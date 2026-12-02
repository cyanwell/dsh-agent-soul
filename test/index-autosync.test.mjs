import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { createIndexAutoSync, indexAutoSyncSettings, handleIndexApi } from '../src/organs/index-autosync.mjs';
import { needsAuth } from '../src/web/auth.mjs';

function fakeSpawnFactory(calls, { code = 0, out = '[增量] 会话 1 · 入库 3\n' } = {}) {
  return (exe, args, opts) => {
    calls.push({ exe, args, opts });
    const child = new EventEmitter();
    child.stdout = new EventEmitter();
    child.stderr = new EventEmitter();
    child.kill = () => {};
    setImmediate(() => { child.stdout.emit('data', Buffer.from(out)); child.emit('close', code); });
    return child;
  };
}

function tmpRoot() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'as-idx-'));
  fs.mkdirSync(path.join(root, 'tools'));
  fs.writeFileSync(path.join(root, 'tools', 'db-sync.mjs'), '// fake');
  return root;
}

test('settings default to on / 10 min and can be turned off explicitly', () => {
  assert.deepEqual(indexAutoSyncSettings({}), { autoSync: true, intervalMin: 10, firstDelayMs: 15000 });
  assert.equal(indexAutoSyncSettings({ index: { autoSync: false } }).autoSync, false);
  assert.equal(indexAutoSyncSettings({ index: { intervalMin: 'x' } }).intervalMin, 10);
});

test('runOnce spawns db-sync --incr in the app root, never overlaps, and records the outcome', async () => {
  const root = tmpRoot();
  try {
    const calls = [];
    const a = createIndexAutoSync({ root, config: {}, dbPath: path.join(root, 'meta.sqlite'), spawnImpl: fakeSpawnFactory(calls), execPath: 'node-x' });
    assert.equal(a.runOnce('t').started, true);
    assert.equal(a.runOnce('t').reason, 'ALREADY_RUNNING');
    await new Promise((r) => setTimeout(r, 20));
    assert.equal(calls.length, 1);
    assert.deepEqual(calls[0].args.slice(1), ['--incr']);
    assert.equal(calls[0].opts.cwd, root);
    const v = a.view();
    assert.equal(v.running, false);
    assert.equal(v.lastExitCode, 0);
    assert.match(v.lastSummary, /入库 3/);
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('a failing run is reported, and a missing script is reported instead of silently skipped', async () => {
  const root = tmpRoot();
  try {
    const a = createIndexAutoSync({ root, config: {}, dbPath: path.join(root, 'm.sqlite'), spawnImpl: fakeSpawnFactory([], { code: 3, out: 'boom' }) });
    a.runOnce('t');
    await new Promise((r) => setTimeout(r, 20));
    assert.match(a.view().lastError, /退出码 3/);
    fs.rmSync(path.join(root, 'tools', 'db-sync.mjs'));
    const r = a.runOnce('t');
    assert.equal(r.reason, 'SCRIPT_MISSING');
    assert.match(a.view().lastError, /db-sync\.mjs/);
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('HTTP: status is a read, sync needs the main token', () => {
  assert.equal(needsAuth('/api/index/status', 'GET'), false);
  assert.equal(needsAuth('/api/index/sync', 'POST'), true);
  const res = { writeHead(c) { this.code = c; }, end(b) { this.body = JSON.parse(b); } };
  assert.equal(handleIndexApi({ method: 'GET' }, res, '/api/other', null), false);
  handleIndexApi({ method: 'GET' }, res, '/api/index/status', null);
  assert.equal(res.code, 503);
});
