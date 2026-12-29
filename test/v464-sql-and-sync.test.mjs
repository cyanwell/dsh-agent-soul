import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import {zstdCompressSync} from 'node:zlib';
import {openMetaStore} from '../src/db/index.mjs';
import {createLedgerService} from '../src/organs/ledger-service.mjs';
import {openLedgerRead} from '../src/organs/ledger-read.mjs';
import {Query} from '../src/tools/query.mjs';
import {handleEchoQueryHttp} from '../src/web/echo-query-http.mjs';
import {supersedeLedgerEntry} from '../src/db/ledger-service.mjs';
import {formatReflexTailSection,selectNaturalAside} from '../src/memory/echo-kernel.mjs';
import {runLiveSync,appendRecoveryCode} from '../tools/echo-live-sync.mjs';

function isolated(t) {
 const home=fs.mkdtempSync(path.join(os.tmpdir(),'ags464-local-'));
 const dataDir=path.join(home,'data'),dbPath=path.join(dataDir,'meta.sqlite');
 const ledgerFile=path.join(dataDir,'ledger.jsonl');
 fs.mkdirSync(path.join(dataDir,'sessions'),{recursive:true});
 const config={dataDir,ledger:{enabled:true,file:ledgerFile},memory:{libraryDir:dataDir},soul:{root:''}};
 fs.writeFileSync(path.join(home,'config.json'),JSON.stringify(config));
 const env=new Map();
 for(const [k,v]of Object.entries({AGENT_SOUL_HOME:home,AGENT_SOUL_META_DB:dbPath,TMP:home,TEMP:home,TMPDIR:home,AGENT_SOUL_READONLY:'0'})) {
    env.set(k,process.env[k]);process.env[k]=v;
 }
 t.after(()=>{
   for(const [k,v]of env)if(v===undefined)delete process.env[k];else process.env[k]=v;
   fs.rmSync(home,{recursive:true,force:true,maxRetries:4});
 });
 const meta=openMetaStore({path:dbPath,mode:'readwrite'});
 meta.migrate();meta.close();
 return {home,dataDir,dbPath,ledgerFile,config};
}
const old=JSON.stringify({type:'fact',text:'历史备份不应读取',t:'2020-01-01'})+'\n';
test('authoritative SQL handles empty, sparse row ids, SQL-only results and restricted viewers through MCP',async t=>{
 const {dbPath,ledgerFile,config}=isolated(t);
 fs.writeFileSync(ledgerFile,old);
 let src=openLedgerRead(config);
 try{
   const q=new Query(null,src);
   assert.equal(q.coverage().ledgerBackend,'sqlite');assert.equal(q.now().ledger.total,0);
   assert.equal(q.open('墨:1').ok,false);
 }finally{src.close()}
 const svc=createLedgerService({dbPath,readonly:false});
 const actor='session-550e8400-e29b-41d4-a716-446655440000';
 try{
   const first=await svc.append({type:'fact',text:'只在数据库里能找到的浅蓝样本',sessionId:actor});
   assert.equal(first.ok,true);
 }finally{svc.close()}
 const m=openMetaStore({path:dbPath,mode:'readwrite'});
 try{
   // Simulate a sparse import by appending an explicit row. Never disable
   // the production append-only triggers, even in a fixture.
   m.db.prepare("INSERT INTO mo_ledger(row_id,t,type,text,by,actor_session,by_user) SELECT 42,t,'shelved','检验淡紫色样本',by,actor_session,by_user FROM mo_ledger WHERE row_id=1").run();
   m.db.prepare("INSERT INTO mo_ledger_visibility(row_id,audience,scene) VALUES (42,'self','direct')").run();
 }finally{m.close()}
 fs.writeFileSync(ledgerFile+'.retired.json','{}');
 src=openLedgerRead(config);
 try{
   const q=new Query(null,src);
   assert.equal(q.open('墨:2').ok,false);
   assert.match(q.open('墨:42').text,/淡紫色/);
   assert.equal(q.now().ledger.last.ptr,'墨:42');
   assert.equal(q.now().ledger.open,1);
   assert.equal(q.search(['淡紫色']).hits[0].ptr,'墨:42');
   assert.equal(q.search(['历史备份']).hits.length,0);
   const pub=new Query(null,src,{viewer:{role:'stranger',scene:'public'}});
   assert.ok(!JSON.stringify(pub.now()).includes('浅蓝样本'));
   assert.equal(pub.open('墨:1').ok,false);
 }finally{src.close()}
 const mcp=await import('../src/adapters/mcp-tools.mjs');
 mcp.setStoreMode('ro');
 try{
   const hit=await mcp.callTool('soul_query',{terms:['浅蓝样本']});
   assert.match(hit,/浅蓝样本/);assert.match(hit,/墨:1/);
   const opened=await mcp.callTool('soul_query',{open:'墨:42'});
   assert.match(opened,/淡紫色/);assert.match(opened,/SQLite/);
   const blocked=await mcp.callTool('soul_query',{open:'墨:1'},{viewer:{role:'stranger',scene:'public'}});
   assert.doesNotMatch(blocked,/浅蓝样本/);
   assert.doesNotMatch(await mcp.callTool('soul_query',{terms:['不存在词']}),/历史备份不应读取/);
   const v=JSON.parse(await mcp.callTool('soul_query',{now:true}));
   assert.equal(v.ledger.total,2);assert.equal(v.ledgerBackend,'sqlite');
 }finally{mcp.closeStore();mcp.closeEchoReaders()}
});
test('a retired, missing or malformed database cannot revive stale legacy rows',t=>{
 const {dbPath,ledgerFile,config}=isolated(t);
 fs.writeFileSync(ledgerFile,old);
 const file=dbPath+'.other';
 process.env.AGENT_SOUL_META_DB=file;
 assert.equal(openLedgerRead(config).backend,'jsonl');
 fs.writeFileSync(ledgerFile+'.retired.json','invalid');
 assert.equal(openLedgerRead(config).blocked,true);
 fs.writeFileSync(file,'not sql');
 assert.throws(()=>{let x;try{x=openLedgerRead(config);new Query(null,x).now()}finally{x?.close?.()}});
});
test('the real SQL retirement column controls topic cards, lookups and the next generation',async t=>{
 const {dbPath,config}=isolated(t);
 const m=openMetaStore({path:dbPath,mode:'readwrite'});
 const svc=createLedgerService({store:m});
 try{
   const actor='session-550e8400-e29b-41d4-a716-446655440007';
   for(const status of ['旧值重复重复','现行值']){
     const r=await svc.append({type:'fact',sessionId:actor,text:'核验清单：'+status});
     assert.equal(r.ok,true);
   }
   const getCard=async()=>{
     const res={writeHead(n){this.code=n},end(body){this.data=JSON.parse(body)}};
     await handleEchoQueryHttp({method:'GET',url:'/api/echo/topic-card?topic='+encodeURIComponent('核验清单')},res,
       {auth:{ok:()=>true},config,metaStore:m,viewer:{role:'owner',scene:'direct'}});
     assert.equal(res.code,200);
     return res.data.items[0];
   };
   assert.equal((await getCard()).state,'conflict');
   supersedeLedgerEntry(m.db,{oldMoId:1,newMoId:2});
   const active=await getCard();
   assert.equal(active.state,'active');
   assert.deepEqual(active.values,['现行值']);
   assert.equal(active.byStatus.withdrawn.length,1);
   const q=new Query(null,{service:svc,backend:'sqlite'});
   assert.equal(q.search(['核验清单']).hits[0].ptr,'墨:2');
   assert.ok(q.open('墨:1').superseded);
   assert.equal(q.now().ledger.last.ptr,'墨:2');
   supersedeLedgerEntry(m.db,{oldMoId:2,newMoId:null});
   const retired=await getCard();
   assert.equal(retired.state,'withdrawn');
   assert.deepEqual(retired.values,[]);
   assert.equal(q.now().ledger.last,null);
   assert.equal(q.now().ledger.retired,2);
 }finally{svc.close();m.close()}
});
test('L0 rechecks empty, replaced and revoked promises on the same engine, both same and external connections', async t=>{
 const {dbPath}=isolated(t);
 const {createEchoMemoryKernel}=await import('../src/memory/echo-kernel.mjs');
 const {resolveSupersedeTarget}=await import('../src/db/ledger-service.mjs');
 const writer=openMetaStore({path:dbPath,mode:'readwrite'});
 const reader=openMetaStore({path:dbPath,mode:'readwrite'});
 const kernel=createEchoMemoryKernel({db:reader.db,resolveMetaPath:()=>dbPath});
 const write=(db,row,type,text)=>Number(db.prepare("INSERT INTO mo_ledger(row_id,t,type,text,by,actor_session,ref) VALUES(?, ?, ?, ?, 'fixture','fixture-lead','log:local#seq=1')").run(row,'2026-12-01T00:00:00Z',type,text).lastInsertRowid);
 const query='PHOTON_LIMIT 配额';
 const read=async(q=query)=>{
  const response=await kernel.recall({query:q,stage:'L0',enableVector:false});
  assert.equal(response.ok,true);assert.equal(response.stage,'L0');
  const body=formatReflexTailSection(response)?.text||'';
  const active=response.results.filter(r=>!r.superseded).map(r=>r.ptr);
  return {active,body,response};
 };
 try{
   assert.deepEqual((await read()).active,[]);
   write(writer.db,1,'lead','第一代测试');
   const a=write(writer.db,10,'promise','必须遵守 PHOTON_LIMIT 配额 7310。');
   assert.deepEqual((await read()).active,['墨:'+a]);
   assert.match((await read()).body,/7310/u);
   const b=write(reader.db,20,'promise','必须遵守 PHOTON_LIMIT 配额 8800。');
   supersedeLedgerEntry(reader.db,{oldMoId:a,newMoId:b});
   const updated=await read();
   assert.deepEqual(updated.active,['墨:'+b]);
   assert.match(updated.body,/8800/);assert.doesNotMatch(updated.body,/7310/);
   assert.deepEqual((await read('再核对 '+query)).active,['墨:'+b]);
   // The same warmed engine has taken its ledger snapshot. Revoke in
   // another connection before the asynchronous recall can hand off.
   const inFlight=kernel.recall({query:'再问一次 '+query,stage:'L0',enableVector:false});
   supersedeLedgerEntry(writer.db,{oldMoId:b,newMoId:null});
   const stale=await inFlight;
   assert.equal(stale.abstainReason,'ECHO_LEDGER_CHANGED');
   assert.deepEqual(stale.results,[]);
   assert.equal(formatReflexTailSection(stale),null);
   const withdrawn=await read();
   assert.deepEqual(withdrawn.active,[]);
   assert.doesNotMatch(withdrawn.body,/7310|8800/);
   assert.equal(selectNaturalAside(withdrawn.response),null);
   assert.ok(withdrawn.response.results.every(x=>!x.replacement?.ptr));
   // A new legal row can occupy a gap below MAX(row_id).
   const c=write(writer.db,15,'promise','必须遵守 PHOTON_LIMIT 配额 9017。');
   const sparse=await read();
   assert.deepEqual(sparse.active,['墨:'+c]);assert.match(sparse.body,/9017/);
   assert.doesNotMatch(sparse.body,/7310|8800/);
 }finally{kernel.close();reader.close();writer.close()}
 const edge=(n)=>({newMoId:n});
 assert.equal(resolveSupersedeTarget(new Map([[1,edge(2)],[2,edge(1)]]),1),null);
 const chain=new Map([[1,edge(2)],[2,edge(3)]]);
 assert.equal(resolveSupersedeTarget(chain,1,1),null);
 assert.equal(resolveSupersedeTarget(chain,1,2),3);
 chain.set(3,edge(null));assert.equal(resolveSupersedeTarget(chain,1),null);
});

