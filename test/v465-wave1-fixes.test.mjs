import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import http from 'node:http';
import { openMetaStore } from '../src/db/index.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { syncNativeSessionToEcho, mergeCoveredRanges } from '../src/memory/v4-self-echo-sync.mjs';
import { acquireMetaWriteLock } from '../src/db/meta-lock.mjs';
import { classifyMcpCall } from '../src/security/write-manifest.mjs';
import { getHybridWorkerStats, disposeHybridWorker, disposeFtsWorkerPool, queryHybridInWorker } from '../src/db/echo-query-worker.mjs';
import { createServer } from '../src/web/server.mjs';

function makeTempDir(t, prefix = 'ags-wave1-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  t.after(() => {
    try { fs.rmSync(dir, { recursive: true, force: true, maxRetries: 6, retryDelay: 100 }); }
    catch { /* companion.sqlite may still be releasing handle on Windows */ }
  });
  return dir;
}

test('soul_echo_graph is classified as read unless track===true (never falsely tags action:write)', () => {
  const ro = classifyMcpCall('soul_echo_graph', { query: 'test' });
  assert.equal(ro.write, false);
  assert.equal(ro.verdict, 'read');
  assert.equal(ro.action, 'read');

  const roExplicit = classifyMcpCall('soul_echo_graph', { query: 'test', track: false });
  assert.equal(roExplicit.write, false);
  assert.equal(roExplicit.verdict, 'read');
  assert.equal(roExplicit.action, 'read');

  const rw = classifyMcpCall('soul_echo_graph', { query: 'test', track: true });
  assert.equal(rw.write, true);
  assert.equal(rw.verdict, 'write');
  assert.equal(rw.action, 'track');
});

test('echo-query-worker decouples hybrid idle TTL from 60s so 10-min vector caches survive idle gaps', () => {
  const stats = getHybridWorkerStats();
  assert.ok(stats.idleTimeoutMs >= 10 * 60 * 1000, `expected >= 600000ms, got ${stats.idleTimeoutMs}`);
});

test('v4-self-echo-sync covers 501+ frames & tool-heavy sessions via paginated readFrames without truncation', async (t) => {
  const root = makeTempDir(t, 'ags-w1-sync501-');
  const dataDir = path.join(root, 'data');
  const dbPath = path.join(dataDir, 'meta.sqlite');
  fs.mkdirSync(path.join(dataDir, 'sessions'), { recursive: true });

  const meta = openMetaStore({ path: dbPath, mode: 'readwrite' });
  meta.migrate();

  const store = new SessionStore(dataDir);
  const sess = store.create(dataDir, null, { source: 'native', title: 'sync501' });
  const sid = sess.id;

  // Write 550 frames: mix of tool outputs (heavy) and dialogue user/assistant frames,
  // including early dialogue at seq 1..10 that a 500-frame tail slice would silently miss!
  let expectedDialogue = 0;
  for (let i = 1; i <= 550; i += 1) {
    if (i <= 5 || i >= 546 || i % 25 === 0) {
      store.append(sid, 'user', { text: `对话校验锚点-${i} 量子校准样本`, t: Date.UTC(2026, 0, 1, 0, i) });
      expectedDialogue += 1;
    } else {
      store.append(sid, 'tool', { tool: 'fs_read', output: 'payload-'.repeat(20) + i, t: Date.UTC(2026, 0, 1, 0, i) });
    }
  }

  const res = await syncNativeSessionToEcho({
    dbPath,
    sessionsRoot: store.root,
    sessionId: sid,
    store,
    readonly: false,
  });
  assert.equal(res.ok, true, res.error);
  assert.equal(res.inserted, expectedDialogue, `expected ${expectedDialogue} dialogue frames synced across 550 frames`);
  assert.equal(res.tailOnly, false);
  assert.equal(res.fullCovered, true);

  // Confirm seq 1 (beyond 500-frame tail!) actually landed in echo_words
  const early = meta.db.prepare(
    'SELECT COUNT(*) AS n FROM echo_words WHERE echo_source_id = ? AND session = ? AND seq = 1'
  ).get(res.echoSourceId, sid);
  assert.equal(Number(early.n), 1);

  // Confirm coverage sidecar is strictly content-free (no message text stored)
  const covFile = dbPath + '.v4-self-coverage.json';
  const covRaw = fs.readFileSync(covFile, 'utf8');
  assert.doesNotMatch(covRaw, /量子校准样本/);

  // Re-run is strictly idempotent
  const res2 = await syncNativeSessionToEcho({
    dbPath,
    sessionsRoot: store.root,
    sessionId: sid,
    store,
    readonly: false,
  });
  assert.equal(res2.ok, true);
  assert.equal(res2.inserted, 0);
  assert.equal(res2.skipped, 'up-to-date');

  // Verify mergeCoveredRanges interval merging
  assert.deepEqual(mergeCoveredRanges([[10, 20], [1, 5], [6, 9], [25, 30]]), [[1, 20], [25, 30]]);

  // Verify cross-process meta-lock blocks sync cleanly when held
  const lock = await acquireMetaWriteLock(dbPath, 'test-holder', { waitMs: 100 });
  assert.equal(lock.ok, true);
  try {
    store.append(sid, 'user', { text: '锁冲突校验消息', t: Date.UTC(2026, 0, 1, 1, 0) });
    const busy = await syncNativeSessionToEcho({
      dbPath,
      sessionsRoot: store.root,
      sessionId: sid,
      store,
      readonly: false,
      lockWaitMs: 80,
    });
    assert.equal(busy.ok, false);
    assert.equal(busy.code, 'META_LOCK_BUSY');
  } finally {
    lock.release();
  }

  store.closeAll();
  meta.close();
});

