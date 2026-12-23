import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createResearch } from '../src/memory/genesis-research.mjs';
import { executeUnit, startResearch } from '../src/memory/genesis-scheduler.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { createHoldoutSealLedger, buildCalibratedProfile, loadCalibratedProfileSafe,
  getPreviousProfilePath, canonicalJson, sha256Hex } from '../src/memory/echo-offline-rsi.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { openMetaStore, buildSearchText } from '../src/db/index.mjs';

const sessionId = 'demo';
const query = '编译参数 remap path prefix 有啥用？';
const correction = '--remap-path-prefix';

test('scheduler defers inaccessible session checks and revokes only on confirmed removal', async t => {
  const { dir, lab, act } = setup(t);
  const store = new SessionStore(dir);
  const live = path.join(store.root,sessionId);
  fs.mkdirSync(live);
  act('confirm',{query,correction});
  let tick;
  const timer = t.mock.method(globalThis,'setInterval',fn => {
    tick = fn;
    return { unref() {} };
  });
  const stop = startResearch(dir,{liveSession:id=>store.researchSessionLive(id)});
  timer.mock.restore();
  t.after(stop);
  await tick();
  assert.equal(lab.state().pending,1);
  const stat = fs.lstatSync;
  const fault = t.mock.method(fs,'lstatSync',function(file,...args) {
    if(file===live) throw Object.assign(new Error('busy'),{code:'EBUSY'});
    return stat.call(this,file,...args);
  });
  await tick();
  fault.mock.restore();
  assert.equal(lab.state().pending,1);
  fs.renameSync(live,path.join(dir,'archived'));
  await tick();
  assert.equal(lab.state().enabled,false);
  assert.equal(lab.state().pending,0);
});

test('worker preemption releases the lease and removes its temporary directory', async t => {
  const { dir, lab, act } = setup(t);
  act('confirm',{query,correction});
  const task = lab.claim(false,()=>true);
  const base = path.join(dir,'scratch');
  fs.mkdirSync(base);
  t.mock.method(os,'tmpdir',()=>base);
  await executeUnit(lab,task,()=>true);
  assert.deepEqual(fs.readdirSync(base),[]);
  assert.equal(lab.claim(false,()=>true).phase,'baseline');
});
test('expiration and explicit revocation erase local records and invalidate late workers', t => {
  const { lab, dir, act } = setup(t);
  for (const revoke of [true, false]) {
    act('confirm', { query, correction });
    const task = lab.claim(false, () => true);
    if (revoke) act('revoke');
    else {
      const future = Date.now()+31*86400000;
      t.mock.method(Date,'now',()=>future);
      lab.maintain();
    }
    assert.equal(lab.finish(task.id,'hit'), false);
    assert.equal(lab.state().enabled,false);
    assert.equal(lab.state().pending,0);
    assert.equal(fs.readFileSync(path.join(dir,'genesis','research.sqlite')).includes(Buffer.from(query)), false);
    if (revoke) act('enable',{mode:'energy'});
  }
});

test('legacy out-of-range RRF settings fall back without rewriting the old profile', t => {
  const { dir } = setup(t);
  const file = path.join(dir,'profile.json');
  const previous = buildCalibratedProfile({profileId:'previous'});
  fs.writeFileSync(getPreviousProfilePath(file),JSON.stringify(previous));
  for (const rrfK of [10,120]) {
    const old = structuredClone(previous);
    old.params.rrfK = rrfK;
    delete old.profileSha256;
    old.profileSha256 = sha256Hex(canonicalJson(old));
    fs.writeFileSync(file,JSON.stringify(old));
    const result = loadCalibratedProfileSafe(file);
    assert.equal(result.source,'previous');
    assert.equal(result.reason,'PARAM_OUT_OF_RANGE');
    assert.equal(result.profile.params.rrfK,60);
    assert.deepEqual(JSON.parse(fs.readFileSync(file)),old);
  }
});
function setup(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'g2-'));
  t.after(() => fs.rmSync(dir, { recursive:true, force:true }));
  const lab = createResearch(dir);
  const act = (action, extra={}) => lab.action({ action, sessionId, revision:lab.state().revision, ...extra });
  assert.equal(lab.state().enabled, false);
  assert.deepEqual(fs.readdirSync(dir), []);
  act('enable', { mode:'energy' });
  return { dir, lab, act };
}