test('no old body, denied excerpt or stale guard can enter a prompt as present evidence',()=>{
 const old={ptr:'墨:1',snippet:'OLD_ONLY_49716',superseded:true,score:100};
 const current={ptr:'墨:2',snippet:'NEW_ONLY_72680',score:3,current:true};
 const blocked={ptr:'墨:3',snippet:'INACCESSIBLE_VALUE',allowed:false,score:900};
 const result={stage:'L0',verdict:'high',confidence:1,results:[blocked,old,current],
   deonticGuard:{triggered:true,evidencePtr:'墨:1',instruction:old.snippet},supersededWarnings:[old.snippet]};
 const delivered=[];
 const s=formatReflexTailSection(result,{evidenceOut:delivered});
 assert.match(s.text,/CURRENT_STATE/);assert.match(s.text,/SUPERSEDED_STATE/);
 assert.match(s.text,/NEW_ONLY_72680/);
 assert.doesNotMatch(s.text,/OLD_ONLY|INACCESSIBLE/);
 assert.equal(delivered.length,2);assert.equal(delivered[1].body,false);
 assert.equal(selectNaturalAside({...result,results:[blocked,old]}),null);
 assert.equal(result.results[0],blocked);
});
test('a large frame read streams sparse UTF-8 rows, refuses ambiguity, and rechecks externally changed counts',async t=>{
 const {dataDir}=isolated(t);
 const {SessionStore}=await import('../src/session/store.mjs');
 const session='s_probe_test',s=new SessionStore(dataDir);
 const folder=path.join(dataDir,'sessions',session);
 fs.mkdirSync(folder);
 const file=path.join(folder,'frames.jsonl');
 const start={seq:0,t:100,type:'session',id:session,cwd:dataDir};
 const body={seq:17,type:'user',text:'潮汐🌙。'.repeat(45000)+'\n保留尾部和空白  ',meta:{num:0.845}};
 const render=o=>JSON.stringify(o);
 fs.writeFileSync(file,[render(start),'{broken',render(body),render({seq:55,type:'assistant',text:'稀疏行'})].join('\r\n'));
 s.load=()=>{throw Error('full load forbidden')};
 assert.deepEqual((await s.selectFrames(session,[17])).frames,[body]);
 assert.equal((await s.selectFrames(session)).count,3);
 const short=await s.selectFrames(session,[17],{preview:true});
 assert.equal(short.frames[0].text,body.text.slice(0,160));
 assert.equal((await s.selectFrames(session,[1,16,18])).frames.length,0);
 fs.appendFileSync(file,'\n'+render({seq:81,type:'user',text:'更新'})+'\n');
 assert.equal((await s.selectFrames(session)).count,4);
 fs.appendFileSync(file,render(body)+'\n');
 await assert.rejects(s.selectFrames(session,[17]),{code:'AMBIGUOUS_FRAME'});
 await assert.rejects(s.selectFrames('../x',[17]),{code:'INVALID_SESSION_SELECTION'});
 assert.equal(await s.selectFrames('otherSession',[17]),null);
 s.closeAll();
});

