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
import { acquireMetaWriteLock, releaseMetaWriteLock, withMetaWriteLock, inspectMetaWriteLock, metaLockPathFor } from '../src/db/meta-lock.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function fakeSpawnFactory(calls, { code = 0, out = '[增量] 会话 1 · 入库 3\n', hang = false, onSpawn = null } = {}) {
  return (exe, args, opts) => {
    const child = new EventEmitter();
    child.stdout = new EventEmitter();
    child.stderr = new EventEmitter();
    child.killed = false;
    child.kill = () => { child.killed = true; setImmediate(() => child.emit('close', null)); };
    calls.push({ exe, args, opts, child });
    if (onSpawn) onSpawn({ exe, args, opts, child });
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
  assert.equal(indexAutoSyncSettings({ index: { intervalMin: 0.0001 } }).intervalMin, 1, '下限 1 分钟');
  assert.equal(indexAutoSyncSettings({ index: { intervalMin: 99999 } }).intervalMin, 1440);
  assert.equal(indexAutoSyncSettings({ index: { intervalMin: ' 30 ' } }).intervalMin, 30);
  assert.equal(indexAutoSyncSettings({ index: { intervalMin: null } }).intervalMin, 10);
  assert.equal(indexAutoSyncSettings({ index: { firstDelayMs: 0 } }).firstDelayMs, 0);
});

