import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { fileURLToPath } from 'node:url';

import { SessionStore } from '../src/session/store.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

function startMiniHttpServer(handler) {
  return new Promise((resolve, reject) => {
    const srv = http.createServer((req, res) => {
      Promise.resolve(handler(req, res)).catch((err) => {
        if (!res.headersSent) {
          res.writeHead(500, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, error: String((err && err.message) || err) }));
        }
      });
    });
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      resolve({
        url: `http://127.0.0.1:${srv.address().port}`,
        close: () => {
          srv.closeAllConnections?.();
          return new Promise((r) => srv.close(() => r()));
        },
      });
    });
  });
}

test('SessionStore 3,000 sessions: cold/warm/fresh/create/update/delete performance and zero drift', { timeout: 60000 }, async () => {
  const N = 3000;
  const dir = makeTmpDir('as-v462-perf3k-');
  try {
    const root = path.join(dir, 'sessions');
    fs.mkdirSync(root, { recursive: true });
    const baseTime = Date.now() - N * 1000;
    for (let i = 0; i < N; i += 1) {
      const id = `sess-${String(i).padStart(5, '0')}`;
      const d = path.join(root, id);
      fs.mkdirSync(d);
      const hdr = {
        seq: 0,
        t: baseTime + i * 1000,
        type: 'session',
        id,
        cwd: 'D:/work',
        persona: 'default',
        ...(i % 3 === 0 ? { title: `Session ${i}` } : {}),
      };
      fs.writeFileSync(path.join(d, 'frames.jsonl'), JSON.stringify(hdr) + '\n', 'utf8');
    }

    // 1. Cold async scan (single-flight across 5 concurrent callers)
    const store = new SessionStore(dir);
    let t0 = performance.now();
    const conc = await Promise.all([
      store.listAsync(),
      store.listAsync(),
      store.listAsync(),
      store.listAsync(),
      store.listAsync(),
    ]);
    const coldAsyncMs = performance.now() - t0;
    for (const arr of conc) {
      assert.equal(arr.length, N);
    }

    // 2. Warm in-memory list() and listAsync() (< 50ms)
    t0 = performance.now();
    const warmSync = store.list();
    const warmSyncMs = performance.now() - t0;
    assert.equal(warmSync.length, N);
    assert.ok(warmSyncMs < 50, `warm sync list() took ${warmSyncMs.toFixed(2)}ms (>= 50ms)`);

    t0 = performance.now();
    const warmAsync = await store.listAsync();
    const warmAsyncMs = performance.now() - t0;
    assert.equal(warmAsync.length, N);
    assert.ok(warmAsyncMs < 50, `warm async listAsync() took ${warmAsyncMs.toFixed(2)}ms (>= 50ms)`);

    // 3. Warm disk cache in fresh SessionStore instance
    const storeDisk = new SessionStore(dir);
    t0 = performance.now();
    const diskList = storeDisk.list();
    const warmDiskMs = performance.now() - t0;
    assert.equal(diskList.length, N);
    assert.ok(warmDiskMs < 250, `warm disk _sessions.meta.jsonl took ${warmDiskMs.toFixed(1)}ms`);

    // 4. Fresh async single-flight (reuses stat-validated _metaByName entries)
    t0 = performance.now();
    const freshConc = await Promise.all([
      store.listAsync({ fresh: true }),
      store.listAsync({ fresh: true }),
      store.listAsync({ fresh: true }),
    ]);
    const freshAsyncMs = performance.now() - t0;
    for (const arr of freshConc) {
      assert.equal(arr.length, N);
    }

    // 5. create() + immediate list() stays fast (< 50ms) and includes new session
    store.create('D:/work', null, { id: 'sess-new-001', title: 'Brand New' });
    t0 = performance.now();
    const afterCreate = store.list();
    const afterCreateMs = performance.now() - t0;
    assert.equal(afterCreate.length, N + 1);
    assert.ok(afterCreate.some((s) => s.id === 'sess-new-001' && s.title === 'Brand New'));
    assert.ok(afterCreateMs < 50, `list() after create() took ${afterCreateMs.toFixed(2)}ms (>= 50ms)`);

    // 6. updateSessionMeta() + immediate list() stays fast (< 50ms) and reflects title change
    store.updateSessionMeta('sess-00001', { title: 'Renamed Title' });
    t0 = performance.now();
    const afterMeta = store.list();
    const afterMetaMs = performance.now() - t0;
    assert.equal(afterMeta.length, N + 1);
    assert.equal(afterMeta.find((s) => s.id === 'sess-00001')?.title, 'Renamed Title');
    assert.ok(afterMetaMs < 50, `list() after updateSessionMeta() took ${afterMetaMs.toFixed(2)}ms (>= 50ms)`);

    // 7. External modification to one session's frames.jsonl is detected on fresh scan
    const targetFile = path.join(root, 'sess-00002', 'frames.jsonl');
    const modHdr = {
      seq: 0,
      t: Date.now() + 5000,
      type: 'session',
      id: 'sess-00002',
      cwd: 'D:/work',
      persona: 'default',
      title: 'Externally Updated',
    };
    fs.writeFileSync(targetFile, JSON.stringify(modHdr) + '\n', 'utf8');
    const afterExtMod = store.list({ fresh: true });
    assert.equal(afterExtMod.length, N + 1);
    assert.equal(afterExtMod.find((s) => s.id === 'sess-00002')?.title, 'Externally Updated');

    // 8. remove() drops deleted session cleanly without leaking stale cache entry
    assert.equal(store.remove('sess-00002'), true);
    const afterRemove = store.list();
    assert.equal(afterRemove.length, N);
    assert.equal(afterRemove.some((s) => s.id === 'sess-00002'), false);

    // 9. Fresh store instance after remove (stale disk stamp) reuses unchanged candidates via stat
    const storeAfterDel = new SessionStore(dir);
    const afterRestart = await storeAfterDel.listAsync();
    assert.equal(afterRestart.length, N);
    assert.equal(afterRestart.some((s) => s.id === 'sess-00002'), false);
    assert.equal(afterRestart.some((s) => s.id === 'sess-new-001'), true);

    console.log('[PERF_3K]', JSON.stringify({
      coldAsyncMs: +coldAsyncMs.toFixed(1),
      warmSyncMs: +warmSyncMs.toFixed(2),
      warmAsyncMs: +warmAsyncMs.toFixed(2),
      warmDiskMs: +warmDiskMs.toFixed(1),
      freshAsyncMs: +freshAsyncMs.toFixed(1),
      afterCreateMs: +afterCreateMs.toFixed(2),
      afterMetaMs: +afterMetaMs.toFixed(2),
    }));
  } finally {
    rmDir(dir);
  }
});

