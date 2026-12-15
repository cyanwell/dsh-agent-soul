import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { createKernelClient, findKernelBinary } from '../src/native/kernel-client.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function requireKernelBinary(t) {
  const bin = findKernelBinary({ root: REPO_ROOT });
  if (!bin) {
    if (process.env.AGENT_SOUL_ALLOW_RUST_SKIP === '1') {
      t.skip('agent-soul-kernel binary not built (explicit AGENT_SOUL_ALLOW_RUST_SKIP=1)');
      return null;
    }
    assert.fail(
      'agent-soul-kernel binary not found (expected bin/agent-soul-kernel.exe). ' +
      'Build native/agent-soul-kernel first, or set AGENT_SOUL_ALLOW_RUST_SKIP=1 explicitly.'
    );
  }
  return bin;
}

function httpJson(port, method, reqPath, body = null) {
  return new Promise((resolve, reject) => {
    const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      headers: payload
        ? { 'Content-Type': 'application/json', 'Content-Length': payload.length }
        : undefined,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        try {
          resolve({
            status: res.statusCode,
            body: JSON.parse(Buffer.concat(chunks).toString('utf8') || 'null'),
          });
        } catch (e) {
          reject(e);
        }
      });
    });
    req.on('error', reject);
    if (payload) req.write(payload);
    req.end();
  });
}

function spawnRawKernel(bin, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(bin, args, {
      windowsHide: true,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    let buf = '';
    const timer = setTimeout(() => {
      try { child.kill(); } catch {}
      reject(new Error('raw kernel startup timeout'));
    }, 5000);
    child.on('error', (err) => {
      clearTimeout(timer);
      reject(err);
    });
    child.stdout.on('data', (chunk) => {
      buf += chunk.toString('utf8');
      const nl = buf.indexOf('\n');
      if (nl < 0) return;
      const line = buf.slice(0, nl).trim();
      try {
        const info = JSON.parse(line);
        if (info && info.ready && info.port > 0) {
          clearTimeout(timer);
          resolve({ child, port: info.port, pid: info.pid });
        }
      } catch {}
    });
  });
}