test('MCP session tools keep all JSON fields and source strings without full loads',async t=>{
 const {dataDir}=isolated(t);
 const session='s_local_stream';
 const folder=path.join(dataDir,'sessions',session);
 fs.mkdirSync(folder);
 const file=path.join(folder,'frames.jsonl');
 const detail={seq:7,type:'user',text:'  逐字\\n原文\n🌌',meta:{a:Array.from({length:1100},(_,i)=>({x:i,p:'字\\n行'}))}};
 fs.writeFileSync(file,[{type:'session',seq:0,t:100,id:session,cwd:'test'},detail].map(x=>JSON.stringify(x)).join('\n')+'\n');
 const api=await import('../src/adapters/mcp-tools.mjs?test464Frame');
 api.setStoreMode('ro');
 const compact=await api.callTool('soul_frame',{session,seq:7});
 const pretty=await api.callTool('soul_frame',{session,seq:7,pretty:true});
 assert.deepEqual(JSON.parse(compact),detail);
 assert.deepEqual(JSON.parse(pretty),detail);
 assert.ok(compact.length<pretty.length);
 assert.match(await api.callTool('soul_sessions',{limit:5}),/s_local_stream\s+2 帧/);
 await assert.rejects(api.callTool('soul_frame',{session,seq:50}),/共 2 帧/);
 assert.equal(fs.readFileSync(file,'utf8').trim().split('\n').length,2);
});

