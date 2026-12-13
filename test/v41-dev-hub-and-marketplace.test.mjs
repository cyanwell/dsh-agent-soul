import test from 'node:test';
import assert from 'node:assert/strict';
import { isDevHubPath, handleDevHubApi } from '../src/web/dev-hub-http.mjs';
import { isPluginMarketplacePath, handlePluginMarketplaceApi, marketplaceContract } from '../src/web/plugin-marketplace-http.mjs';
import { createDevAccountService } from '../src/web/dev-account-http.mjs';

function responseRecorder() {
  return {
    status: 0, headers: {}, body: '', writableEnded: false,
    writeHead(status, headers) { this.status = status; this.headers = headers; },
    end(body = '') { this.body = body; this.writableEnded = true; },
    json() { return JSON.parse(this.body || '{}'); },
  };
}
function request(method, url, parsedBody) { return { method, url, _parsedBody: parsedBody, socket: { remoteAddress: '127.0.0.1' } }; }
const safeDeps = { checkAuth: () => true, isReadonly: () => false };

test('developer hub routes and local mock fallback', async () => {
  assert.equal(isDevHubPath('/api/dev/feed?after=a'), true);
  assert.equal(isDevHubPath('/api/dev/other'), false);
  const res = responseRecorder();
  await handleDevHubApi(request('GET', '/api/dev/feed'), res, '/api/dev/feed', { ...safeDeps, fetchImpl: async () => { throw new Error('offline'); } });
  assert.equal(res.status, 200);
  assert.equal(res.json().mock, true);
  assert.equal(res.json().items.length, 1);
});

test('developer hub blocks credential-like messages before cloud calls', async () => {
  let called = false;
  const res = responseRecorder();
  await handleDevHubApi(request('POST', '/api/dev/messages', { body: 'ghp_123456789012345678901234' }), res, '/api/dev/messages', {
    ...safeDeps, fetchImpl: async () => { called = true; throw new Error('unexpected'); },
  });
  assert.equal(res.status, 400);
  assert.equal(res.json().code, 'PRIVACY_BLOCKED');
  assert.equal(called, false);
});

test('debug probes stay closed without account and local grant', async () => {
  const res = responseRecorder();
  await handleDevHubApi(request('GET', '/api/dev/debug/probe'), res, '/api/dev/debug/probe', {
    devAccountService: { async getStatus() { return { authenticated: false, debugPermission: false }; } },
    getDebugState: () => ({ enabled: false }),
  });
  assert.equal(res.status, 403);
  assert.equal(res.json().code, 'DEBUG_PERMISSION_REQUIRED');
});

test('developer debug mode requires an authenticated developer role', async () => {
  const secretStore = new Map();
  const store = { async get(k) { return secretStore.get(k) || null; }, async set(k, v) { secretStore.set(k, v); }, async delete(k) { secretStore.delete(k); } };
  const svc = createDevAccountService({ secretStore: store, cloudClient: {} });
  const denied = await svc.setHighestDebugMode(true);
  assert.equal(denied.code, 'DEBUG_PERMISSION_REQUIRED');
});

test('plugin marketplace uses local mock catalog and validates contract', async () => {
  assert.equal(isPluginMarketplacePath('/api/plugins/catalog?q=reader'), true);
  const res = responseRecorder();
  await handlePluginMarketplaceApi(request('GET', '/api/plugins/catalog'), res, '/api/plugins/catalog', { fetchImpl: async () => { throw new Error('offline'); } });
  assert.equal(res.status, 200);
  assert.equal(res.json().mock, true);
  assert.equal(marketplaceContract.validateManifest({ id: 'reader', version: '1.2.3', entry: 'index.mjs', capabilities: [] }, 'reader').ok, true);
  assert.equal(marketplaceContract.validateManifest({ id: 'reader', version: '1.2.3', entry: '../escape.mjs', capabilities: [] }, 'reader').ok, false);
});

test('plugin install rejects unapproved manifests and never calls host', async () => {
  let called = false;
  const res = responseRecorder();
  await handlePluginMarketplaceApi(request('POST', '/api/plugins/install', { pluginId: 'reader', confirmation: true }), res, '/api/plugins/install', {
    ...safeDeps,
    getCatalogEntry: async () => ({ installable: false, manifest: { id: 'reader' } }),
    pluginHostActions: { install: async () => { called = true; } },
  });
  assert.equal(res.status, 403);
  assert.equal(called, false);
});

test('plugin install requires explicit confirmation', async () => {
  const res = responseRecorder();
  await handlePluginMarketplaceApi(request('POST', '/api/plugins/install', { pluginId: 'reader' }), res, '/api/plugins/install', {
    ...safeDeps,
    getCatalogEntry: async () => ({ installable: true, version: '1.2.3', manifest: { id: 'reader', version: '1.2.3', entry: 'index.mjs', capabilities: [] }, audit: { scanPassed: true, reportId: 'audit-1', commit: 'a'.repeat(40) } }),
    pluginHostActions: { install: async () => ({ ok: true }) },
  });
  assert.equal(res.status, 400);
  assert.equal(res.json().code, 'CONFIRMATION_REQUIRED');
});