test('Rust kernel: overview, SessionMeta, CJK 2-gram search scoring, frames, diagnose & status', async (t) => {
  const bin = requireKernelBinary(t);
  if (!bin) return;

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-rust-kernel-core-'));
  const soulDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-rust-soul-'));
  fs.writeFileSync(path.join(soulDir, 'notes.md'), '# 测试书房文档\n内容用于测试扫描缓存\n', 'utf8');

  const kernel = createKernelClient({ binPath: bin, dataDir: dir, soulRoot: soulDir });
  try {
    assert.equal(kernel.isAvailable(), true);
    assert.equal(kernel.status().available, true);

    const store = new SessionStore(dir);
    const h1 = store.create(dir, 'architect-persona');
    store.append(h1.id, FRAME.USER, { text: '历史记录：关于传输层拆分这件事的讨论' });
    store.append(h1.id, FRAME.USER, { text: '你好 反重力 RUST 内核 测试关键词' });
    for (let i = 0; i < 4; i++) {
      store.append(h1.id, FRAME.TOOL_CALL, {
        callId: 'c' + i,
        name: 'read_file',
        args: { p: 'x' },
        meta: { seq: 10 + i },
      });
      store.append(h1.id, FRAME.TOOL_RESULT, {
        callId: 'c' + i,
        name: 'read_file',
        content: 'Error: ENOENT not found',
        meta: { seq: 20 + i },
      });
    }
    store.append(h1.id, FRAME.ASSISTANT, { text: '好的。', meta: { seq: 30 } });

    const h2 = store.create(dir, 'reviewer-persona');
    store.append(h2.id, FRAME.USER, { text: '精确短语命中：传输层那件事已经收尾' });
    store.append(h2.id, FRAME.USER, { text: '单字兜底锚点测试：锚' });

    store.buildIndex();
    store.saveIndexCache();

    const started = await kernel.start(5000);
    assert.equal(started, true);
    assert.equal(kernel.isReady(), true);

    const hl = await kernel.health();
    assert.equal(hl.ok, true);
    assert.equal(hl.engine, 'rust');

    const ov = await kernel.getOverview({ fresh: true });
    assert.equal(ov.ok, true);
    assert.equal(ov.sessions, 2);
    assert.ok(ov.indexRows >= 4);
    assert.ok(ov.soul && ov.soul.files >= 1, 'overview should include soulDir scan cache');

    const st = kernel.status();
    assert.equal(st.available, true);
    assert.equal(st.ready, true);
    assert.ok(st.pid > 0);
    assert.ok(st.port > 0);
    assert.equal(typeof st.rssMb, 'number');
    assert.equal(st.built, true);
    assert.equal(st.building, false);
    assert.equal(st.sessions, 2);
    assert.ok(st.rows >= 4);

    // SessionMeta alignment: createdAt, persona, t, preset + pagination
    const lsAll = await kernel.listSessions({ fresh: true });
    assert.equal(lsAll.ok, true);
    assert.equal(lsAll.total, 2);
    assert.equal(lsAll.sessions.length, 2);
    const m1 = lsAll.sessions.find((s) => s.id === h1.id);
    assert.ok(m1);
    assert.equal(m1.persona, 'architect-persona');
    assert.equal(m1.preset, 'architect-persona');
    assert.equal(typeof m1.createdAt, 'number');
    assert.equal(m1.t, m1.createdAt);

    const lsPage = await kernel.listSessions({ limit: 1, offset: 1 });
    assert.equal(lsPage.ok, true);
    assert.equal(lsPage.total, 2);
    assert.equal(lsPage.sessions.length, 1);

    // CJK 2-gram fuzzy matching & exact-match priority scoring:
    // "传输层那件事" -> 2-grams: 传输/输层/层那/那件/件事
    // Exact match in h2 scores 1.0; partial 2-gram match in h1 ("传输层拆分这件事") has >= 0.34 coverage
    const cjkHits = await kernel.searchAll('传输层那件事', 10);
    assert.equal(cjkHits.ok, true);
    assert.ok(cjkHits.hits.length >= 2, `expected >= 2 hits for 2-gram search, got ${cjkHits.hits.length}`);
    assert.equal(cjkHits.hits[0].sessionId, h2.id);
    assert.equal(cjkHits.hits[0].score, 1);
    assert.equal(cjkHits.hits[1].sessionId, h1.id);
    assert.ok(cjkHits.hits[1].score < 1 && cjkHits.hits[1].score >= 0.34 * 0.95 - 1e-6);

    // Single-session search endpoint (/kernel/sessions/:id/search)
    const s1Hits = await kernel.searchSession(h1.id, '传输层那件事', 10);
    assert.equal(s1Hits.ok, true);
    assert.equal(s1Hits.hits.length, 1);
    assert.equal(s1Hits.hits[0].sessionId, h1.id);

    // Single CJK char fallback
    const singleChar = await kernel.searchAll('锚', 10);
    assert.equal(singleChar.ok, true);
    assert.equal(singleChar.hits.length, 1);
    assert.equal(singleChar.hits[0].sessionId, h2.id);

    // Frames endpoint (/kernel/sessions/:id/frames) with tail & limit
    const tailFrames = await kernel.readRecentFrames(h1.id, { limit: 3, tail: true });
    assert.equal(tailFrames.ok, true);
    assert.equal(tailFrames.frames.length, 3);

    const headFrames = await kernel.readRecentFrames(h1.id, { limit: 2, tail: false });
    assert.equal(headFrames.ok, true);
    assert.equal(headFrames.frames.length, 2);
    assert.equal(headFrames.frames[0].type, 'session');

    // Diagnose by session id (/kernel/diagnose/:id)
    const dg = await kernel.diagnoseSession(h1.id, { cached: false });
    assert.equal(dg.ok, true);
    assert.ok(dg.total >= 1);
    assert.equal(dg.items[0].kind, 'spin');
  } finally {
    await kernel.stop();
    fs.rmSync(dir, { recursive: true, force: true });
    fs.rmSync(soulDir, { recursive: true, force: true });
  }
});

