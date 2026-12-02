import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { EventEmitter } from 'node:events';
import { fileURLToPath } from 'node:url';
import { createIndexAutoSync, indexAutoSyncSettings, handleIndexApi, redactHome } from '../src/organs/index-autosync.mjs';
import { handleSearchEndpoint, dropStore } from '../src/adapters/search-http.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { needsAuth } from '../src/web/auth.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function fakeSpawnFactory(calls, { code = 0, out = '[增量] 会话 1 · 入库 3\n', hang = false } = {}) {
  return (exe, args, opts) => {
    const child = new EventEmitter();
    child.stdout = new EventEmitter();
    child.stderr = new EventEmitter();
    child.killed = false;
    child.kill = () => { child.killed = true; setImmediate(() => child.emit('close', null)); };
    calls.push({ exe, args, opts, child });
    if (!hang) setImmediate(() => { child.stdout.emit('data', Buffer.from(out)); child.emit('close', code); });
    return child;
  };
}
function fakeProc() {
  const p = new EventEmitter();
  p.pid = 4242;
  return p;
}

function tmpRoot() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'as-idx-'));
  fs.mkdirSync(path.join(root, 'tools'));
  fs.writeFileSync(path.join(root, 'tools', 'db-sync.mjs'), '// fake');
  return root;
}

test('settings: defaults, explicit off (also as strings), and bounds', () => {
  assert.deepEqual(indexAutoSyncSettings({}), { autoSync: true, intervalMin: 10, firstDelayMs: 15000, timeoutMs: 30 * 60 * 1000 });
  assert.equal(indexAutoSyncSettings({ index: { autoSync: false } }).autoSync, false);
  assert.equal(indexAutoSyncSettings({ index: { autoSync: 'false' } }).autoSync, false, '字符串 "false" 也是关');
  assert.equal(indexAutoSyncSettings({ index: { autoSync: 'off' } }).autoSync, false);
  assert.equal(indexAutoSyncSettings({ index: { intervalMin: 'x' } }).intervalMin, 10);
  assert.equal(indexAutoSyncSettings({ index: { intervalMin: 0.0001 } }).intervalMin, 1, '下限 1 分钟（不会变成每几毫秒一轮）');
  assert.equal(indexAutoSyncSettings({ index: { intervalMin: 99999 } }).intervalMin, 1440);
  assert.equal(indexAutoSyncSettings({ index: { intervalMin: ' 30 ' } }).intervalMin, 30);
  assert.equal(indexAutoSyncSettings({ index: { intervalMin: null } }).intervalMin, 10);
  assert.equal(indexAutoSyncSettings({ index: { firstDelayMs: 0 } }).firstDelayMs, 0);
});

