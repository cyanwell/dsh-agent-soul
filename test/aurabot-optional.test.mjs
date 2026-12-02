import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { listPayloadFiles, referencedFiles, isAurabotFile } from '../tools/payload-policy.mjs';
import { handleVendorStatic } from '../src/web/vendor-static.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

test('nothing outside src/aurabot/ statically imports it — the core payload works without the add-on', () => {
  const offenders = [];
  for (const rel of listPayloadFiles(ROOT)) {
    if (isAurabotFile(rel) || !/\.(mjs|cjs|js)$/.test(rel)) continue;
    const text = fs.readFileSync(path.join(ROOT, rel), 'utf8');
    for (const dep of referencedFiles(ROOT, rel)) {
      if (!isAurabotFile(dep)) continue;
      // 唯一允许的入口：core-entry 里受 existsSync + enabled 保护的动态 import
      if (rel === 'src/core-entry.mjs' && dep === 'src/aurabot/adapter/mount.mjs') continue;
      offenders.push(rel + ' -> ' + dep);
    }
    if (/^import [^\n]*from ['"][^'"]*\/aurabot\//m.test(text)) offenders.push(rel + ' (static import line)');
  }
  assert.deepEqual(offenders, []);
});

test('core loads mount.mjs only when Aurabot is enabled AND installed', () => {
  const core = fs.readFileSync(path.join(ROOT, 'src/core-entry.mjs'), 'utf8');
  const guardAt = core.indexOf('} else if (!fs.existsSync(AURABOT_MOUNT)) {');
  const enabledAt = core.indexOf('} else if (!aurabotEnabled) {');
  const importAt = core.indexOf("await import('./aurabot/adapter/mount.mjs')");
  assert.ok(enabledAt > 0 && guardAt > enabledAt && importAt > guardAt, 'enabled check → installed check → dynamic import');
});

function fakeRes() {
  const r = { code: 0, headers: null, body: null };
  r.writeHead = (c, h) => { r.code = c; r.headers = h; };
  r.end = (b) => { r.body = b; };
  return r;
}

test('core serves /vendor/* itself (galaxy home page must not depend on the Aurabot add-on)', () => {
  const webDir = path.join(ROOT, 'src', 'web');
  const ok1 = fakeRes();
  assert.equal(handleVendorStatic({ method: 'GET', url: '/vendor/three.module.min.js' }, ok1, { webDir }), true);
  assert.equal(ok1.code, 200);
  assert.match(ok1.headers['Content-Type'], /javascript/);
  const ok2 = fakeRes();
  handleVendorStatic({ method: 'GET', url: '/vendor/postprocessing/Pass.js' }, ok2, { webDir });
  assert.equal(ok2.code, 200, 'whitelisted sub-directory');
  for (const bad of ['/vendor/../server.mjs', '/vendor/%2e%2e/server.mjs', '/vendor/other/x.js', '/vendor/postprocessing/../../server.mjs', '/vendor/']) {
    const r = fakeRes();
    handleVendorStatic({ method: 'GET', url: bad }, r, { webDir });
    assert.notEqual(r.code, 200, 'must not serve ' + bad);
  }
  assert.equal(handleVendorStatic({ method: 'GET', url: '/api/health' }, fakeRes(), { webDir }), false);
});
