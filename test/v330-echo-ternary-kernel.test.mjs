// test/v330-echo-ternary-kernel.test.mjs —— Wave 2 ECHO-T0 三进制加速内核端到端集成验收测试
// 覆盖：
//   1. 同步契约守卫（searchWindowVectors 保持同步、echo-ternary-client 零 node:sqlite / tools 反向依赖）
//   2. 二进制帧编码精确性（4B 对齐 + Float32 LE 零舍入）
//   3. 真实 Rust agent-soul-kernel 在线加速（Stage 0 + Stage 1 + 增量 DeltaTail + clear/replace 失效）
//   4. 强制 kill Kernel 无感回落同步路径 + 3 次失败进 OPEN 断路器 + 零 stderr 噪音红线
//   5. 硬超时回落（显式 50ms 覆盖默认 100ms）+ warming:true 不触发断路器
//   6. strictMode() 与 AGENT_SOUL_ECHO_TERNARY=off 自动旁路
//   7. ECHO_WINDOW_STALE fail-closed 交付前强校验守卫 + echoHybridSearch 热路径集成

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

import { openMetaStore } from '../src/db/index.mjs';
import { buildSearchText } from '../src/db/search.mjs';
import { registerEchoVectorModel } from '../src/db/echo-vectors.mjs';
import { putWindowVectors, clearWindowVectors } from '../src/db/echo-windows.mjs';
import { searchWindowVectors, searchWindowVectorsAsync } from '../src/db/echo-window-search.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import {
  encodeTernarySearchFrame,
  searchTernaryKernel,
  syncTernaryKernel,
  getTernaryKernelStatus,
  getTernaryClientStats,
  resetTernaryCircuitBreaker,
  setTernaryKernelEndpointForTest,
} from '../src/db/echo-ternary-client.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function sha256(s) {
  return crypto.createHash('sha256').update(String(s), 'utf8').digest('hex');
}

function makeNormalizedVector(dim, seedInt) {
  const vec = new Float32Array(dim);
  let s = (seedInt >>> 0) || 1;
  let normSq = 0;
  for (let i = 0; i < dim; i += 1) {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    const raw = ((s >>> 8) / 16777216) * 2 - 1;
    // 注入轻微锥心偏置以测试 Centered+FWHT
    const v = raw * 0.35 + (i === 11 ? -0.4 : 0.03);
    vec[i] = v;
    normSq += v * v;
  }
  const inv = 1 / Math.sqrt(normSq);
  for (let i = 0; i < dim; i += 1) vec[i] *= inv;
  return vec;
}

function findKernelBinaryForTest() {
  const binName = process.platform === 'win32' ? 'agent-soul-kernel.exe' : 'agent-soul-kernel';
  const cands = [
    path.join(REPO_ROOT, 'native', 'agent-soul-kernel', 'target', 'release', binName),
    path.join(REPO_ROOT, 'native', 'agent-soul-kernel', 'target', 'debug', binName),
    path.join(REPO_ROOT, 'native', 'agent-soul-kernel', 'target', 'x86_64-pc-windows-gnu', 'release', binName),
    path.join(REPO_ROOT, 'bin', binName),
  ];
  for (const c of cands) {
    if (fs.existsSync(c)) return c;
  }
  return null;
}

async function startTempKernel(binPath, dataDir) {
  return new Promise((resolve, reject) => {
    const child = spawn(binPath, ['--data-dir', dataDir, '--port', '0', '--watch-stdin'], {
      windowsHide: true,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    let buf = '';
    let settled = false;
    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      try { child.kill('SIGKILL'); } catch {}
      reject(new Error('temp rust kernel startup timed out'));
    }, 8000);
    timer.unref?.();

    child.stdout.on('data', (chunk) => {
      if (settled) return;
      buf += chunk.toString('utf8');
      let nl;
      while ((nl = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, nl).trim();
        buf = buf.slice(nl + 1);
        if (!line) continue;
        try {
          const info = JSON.parse(line);
          if (info && info.ready && Number(info.port) > 0) {
            settled = true;
            clearTimeout(timer);
            resolve({
              child,
              port: Number(info.port),
              async stop() {
                try { child.stdin.end(); } catch {}
                try { child.kill('SIGKILL'); } catch {}
                await new Promise((r) => {
                  if (child.exitCode !== null || child.signalCode !== null) return r();
                  child.once('exit', () => r());
                  setTimeout(r, 800).unref?.();
                });
              },
            });
            return;
          }
        } catch {}
      }
    });
    child.on('exit', (code) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        reject(new Error(`temp rust kernel exited early with code ${code}`));
      }
    });
  });
}

