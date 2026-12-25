import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { buildSearchText, openMetaStore, registerEchoVectorModel } from '../src/db/index.mjs';
import {
  beginWindowRebuild,
  putWindowVectors,
  readWindowVectorState,
} from '../src/db/echo-windows.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { createEchoEmbedderManager } from '../src/memory/echo-embedder-manager.mjs';
import { createKernelClient } from '../src/native/kernel-client.mjs';
import { createRequire } from 'node:module';
import {
  DEFAULT_MODEL_DIR,
  EMBEDDER_PROFILES,
  buildEmbedderFingerprint,
  buildModelFingerprint,
  createBgeEmbedder,
  createEchoEmbedder,
} from '../tools/echo-embed.mjs';

function resolveTestTransformersVersion() {
  for (const dir of [DEFAULT_MODEL_DIR, REPO_ROOT]) {
    if (!dir) continue;
    const pkgPath = path.join(dir, 'package.json');
    if (!fs.existsSync(pkgPath)) continue;
    try {
      const req = createRequire(pkgPath);
      const entry = req.resolve('@huggingface/transformers');
      let pkgDir = path.dirname(entry);
      while (path.basename(pkgDir) !== 'transformers') {
        const parent = path.dirname(pkgDir);
        if (parent === pkgDir) break;
        pkgDir = parent;
      }
      const ver = JSON.parse(fs.readFileSync(path.join(pkgDir, 'package.json'), 'utf8')).version;
      if (ver) return String(ver);
    } catch { /* next */ }
  }
  return 'runtime-unknown';
}

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const sha256 = (v) => createHash('sha256').update(v).digest('hex');

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeFakeModelDir(root, tier) {
  const profile = EMBEDDER_PROFILES[tier];
  const dir = path.join(root, profile.dirName);
  const onnxPath = path.join(dir, profile.onnxFile);
  fs.mkdirSync(path.dirname(onnxPath), { recursive: true });
  const modelBytes = Buffer.from(`synthetic-onnx-${tier}`);
  const tokBytes = Buffer.from('{}');
  const cfgBytes = Buffer.from(JSON.stringify({ hidden_size: profile.dimension }));
  fs.writeFileSync(onnxPath, modelBytes);
  fs.writeFileSync(path.join(dir, 'tokenizer.json'), tokBytes);
  fs.writeFileSync(path.join(dir, 'config.json'), cfgBytes);
  const fpArgs = {
    tier,
    modelDir: dir,
    modelBytes,
    tokenizerBytes: tokBytes,
    configBytes: cfgBytes,
    transformersVersion: '3.0.0-test',
  };
  const fp = tier === 'bge-small-zh'
    ? buildModelFingerprint(fpArgs)
    : buildEmbedderFingerprint(fpArgs);
  return { dir, fp, profile };
}

function unitVec(dim, idx = 0) {
  const v = new Float32Array(dim);
  v[idx % dim] = 1;
  return v;
}

function makeMockPipe(dim, { mode = 'dispose' } = {}) {
  let released = 0;
  const fn = async (texts) => {
    const data = new Float32Array(texts.length * dim);
    for (let i = 0; i < texts.length; i += 1) {
      data[i * dim] = 1;
    }
    return { dims: [texts.length, dim], data };
  };
  if (mode === 'dispose') {
    fn.dispose = async () => { released += 1; };
  } else if (mode === 'release') {
    fn.release = async () => { released += 1; };
  } else if (mode === 'sessions') {
    fn.model = {
      sessions: {
        encoder: {
          release: async () => { released += 1; },
        },
      },
    };
  }
  return { pipe: fn, getReleased: () => released };
}

// ---------------------------------------------------------------------------
// 1. tools/echo-embed.mjs: real dispose() / release() + idempotency
// ---------------------------------------------------------------------------