test('a confirmed correction needs two isolated units and approval; exact session only', async t => {
  const { dir, lab, act } = setup(t);
  const miss = { ok:true, abstained:true, stage:'L1' };
  lab.observe('other', query, miss);
  lab.observe(sessionId, 'password 123', miss);
  assert.equal(lab.state().clue, '');
  lab.observe(sessionId, query, miss);
  assert.equal(lab.state().clue, query);
  assert.equal(lab.claim(false,()=>true), undefined);
  assert.throws(() => act('confirm', { query, correction:'malicious' }));
  act('confirm', { query, correction });
  assert.throws(() => act('confirm', { query, correction }));
  assert.throws(() => act('apply'));
  const first = lab.claim(false,()=>true);
  assert.equal(createResearch(dir).claim(false,()=>true), undefined);
  await executeUnit(lab, first, ()=>false);
  const resumed = createResearch(dir);
  const second = resumed.claim(false,()=>true);
  assert.equal(second.phase, 'trial');
  await executeUnit(resumed, second, ()=>false);
  assert.equal(lab.state().ready, true);
  assert.equal(lab.expand(sessionId, query), query);
  act('apply');
  assert.equal(lab.expand(sessionId, query), query+' '+correction);
  assert.equal(lab.expand('other', query), query);
  assert.equal(lab.expand(sessionId, query+'1'), query+'1');
  const store = openMetaStore({ path:path.join(dir,'meta.sqlite'), mode:'readwrite' });
  store.migrate();
  const db = store.db;
  const time = new Date().toISOString();
  db.prepare("INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES ('s1','/v','v4','log',1,'committed',1,'{}',1,0,0,?,100,?,?,'test')").run('a'.repeat(64),time,time);
  const text = '构建脚本通过 RUSTFLAGS 传入 --remap-path-prefix 将本机绝对工作区前缀映射为虚拟路径。';
  const row = db.prepare("INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES ('s1',0,1,?,'demo','ws',1,1,'l','assistant','message',?,0,?,?,'dialogue')").run(time,text.length,text,'b'.repeat(64));
  db.prepare("INSERT INTO echo_words_fts (rowid,search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,'s1',0,'demo',1)").run(row.lastInsertRowid,buildSearchText(text).searchText,text);
  const other = '编译参数 --target-dir 有啥用？用于指定输出目录。';
  const distractor = db.prepare("INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES ('s1',1,2,?,'demo','ws',2,2,'l','assistant','message',?,0,?,?,'dialogue')").run(time,other.length,other,'c'.repeat(64));
  db.prepare("INSERT INTO echo_words_fts (rowid,search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,'s1',1,'demo',2)").run(distractor.lastInsertRowid,buildSearchText(other).searchText,other);
  const kernel = createEchoMemoryKernel({ dataDir:dir, db, enableVector:false });
  try {
    const recall = () => kernel.recall({ sessionId, query, genesisUserTurn:true, budgetMs:5000, enableVector:false });
    const result = await recall();
    assert.ok(result.genesisApplied, JSON.stringify(result).slice(0,500));
    assert.equal(result.results[0].ptr, 'log:demo#seq=1');
    act('pause');
    assert.equal(lab.expand(sessionId, query), query);
    act('resume');
    act('rollback');
    const reverted = await recall();
    assert.equal(reverted.genesisApplied, undefined);
    assert.notEqual(reverted.results[0]?.ptr, 'log:demo#seq=1');
  } finally { kernel.close(); store.close(); }
  act('revoke');
  assert.equal(lab.state().summary, '');
  assert.equal(lab.state().enabled, false);
});

test('mode, stale client, preemption, revocation and budget protect the queue', t => {
  const { lab, act } = setup(t);
  act('confirm', { query, correction });
  act('enable', { mode:'independent' });
  assert.equal(lab.claim(false,()=>true), undefined);
  assert.equal(lab.claim(true,()=>false), undefined);
  const stale = lab.claim(true,()=>true);
  act('pause');
  assert.equal(lab.finish(stale.id,'hit'),false);
  act('resume');
  for (let i=1;i<24;i++) lab.finish(lab.claim(true,()=>true).id,'yield');
  assert.equal(lab.claim(true,()=>true), undefined);
  assert.throws(()=>act('revoke',{revision:1}));
  act('revoke');
  assert.equal(lab.state().pending,0);
});

test('ledger prevents development exposure crossing into holdout and vice versa', t => {
  const { dir } = setup(t);
  const ledger = () => createHoldoutSealLedger({ dataDir:dir });
  ledger().recordExposure(['dev','val']);
  assert.throws(()=>ledger().markUnsealed('mixed',{},['unused','val']), { code:'HOLDOUT_CONTAMINATED' });
  ledger().markUnsealed('good',{},['unused']);
  assert.throws(()=>ledger().recordExposure(['unused']), { code:'HOLDOUT_ALREADY_UNSEALED' });
});