function seedWindowTestDb({ count = 1280, dim = 512 } = {}) {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v330-ternary-'));
  const dbPath = path.join(tmpDir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;
  const now = '2026-12-11T00:00:00.000Z';
  const sourceId = 'src-ternary-v330';

  db.prepare(`
    INSERT INTO echo_index_sources
      (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
       words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES (?, '/virtual/ternary', 'echo-index/1', 'log', 1, 'committed', ?, ?, ?, 0, 0, ?, 4096, ?, ?, 'test')
  `).run(sourceId, count, JSON.stringify({ seq: count }), count, 'b'.repeat(64), now, now);

  const model = registerEchoVectorModel(db, {
    modelId: 'test-bge-512',
    revision: '1.0',
    modelSha256: 'c'.repeat(64),
    tokenizerSpec: 'bert-wordpiece-v1',
    preprocessSpec: 'sentence-window:v1:225/35',
    poolingSpec: 'cls',
    normalize: true,
    dimension: dim,
    maxSeqLength: 512,
  });
  const modelKey = model.modelKey;

  const insertWord = db.prepare(`
    INSERT INTO echo_words (
      echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
      role, kind, len, truncated, text, content_hash, content_class
    ) VALUES (?, ?, ?, ?, ?, 'ws-t0', ?, 1, 't0.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
  `);
  const insertFts = db.prepare(
    'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
  );

  const vectors = [];
  const winRows = [];
  db.exec('BEGIN IMMEDIATE');
  try {
    for (let i = 0; i < count; i += 1) {
      const txt = i === 777
        ? 'ECHO-T0 三进制加速内核核心参数：自适应窗口 M*(N) 与 F3[x] CRC 校验锚点。'
        : `测试句窗记忆条目编号 #${i}，用于验证位切片三进制召回与精确精排一致性。`;
      const hash = sha256(txt);
      const sess = `sess-${Math.floor(i / 50)}`;
      const rid = Number(insertWord.run(sourceId, i, i + 1, now, sess, i + 1, txt.length, txt, hash).lastInsertRowid);
      if (i === 777 || i < 10) {
        const built = buildSearchText(txt);
        insertFts.run(rid, built.searchText, txt, sourceId, i, sess, i + 1);
      }
      const vec = makeNormalizedVector(dim, 10000 + i * 37);
      vectors.push(vec);
      winRows.push({
        wordOrd: i,
        windowOrd: 0,
        charStart: 0,
        charEnd: txt.length,
        text: txt,
        sourceContentHash: hash,
        vector: vec,
      });
    }
    db.exec('COMMIT');
  } catch (e) {
    try { db.exec('ROLLBACK'); } catch {}
    throw e;
  }

  putWindowVectors(db, sourceId, modelKey, dim, winRows, { mode: 'replace' });

  return {
    tmpDir,
    dbPath,
    store,
    db,
    sourceId,
    modelKey,
    dim,
    vectors,
    cleanup() {
      try { store.close(); } catch {}
      try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
    },
  };
}

test('1. 架构契约守卫：searchWindowVectors 保持同步 + echo-ternary-client 无禁忌导入 + 二进制帧精确编码', () => {
  assert.equal(searchWindowVectors.constructor.name, 'Function', 'searchWindowVectors must remain synchronous');
  assert.equal(searchWindowVectorsAsync.constructor.name, 'AsyncFunction', 'searchWindowVectorsAsync must be async');

  const clientSrc = fs.readFileSync(path.join(REPO_ROOT, 'src', 'db', 'echo-ternary-client.mjs'), 'utf8');
  assert.equal(/['"]node:sqlite['"]/.test(clientSrc), false, 'echo-ternary-client must NOT import node:sqlite');
  assert.equal(/from\s+['"][^'"]*tools\//.test(clientSrc), false, 'src/db must NOT import tools/');

  const q = new Float32Array([0.125, -0.5, 0.75, 1.0]);
  const meta = { dbPath: 'D:/tmp/m.sqlite', dim: 4, limit: 5 };
  const frame = encodeTernarySearchFrame(meta, q);
  const metaLen = frame.readUInt32LE(0);
  const padded = (metaLen + 3) & ~3;
  assert.equal(frame.length, 4 + padded + 16);
  const decodedMeta = JSON.parse(frame.subarray(4, 4 + metaLen).toString('utf8'));
  assert.deepEqual(decodedMeta, meta);
  for (let i = 0; i < 4; i += 1) {
    assert.equal(frame.readFloatLE(4 + padded + i * 4), q[i]);
  }
});

test('2. 真实 Rust Kernel 端到端加速、DeltaTail 增量同步、强杀无感回落与零 stderr 红线', async () => {
  const binPath = findKernelBinaryForTest();
  assert.ok(binPath, 'compiled agent-soul-kernel binary must exist before running integration test');

  const env = seedWindowTestDb({ count: 1280, dim: 512 });
  const kernelDataDir = path.join(env.tmpDir, 'kernel-data');
  fs.mkdirSync(kernelDataDir, { recursive: true });
  const kernel = await startTempKernel(binPath, kernelDataDir);

  // 拦截 stderr 验证降级全程零噪音
  const stderrChunks = [];
  const origStderrWrite = process.stderr.write.bind(process.stderr);
  const origConsoleError = console.error.bind(console);
  process.stderr.write = (chunk, ...rest) => {
    stderrChunks.push(String(chunk));
    return origStderrWrite(chunk, ...rest);
  };
  console.error = (...args) => {
    stderrChunks.push(args.join(' '));
    return origConsoleError(...args);
  };

  try {
    resetTernaryCircuitBreaker();
    setTernaryKernelEndpointForTest({ host: '127.0.0.1', port: kernel.port });

    // 2a. 显式 sync 建库，确认 > 1024 行真实启用 Stage 0 + Stage 1
    const syncRes = await syncTernaryKernel({
      dbPath: env.dbPath,
      libraryDir: env.tmpDir,
      echoSourceId: env.sourceId,
      modelKey: env.modelKey,
      dim: env.dim,
      wait: true,
    });
    assert.equal(syncRes.ok, true);
    assert.equal(syncRes.ready, true);
    assert.equal(syncRes.rows, 1280);

    const status = await getTernaryKernelStatus();
    assert.equal(status.ok, true);
    assert.equal(status.shards.length, 1);

    // 2b. 在线查询：对比 Rust ternary-t0 与 Node 同步 Float32 精确全扫 Top-10
    const queryVec = env.vectors[777];
    const refSync = searchWindowVectors(env.db, queryVec, {
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      limit: 10,
    });
    const fastAsync = await searchWindowVectorsAsync(env.db, queryVec, {
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      limit: 10,
    });

    assert.equal(fastAsync.store, 'meta.sqlite (ternary-t0)');
    assert.equal(fastAsync.mode, 'ternary-t0');
    assert.equal(fastAsync.scanned, 1280);
    assert.equal(fastAsync.results.length, 10);
    assert.equal(fastAsync.results[0].wordOrd, 777);
    assert.equal(fastAsync.results[0].ptr, refSync.results[0].ptr);
    assert.ok(Math.abs(fastAsync.results[0].score - refSync.results[0].score) < 1e-5);

    // 验证 echoHybridSearch 异步热路径无缝走 ternary-t0
    const hybridRes = await echoHybridSearch(env.db, 'ECHO-T0 三进制加速内核核心参数', {
      limit: 5,
      queryVector: queryVec,
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
    });
    assert.equal(hybridRes.abstained, false);
    assert.equal(hybridRes.results[0].wordOrd, 777);

    // 2c. 跨进程风格增量追加 1 条新句窗 -> 自动进入 Rust DeltaTail 立刻可查
    const newWordOrd = 1280;
    const newTxt = '全新增量写入的记忆句窗：验证 DeltaTail 零重扫实时召回。';
    const newHash = sha256(newTxt);
    env.db.prepare(`
      INSERT INTO echo_words (
        echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
        role, kind, len, truncated, text, content_hash, content_class
      ) VALUES (?, ?, ?, '2026-12-11T01:00:00.000Z', 'sess-delta', 'ws-t0', 9999, 1, 't0.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
    `).run(env.sourceId, newWordOrd, newWordOrd + 1, newTxt.length, newTxt, newHash);
    const deltaVec = makeNormalizedVector(env.dim, 999999);
    putWindowVectors(env.db, env.sourceId, env.modelKey, env.dim, [{
      wordOrd: newWordOrd,
      windowOrd: 0,
      charStart: 0,
      charEnd: newTxt.length,
      text: newTxt,
      sourceContentHash: newHash,
      vector: deltaVec,
    }], { mode: 'upsert' });

    const deltaHit = await searchWindowVectorsAsync(env.db, deltaVec, {
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      limit: 5,
    });
    assert.equal(deltaHit.store, 'meta.sqlite (ternary-t0)');
    assert.equal(deltaHit.scanned, 1281);
    assert.equal(deltaHit.ternary.deltaScanned, 1);
    assert.equal(deltaHit.results[0].wordOrd, newWordOrd);
    assert.equal(deltaHit.results[0].ptr, 'log:sess-delta#seq=9999');

    // 2d. ECHO_WINDOW_STALE fail-closed 守卫：底层词条 content_hash 漂移必须立刻抛错，绝不放行脏结果
    env.db.prepare('UPDATE echo_words SET content_hash=? WHERE echo_source_id=? AND word_ord=?')
      .run('d'.repeat(64), env.sourceId, newWordOrd);
    await assert.rejects(
      () => searchWindowVectorsAsync(env.db, deltaVec, {
        modelKey: env.modelKey,
        echoSourceId: env.sourceId,
        limit: 5,
      }),
      (err) => err && err.code === 'ECHO_WINDOW_STALE',
      'assertFreshRows must throw ECHO_WINDOW_STALE even when Rust kernel returns Top-K',
    );
    // 恢复原 hash
    env.db.prepare('UPDATE echo_words SET content_hash=? WHERE echo_source_id=? AND word_ord=?')
      .run(newHash, env.sourceId, newWordOrd);

    // 2e. 强制杀掉 Rust Kernel -> 连续检索无感回落同步路径、触发 3 次断路器、全程零 stderr 噪音！
    await kernel.stop();
    const beforeSkips = getTernaryClientStats().circuitSkips;
    for (let attempt = 0; attempt < 5; attempt += 1) {
      const fb = await searchWindowVectorsAsync(env.db, queryVec, {
        modelKey: env.modelKey,
        echoSourceId: env.sourceId,
        limit: 5,
      });
      assert.equal(fb.store, 'meta.sqlite', 'must silently fall back to synchronous meta.sqlite path');
      assert.equal(fb.results[0].wordOrd, 777);
    }
    const afterStats = getTernaryClientStats();
    assert.equal(afterStats.circuitState, 'OPEN', 'circuit breaker must open after 3 consecutive failures');
    assert.ok(afterStats.circuitSkips >= beforeSkips + 2, 'subsequent calls must short-circuit without network I/O');

    const capturedStderr = stderrChunks.join('');
    assert.equal(capturedStderr.length, 0, `fallback must emit ZERO stderr noise, got: ${capturedStderr}`);
  } finally {
    process.stderr.write = origStderrWrite;
    console.error = origConsoleError;
    setTernaryKernelEndpointForTest(null);
    resetTernaryCircuitBreaker();
    await kernel.stop().catch(() => {});
    env.cleanup();
  }
});

test('3. 硬超时回落、warming 不触发断路器、strictMode 与 AGENT_SOUL_ECHO_TERNARY=off 旁路、clearWindowVectors 失效', async () => {
  const env = seedWindowTestDb({ count: 32, dim: 512 });
  let mockMode = 'warming';
  let mockCalls = 0;

  const server = http.createServer((req, res) => {
    mockCalls += 1;
    if (req.url === '/kernel/echo/ternary/invalidate') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: true, invalidated: 1 }));
      return;
    }
    if (mockMode === 'warming') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: true, ready: false, warming: true, reason: 'shard_not_loaded' }));
      return;
    }
    if (mockMode === 'slow') {
      setTimeout(() => {
        if (!res.writableEnded) {
          res.writeHead(200, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: true, ready: true, results: [] }));
        }
      }, 200).unref?.();
    }
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const { port } = server.address();

  const origStrict = process.env.AGENT_SOUL_ECHO_VECTOR_STRICT;
  const origTernary = process.env.AGENT_SOUL_ECHO_TERNARY;
  try {
    resetTernaryCircuitBreaker();
    setTernaryKernelEndpointForTest({ host: '127.0.0.1', port });

    const q = env.vectors[5];

    // 3a. warming:true 回落同步版，且不增加断路器失败计数
    mockMode = 'warming';
    const rWarm = await searchWindowVectorsAsync(env.db, q, {
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      limit: 5,
    });
    assert.equal(rWarm.store, 'meta.sqlite');
    assert.equal(rWarm.results[0].wordOrd, 5);
    assert.equal(getTernaryClientStats().consecutiveFailures, 0, 'warming must not increment failure counter');

    // 3b. strictMode() 自动旁路，0 网络请求
    const callsBeforeStrict = mockCalls;
    process.env.AGENT_SOUL_ECHO_VECTOR_STRICT = '1';
    const rStrict = await searchWindowVectorsAsync(env.db, q, {
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      limit: 5,
    });
    assert.equal(rStrict.results[0].wordOrd, 5);
    assert.equal(mockCalls, callsBeforeStrict, 'strictMode must bypass ternary kernel completely');
    delete process.env.AGENT_SOUL_ECHO_VECTOR_STRICT;

    // 3c. AGENT_SOUL_ECHO_TERNARY=off 自动旁路
    const callsBeforeOff = mockCalls;
    process.env.AGENT_SOUL_ECHO_TERNARY = 'off';
    const rOff = await searchWindowVectorsAsync(env.db, q, {
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      limit: 5,
    });
    assert.equal(rOff.results[0].wordOrd, 5);
    assert.equal(mockCalls, callsBeforeOff, 'AGENT_SOUL_ECHO_TERNARY=off must bypass kernel');
    delete process.env.AGENT_SOUL_ECHO_TERNARY;

    // 3d. 显式小超时（50ms）硬超时保护：200ms 慢响应必须在 ~50ms 内回落同步版
    mockMode = 'slow';
    const t0 = Date.now();
    const rSlow = await searchWindowVectorsAsync(env.db, q, {
      modelKey: env.modelKey,
      echoSourceId: env.sourceId,
      limit: 5,
      ternaryTimeoutMs: 50,
    });
    const elapsed = Date.now() - t0;
    assert.equal(rSlow.store, 'meta.sqlite');
    assert.equal(rSlow.results[0].wordOrd, 5);
    assert.ok(elapsed < 160, `hard 50ms timeout must abort before 200ms slow response, took ${elapsed}ms`);

    // 3e. clearWindowVectors 触发缓存失效（含 fire-and-forget 通知 Kernel）
    const callsBeforeClear = mockCalls;
    const deleted = clearWindowVectors(env.db, env.sourceId, env.modelKey);
    assert.equal(deleted, 32);
    await new Promise((r) => setTimeout(r, 40));
    assert.ok(mockCalls > callsBeforeClear, 'clearWindowVectors should fire-and-forget invalidate to kernel');

    // 3f. [P2-1] HALF_OPEN 探测期若 encode_failed 必须复位 halfOpenProbing，绝不永久卡死在 circuit_open
    resetTernaryCircuitBreaker();
    mockMode = 'slow';
    for (let i = 0; i < 3; i += 1) {
      await searchTernaryKernel({ dbPath: env.dbPath, dim: env.dim, limit: 5 }, q, { timeoutMs: 20 });
    }
    assert.equal(getTernaryClientStats().circuitState, 'OPEN');

    const origDateNow = Date.now;
    const baseNow = origDateNow();
    Date.now = () => baseNow + 20000; // 越过 15s 冷却窗口进入 HALF_OPEN
    try {
      const circularMeta = { dbPath: env.dbPath };
      circularMeta.self = circularMeta;
      const encFail = await searchTernaryKernel(circularMeta, q, { timeoutMs: 50 });
      assert.equal(encFail.reason, 'encode_failed');
      assert.notEqual(getTernaryClientStats().circuitState, 'HALF_OPEN', 'encode_failed 必须复位 halfOpenProbing');

      mockMode = 'warming';
      const probeOk = await searchTernaryKernel({ dbPath: env.dbPath, dim: env.dim, limit: 5 }, q, { timeoutMs: 50 });
      assert.notEqual(probeOk.reason, 'circuit_open', '复位后后续探测请求不得永久卡死在 circuit_open');
      assert.equal(getTernaryClientStats().circuitState, 'CLOSED');
    } finally {
      Date.now = origDateNow;
    }
  } finally {
    if (origStrict === undefined) delete process.env.AGENT_SOUL_ECHO_VECTOR_STRICT;
    else process.env.AGENT_SOUL_ECHO_VECTOR_STRICT = origStrict;
    if (origTernary === undefined) delete process.env.AGENT_SOUL_ECHO_TERNARY;
    else process.env.AGENT_SOUL_ECHO_TERNARY = origTernary;
    setTernaryKernelEndpointForTest(null);
    resetTernaryCircuitBreaker();
    server.close();
    env.cleanup();
  }
});