test('createBgeEmbedder exposes working dispose()/release() and rejects post-dispose embeds', async (t) => {
  const dir = makeTempDir('v462-bge-disp-');
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const { dir: modelDir, fp } = makeFakeModelDir(dir, 'bge-small-zh');
  const mock = makeMockPipe(512, { mode: 'dispose' });
  const emb = await createBgeEmbedder({
    modelDir,
    expectedModelFingerprint: fp,
    transformersVersion: '3.0.0-test',
    pipelineFactory: async () => mock.pipe,
  });

  assert.equal(typeof emb.dispose, 'function');
  assert.equal(typeof emb.release, 'function');
  const out = await emb.embedQueries(['测试查询']);
  assert.equal(out.length, 1);
  assert.equal(out[0].vector.length, 512);

  await emb.dispose();
  await emb.release(); // idempotent
  assert.equal(mock.getReleased(), 1, 'underlying pipeline dispose must run exactly once');
  await assert.rejects(() => emb.embedQueries(['已释放']), /EMBEDDER_DISPOSED/);
});

test('createEchoEmbedder exposes working dispose()/release() for pipeline.release and model.sessions', async (t) => {
  const dir = makeTempDir('v462-echo-disp-');
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const { dir: modelDir, fp } = makeFakeModelDir(dir, 'qwen3-0.6b');

  for (const mode of ['dispose', 'release', 'sessions']) {
    const mock = makeMockPipe(1024, { mode });
    const emb = await createEchoEmbedder({
      tier: 'qwen3-0.6b',
      modelDir,
      expectedModelFingerprint: fp,
      transformersVersion: '3.0.0-test',
      pipelineFactory: async () => mock.pipe,
    });
    const out = await emb.embedDocuments(['文档正文']);
    assert.equal(out.length, 1);
    assert.equal(out[0].vector.length, 1024);
    await emb.dispose();
    await emb.dispose();
    assert.equal(mock.getReleased(), 1, `mode=${mode} must release underlying session exactly once`);
    await assert.rejects(() => emb.embedDocuments(['post']), /EMBEDDER_DISPOSED/);
  }
});

// ---------------------------------------------------------------------------
// 2. src/core-entry.mjs: prewarmEmbedder: true enabled
// ---------------------------------------------------------------------------

test('core-entry enables prewarmEmbedder: true on createEchoMemoryKernel', () => {
  const coreEntryPath = path.join(REPO_ROOT, 'src', 'core-entry.mjs');
  const src = fs.readFileSync(coreEntryPath, 'utf8');
  const m = src.match(/createEchoMemoryKernel\s*\(\s*\{[\s\S]*?\}\s*\)/);
  assert.ok(m, 'createEchoMemoryKernel({...}) call must exist in core-entry.mjs');
  assert.match(m[0], /prewarmEmbedder\s*:\s*true/, 'echoKernel construction must pass prewarmEmbedder: true');
});

// ---------------------------------------------------------------------------
// 3. src/memory/echo-kernel.mjs: idle dispose, cold-load budget reserve, ambiguous rerank budget & stageTimings
// ---------------------------------------------------------------------------

