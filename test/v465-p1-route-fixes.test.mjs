import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { openMetaStore } from '../src/db/index.mjs';
import { handleHarnessDomainRoutes } from '../src/web/routes/harness-routes.mjs';
import { handleStorageArkRoutes } from '../src/web/routes/storage-ark-routes.mjs';
import { runDatabaseMaintenanceOffThread } from '../src/db/maintenance-worker.mjs';

function mockRes() {
  return {
    status: 0,
    headers: {},
    body: '',
    headersSent: false,
    writableEnded: false,
    writeHead(code, hdrs = {}) { this.status = code; this.headers = hdrs; this.headersSent = true; },
    end(chunk) { if (chunk) this.body += String(chunk); this.writableEnded = true; },
  };
}

test('P1-05: harness-routes admits /api/model/global and /api/model/follow-host and resolves global-model-sync', async (t) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ags-p105-'));
  t.after(() => fs.rmSync(tmp, { recursive: true, force: true }));
  const cfgPath = path.join(tmp, 'config.json');
  fs.writeFileSync(cfgPath, JSON.stringify({ llm: { provider: 'openai', model: 'gpt-4o' } }));

  for (const route of ['/api/model/global', '/api/model/follow-host']) {
    const req = { method: 'POST', headers: {} };
    const res = mockRes();
    const url = new URL(`http://127.0.0.1${route}`);
    const handled = await handleHarnessDomainRoutes(req, res, route, url, {
      auth: { ok: () => false },
      readonlyEnabled: () => false,
      json: (r, code, obj) => { r.writeHead(code); r.end(JSON.stringify(obj)); },
    });
    assert.equal(res.writableEnded, true, `${route} must be admitted by harness-routes guard`);
    assert.equal(res.status, 401);
  }

  // Authorized request must reach ../../harness/global-model-sync.mjs (never MODULE_NOT_FOUND)
  const req = { method: 'POST', headers: {} };
  const res = mockRes();
  const handled = await handleHarnessDomainRoutes(req, res, '/api/model/follow-host', new URL('http://127.0.0.1/api/model/follow-host'), {
    auth: { ok: () => true },
    readonlyEnabled: () => false,
    readBody: async () => ({ mode: 'follow-host', model: 'test-model', provider: 'test-prov' }),
    appRoot: () => tmp,
    config: { dataDir: tmp },
    configFile: () => cfgPath,
    fs,
    path,
    harnessRuntime: null,
    reloadLlmFromConfigDisk: async () => {},
    json: (r, code, obj) => { r.writeHead(code); r.end(JSON.stringify(obj)); },
  });
  assert.equal(res.writableEnded, true);
  assert.doesNotMatch(res.body, /ERR_MODULE_NOT_FOUND|Cannot find module/);
});

test('P1-06: storage-ark-routes & maintenance-worker import paths work end-to-end off-thread', async (t) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ags-p106-'));
  t.after(() => { try { fs.rmSync(tmp, { recursive: true, force: true, maxRetries: 5 }); } catch {} });
  const metaPath = path.join(tmp, 'meta.sqlite');
  const meta = openMetaStore({ path: metaPath, mode: 'readwrite' });
  meta.migrate();
  meta.close();

  const direct = await runDatabaseMaintenanceOffThread(metaPath, { vacuum: false });
  assert.equal(typeof direct, 'object');

  const req = { method: 'POST', headers: {} };
  const res = mockRes();
  const handled = await handleStorageArkRoutes(req, res, '/api/storage/maintain', new URL('http://127.0.0.1/api/storage/maintain'), {
    readonlyEnabled: () => false,
    config: { dataDir: tmp },
    resolveMetaDbPath: () => metaPath,
    extractMetaPath: (x) => x,
    fs,
    json: (r, code, obj) => { r.writeHead(code); r.end(JSON.stringify(obj)); },
  });
  assert.equal(res.writableEnded, true);
  assert.equal(res.status, 200, res.body);
  assert.doesNotMatch(res.body, /ERR_MODULE_NOT_FOUND|Cannot find module/);
  const parsed = JSON.parse(res.body);
  assert.equal(parsed.ok, true);
});