test('status polling never reads the whole session for the optional comparison',async()=>{
 const {readMirrorWater}=await import('../src/web/status-data.mjs');
 const {readWater}=await import('../src/yantai/panel.mjs');
 const frames=[{seq:5,type:'user',text:'一段对话'}];
 let calls=0;
 const store={list:()=>[{id:'old',bytes:9*1024*1024,mtime:1}],recent:()=>frames,load:()=>{calls++;return {frames}}};
 const ctx={config:{context:{windowTokens:1000}},store};
 const mirror=await readMirrorWater(ctx);
 assert.equal(calls,0);assert.equal(mirror.ok,true);
 const full=readWater(ctx);
 assert.equal(full.used,mirror.used);assert.equal(full.usedAll,mirror.used);assert.equal(calls,1);
});

test('explicit ECHO audit yields the UI, isolates cursor policy and refreshes after changes',async t=>{
 const {dataDir,dbPath}=isolated(t);
 const {syncNativeSessionToEcho}=await import('../src/memory/v4-self-echo-sync.mjs');
 const write=text=>syncNativeSessionToEcho({dbPath,sessionsRoot:path.join(dataDir,'sessions'),sessionId:'window',
   store:{readFrames:()=>text.map((s,i)=>({seq:i+1,type:'user',text:s}))}});
 assert.equal((await write(['最初的记录'])).inserted,1);
 const client=await import('../src/adapters/mcp-tools.mjs?isolatedFullStats');
 client.setStoreMode('ro');
 const call=async(options,ctx)=>JSON.parse(await client.callTool('soul_echo_stats',options,ctx));
 try {
   const q=await call({deep:false});
   assert.equal(q.mode,'fast');assert.equal(q.deepChecked,false);
   const abort=new AbortController();
   let yielded=false;
   const first=call({deep:true});
   const second=call({deep:true},{signal:abort.signal});
   setImmediate(()=>{yielded=true;abort.abort(new Error('do not echo this fixture'))});
   const [deep,cancelled]=await Promise.all([first,second]);
   assert.equal(yielded,true);
   assert.equal(cancelled.code,'ECHO_QUERY_ABORTED');
   assert.doesNotMatch(JSON.stringify(cancelled),/do not echo/);
   assert.equal(deep.mode,'deep');assert.equal(deep.ok,true);
   assert.equal(deep.words,1);assert.equal(deep.sources[0].cursorJson,undefined);
   assert.equal((await write(['最初的记录','另一个时间点'])).inserted,1);
   const newer=await call({deep:true,includeCursorJson:true});
   assert.equal(newer.words,2);assert.equal(JSON.parse(newer.sources[0].cursorJson).seq,2);
   assert.deepEqual(newer.orphanFts,{words:0,summaries:0});
 } finally {client.closeEchoReaders()}
});

