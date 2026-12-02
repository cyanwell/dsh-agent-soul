import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync, spawn } from 'node:child_process';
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
  texts.forEach((t, i) => lines.push(JSON.stringify({ type: 'user', seq: i + 1, t: new Date(Date.UTC(2026, 11, 1, 0, 0, 0, i)).toISOString(), text: t })));
  fs.writeFileSync(path.join(dir, 'frames.jsonl'), lines.join('\n') + '\n');
}

// 第二轮复核修：AGENT_SOUL_HOME 也指到临时目录 —— 不然作者开发机上仓库根有带 libraryDir 的 config.json 时，
// 跑这个测试会读到（甚至改写）真实库目录里的东西
function dbSyncEnv(dataDir, dbPath, extra = {}) {
  const home = path.join(path.dirname(dataDir), 'home');
  fs.mkdirSync(home, { recursive: true });
  return { ...process.env, AGENT_SOUL_HOME: home, AGENT_SOUL_DATA: dataDir, AGENT_SOUL_META_DB: dbPath, AGENT_SOUL_NO_SECRETS: '1', AGENT_SOUL_PARENT: '', ...extra };
}
function runDbSync(dataDir, dbPath, extra = [], env = {}) {
  return spawnSync(process.execPath, [path.join(ROOT, 'tools', 'db-sync.mjs'), ...extra], {
    cwd: ROOT,
    env: dbSyncEnv(dataDir, dbPath, env),
    encoding: 'utf8',
    timeout: 120000,
  });
}
function countFrames(dbPath) {
  const st = openMetaStore({ path: dbPath, mode: 'readonly' });
  try { return Number(st.db.prepare('SELECT COUNT(*) AS n FROM frame_index').get().n); } finally { st.close(); }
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

test('a rebuild killed half-way does not let the old cursors come back (all frames arrive on the next run)', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-dbsync-kill-'));
  try {
    const dataDir = path.join(tmp, 'data');
    const dbPath = path.join(tmp, 'lib', 'meta.sqlite');
    const texts = (s) => Array.from({ length: 300 }, (_, i) => '会话 ' + s + ' 的第 ' + i + ' 句 关键字' + s);
    for (let s = 0; s < 40; s++) writeSession(dataDir, 's_kill_' + String(s).padStart(2, '0'), texts(s));
    assert.equal(runDbSync(dataDir, dbPath, ['--incr']).status, 0);
    const full = countFrames(dbPath);
    assert.ok(full >= 40 * 300);
    const cursorsFile = path.join(path.dirname(dbPath), 'index-cursors.json');
    const oldKeys = Object.keys(JSON.parse(fs.readFileSync(cursorsFile, 'utf8'))).filter((k) => !k.startsWith('__'));
    assert.ok(oldKeys.length === 40);
    // 删库重建，等到「游标作废」那一下落盘之后、入库还没完时强杀（关窗口 / 超时 / 父进程退出连带强杀都是这种死法）
    for (const f of fs.readdirSync(path.dirname(dbPath))) if (f.startsWith('meta.sqlite')) fs.rmSync(path.join(path.dirname(dbPath), f), { force: true });
    const child = spawn(process.execPath, [path.join(ROOT, 'tools', 'db-sync.mjs'), '--incr'], { cwd: ROOT, env: dbSyncEnv(dataDir, dbPath), stdio: 'ignore' });
    let sawReset = false;
    for (let i = 0; i < 2000 && !sawReset; i++) {
      await new Promise((r) => setTimeout(r, 5));
      try {
        const keys = Object.keys(JSON.parse(fs.readFileSync(cursorsFile, 'utf8'))).filter((k) => !k.startsWith('__'));
        if (keys.length < oldKeys.length) sawReset = true;
      } catch { /* 正在写 */ }
      if (child.exitCode !== null) break;
    }
    child.kill();
    await new Promise((r) => child.once('exit', r).once('error', r));
    assert.ok(sawReset, '游标作废必须在入库之前就落盘');
    // 下一次启动：以前旧游标会「复活」、把没建完的会话当成没变跳过，库永久缺帧还报成功
    const r = runDbSync(dataDir, dbPath, ['--incr']);
    assert.equal(r.status, 0, r.stdout + r.stderr);
    assert.equal(countFrames(dbPath), full, '一帧不少');
  } finally { fs.rmSync(tmp, { recursive: true, force: true }); }
});