test('SessionStore evidenceRevision/readEvidenceWindow uses incremental cache and invalidates on change', (t) => {
  const root = makeTempDir(t, 'ags-w1-evcache-');
  const store = new SessionStore(root);
  const sess = store.create(root, null, { source: 'native', title: 'evcache' });
  const sid = sess.id;
  store.append(sid, 'user', { text: 'first evidence line' });

  const rev1 = store.evidenceRevision(sid);
  assert.ok(rev1);
  assert.ok(store.evidenceCache.size >= 1);
  // Second call hits cache and returns identical revision
  const rev2 = store.evidenceRevision(sid);
  assert.equal(rev2, rev1);

  const win1 = store.readEvidenceWindow(sid, { trackRevision: true });
  assert.equal(win1.revision, rev1);
  assert.equal(win1.frames.length, 1);

  // Appending invalidates cache & produces a new revision
  store.append(sid, 'assistant', { text: 'second evidence line' });
  const rev3 = store.evidenceRevision(sid);
  assert.notEqual(rev3, rev1);
  const win2 = store.readEvidenceWindow(sid, { trackRevision: true });
  assert.equal(win2.frames.length, 2);

  store.closeAll();
});

test('/api/health stays <100ms under concurrent hybrid worker queries and routeDomainCtx has no ReferenceError', async (t) => {
  const root = makeTempDir(t, 'ags-w1-health-');
  const dataDir = path.join(root, 'data');
  const dbPath = path.join(dataDir, 'meta.sqlite');
  fs.mkdirSync(path.join(dataDir, 'sessions'), { recursive: true });
  const meta = openMetaStore({ path: dbPath, mode: 'readwrite' });
  meta.migrate();
  const store = new SessionStore(dataDir);
  for (let i = 0; i < 60; i += 1) {
    const s = store.create(dataDir, null, { source: 'native', title: `h${i}` });
    store.append(s.id, 'user', { text: `并发压测检索样本-${i} 令牌校验` });
  }
  const config = { dataDir, llm: {}, web: { port: 0, host: '127.0.0.1' }, quiet: true, memory: { libraryDir: dataDir } };
  const server = createServer({
    store,
    echoStore: meta,
    config,
    loop: {
      busy: false,
      llm: { ready: () => false, protocol: 'openai', baseUrl: 'http://127.0.0.1:0', model: 'mock', usable: () => false },
    },
    tools: { list: () => [] },
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  t.after(() => new Promise((resolve) => {
    disposeHybridWorker();
    server.closeAllConnections?.();
    store.closeAll();
    meta.close();
    server.close(() => resolve());
  }));

  const get = (p) => new Promise((resolve, reject) => {
    const t0 = Date.now();
    const req = http.get({ host: '127.0.0.1', port, path: p, headers: { Host: `127.0.0.1:${port}` } }, (res) => {
      let body = '';
      res.on('data', (c) => { body += c; });
      res.on('end', () => resolve({ status: res.statusCode, ms: Date.now() - t0, body }));
    });
    req.on('error', reject);
  });

  // Warm /api/health once so first-hit module/route JIT isn't counted as steady-state latency
  const warmHealth = await get('/api/health');
  assert.equal(warmHealth.status, 200);

  // Fire 4 concurrent hybrid worker searches alongside /api/health probes
  const hybridPromises = Array.from({ length: 4 }, (_, idx) =>
    queryHybridInWorker(meta.db, `并发压测检索样本-${idx}`, { enableVector: false, limit: 5 })
  );
  const healthResults = await Promise.all([
    get('/api/health'),
    get('/api/health?fresh=1'),
    get('/api/health'),
  ]);
  for (const h of healthResults) {
    assert.equal(h.status, 200);
    assert.ok(h.ms < 100, `/api/health took ${h.ms}ms under concurrent hybrid load (expected <100ms)`);
  }
  const hyb = await Promise.all(hybridPromises);
  for (const r of hyb) assert.ok(r && r.ok !== false);

  // Smoke-check split route modules (ensure zero ReferenceError in routeDomainCtx)
  for (const route of ['/api/storage/health', '/api/config', '/api/aurabot/rust/status', '/api/echo-live']) {
    const r = await get(route);
    assert.notEqual(r.status, 500, `${route} returned 500: ${r.body.slice(0, 200)}`);
  }
  disposeHybridWorker();
  disposeFtsWorkerPool();
});