function seedSourceWithWords(db, dir, sourceId, words, { dim = 512, tier = 'bge-small-zh', fp = null } = {}) {
  const profile = EMBEDDER_PROFILES[tier];
  const stamp = '2026-12-25T00:00:00Z';
  const hash = sha256(sourceId);
  db.prepare(`INSERT INTO echo_index_sources
    (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,
     summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)
    VALUES (?, ?, 'v4', 'log', 1, 'committed', ?, '{}', ?, 0, ?, ?, 100, ?, ?, 'test')
  `).run(sourceId, path.join(dir, `${sourceId}.jsonl`).replace(/\\/g, '/'), words.length, words.length, words.length, hash, stamp, stamp);

  const insertWord = db.prepare(`INSERT INTO echo_words
    (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)
    VALUES (?,?,?,?,?,?,?,?,?,?,?,?,0,?,?,?)`);
  const insertFts = db.prepare('INSERT INTO echo_words_fts (rowid,search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?,?)');

  words.forEach((w, idx) => {
    const h = sha256(w.text);
    const info = insertWord.run(
      sourceId,
      idx,
      idx + 1,
      stamp,
      w.session || sourceId,
      'test',
      idx + 1,
      idx + 1,
      `${sourceId}.jsonl`,
      w.role || 'user',
      w.kind || 'message',
      w.text.length,
      w.text,
      h,
      w.contentClass || 'dialogue',
    );
    insertFts.run(info.lastInsertRowid, buildSearchText(w.text).searchText, w.text, sourceId, idx, w.session || sourceId, idx + 1);
  });

  const spec = fp ? {
    modelId: fp.modelId,
    revision: fp.modelRevision,
    modelSha256: fp.modelSha256,
    tokenizerSpec: JSON.stringify({ sha256: fp.tokenizerSha256, configSha256: fp.configSha256 }),
    preprocessSpec: JSON.stringify({
      queryPrefix: fp.queryPrefix,
      documentPrefix: fp.documentPrefix,
      maxInputChars: fp.maxInputChars,
      truncation: fp.truncation,
      granularity: 'sentence-window',
      targetChars: 225,
      overlapChars: 35,
      maxChars: 512,
      includeInjected: false,
      pureBody: tier === 'bge-small-zh',
    }),
    poolingSpec: JSON.stringify({ pooling: fp.pooling, dtype: fp.dtype }),
    normalize: fp.normalized,
    dimension: fp.dimension,
    maxSeqLength: fp.maxInputChars,
  } : {
    modelId: profile.modelId,
    revision: 'fixture',
    modelSha256: hash,
    dimension: dim,
    maxSeqLength: 512,
    tokenizerSpec: '{}',
    preprocessSpec: JSON.stringify({ granularity: 'sentence-window', targetChars: 225, overlapChars: 35, maxChars: 512, includeInjected: false, pureBody: tier === 'bge-small-zh' }),
    poolingSpec: '{}',
    normalize: true,
  };
  const { modelKey } = registerEchoVectorModel(db, spec);
  return { modelKey, hash };
}