test('echo-query-http.mjs passes through fallback and preserves fallback context neighbors', async () => {
  const dir = makeTmpDir('as-v462-echo-fb-');
  const dbPath = path.join(dir, 'meta.sqlite');
  let srv = null;
  try {
    const rw = openMetaStore({ path: dbPath, mode: 'readwrite' });
    rw.migrate();
    rw.close();

    const store = new SessionStore(dir);
    store.create('/tmp/ws', null, { id: 'sess-fb' });
    store.append('sess-fb', 'user', { text: 'before line' });
    store.append('sess-fb', 'assistant', { text: 'target fallback line' });
    store.append('sess-fb', 'user', { text: 'after line' });

    srv = await startMiniHttpServer((req, res) => handleEchoQueryHttp(req, res, {
      metaDbPath: dbPath,
      dataDir: dir,
      store,
    }));

    const resp = await fetch(`${srv.url}/api/echo/open?ptr=${encodeURIComponent('v4log:sess-fb#seq=2')}&context=1`);
    assert.equal(resp.status, 200);
    const data = await resp.json();
    assert.equal(data.ok, true);
    assert.equal(data.fallback, 'session_store');
    assert.equal(data.context.before.length, 1);
    assert.equal(data.context.after.length, 1);
    assert.match(data.word.text, /target fallback line/);
  } finally {
    if (srv) await srv.close();
    rmDir(dir);
  }
});

test('llm/client.mjs DeepSeek off (non-strictNoThinking) emits reasoning_effort:none and degrades on HTTP 400', async () => {
  const seen = [];
  const srv = await startMiniHttpServer(async (_req, res) => {
    let raw = '';
    for await (const c of _req) raw += c;
    const body = JSON.parse(raw || '{}');
    seen.push(body);
    if (Object.prototype.hasOwnProperty.call(body, 'reasoning_effort')) {
      res.writeHead(400, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'Unrecognized request argument: reasoning_effort' } }));
      return;
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: 'ok' } }] }));
  });
  try {
    const cli = new LlmClient({
      provider: 'deepseek-official',
      protocol: 'openai',
      baseUrl: srv.url,
      apiKey: 'mock-key',
      model: 'deepseek-chat',
      stream: false,
    });
    const r1 = await cli.chat([{ role: 'user', content: 'hi' }], [], null, { reasoningEffort: 'off' });
    assert.equal(r1.text, 'ok');
    assert.equal(seen.length, 2);
    assert.deepEqual(seen[0].thinking, { type: 'disabled' });
    assert.equal(seen[0].reasoning_effort, 'none');
    assert.deepEqual(seen[1].thinking, { type: 'disabled' });
    assert.equal(seen[1].reasoning_effort, undefined);

    const r2 = await cli.chat([{ role: 'user', content: 'again' }], [], null, { reasoningEffort: 'off' });
    assert.equal(r2.text, 'ok');
    assert.equal(seen.length, 3);
    assert.equal(seen[2].reasoning_effort, undefined);
  } finally {
    await srv.close();
  }
});

test('project-ledger.mjs and echo-pulse-review.mjs do not directly import node:sqlite', () => {
  const importRe = /(?:require\(\s*['"]node:sqlite['"]\s*\)|from\s+['"]node:sqlite['"]|import\(\s*['"]node:sqlite['"]\s*\))/;
  for (const rel of ['src/harness/project-ledger.mjs', 'src/memory/echo-pulse-review.mjs']) {
    const src = fs.readFileSync(path.join(ROOT, rel), 'utf8');
    assert.equal(importRe.test(src), false, `${rel} must route sqlite through src/db/engine.mjs`);
    assert.match(src, /from\s+['"]\.\.\/db\/engine\.mjs['"]/);
  }
});
