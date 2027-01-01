import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdtempSync,mkdirSync,rmSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {createDecisionShadow} from '../src/memory/echo-decision-shadow.mjs';

const path=process.env.ECHO_TEST_KERNEL;
const native={skip:!path?'Set ECHO_TEST_KERNEL to the locally built agent-soul-kernel':false,timeout:90000};
const stamp={scope:'shadow.demo',epoch:1,policy:'v1'};
const ticket={sessionId:'sessionA',traceId:'traceA'};
const request={...ticket,op:'impact',input:{book:{roots:[],claims:[]},changes:[],structureChanged:false}};
function create(kernelPath,reader=()=>stamp){
  const api=createDecisionShadow({kernelPath,currentStamp:reader,timeoutMs:15000});
  const t=api.begin(ticket.sessionId);
  api.record(t,{...ticket,returnedCount:3,abstained:false,queryPreview:'FORBIDDEN',returnedPtrs:['forbidden']});
  return api;
}
test('no implicit binary, scope or successful receipt on unavailable host',async()=>{
  assert.throws(()=>create('relative'),/ECHO_DECISION_HOST_REQUIRED/);
  const missing=join(tmpdir(),'echo-no-such-host-15','missing.exe');
  const api=create(missing);
  assert.equal((await api.reviewDecision(request)).error,'KERNEL_UNAVAILABLE');
  assert.equal((await api.reviewDecision({...request,input:{stamp}})).error,'INVALID_INPUT');
  assert.equal((await api.reviewDecision({...request,sessionId:'other'})).error,'STALE_RECEIPT');
  assert.equal((await api.reviewDecision({...request,traceId:'other'})).error,'STALE_RECEIPT');
  assert.equal((await api.reviewDecision({...request,op:'send'})).error,'INVALID_INPUT');
  api.close();
  assert.equal((await api.reviewDecision(request)).error,'STALE_RECEIPT');
  for(const fn of [()=>null,()=>{throw Error('unavailable')},()=>({...stamp,epoch:0})]){
    const other=create(missing,fn);
    assert.equal((await other.reviewDecision(request)).error,'STALE_RECEIPT');
  }
});
test('cache clear, replacement recall and out-of-order completion revoke old handles',async()=>{
  const api=create(join(tmpdir(),'unused.exe'));
  const old=api.begin(ticket.sessionId), fresh=api.begin(ticket.sessionId);
  api.record(old,ticket);
  assert.equal((await api.reviewDecision(request)).error,'STALE_RECEIPT');
  api.record(fresh,ticket);api.clear();
  assert.equal((await api.reviewDecision(request)).error,'STALE_RECEIPT');
});
test('real CLI, version changes, stale in-flight results and single-flight',native,async()=>{
  let live={...stamp};
  const api=create(path,()=>live);
  const safe=await api.reviewDecision(request);
  assert.equal(safe.ok,true,JSON.stringify(safe));
  assert.equal(safe.observation.returnedCount,3);
  assert.equal(safe.report.total,0);
  assert.doesNotMatch(JSON.stringify(safe),/FORBIDDEN|forbidden|traceA|sessionA/);
  for(const k of ['automaticDelivery','grantsPermission','applied'])assert.equal(safe[k],false);
  const a=api.reviewDecision(request);
  assert.equal((await api.reviewDecision(request)).error,'REVIEW_BUSY');
  live={...stamp,epoch:2};
  assert.equal((await a).error,'STALE_RECEIPT');
  for(const edit of [{scope:'other'},{epoch:2},{policy:'revoked'}]){
    live={...stamp};
    const repeat=create(path,()=>live);
    live={...stamp,...edit};
    assert.equal((await repeat.reviewDecision(request)).error,'STALE_RECEIPT');
    live={...stamp};
    assert.equal((await repeat.reviewDecision(request)).error,'STALE_RECEIPT');
    assert.equal((await api.reviewDecision(request)).error,'STALE_RECEIPT');
  }
  api.close();
});
test('opt-in kernel reviews a real synthetic FTS recall, keeping normal recall intact',native,async()=>{
  const root=mkdtempSync(join(tmpdir(),'as-decision-'));
  const dataDir=join(root,'data'), dbPath=join(dataDir,'meta.sqlite');mkdirSync(dataDir);
  const settings={AGENT_SOUL_HOME:root,AGENT_SOUL_DATA:dataDir,AGENT_SOUL_META_DB:dbPath,
    AGENT_SOUL_WORKSPACE:root,AGENT_SOUL_SOUL_ROOT:join(root,'soul'),
    AGENT_SOUL_NO_UPDATE_CHECK:'1',AGENT_SOUL_SYNTHETIC_TEST:'1'};
  const before=new Map(Object.keys(settings).map(k=>[k,process.env[k]]));
  const kernels=[];
  try{
    Object.assign(process.env,settings);
    writeFileSync(join(root,'config.json'),JSON.stringify({dataDir,__managedTemp:true,workspace:root,memory:{libraryDir:dataDir,indexFile:'meta.sqlite'}}));
    const {openMetaStore,buildSearchText}=await import('../src/db/index.mjs');
    const meta=openMetaStore({path:dbPath,mode:'readwrite'});
    const text='AuroraDemoHall 虚构的蓝湾礼堂于2016年正式关闭。';
    try{
      meta.migrate();
      const t='2026-12-01T00:00:00Z',s='lab15';
      const hash=createHash('sha256').update(text).digest('hex');
      meta.db.prepare("INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,1,'committed',1,'{}',1,0,1,?,4096,?,?,'synthetic')").run(s,'/example/'+s,'echo-index/1','v4log',hash,t,t);
      meta.db.prepare("INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,0,1,?,'stage','ws',1,1,'sample','user','human',?,0,?,?,'dialogue')").run(s,t,text.length,text,hash);
      meta.db.prepare('INSERT INTO echo_words_fts(search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES(?,?,?,0,?,1)').run(buildSearchText(text).searchText,text,s,'stage');
    }finally{meta.close();}
    const {createEchoMemoryKernel}=await import('../src/memory/echo-kernel.mjs');
    const options={dataDir,resolveMetaPath:()=>dbPath,enableVector:false,l1BudgetMs:10000};
    const base=createEchoMemoryKernel(options);kernels.push(base);
    assert(!('reviewDecision' in base));
    const k=createEchoMemoryKernel({...options,decisionShadow:{kernelPath:path,currentStamp:()=>stamp,timeoutMs:15000}});
    kernels.push(k);
    const query={sessionId:'other-stage',query:'AuroraDemoHall 虚构的蓝湾礼堂何时关闭？',enableVector:false,budgetMs:15000};
    const a=await base.recall(query),b=await k.recall(query);
    const stable=x=>[x.abstained,x.verdict,x.results.map(t=>[t.ptr,t.text])];
    assert.deepEqual(stable(a),stable(b));
    assert(b.results.length>0,'Actual result required '+JSON.stringify({verdict:b.verdict,why:b.abstainReason,stage:b.stage,counts:b.trace?.channels,guard:b.deliveryReview?.status,reason:b.reason}));
    const ask=t=>k.reviewDecision({...request,sessionId:query.sessionId,traceId:t});
    const count=k.getStatus().queryCount;
    const saved=b.traceId;
    if(b.trace){b.trace.traceId='edited';b.trace.returnedCount=99999;}
    const d=await ask(saved);
    assert.equal(d.ok,true,JSON.stringify(d));assert.equal(d.observation.returnedCount,b.results.length);
    assert.equal(k.getStatus().queryCount,count);
    assert.doesNotMatch(JSON.stringify(d),/AuroraDemoHall|蓝湾|lab15|v4log/);
    assert.equal((await ask('edited')).error,'STALE_RECEIPT');
    const e=await k.recall(query);
    assert.equal((await ask(saved)).error,'STALE_RECEIPT');
    const next=await ask(e.traceId);
    assert.equal(next.ok,true);
    console.log('real FTS: returned=%d repeatedCacheHit=%s',b.results.length,next.observation.cacheHit);
    // Same source session: the existing typedResidual exception must not revive
    // a highly overlapping self echo. FTS hit and downstream abstention can coexist.
    const sameSession={...query,sessionId:'stage'};
    const initial=k.getStatus().counters.selfEchoFiltered;
    const held=await k.recall(sameSession), normal=await base.recall(sameSession);
    assert.deepEqual(stable(held),stable(normal));
    assert.equal(held.trace.channels.fts,1);
    assert.equal(held.abstained,true);
    assert.equal(k.getStatus().counters.selfEchoFiltered,initial+1);
    const seen=await k.reviewDecision({...request,sessionId:'stage',traceId:held.traceId});
    assert.equal(seen.observation.abstained,true);
    assert.equal(seen.observation.returnedCount,0);
    assert.equal(seen.observation.rawCandidates,1);
    assert.equal(seen.observation.selfEchoDropped,1);
    assert.equal(seen.applied,false);
    k.clearRecallCache();
    assert.equal((await ask(e.traceId)).error,'STALE_RECEIPT');
  }finally{
    for(const k of kernels)k.close();
    for(const [k,v]of before)if(v===undefined)delete process.env[k];else process.env[k]=v;
    rmSync(root,{recursive:true,force:true,maxRetries:3});
  }
});