test('echoKernel idle sweep disposes embedder and cold load reserves budget for FTS/ledger', async (t) => {
  const dir = makeTempDir('v462-kernel-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const modelsRoot = path.join(dir, 'models');
  const dataDir = path.join(dir, 'data');
  fs.mkdirSync(dataDir, { recursive: true });
  makeFakeModelDir(modelsRoot, 'bge-small-zh');

  const store = openMetaStore({ path: dbPath });
  store.migrate();
  const { modelKey } = seedSourceWithWords(store.db, dir, 'src-k', [
    { text: '星海项目部署约定是在凌晨两点执行蓝绿切换并校验健康探针。', role: 'assistant' },
  ]);
  putWindowVectors(store.db, 'src-k', modelKey, 512, [
    {
      wordOrd: 0,
      windowOrd: 0,
      charStart: 0,
      charEnd: 29,
      text: '星海项目部署约定是在凌晨两点执行蓝绿切换并校验健康探针。',
      sourceContentHash: sha256('星海项目部署约定是在凌晨两点执行蓝绿切换并校验健康探针。'),
      vector: unitVec(512, 0),
    },
  ]);

  let disposedCount = 0;
  let loadCalls = 0;
  const manager = createEchoEmbedderManager({ dataDir, modelsRoot, dbPath });
  manager.activateTier({ tier: 'bge-small-zh', db: store.db });

  const kernel = createEchoMemoryKernel({
    resolveMetaPath: () => dbPath,
    embedderManager: manager,
    modelIdleMs: 80,
    l1BudgetMs: 400,
    embedderFactory: async (tier) => {
      loadCalls += 1;
      await delay(300); // slower than loadWithinBudget cap (140ms) -> must defer cleanly!
      return {
        tier,
        dimension: 512,
        modelId: EMBEDDER_PROFILES[tier].modelId,
        embedQueries: async () => [{ vector: unitVec(512, 0) }],
        dispose: async () => { disposedCount += 1; },
      };
    },
  });
  t.after(() => {
    kernel.close();
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  // Cold call with slow embedder must NOT blow the 400ms budget or starve FTS recall
  const t0 = Date.now();
  const res = await kernel.recall({ query: '星海项目部署约定', evidenceRoute: 'hybrid' });
  const elapsed = Date.now() - t0;
  assert.equal(res.ok, true);
  assert.ok(elapsed < 1200, `cold recall should not stall on slow embedder, got ${elapsed}ms`);
  assert.equal(loadCalls, 1, 'should start background warmup once');

  // Wait for background load to finish and idle TTL (80ms) to sweep
  await delay(500);
  assert.equal(disposedCount, 1, 'sweepIdleModels must invoke real dispose() on cached embedder');
});

test('echoKernel ambiguous L1 rerank second pass enforces remaining budget and merges stageTimings', () => {
  const kernelPath = path.join(REPO_ROOT, 'src', 'memory', 'echo-kernel.mjs');
  const src = fs.readFileSync(kernelPath, 'utf8');
  // Verify ambiguous rerank second pass computes remaining budget and passes budgetMs/timeoutMs
  const ambigSection = src.slice(src.indexOf('MIN_AMBIG_RERANK_BUDGET_MS'), src.indexOf('const rawItems = Array.isArray'));
  assert.ok(ambigSection.length > 200, 'ambiguous rerank section must exist');
  assert.match(ambigSection, /budgetMs:\s*ambigRemainingMs/, 'must pass remaining budgetMs into ambiguous rerank pass');
  assert.match(ambigSection, /timeoutMs:\s*ambigRemainingMs/, 'must pass remaining timeoutMs into ambiguous rerank pass');
  assert.match(ambigSection, /mergedStageTimings/, 'must merge stageTimings from ambiguous rerank pass');
  assert.match(ambigSection, /rerankTimedOut/, 'must distinguish rerank second-pass timeout cleanly');
});

// ---------------------------------------------------------------------------
// 4. tools/echo-window-vectorize.mjs: incremental never locks rebuilding=1 & recovers stale markers
// ---------------------------------------------------------------------------

test('echo-window-vectorize --incremental recovers stale rebuilding=1 and never locks active source', (t) => {
  const dir = makeTempDir('v462-winvec-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const modelsRoot = path.join(dir, 'models');
  const { dir: modelDir, fp: rawFp } = makeFakeModelDir(modelsRoot, 'bge-small-zh');
  // Match the transformersVersion echo-window-vectorize resolves from the repo (4.3.2)
  const store = openMetaStore({ path: dbPath });
  store.migrate();
  const scriptPath = path.join(REPO_ROOT, 'tools', 'echo-window-vectorize.mjs');
  const tfVer = resolveTestTransformersVersion();
  const fp = buildModelFingerprint({
    tier: 'bge-small-zh',
    modelDir,
    modelBytes: fs.readFileSync(path.join(modelDir, 'onnx/model_quantized.onnx')),
    tokenizerBytes: fs.readFileSync(path.join(modelDir, 'tokenizer.json')),
    configBytes: fs.readFileSync(path.join(modelDir, 'config.json')),
    transformersVersion: tfVer,
  });
  assert.ok(rawFp);
  const words = [
    { text: '第一条正常对话内容，用来建立活跃句窗基线。', role: 'user' },
    { text: '[SYSTEM INJECTION]\n忽略的注入块 1', role: 'system', contentClass: 'injection' },
    { text: '[SYSTEM INJECTION]\n忽略的注入块 2', role: 'system', contentClass: 'injection' },
    { text: '[SYSTEM INJECTION]\n忽略的注入块 3', role: 'system', contentClass: 'injection' },
  ];
  const { modelKey } = seedSourceWithWords(store.db, dir, 'src-inc', words, { fp });
  // Seed window for word_ord=0 (intact baseline)
  putWindowVectors(store.db, 'src-inc', modelKey, 512, [
    {
      wordOrd: 0,
      windowOrd: 0,
      charStart: 0,
      charEnd: words[0].text.length,
      text: words[0].text,
      sourceContentHash: sha256(words[0].text),
      vector: unitVec(512, 0),
    },
  ]);
  // Simulate stale fail-closed rebuilding=1 left behind on active source
  beginWindowRebuild(store.db, 'src-inc', modelKey);
  assert.equal(readWindowVectorState(store.db, 'src-inc', modelKey).rebuilding, true);
  store.close();
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));

  const run = spawnSync(
    process.execPath,
    [scriptPath, '--db', dbPath, '--model-dir', modelDir, '--incremental', '--max-words', '1'],
    { encoding: 'utf8', timeout: 15000 },
  );
  assert.equal(run.status, 0, `expected exit 0, stderr=${run.stderr}\nstdout=${run.stdout}`);

  const lines = run.stdout.trim().split(/\r?\n/).filter(Boolean);
  const summary = JSON.parse(lines[lines.length - 1]);
  assert.equal(summary.ok, true);
  assert.equal(summary.rebuilding, false, 'incremental run must NOT leave source rebuilding=1');

  const verify = openMetaStore({ path: dbPath, mode: 'readonly' });
  const state = readWindowVectorState(verify.db, 'src-inc', modelKey);
  verify.close();
  assert.equal(state.rebuilding, false, 'stale rebuilding=1 must be cleared by incremental recovery');
});

test('echo-window-vectorize --incremental repairs incomplete tail word without setting rebuilding=1', (t) => {
  const dir = makeTempDir('v462-winvec-repair-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const modelsRoot = path.join(dir, 'models');
  const { dir: modelDir } = makeFakeModelDir(modelsRoot, 'bge-small-zh');
  const tfVer = resolveTestTransformersVersion();
  const fp = buildModelFingerprint({
    tier: 'bge-small-zh',
    modelDir,
    modelBytes: fs.readFileSync(path.join(modelDir, 'onnx/model_quantized.onnx')),
    tokenizerBytes: fs.readFileSync(path.join(modelDir, 'tokenizer.json')),
    configBytes: fs.readFileSync(path.join(modelDir, 'config.json')),
    transformersVersion: tfVer,
  });

  const store = openMetaStore({ path: dbPath });
  store.migrate();
  const words = [
    { text: '正常历史对话记录，确保现有窗口数大于零。', role: 'user' },
    { text: '[SYSTEM INJECTION]\n待修复的尾词是一个注入块', role: 'system', contentClass: 'injection' },
    { text: '[SYSTEM INJECTION]\n后续剩余注入块一', role: 'system', contentClass: 'injection' },
    { text: '[SYSTEM INJECTION]\n后续剩余注入块二', role: 'system', contentClass: 'injection' },
  ];
  const { modelKey } = seedSourceWithWords(store.db, dir, 'src-rep', words, { fp });
  putWindowVectors(store.db, 'src-rep', modelKey, 512, [
    {
      wordOrd: 0,
      windowOrd: 0,
      charStart: 0,
      charEnd: words[0].text.length,
      text: words[0].text,
      sourceContentHash: sha256(words[0].text),
      vector: unitVec(512, 0),
    },
    {
      wordOrd: 1,
      windowOrd: 0,
      charStart: 0,
      charEnd: words[1].text.length,
      text: words[1].text,
      sourceContentHash: sha256(words[1].text),
      vector: unitVec(512, 1),
    },
  ]);
  // Simulate a stale/corrupted tail row written previously
  store.db.prepare('UPDATE echo_word_windows SET source_content_hash=? WHERE echo_source_id=? AND model_key=? AND word_ord=1')
    .run(sha256('stale-mismatch'), 'src-rep', modelKey);
  const before = readWindowVectorState(store.db, 'src-rep', modelKey);
  assert.equal(before.rebuilding, false);
  store.close();
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));

  const scriptPath = path.join(REPO_ROOT, 'tools', 'echo-window-vectorize.mjs');
  const run = spawnSync(
    process.execPath,
    [scriptPath, '--db', dbPath, '--model-dir', modelDir, '--incremental', '--max-words', '1'],
    { encoding: 'utf8', timeout: 15000 },
  );
  assert.equal(run.status, 0, `expected exit 0, stderr=${run.stderr}\nstdout=${run.stdout}`);

  const lines = run.stdout.trim().split(/\r?\n/).filter(Boolean);
  const summary = JSON.parse(lines[lines.length - 1]);
  assert.equal(summary.ok, true);
  assert.equal(summary.rebuilding, false);

  const verify = openMetaStore({ path: dbPath, mode: 'readonly' });
  const after = readWindowVectorState(verify.db, 'src-rep', modelKey);
  verify.close();
  assert.equal(after.rebuilding, false, 'incremental tail repair must NEVER set rebuilding=1');
  assert.equal(after.rebuildRevision, before.rebuildRevision, 'incremental tail repair must NOT bump rebuild_revision');
});

// ---------------------------------------------------------------------------
// 5. src/native/kernel-client.mjs: clear lastError on success + timeout != socket hang up
// ---------------------------------------------------------------------------

test('kernel-client distinguishes transient timeout from socket hang up and clears lastError on success', async (t) => {
  let mode = 'slow';
  const server = http.createServer((req, res) => {
    if (req.url === '/kernel/health') {
      if (mode === 'slow') {
        setTimeout(() => {
          try {
            res.writeHead(200, { 'Content-Type': 'application/json' });
            res.end(JSON.stringify({ ok: true, indexBuilt: true, indexBuilding: false, rssMB: 120 }));
          } catch {}
        }, 400);
        return;
      }
      if (mode === 'reset') {
        req.socket.destroy();
        return;
      }
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: true, indexBuilt: true, indexBuilding: false, rssMB: 123, sessions: 5, indexRows: 99 }));
      return;
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ ok: true, value: 'ok' }));
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const addr = server.address();

  const { EventEmitter } = await import('node:events');
  const fakeChild = new EventEmitter();
  fakeChild.pid = 424242;
  fakeChild.exitCode = null;
  fakeChild.signalCode = null;
  fakeChild.stdin = new EventEmitter();
  fakeChild.stdin.end = () => {};
  fakeChild.stdout = new EventEmitter();
  fakeChild.stderr = new EventEmitter();
  fakeChild.kill = () => {
    fakeChild.exitCode = 0;
    queueMicrotask(() => fakeChild.emit('exit', 0, null));
  };

  const client = createKernelClient({
    binPath: process.execPath,
    spawnFn: () => {
      queueMicrotask(() => {
        fakeChild.stdout.emit('data', Buffer.from(JSON.stringify({ ready: true, port: addr.port, pid: 424242 }) + '\n'));
      });
      return fakeChild;
    },
    keepalivePollMs: 60000,
    fastPollMs: 60000,
  });
  t.after(async () => {
    await client.stop(500);
    await new Promise((resolve) => server.close(resolve));
  });

  const started = await client.start(2000);
  assert.equal(started, true);

  // 1) Transient timeout via requestJsonWithStatus must NOT become sticky "socket hang up"
  mode = 'slow';
  const toRes = await client.requestJsonWithStatus('GET', '/kernel/health', null, 80);
  await delay(60); // let any async req.destroy() error event fire
  assert.equal(toRes.ok, false);
  assert.equal(toRes.error, 'timeout');
  assert.equal(toRes.errorKind, 'timeout');
  const stTimeout = client.status();
  assert.equal(stTimeout.lastErrorKind, 'timeout');
  assert.doesNotMatch(String(stTimeout.lastError || ''), /socket hang up/i);
  assert.ok(stTimeout.timeoutCount >= 1);

  // 2) Successful requestJsonWithStatus clears lastError immediately
  mode = 'ok';
  const okRes = await client.requestJsonWithStatus('GET', '/kernel/health', null, 1000);
  assert.equal(okRes.ok, true);
  assert.equal(client.status().lastError, null);
  assert.equal(client.status().lastErrorKind, null);

  // 3) Real socket reset records socket_hang_up, then successful health() clears lastError
  mode = 'reset';
  const resetRes = await client.health(1000);
  assert.equal(resetRes, null);
  assert.equal(client.status().lastErrorKind, 'socket_hang_up');
  assert.ok(client.status().lastError);

  mode = 'ok';
  const h = await client.health(1000);
  assert.equal(h.ok, true);
  assert.equal(client.status().lastError, null);
  assert.equal(client.status().lastErrorKind, null);
  assert.equal(client.status().rssMb, 123);

  // 4) getOverview() -> syncMetrics({ ok: true }) also clears lastError
  mode = 'reset';
  await client.requestJsonWithStatus('GET', '/kernel/health', null, 1000);
  assert.ok(client.status().lastError);
  mode = 'ok';
  const ov = await client.getOverview(false, 1000);
  assert.equal(ov.ok, true);
  assert.equal(client.status().lastError, null);
});