test('append errors are narrowly classified',()=>{
 for(const code of ['APPEND_COUNT_MISMATCH','APPEND_WITHOUT_BASE','APPEND_GAP'])assert.equal(appendRecoveryCode({code}),code);
 assert.equal(appendRecoveryCode(Error('append mode needs an already-committed generation')),'APPEND_WITHOUT_BASE');
 for(const code of ['SCHEMA_TOO_NEW','SQLITE_FULL','SQLITE_BUSY','EACCES'])assert.equal(appendRecoveryCode({code}),null);
});
test('live-sync has no owned temp residue on build, manifest, or import failure and keeps caller material',t=>{
 const {dbPath,home}=isolated(t);
 const root=path.join(home,'origin'),sid=path.join(root,'tavern'),file=path.join(sid,'session.jsonl.zstd');
 fs.mkdirSync(sid,{recursive:true});
 const supplied=path.join(home,'user-output');
 fs.mkdirSync(supplied);const guard=path.join(supplied,'untouched');fs.writeFileSync(guard,'keep');
 const tmp=()=>fs.readdirSync(home).filter(x=>/^echo-live-(?:out|manifest)-/.test(x));
 const alive=path.join(home,'echo-live-out-not-this-run');fs.mkdirSync(alive);
 const before=tmp();
 const run=o=>runLiveSync({db:dbPath,sourceRoot:root,...o});
 fs.writeFileSync(file,'broken input');
 const saved=fs.writeFileSync;
 let injected=false;
 try{
   fs.writeFileSync=(p,...a)=>{
     if(typeof p==='string'&&p.startsWith(home)&&p.endsWith('files.jsonl')){
       injected=true;throw Object.assign(Error('simulated no space'),{code:'ENOSPC'});
     }
     return saved(p,...a);
   };
   assert.throws(()=>run({}));
 }finally{fs.writeFileSync=saved}
 assert.equal(injected,true);assert.deepEqual(tmp(),before);
 for(let i=0;i<3;i++){
   assert.throws(()=>run(i===1?{outDir:supplied}:{}));
   assert.deepEqual(tmp(),before);assert.equal(fs.readFileSync(guard,'utf8'),'keep');
 }
 fs.writeFileSync(file,zstdCompressSync(Buffer.from(JSON.stringify({seq:1,time:Date.parse('2026-12-01T01:00:00Z'),type:'user/message',data:{content:[{type:'text',text:'孤立样本'}]}})+'\n')));
 const w=openMetaStore({path:dbPath,mode:'readwrite'});
 try{
    w.db.exec("CREATE TRIGGER simulated_failure BEFORE INSERT ON echo_words BEGIN SELECT RAISE(ABORT,'import_simulation'); END");
    assert.throws(()=>run({fullRebuild:true}));
    assert.deepEqual(tmp(),before);
    w.db.exec('DROP TRIGGER simulated_failure');
 }finally{w.close()}
 assert.equal(run({fullRebuild:true}).ok,true);assert.deepEqual(tmp(),before);
});