test('runOnce spawns db-sync --incr with core-chosen library, no secrets, parent pid, and fires onDbBuilt callback', async () => {
  const root = tmpRoot();
  try {
    const calls = [];
    const builtEvents = [];
    const syncedEvents = [];
    const dbPath = path.join(root, 'lib', 'meta.sqlite');
    const a = createIndexAutoSync({
      root,
      config: { dataDir: path.join(root, 'data') },
      dbPath,
      onDbBuilt: (info) => builtEvents.push(info),
      onSynced: (info) => syncedEvents.push(info),
      spawnImpl: fakeSpawnFactory(calls, {
        onSpawn: () => {
          fs.mkdirSync(path.dirname(dbPath), { recursive: true });
          fs.writeFileSync(dbPath, 'placeholder');
        },
      }),
      execPath: 'node-x',
      env: { PATH: 'p', AGENT_SOUL_KEY: 'sk-should-not-leak' },
      processRef: fakeProc(),
    });
    assert.equal(a.runOnce('first-build').started, true);
    assert.equal(a.runOnce('t').reason, 'ALREADY_RUNNING');
    for (let i = 0; i < 200 && a.view().running; i++) await new Promise((r) => setTimeout(r, 10));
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
    assert.equal(builtEvents.length, 1, '首次建库完成应触发 onDbBuilt 回调');
    assert.equal(builtEvents[0].firstBuild, true);
    assert.equal(syncedEvents.length, 1, '成功同步应触发 onSynced 回调');
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('a failing run is reported (error lines first), and a missing script is reported instead of silently skipped', async () => {
  const root = tmpRoot();
  try {
    const a = createIndexAutoSync({ root, config: {}, dbPath: path.join(root, 'm.sqlite'), spawnImpl: fakeSpawnFactory([], { code: 3, out: 'a\nb\n  失败: SQLITE_CANTOPEN\nc\nd\n' }), processRef: fakeProc() });
    a.runOnce('t');
    for (let i = 0; i < 200 && a.view().running; i++) await new Promise((r) => setTimeout(r, 10));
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
    for (let i = 0; i < 200 && a.view().running; i++) await new Promise((r) => setTimeout(r, 10));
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

test('HTTP: handleIndexApi returns distinct status codes for unavailable/error/busy', () => {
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

test('meta-lock: mutual exclusion, stale dead-PID reclamation, and withMetaWriteLock release', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-metalock-'));
  try {
    const dbPath = path.join(tmp, 'meta.sqlite');
    const h1 = await acquireMetaWriteLock(dbPath, 'owner-1', { waitMs: 500 });
    assert.equal(h1.ok, true);
    assert.equal(inspectMetaWriteLock(dbPath).locked, true);

    // 同一时刻第二个写者应拿不到锁（超时返回 busy）
    const h2 = await acquireMetaWriteLock(dbPath, 'owner-2', { waitMs: 120, pollMs: 25 });
    assert.equal(h2.ok, false);
    assert.equal(h2.holder.owner, 'owner-1');

    // withMetaWriteLock 拿不到锁抛 META_LOCK_BUSY
    await assert.rejects(
      withMetaWriteLock(dbPath, 'owner-3', async () => 'nope', { waitMs: 80, pollMs: 20 }),
      (e) => e && e.code === 'META_LOCK_BUSY'
    );

    // 释放后可正常获取并自动释放
    assert.equal(releaseMetaWriteLock(h1), true);
    const val = await withMetaWriteLock(dbPath, 'owner-4', async () => 'done', { waitMs: 500 });
    assert.equal(val, 'done');
    assert.equal(inspectMetaWriteLock(dbPath).locked, false);

    // 写入一个伪造死 PID 陈旧锁文件，验证自动回收
    const lockPath = metaLockPathFor(dbPath);
    fs.writeFileSync(lockPath, JSON.stringify({
      pid: 99999999,
      owner: 'dead-worker',
      acquiredAt: Date.now() - 5000,
      iso: new Date(Date.now() - 5000).toISOString(),
      nonce: 'deadnonce',
    }), 'utf8');
    const recovered = await withMetaWriteLock(dbPath, 'owner-5', async () => 'reclaimed', { waitMs: 500 });
    assert.equal(recovered, 'reclaimed');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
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

test('real db-sync: builds library in missing dir, rebuilds deleted library despite old cursors, and respects meta-lock', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-dbsync-'));
  try {
    const dataDir = path.join(tmp, 'data');
    const dbPath = path.join(tmp, 'lib', 'nested', 'meta.sqlite');
    writeSession(dataDir, 's_fixture_one', ['第一句 搜索验证词 alpha', '第二句 别的内容']);
    const r1 = runDbSync(dataDir, dbPath, ['--incr']);
    assert.equal(r1.status, 0, r1.stdout + r1.stderr);
    assert.ok(fs.existsSync(dbPath));
    const cursorsFile = path.join(path.dirname(dbPath), 'index-cursors.json');
    const cur = JSON.parse(fs.readFileSync(cursorsFile, 'utf8'));
    assert.equal(path.resolve(cur.__db), path.resolve(dbPath), '游标记着自己属于哪本库');
    assert.equal(cur.s_fixture_one.lines, 3);

    // 占住写锁时，db-sync 应优雅返回退出码 3 (META_LOCK_BUSY) 而不撞 SQLITE_BUSY
    const held = await acquireMetaWriteLock(dbPath, 'test-blocker', { waitMs: 500 });
    assert.equal(held.ok, true);
    let rBusy;
    try {
      rBusy = runDbSync(dataDir, dbPath, ['--incr'], { AGENT_SOUL_META_LOCK_WAIT_MS: '150' });
    } finally {
      releaseMetaWriteLock(held);
    }
    assert.equal(rBusy.status, 3, '持锁阻塞时返回退出码 3：' + rBusy.stdout + rBusy.stderr);
    assert.match(rBusy.stderr, /META_LOCK_BUSY/);

    // 删库重建：旧游标留在旁边，--incr 应作废旧游标从头建库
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
    assert.equal(oldKeys.length, 40);
    for (const f of fs.readdirSync(path.dirname(dbPath))) if (f.startsWith('meta.sqlite')) fs.rmSync(path.join(path.dirname(dbPath), f), { force: true });
    // Observe two real boundaries rather than hoping to catch a short
    // rename between two timer ticks. Only the disposable child sees this
    // preload. No database operation, return value or cursor is mocked.
    const pause=path.join(tmp,'observe-rebuild.cjs');
    fs.writeFileSync(pause,`
      const fs=require('node:fs'),path=require('node:path');
      const db=process.env.AGENT_SOUL_META_DB;
      const marker=path.join(path.dirname(db),'index-cursors.json');
      const read=fs.readFileSync,rename=fs.renameSync;
      let cleared=false,scans=0;
      const keys=()=>Object.keys(JSON.parse(read(marker,'utf8'))).filter(k=>!k.startsWith('__'));
      fs.renameSync=function(from,to){
        const result=rename.call(this,from,to);
        if(to===marker && !fs.existsSync(db) && !keys().length)cleared=true;
        return result;
      };
      fs.readFileSync=function(file,...args){
        if(typeof file==='string' && path.basename(file)==='frames.jsonl' && ++scans===2){
          fs.writeSync(1,'SYNC_CHECK '+JSON.stringify({cleared,sessionKeys:keys().length})+'\\n');
          Atomics.wait(new Int32Array(new SharedArrayBuffer(4)),0,0,120000);
        }
        return read.call(this,file,...args);
      };
    `);
    const child = spawn(process.execPath, ['--require',pause,path.join(ROOT, 'tools', 'db-sync.mjs'), '--incr'],
      { cwd:ROOT, env:dbSyncEnv(dataDir,dbPath), stdio:['ignore','pipe','ignore'], windowsHide:true });
    const exited = new Promise(resolve=>child.once('exit',resolve).once('error',resolve));
    let signal;
    try {
      const checkpoint=await new Promise((resolve,reject)=>{
        let text='';
        signal=setTimeout(()=>reject(new Error('no observable first committed session')),120000);
        child.stdout.setEncoding('utf8');
        child.stdout.on('data',chunk=>{
          text+=chunk;
          const match=/SYNC_CHECK (\{[^\n]+\})\n/.exec(text);
          if(match)resolve(JSON.parse(match[1]));
        });
        child.once('error',reject);
        child.once('exit',code=>reject(new Error('rebuild exited before interruption: '+code)));
      });
      assert.equal(checkpoint.cleared,true,'新库打开之前，旧游标必须已经作废');
      assert.ok(checkpoint.sessionKeys<oldKeys.length,'游标不应超前于已提交批次');
    } finally {
      clearTimeout(signal);
      if(child.exitCode===null && child.signalCode===null)child.kill();
      await exited;
    }
    const partial=countFrames(dbPath);
    assert.ok(partial>0&&partial<full,'确实在导入中途退出');
    // 下一次启动：被杀子进程的死锁自动回收，全部帧完整入库
    const r = runDbSync(dataDir, dbPath, ['--incr']);
    assert.equal(r.status, 0, r.stdout + r.stderr);
    assert.equal(countFrames(dbPath), full, '一帧不少');
  } finally { fs.rmSync(tmp, { recursive: true, force: true }); }
});

test('db-sync rolls back a failed batch and its FTS rows before publishing the restart position',()=>{
  const tmp=fs.mkdtempSync(path.join(os.tmpdir(),'as-index-batch-'));
  const dataDir=path.join(tmp,'data'),dbPath=path.join(tmp,'meta.sqlite');
  const sid='s_batch_io';
  const texts=Array.from({length:240},(_,i)=>'按批写入的合成记录 '+i);
  try {
    writeSession(dataDir,sid,texts);
    const store=openMetaStore({path:dbPath,mode:'readwrite'});
    let transactions;
    try {
      store.migrate();
      transactions=typeof store.db.isTransaction==='boolean';
      store.db.exec("CREATE TRIGGER fail_row BEFORE INSERT ON frame_index WHEN NEW.seq=154 BEGIN SELECT RAISE(ABORT,'simulated write failure'); END");
    } finally {store.close()}
    const failed=runDbSync(dataDir,dbPath,['--incr']);
    assert.equal(failed.status,3,failed.stdout+failed.stderr);
    const file=path.join(tmp,'index-cursors.json');
    const cursor=JSON.parse(fs.readFileSync(file,'utf8'))[sid];
    assert.equal(cursor.mtime,0);
    const count=countFrames(dbPath);
    assert.equal(count,transactions?127:153);
    assert.equal(cursor.lines,count+1); // session header at physical line zero
    const repair=openMetaStore({path:dbPath,mode:'readwrite'});
    try{
      assert.equal(repair.db.prepare('SELECT COUNT(*) n FROM frame_fts').get().n,count);
      repair.db.exec('DROP TRIGGER fail_row');
    }finally{repair.close()}
    for(let i=0;i<2;i++){
      const r=runDbSync(dataDir,dbPath,['--incr']);
      assert.equal(r.status,0,r.stdout+r.stderr);
      assert.equal(countFrames(dbPath),texts.length);
    }
    const done=openMetaStore({path:dbPath,mode:'readonly'});
    try {
      assert.equal(done.db.prepare('SELECT COUNT(*) n FROM frame_fts').get().n,texts.length);
      assert.equal(done.db.prepare('SELECT COUNT(*) n FROM frame_index f JOIN frame_fts t ON f.rowid=t.rowid AND f.ptr=t.ptr').get().n,texts.length);
    } finally {done.close()}
    assert.ok(!fs.readdirSync(tmp).some(n=>n.startsWith('index-cursors.json.tmp-')));
  } finally { fs.rmSync(tmp,{recursive:true,force:true,maxRetries:4}); }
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
    assert.notEqual(r.status, 0, '写不进库要以非 0 退出：' + r.stdout + r.stderr);
    const r2 = runDbSync(dataDir, dbPath, ['--incr']);
    assert.equal(r2.status, 0, r2.stdout + r2.stderr);
    assert.equal(countFrames(dbPath), before + 2, '恢复可写后补上那两帧（游标没被推过去）');
  } finally { fs.rmSync(tmp, { recursive: true, force: true }); }
});

test('with AGENT_SOUL_META_DB cursors live next to that library, and broken config.json is not guessed around', () => {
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
