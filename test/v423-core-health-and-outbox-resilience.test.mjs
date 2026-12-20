import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import { Worker } from 'node:worker_threads';
import { disposeFtsWorkerPool } from '../src/db/echo-query-worker.mjs';
import os from 'node:os';
import path from 'node:path';

import { handlePresenceApi } from '../src/presence/http.mjs';
import { savePresenceConfig } from '../src/presence/config.mjs';
import { createChannelLeaseManager } from '../src/presence/lease.mjs';
import { createPresenceCoordinationBridge } from '../src/presence/coordination-bridge.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';

function startHttp(handler) {
  return new Promise((resolve, reject) => {
    const server = http.createServer(async (req, res) => {
      try {
        const pathname = new URL(req.url, 'http://localhost').pathname;
        if (!await handler(req, res, pathname)) {
          res.writeHead(404);
          res.end();
        }
      } catch {
        if (!res.headersSent) res.writeHead(500);
        res.end();
      }
    });
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => resolve({ server, url: `http://127.0.0.1:${server.address().port}` }));
  });
}

function postJson(url, pathname, json) {
  const body = Buffer.from(json);
  return new Promise((resolve, reject) => {
    const req = http.request(url + pathname, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'content-length': body.length },
    }, (res) => {
      res.resume();
      res.once('end', () => resolve(res.statusCode));
    });
    req.once('error', reject);
    req.end(body);
  });
}

test('/api/health uses cached values and retains its established response fields', () => {
  const source = fs.readFileSync(new URL('../src/web/server.mjs', import.meta.url), 'utf8');
  const health = source.slice(source.indexOf("if (p === '/api/health')"), source.indexOf("if (p === '/api/health')") + 6500);
  assert.doesNotMatch(health, /readFileSync|\.list\(\)|syncPluginTools/);
  assert.match(source, /HEALTH_APP_VERSION\s*=\s*\(\(\)\s*=>/);
  assert.match(health, /sessions:\s*fastSessions/);
  for (const field of ['ok:', 'service:', 'version:', 'pid:', 'port:', 'kernel:', 'aurabot:', 'plugins:', 'federation:', 'dshTurbo:', 'llmReady:', 'tools:', 'harness:', 'sessions:']) {
    assert.ok(health.includes(field), `health response must keep ${field}`);
  }
});

test('outbox dispatch accepts 1.5 MB and rejects over 16 MB while other routes keep the 1 MB limit', async (t) => {
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'v423-outbox-'));
  t.after(() => fs.rmSync(dataDir, { recursive: true, force: true }));
  savePresenceConfig({ dataDir, patch: { enabled: false }, now: () => Date.now() });
  const leaseManager = createChannelLeaseManager({ dataDir });
  const bridge = createPresenceCoordinationBridge({ dataDir, coreOutbox: { send: async () => ({ ok: true }) } });
  const server = await startHttp((req, res, pathname) => handlePresenceApi(req, res, pathname, {
    dataDir,
    leaseManager,
    bridge,
    requireAuth: false,
  }));
  t.after(() => new Promise((resolve) => server.server.close(resolve)));

  const mediaJson = JSON.stringify({ channelId: 'qq_onebot', payload: { media: 'x'.repeat(1_500_000) } });
  const accepted = await postJson(server.url, '/api/presence/outbox/dispatch', mediaJson);
  assert.notEqual(accepted, 413, '1.5 MB outbox payload should pass body size validation');

  const tooLarge = JSON.stringify({ channelId: 'qq_onebot', payload: { media: 'x'.repeat(16 * 1024 * 1024) } });
  assert.equal(await postJson(server.url, '/api/presence/outbox/dispatch', tooLarge), 413);

  const controlBody = JSON.stringify({ value: 'x'.repeat(1_100_000) });
  assert.equal(await postJson(server.url, '/api/presence/leases/acquire', controlBody), 413);
});

test('file backed ECHO routes select Worker retrieval and define bounded graceful fallback', () => {
  const source = fs.readFileSync(new URL('../src/web/echo-query-http.mjs', import.meta.url), 'utf8');
  const search = source.slice(source.indexOf("if (p === '/api/echo/search')"), source.indexOf('// ── 1b. GET /api/echo/hybrid-search'));
  const hybrid = source.slice(source.indexOf("if (p === '/api/echo/hybrid-search')"), source.indexOf("if (p === '/api/echo/graph')"));
  assert.match(search, /queryFtsInWorker/);
  assert.match(search, /await runFtsWorker\(/);
  assert.match(search, /workerOffloaded:\s*true/);
  assert.match(hybrid, /offload:\s*!\(deps/);
  assert.match(hybrid, /MAX_HYBRID_HTTP_WORKERS/);
  assert.match(source, /ECHO_WORKER_TIMEOUT_MS\s*=\s*8000/);
  assert.match(source, /ECHO_SEARCH_TIMEOUT/);
});

test('timed out ECHO search stays on a Worker and leaves the HTTP loop responsive', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'v423-echo-worker-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  store.close();
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));

  const server = await startHttp(async (req, res, pathname) => {
    if (pathname === '/probe') {
      res.writeHead(200);
      res.end('ok');
      return true;
    }
    return handleEchoQueryHttp(req, res, { metaDbPath: dbPath, workerTimeoutMs: 1200 });
  });
  t.after(() => new Promise((resolve) => server.server.close(resolve)));

  t.after(() => disposeFtsWorkerPool());
  const search = () => fetch(server.url + '/api/echo/search?q=worker%20test')
    .then(async res => ({status:res.status,body:await res.json()}));
  // A real empty search can beat a one-millisecond timer. Establish its
  // normal result first. Then withhold only the second reply for this DB,
  // leaving the actual worker, HTTP handler and deadline code untouched.
  const empty = await search();
  assert.equal(empty.status,200);
  assert.equal(empty.body.workerOffloaded,true);
  assert.deepEqual(empty.body.results,[]);
  let announce;
  const withheld = new Promise(resolve => { announce=resolve; });
  const post = Worker.prototype.postMessage;
  t.mock.method(Worker.prototype,'postMessage',function (request,...args) {
    if (request?.dbPath===dbPath && request.id!=null) {
      const emit=this.emit;
      t.mock.method(this,'emit',function (name,reply,...rest) {
        if (name==='message' && reply?.id===request.id && reply.ok) {
          announce(true);
          return true;
        }
        return emit.call(this,name,reply,...rest);
      });
    }
    return post.call(this,request,...args);
  });
  let settled=false;
  const pending = search().finally(()=>{settled=true;});
  assert.equal(await Promise.race([withheld,pending.then(()=>false)]),true,'the worker produced a real reply');
  const probeStarted = performance.now();
  const probe = await fetch(server.url + '/probe');
  const probeElapsed = performance.now() - probeStarted;
  assert.equal(probe.status, 200);
  assert.ok(probeElapsed < 500, `independent HTTP request took ${probeElapsed} ms`);

  assert.equal(settled,false,'the independent probe completed while the reply was still outstanding');
  const timedOut = await pending;
  assert.equal(timedOut.status, 503);
  assert.equal(timedOut.body.code,'ECHO_SEARCH_TIMEOUT');
  assert.equal(timedOut.body.matchCountComplete,false);
  assert.equal(timedOut.body.timeout, true);
  assert.equal(timedOut.body.workerOffloaded, true);
});