test('db-sync stops (non-zero, cursor kept) on store-level write errors instead of skipping frames', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-dbsync-ro-'));
  try {
    const dataDir = path.join(tmp, 'data');
    const dbPath = path.join(tmp, 'meta.sqlite');
    writeSession(dataDir, 's_ro', ['第一句 只读测试 aaa']);
    assert.equal(runDbSync(dataDir, dbPath, ['--incr']).status, 0);
    const before = countFrames(dbPath);
    writeSession(dataDir, 's_ro', ['第一句 只读测试 aaa', '第二句 只读测试 bbb', '第三句 只读测试 ccc']);
    fs.chmodSync(dbPath, 0o444);
    let r;
    try { r = runDbSync(dataDir, dbPath, ['--incr']); } finally { fs.chmodSync(dbPath, 0o644); }
    assert.notEqual(r.status, 0, '写不进库要以非 0 退出（自动同步据此报失败）：' + r.stdout + r.stderr);
    const r2 = runDbSync(dataDir, dbPath, ['--incr']);
    assert.equal(r2.status, 0, r2.stdout + r2.stderr);
    assert.equal(countFrames(dbPath), before + 2, '恢复可写后补上那两帧（游标没被推过去）');
  } finally { fs.rmSync(tmp, { recursive: true, force: true }); }
});

test('with AGENT_SOUL_META_DB the cursors live next to that library, and a broken config.json is not guessed around', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-dbsync-cfg-'));
  try {
    const dataDir = path.join(tmp, 'data');
    const home = path.join(tmp, 'home');
    const realLib = path.join(tmp, 'reallib');
    fs.mkdirSync(home, { recursive: true });
    fs.mkdirSync(realLib, { recursive: true });
    fs.writeFileSync(path.join(home, 'config.json'), JSON.stringify({ memory: { libraryDir: realLib } }));
    writeSession(dataDir, 's_cfg', ['一句 cfg 测试']);
    const testDb = path.join(tmp, 'testlib', 'meta.sqlite');
    assert.equal(runDbSync(dataDir, testDb, ['--incr']).status, 0);
    assert.ok(fs.existsSync(path.join(tmp, 'testlib', 'index-cursors.json')), '游标在被指定的库旁边');
    assert.equal(fs.existsSync(path.join(realLib, 'index-cursors.json')), false, '没去改写真库目录里的游标');
    // 配置写坏、又没有 core 指定的路径：不猜，退出码 2
    fs.writeFileSync(path.join(home, 'config.json'), '{broken');
    const r = spawnSync(process.execPath, [path.join(ROOT, 'tools', 'db-sync.mjs'), '--incr'], {
      cwd: ROOT, encoding: 'utf8', timeout: 60000,
      env: { ...process.env, AGENT_SOUL_HOME: home, AGENT_SOUL_DATA: '', AGENT_SOUL_META_DB: '', AGENT_SOUL_PARENT: '' },
    });
    assert.equal(r.status, 2, r.stdout + r.stderr);
  } finally { fs.rmSync(tmp, { recursive: true, force: true }); }
});

test('the timeout branch really kills a run that never ends', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
  const root = tmpRoot();
  try {
    const calls = [];
    const a = createIndexAutoSync({ root, config: {}, dbPath: path.join(root, 'm.sqlite'), spawnImpl: fakeSpawnFactory(calls, { hang: true }), processRef: fakeProc() });
    a.runOnce('t');
    assert.equal(calls[0].child.killed, false);
    t.mock.timers.tick(a.settings.timeoutMs + 1);
    assert.equal(calls[0].child.killed, true, '超时后杀掉子进程');
    assert.equal(a.view().lastTimedOut, true);
    a.stop();
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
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