test('runOnce spawns db-sync --incr with the core-chosen library, no secrets, and the parent pid', async () => {
  const root = tmpRoot();
  try {
    const calls = [];
    const dbPath = path.join(root, 'lib', 'meta.sqlite');
    const a = createIndexAutoSync({
      root, config: { dataDir: path.join(root, 'data') }, dbPath, spawnImpl: fakeSpawnFactory(calls), execPath: 'node-x',
      env: { PATH: 'p', AGENT_SOUL_KEY: 'sk-should-not-leak' }, processRef: fakeProc(),
    });
    assert.equal(a.runOnce('t').started, true);
    assert.equal(a.runOnce('t').reason, 'ALREADY_RUNNING');
    await new Promise((r) => setTimeout(r, 20));
    assert.equal(calls.length, 1);
    assert.deepEqual(calls[0].args.slice(1), ['--incr']);
    assert.equal(calls[0].opts.cwd, root);
    const e = calls[0].opts.env;
    assert.equal(e.AGENT_SOUL_META_DB, dbPath);
    assert.equal(e.AGENT_SOUL_DATA, path.join(root, 'data'));
    assert.equal(e.AGENT_SOUL_NO_SECRETS, '1');
    assert.equal(e.AGENT_SOUL_PARENT, '4242');
    assert.equal('AGENT_SOUL_KEY' in e, false, 'key 不进子进程');
    assert.equal(e.PATH, 'p');
    const v = a.view();
    assert.equal(v.running, false);
    assert.equal(v.lastExitCode, 0);
    assert.match(v.lastSummary, /入库 3/);
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('a failing run is reported (error lines first), and a missing script is reported instead of silently skipped', async () => {
  const root = tmpRoot();
  try {
    const a = createIndexAutoSync({ root, config: {}, dbPath: path.join(root, 'm.sqlite'), spawnImpl: fakeSpawnFactory([], { code: 3, out: 'a\nb\n  失败: SQLITE_CANTOPEN\nc\nd\n' }), processRef: fakeProc() });
    a.runOnce('t');
    await new Promise((r) => setTimeout(r, 20));
    assert.match(a.view().lastError, /退出码 3/);
    assert.match(a.view().lastSummary, /SQLITE_CANTOPEN/);
    fs.rmSync(path.join(root, 'tools', 'db-sync.mjs'));
    const r = a.runOnce('t');
    assert.equal(r.reason, 'SCRIPT_MISSING');
    assert.match(a.view().lastError, /db-sync\.mjs/);
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('a run that never ends is killed after the timeout; stop() kills the child and blocks new runs', async () => {
  const root = tmpRoot();
  try {
    const calls = [];
    const proc = fakeProc();
    const a = createIndexAutoSync({ root, config: { index: { timeoutMs: 60000 } }, dbPath: path.join(root, 'm.sqlite'), spawnImpl: fakeSpawnFactory(calls, { hang: true }), processRef: proc });
    a.runOnce('t');
    assert.equal(proc.listenerCount('exit'), 1, 'core 退出时会杀子进程');
    proc.emit('exit');
    assert.equal(calls[0].child.killed, true);
    await new Promise((r) => setTimeout(r, 10));
    a.runOnce('t2');
    a.stop();
    assert.equal(calls[1].child.killed, true);
    assert.equal(a.runOnce('t3').reason, 'STOPPED');
    assert.equal(proc.listenerCount('exit'), 0);
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('AGENT_SOUL_SYNC=off turns the schedule off (manual sync still allowed)', () => {
  const root = tmpRoot();
  try {
    const a = createIndexAutoSync({ root, config: {}, dbPath: path.join(root, 'm.sqlite'), spawnImpl: fakeSpawnFactory([]), env: { AGENT_SOUL_SYNC: 'off' }, processRef: fakeProc() });
    assert.equal(a.start(), false);
    assert.equal(a.view().scheduleOffReason, 'AGENT_SOUL_SYNC=off');
    assert.equal(a.runOnce('manual').started, true);
    a.stop();
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('status hides the user home directory', () => {
  const home = os.homedir();
  assert.equal(redactHome(path.join(home, 'x', 'meta.sqlite'), home), path.join('~', 'x', 'meta.sqlite'));
  assert.equal(redactHome('库 ' + home.replace(/\\/g, '/') + '/y', home), '库 ~/y');
});

test('HTTP: status is a read, sync needs the main token; failures get distinct codes', () => {
  assert.equal(needsAuth('/api/index/status', 'GET'), false);
  assert.equal(needsAuth('/api/index/sync', 'POST'), true);
  const res = () => ({ writeHead(c) { this.code = c; }, end(b) { this.body = JSON.parse(b); } });
  assert.equal(handleIndexApi({ method: 'GET' }, res(), '/api/other', null), false);
  const r1 = res(); handleIndexApi({ method: 'GET' }, r1, '/api/index/status', null);
  assert.equal(r1.code, 503);
  const boom = { view() { throw new Error('x'); }, runOnce() { throw new Error('y'); } };
  const r2 = res(); handleIndexApi({ method: 'GET' }, r2, '/api/index/status', boom);
  assert.equal(r2.code, 500); assert.equal(r2.body.error, 'INDEX_STATUS_FAILED');
  const r3 = res(); handleIndexApi({ method: 'POST' }, r3, '/api/index/sync', boom);
  assert.equal(r3.code, 500); assert.equal(r3.body.error, 'INDEX_SYNC_FAILED');
  const busy = { runOnce: () => ({ started: false, reason: 'ALREADY_RUNNING' }) };
  const r4 = res(); handleIndexApi({ method: 'POST' }, r4, '/api/index/sync', busy);
  assert.equal(r4.code, 409);
});

function searchReq(q) {
  return new Promise((resolve) => {
    const res = { writeHead(c) { this.code = c; }, end(b) { this.body = JSON.parse(b); resolve(this); } };
    handleSearchEndpoint({ method: 'GET', url: '/api/search?q=' + encodeURIComponent(q) }, res, { dbPath: global.__searchDb });
  });
}

function writeSession(dataDir, sid, texts) {
  const dir = path.join(dataDir, 'sessions', sid);
  fs.mkdirSync(dir, { recursive: true });
  const lines = [JSON.stringify({ type: 'session', seq: 0, id: sid })];
  texts.forEach((t, i) => lines.push(JSON.stringify({ type: 'user', seq: i + 1, t: '2026-12-01T00:00:0' + i + 'Z', text: t })));
  fs.writeFileSync(path.join(dir, 'frames.jsonl'), lines.join('\n') + '\n');
}

function runDbSync(dataDir, dbPath, extra = []) {
  return spawnSync(process.execPath, [path.join(ROOT, 'tools', 'db-sync.mjs'), ...extra], {
    cwd: ROOT,
    env: { ...process.env, AGENT_SOUL_DATA: dataDir, AGENT_SOUL_META_DB: dbPath, AGENT_SOUL_NO_SECRETS: '1', AGENT_SOUL_PARENT: '' },
    encoding: 'utf8',
    timeout: 120000,
  });
}

test('real db-sync: builds the library in a missing directory, and a deleted library is rebuilt despite old cursors', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-dbsync-'));
  try {
    const dataDir = path.join(tmp, 'data');
    const dbPath = path.join(tmp, 'lib', 'nested', 'meta.sqlite');   // 目录还不存在
    writeSession(dataDir, 's_fixture_one', ['第一句 搜索验证词 alpha', '第二句 别的内容']);
    const r1 = runDbSync(dataDir, dbPath, ['--incr']);
    assert.equal(r1.status, 0, r1.stdout + r1.stderr);
    assert.ok(fs.existsSync(dbPath));
    const cursorsFile = path.join(path.dirname(dbPath), 'index-cursors.json');
    const cur = JSON.parse(fs.readFileSync(cursorsFile, 'utf8'));
    assert.equal(path.resolve(cur.__db), path.resolve(dbPath), '游标记着自己属于哪本库');
    assert.equal(cur.s_fixture_one.lines, 3);
    // 删库重建：旧游标留在旁边，以前 --incr 会把会话当成「没变」跳过，重建出一本空库
    for (const f of fs.readdirSync(path.dirname(dbPath))) if (f.startsWith('meta.sqlite')) fs.rmSync(path.join(path.dirname(dbPath), f), { force: true });
    const r2 = runDbSync(dataDir, dbPath, ['--incr']);
    assert.equal(r2.status, 0, r2.stdout + r2.stderr);
    assert.match(r2.stdout, /游标作废/);
    const st = openMetaStore({ path: dbPath, mode: 'readonly' });
    try {
      const hits = st.search('搜索验证词');
      assert.ok((hits.results || []).length >= 1, '重建出来的库里搜得到');
    } finally { st.close(); }
  } finally { fs.rmSync(tmp, { recursive: true, force: true }); }
});

test('search endpoint: a library created after the first (failed) request is picked up — no ReferenceError fallthrough', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-search-'));
  try {
    dropStore();
    const dataDir = path.join(tmp, 'data');
    global.__searchDb = path.join(tmp, 'meta.sqlite');
    const first = await searchReq('搜索验证词');
    assert.equal(first.code, 503, '库还不存在');
    writeSession(dataDir, 's_fixture_two', ['这一句里有 搜索验证词 beta']);
    const r = runDbSync(dataDir, global.__searchDb, ['--incr']);
    assert.equal(r.status, 0, r.stdout + r.stderr);
    const second = await searchReq('搜索验证词');
    assert.equal(second.code, 200, JSON.stringify(second.body));
    assert.ok(second.body.hits.length >= 1);
    assert.ok(second.body.index, '回的是 search-http 自己的形状（带 index 字段）');
  } finally {
    dropStore();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
