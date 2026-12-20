import test from 'node:test';
import assert from 'node:assert/strict';
import {tmpdir} from 'node:os';
import {mkdtempSync,mkdirSync,rmSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createHash} from 'node:crypto';

test('an exposed receipt can recover only its own indexed original once through the consumer tool',async()=>{
 const root=mkdtempSync(join(tmpdir(),'as44-live-'));
 const dataDir=join(root,'data');mkdirSync(dataDir);
 const dbPath=join(dataDir,'meta.sqlite');
 const settings={AGENT_SOUL_HOME:root,AGENT_SOUL_DATA:dataDir,AGENT_SOUL_META_DB:dbPath,
   AGENT_SOUL_WORKSPACE:root,AGENT_SOUL_SOUL_ROOT:join(root,'soul'),AGENT_SOUL_NO_UPDATE_CHECK:'1',AGENT_SOUL_SYNTHETIC_TEST:'1'};
 const before=new Map(Object.keys(settings).map(k=>[k,process.env[k]]));
 const saved=globalThis.__echoKernel;
 let close;
 try {
  Object.assign(process.env,settings);
  writeFileSync(join(root,'config.json'),JSON.stringify({dataDir,__managedTemp:true,workspace:root,memory:{libraryDir:dataDir,indexFile:'meta.sqlite'}}));
  const {openMetaStore}=await import('../src/db/index.mjs');
  const {createTurnRecheck}=await import('../src/memory/echo-recheck.mjs');
  const tools=await import('../src/adapters/mcp-tools.mjs');
  close=tools.closeEchoReaders;
  assert.equal(tools.metaDbPath().replaceAll('\\','/'),dbPath.replaceAll('\\','/'));
  const meta=openMetaStore({path:dbPath,mode:'readwrite'});
  try {
   meta.migrate();
   const t='2026-12-01T00:00:00Z',s='lab-44',text='试点12元，正式期20元。';
   const hash=createHash('sha256').update(text).digest('hex');
   meta.db.prepare("INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES (?,?,?,?,1,'committed',1,'{}',1,0,1,?,4096,?,?,'synthetic')").run(s,'/example/'+s,'echo-index/1','v4log',hash,t,t);
   meta.db.prepare("INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,0,1,?,'stage','ws',1,1,'sample','user','human',?,0,?,?,'dialogue')").run(s,t,text.length,text,hash);
  }finally{meta.close();}
  const item={ptr:'v4log:stage#seq=1',sourceId:'lab-44'};
  const turnRecheck=createTurnRecheck(new Map([['t',{sessionId:'work',items:[item],query:'试点多少钱？'}]]));
  globalThis.__echoKernel={turnRecheck};
  assert(turnRecheck.present('t','work',item));
  const args={action:'recheck',traceId:'t',ptr:item.ptr,sid:item.sourceId,sessionId:'work',issue:'role'};
  const call=async a=>JSON.parse(await tools.callTool('soul_echo_pulse',a,{sessionId:'work'}));
  assert.equal((await call({...args,sid:'somewhere-else'})).code,'NOT_PRESENTED');
  const ack=await call(args);
  assert.equal(ack.excerpt,'试点12元',JSON.stringify(ack));
  assert.equal((await call(args)).code,'REVIEW_BUDGET');
 } finally {
  globalThis.__echoKernel=saved;
  close?.();
  for(const [key,value]of before) if(value==null)delete process.env[key];else process.env[key]=value;
  rmSync(root,{recursive:true,force:true,maxRetries:4,retryDelay:80});
 }
});

test('ten committed native folds use the original sequence and reject a later loss of authority',async()=>{
 const {SessionStore}=await import('../src/session/store.mjs');
 const {compactNativeSession}=await import('../src/agent/context-manager.mjs');
 const dir=mkdtempSync(join(tmpdir(),'as44-ten-fold-'));
 const store=new SessionStore(dir);
 try {
  const sid=store.create(dir,'test').id;
  const first=store.append(sid,'user',{text:'发布前必须核实原始报告。'});
  const fold=()=>{
    for(let j=0;j<6;j++){
      store.append(sid,'user',{text:'继续核对当前的工作进度。'});
      store.append(sid,'assistant',{text:'按当前清单继续。'});
    }
    return compactNativeSession({store,sessionId:sid,force:true,ratio:.8,keepTailFrames:3});
  };
  for(let generation=1;generation<=10;generation++){
    const result=fold();
    assert.equal(result.compacted,true,JSON.stringify(result.fidelity?.reasons));
    assert.equal(result.fidelity.origins.generation,generation);
    assert.equal(result.fidelity.origins.refs[0].seq,first.seq);
  }
  store.canReadOrigin=()=>false;
  const rejected=fold();
  assert.equal(rejected.compacted,false);
  assert(rejected.fidelity.reasons.includes('origin_unavailable'));
 }finally{
  store.closeAll();
  rmSync(dir,{recursive:true,force:true});
 }
});