test('Rust kernel: concurrent pushes during build/refresh do not drop or duplicate frames', async (t) => {
  const bin = requireKernelBinary(t);
  if (!bin) return;

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-rust-kernel-push-'));
  const kernel = createKernelClient({ binPath: bin, dataDir: dir });
  try {
    const store = new SessionStore(dir);
    // Create 30 sessions on disk without _index.cache so cold build does real disk work
    const sids = [];
    for (let s = 0; s < 30; s++) {
      const h = store.create(dir, 'batch');
      sids.push(h.id);
      for (let k = 0; k < 5; k++) {
        store.append(h.id, FRAME.USER, { text: `基线历史会话 ${s} 帧 ${k}` });
      }
    }
    const targetSid = sids[0];

    const started = await kernel.start(5000);
    assert.equal(started, true);

    // Fire fresh rebuild + 20 concurrent live pushes (plus duplicates) simultaneously
    const baseTs = Date.now();
    const pushTasks = [];
    const rebuildTask = kernel.getOverview({ fresh: true });
    for (let i = 0; i < 20; i++) {
      const seq = 500 + i;
      const row = { seq, t: baseTs + i, type: 'user', text: `并发实时帧 LiveToken_${i}_End` };
      pushTasks.push(kernel.pushIndexRow(targetSid, row));
      // Send duplicate seq for every even frame to verify seq deduplication
      if (i % 2 === 0) {
        pushTasks.push(kernel.pushIndexRow(targetSid, row));
      }
    }

    const [ov, ...pushResults] = await Promise.all([rebuildTask, ...pushTasks]);
    assert.equal(ov.ok, true);
    assert.ok(pushResults.every((r) => r && r.ok === true));

    // Trigger another fresh refresh to ensure merged rows survive
    const ov2 = await kernel.getOverview({ fresh: true });
    assert.equal(ov2.ok, true);

    const allLive = await kernel.searchSession(targetSid, 'LiveToken_', 50);
    assert.equal(allLive.ok, true);
    assert.equal(allLive.hits.length, 20, `expected exactly 20 deduplicated live hits, got ${allLive.hits.length}`);

    const seqSet = new Set(allLive.hits.map((h) => h.seq));
    assert.equal(seqSet.size, 20);
    for (let i = 0; i < 20; i++) {
      assert.ok(seqSet.has(500 + i), `missing live seq ${500 + i}`);
    }
  } finally {
    await kernel.stop();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Rust kernel: concurrent overview requests never block or deadlock under refresh', async (t) => {
  const bin = requireKernelBinary(t);
  if (!bin) return;

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-rust-kernel-ov-'));
  const soulDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-rust-soul-ov-'));
  for (let i = 0; i < 15; i++) {
    fs.writeFileSync(path.join(soulDir, `doc_${i}.md`), `# Doc ${i}\nbody\n`, 'utf8');
  }

  const kernel = createKernelClient({ binPath: bin, dataDir: dir, soulRoot: soulDir });
  try {
    const store = new SessionStore(dir);
    for (let i = 0; i < 12; i++) {
      const h = store.create(dir, 'ov-test');
      store.append(h.id, FRAME.USER, { text: `并发概览测试会话 ${i}` });
    }

    assert.equal(await kernel.start(5000), true);

    const t0 = Date.now();
    const reqs = [
      kernel.getOverview({ fresh: true }),
      ...Array.from({ length: 12 }, () => kernel.getOverview(false)),
      ...Array.from({ length: 4 }, () => kernel.health()),
    ];
    const results = await Promise.all(reqs);
    const elapsed = Date.now() - t0;

    for (const r of results) {
      assert.ok(r && r.ok === true, 'every concurrent overview/health call should succeed');
    }
    assert.ok(elapsed < 4000, `concurrent overview burst took too long: ${elapsed}ms`);
  } finally {
    await kernel.stop();
    fs.rmSync(dir, { recursive: true, force: true });
    fs.rmSync(soulDir, { recursive: true, force: true });
  }
});

test('Rust kernel: --watch-stdin controls stdin EOF lifecycle', async (t) => {
  const bin = requireKernelBinary(t);
  if (!bin) return;

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-rust-kernel-stdin-'));
  try {
    // 1. Without --watch-stdin: closing stdin must NOT kill the standalone process
    const standalone = await spawnRawKernel(bin, ['--data-dir', dir, '--port', '0']);
    let standaloneExited = false;
    standalone.child.once('exit', () => { standaloneExited = true; });
    standalone.child.stdin.end();

    await new Promise((r) => setTimeout(r, 350));
    assert.equal(standaloneExited, false, 'standalone kernel must stay alive after stdin EOF');

    const healthRes = await httpJson(standalone.port, 'GET', '/kernel/health');
    assert.equal(healthRes.status, 200);
    assert.equal(healthRes.body.ok, true);

    // Graceful shutdown via HTTP
    const exitP1 = new Promise((r) => standalone.child.once('exit', (code) => r(code)));
    await httpJson(standalone.port, 'POST', '/kernel/shutdown', {});
    const code1 = await Promise.race([
      exitP1,
      new Promise((r) => setTimeout(() => r('timeout'), 3000)),
    ]);
    assert.notEqual(code1, 'timeout', 'standalone kernel should exit after /kernel/shutdown');

    // 2. With --watch-stdin: closing stdin MUST gracefully exit the process
    const watched = await spawnRawKernel(bin, ['--data-dir', dir, '--port', '0', '--watch-stdin']);
    const exitP2 = new Promise((r) => watched.child.once('exit', (code) => r(code)));
    watched.child.stdin.end();
    const code2 = await Promise.race([
      exitP2,
      new Promise((r) => setTimeout(() => r('timeout'), 8000)),
    ]);
    if (code2 === 'timeout') {
      try { watched.child.kill('SIGKILL'); } catch {}
    }
    assert.equal(code2, 0, 'kernel with --watch-stdin should exit cleanly with code 0 on stdin EOF');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Kernel client: graceful degradation for missing binary, AGENT_SOUL_NO_KERNEL=1, and spawn ENOENT', async () => {
  // 1. Explicitly disabled (binPath: null)
  const disabled = createKernelClient({ binPath: null });
  assert.equal(disabled.isAvailable(), false);
  assert.equal(disabled.status().available, false);
  assert.equal(await disabled.start(500), false);
  assert.equal(disabled.isReady(), false);
  assert.equal(await disabled.getOverview(), null);
  assert.equal(await disabled.listSessions(), null);
  assert.equal(await disabled.searchAll('test'), null);
  assert.equal(await disabled.searchSession('s1', 'test'), null);
  assert.equal(await disabled.readRecentFrames('s1', 10), null);
  assert.equal(await disabled.diagnoseSession('s1'), null);
  assert.equal(await disabled.pushIndexRow('s1', { seq: 1, type: 'user', text: 'x' }), null);
  await disabled.stop();

  // 2. Non-existent binary path -> spawn ENOENT must be caught via child.on('error') without crashing Node
  const missingBin = path.join(os.tmpdir(), `nonexistent-agent-soul-kernel-${Date.now()}.bin`);
  const missing = createKernelClient({ binPath: missingBin, dataDir: os.tmpdir() });
  let uncaught = null;
  const onUncaught = (err) => { uncaught = err; };
  process.once('uncaughtException', onUncaught);
  try {
    const ok = await missing.start(1000);
    assert.equal(ok, false);
    assert.equal(missing.isReady(), false);
    assert.ok(missing.status().lastError, 'lastError should record spawn failure');
    assert.equal(uncaught, null, 'missing binary must never emit uncaughtException');
  } finally {
    process.removeListener('uncaughtException', onUncaught);
    await missing.stop();
  }

  // 3. AGENT_SOUL_NO_KERNEL=1 must keep isAvailable() and status().available strictly consistent
  const prevNoKernel = process.env.AGENT_SOUL_NO_KERNEL;
  process.env.AGENT_SOUL_NO_KERNEL = '1';
  try {
    const envBlocked = createKernelClient({ binPath: process.execPath });
    assert.equal(envBlocked.isAvailable(), false);
    assert.equal(envBlocked.status().available, false);
    assert.equal(await envBlocked.start(500), false);
  } finally {
    if (prevNoKernel === undefined) delete process.env.AGENT_SOUL_NO_KERNEL;
    else process.env.AGENT_SOUL_NO_KERNEL = prevNoKernel;
  }

  // 4. findKernelBinary returns null for an empty directory (no hardcoded crash)
  const emptyDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-empty-bin-'));
  const prevEnvBin = process.env.AGENT_SOUL_KERNEL_BIN;
  delete process.env.AGENT_SOUL_KERNEL_BIN;
  try {
    // Only when cwd doesn't happen to contain a binary; pass explicit non-existent root & check isolation
    const found = findKernelBinary({ appRoot: emptyDir, root: emptyDir });
    if (found) {
      assert.ok(fs.statSync(found).isFile());
    }
  } finally {
    if (prevEnvBin !== undefined) process.env.AGENT_SOUL_KERNEL_BIN = prevEnvBin;
    fs.rmSync(emptyDir, { recursive: true, force: true });
  }
});
