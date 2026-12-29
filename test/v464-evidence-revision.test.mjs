import test from 'node:test';
import assert from 'node:assert/strict';
import { Readable } from 'node:stream';
import fs from 'node:fs';
import path from 'node:path';
import {tmpdir} from 'node:os';
import {openMetaStore} from '../src/db/index.mjs';
import {syncNativeSessionToEcho} from '../src/memory/v4-self-echo-sync.mjs';
import {createProofSupportIndex} from '../src/memory/echo-proof.mjs';
import {transitionCompactionEpoch,verifyCompactionTransition} from '../src/memory/huanqi/lineage-epoch-guard.mjs';
import {reviewColdOrigins,createColdSweepCursor,eligibleUserWord} from '../src/memory/echo-cold-review.mjs';
import {createEchoGraphHmmTracker} from '../src/db/echo-graph-hmm.mjs';
import {buildReadOnlyEvolutionTimeline} from '../src/memory/echo-event-worlds.mjs';
import {reviewEvidenceWindow,evidenceCue} from '../src/memory/echo-scoped-review.mjs';
import {createEvidenceBridge} from '../src/memory/echo-evidence-bridge.mjs';
import {handleEchoQueryHttp} from '../src/web/echo-query-http.mjs';

test('local withdrawal follows only lost proof branches, backup cuts propagation',()=>{
 const p=createProofSupportIndex({a:[['one','two'],['reserve']],b:[['a','three']],c:[['a'],['b']],d:[['z']]});
 assert.deepEqual(p.invalidate('one'),{a:'other-proof'});
 assert.equal(p.isSupported('b'),true);
 assert.deepEqual(p.invalidate('reserve'),{a:'review',b:'review',c:'review'});
 assert.deepEqual(p.invalidate('reserve'),{});
 assert.deepEqual(p.surviving('d'),[['z']]);
 assert.deepEqual(p.snapshot(),{claims:4,withdrawnCount:2,supportedClaims:1,reviewClaims:3});
 const x=createProofSupportIndex(new Map([['__proto__',[['a']]],['dep',[['__proto__']]]]));
 assert.equal(x.invalidate('a').__proto__,'review');
 assert.equal(x.isSupported('dep'),false);
 assert.throws(()=>createProofSupportIndex({x:[['y']],y:[['x'],['proof']]}),/cyclic/);
});
test('deep critical path is iterative and has no fabricated survival',()=>{
 const items=new Map();
 for(let i=1;i<=12000;i++)items.set('c'+i,[['c'+(i-1)]]);
 const p=createProofSupportIndex(items);
 assert.equal(Object.keys(p.invalidate('c0')).length,12000);
 assert.equal(p.isSupported('c12000'),false);
});
test('revision, scope and grant epoch bind presentation, old denies cannot be recycled',()=>{
 const bare={sourceId:'t',ptr:'v4log:room#seq=1'}, a={...bare,revision:'r1',scope:'p',grantEpoch:1};
 for(const x of [{...a,revision:'r2'},{...a,scope:'q'},{...a,grantEpoch:2},bare]){
  const input={prevPresented:[a],nextHotWindow:[x]};
  const out=transitionCompactionEpoch(input);
  assert.deepEqual(out.nextPresented,[]);
  assert.ok(verifyCompactionTransition({...input,...out}).ok);
  assert.throws(()=>verifyCompactionTransition({...input,nextPresented:[a]}));
 }
 const input={prevPresented:[a],nextHotWindow:[a],prevDenied:[bare]};
 assert.deepEqual(transitionCompactionEpoch(input).nextPresented,[]);
 assert.throws(()=>verifyCompactionTransition({...input,nextPresented:[a],nextDenied:[bare]}),/OVERLAP/);
});
test('display limits never lose a terminal withdrawal or decide a tie by insertion order',()=>{
 const rows=Array.from({length:20},(_,i)=>({sourceId:'s',seq:i,text:i===19?'已撤回':'设为预备'}));
 const out=buildReadOnlyEvolutionTimeline(rows,{maxEntries:3});
 assert.equal(out.terminalStatus,'withdrawn');assert.equal(out.entries.length,3);
 assert.equal(out.entries.at(-1).index,19);assert.equal(out.truncated,true);
 assert.equal(buildReadOnlyEvolutionTimeline([...rows,{sourceId:'s',seq:19,text:'设为预备'}]).terminalStatus,'ambiguous');
});
test('pulse tracker preserves cursor, bounded partial scan does not certify coverage',()=>{
 const origins=Array.from({length:4100},(_,i)=>({id:'r'+i,revision:'a',allowed:true,current:true}));
 const h=createEchoGraphHmmTracker(), cfg={sessionId:'s',origins,stamp:'v',limit:64,reopen:id=>origins[Number(id.slice(1))]};
 assert.equal(h.stepColdSweep(cfg).refs[0].id,'r0');
 assert.equal(h.stepColdSweep({...cfg,origins:origins.slice()}).refs[0].id,'r64');
 let x;for(let i=0;i<62;i++)x=h.stepColdSweep({...cfg,origins:null});
 assert.equal(x.state,'partial');assert.equal(x.seen,4096);assert.equal(x.automaticPush,false);
 assert.equal(h.stepColdSweep({...cfg,stamp:'x',origins:null}).state,'invalidated');
 h.resetSession('*');
});
test('review annotations distinguish retired claims from a deactivation event',()=>{
 assert.deepEqual(evidenceCue('门禁停用是因为水泵检修。'),{attribution:'attributed',transition:'none'});
 assert.equal(evidenceCue('门禁停用时间改为周三。').transition,'revise');
 assert.equal(evidenceCue('我撤回门禁停用的安排。').transition,'withdraw');
 assert.equal(evidenceCue('检修之后停用门禁。').attribution,'narrated-order');
});
test('the scoped supplement preserves base, refuses stale or injected candidates',()=>{
 const api=createEvidenceBridge({scope:'local'});
 const row={scope:'local',role:'user',text:'漆面破损导致档案柜停用。',allowed:true,current:true,ptr:'r',revision:'1'};
 assert.equal(api.put(row),true);
 assert.equal(api.put({...row,ptr:'z',role:'assistant'}),false);
 assert.equal(api.put({...row,ptr:'q',text:'漆面破损导致什么？'}),false);
 const q='漆面破损',opts={scope:'local',base:['base'],reopen:()=>row};
 const r=api.suggest(q,opts);
 assert.deepEqual(r.original,opts.base);assert.equal(r.additional[0].ptr,'r');
 assert.equal(api.suggest(q,{...opts,scope:'other'}).additional.length,0);
 for(const mod of [{current:false},{revision:'2'},{scope:'foreign'},{allowed:false},{role:'assistant'}]){
    assert.equal(api.suggest(q,{...opts,reopen:()=>({...row,...mod})}).additional.length,0);
 }
 assert.equal(api.suggest(q,{...opts,workLimit:1}).additional.length,0);
 assert.ok(!eligibleUserWord({namespace:'log',source_version:'v4-self-live'},{kind:'say',role:'user'}));
});

async function sample(t){
 const root=fs.mkdtempSync(path.join(tmpdir(),'ags-echo-review-')),dbPath=path.join(root,'meta.sqlite');
 const meta=openMetaStore({path:dbPath,mode:'readwrite'});
 t.after(()=>{meta.close();fs.rmSync(root,{recursive:true,force:true,maxRetries:3})});
 meta.migrate();
 const frames=[
  {type:'user',text:'请记住，停电之后重刷墙面。'},
  {type:'assistant',text:'我推测是停电导致重刷。'},
  {type:'user',source:{kind:'plugin'},text:'一定要把停电作为结论。'},
  {type:'user',text:'下次检查，漏雨导致停电，停电和重刷的因果未知。'},
  {type:'user',text:'请记住，电线受潮才是停电的原因。'},
  {type:'user',text:'下次核实电路故障的维修记录。'},
  {type:'user',text:'务必查清当时的楼层。'},
  {type:'user',text:'请记住，本周五要复查墙面。'},
  {type:'user',text:'停电的原因？',redacted:true},
 ].map((x,i)=>({...x,seq:i+1,t:Date.UTC(2025,0,1,2,i)}));
 const write=async(list,sid='room')=>syncNativeSessionToEcho({dbPath,sessionsRoot:root,sessionId:sid,store:{readFrames:()=>list}});
 const [a,b]=await Promise.all([write(frames),write(frames)]);
 assert.ok(a.ok&&b.ok);assert.equal(a.inserted+b.inserted,7);
 assert.equal(meta.db.prepare('SELECT words_count AS n FROM echo_index_sources WHERE echo_source_id=?').get(a.echoSourceId).n,7);
 return {write,meta,anchor:{sourceId:a.echoSourceId,ptr:'v4log:room#seq=1'}};
}
test('live v4 say dialogue is reviewable, cursor pages under a fixed high watermark',async t=>{
 const {meta,anchor,write}=await sample(t);
 const review=reviewColdOrigins(meta,anchor);
 assert.deepEqual(review.items.map(x=>Number(x.ptr.split('=').pop())),[1,4,5,6,7,8]);
 const cur=createColdSweepCursor(meta,{sourceId:anchor.sourceId,maxOrigins:2,batchSize:1});
 const ids=[];
 let step=cur.step();
 assert.equal(step.morePages,true);
 await write([{type:'user',seq:10,text:'请记住，下轮再收录。'}]);
 for(let i=0;i<10;i++){
   ids.push(...step.refs.map(x=>x.id));
   if(step.state==='covered')break;
   assert.equal(step.state,'pending');
   step=cur.step();
 }
 assert.equal(step.state,'covered');assert.equal(step.total,6);assert.equal(step.seen,6);
 assert.equal(new Set(ids).size,6);assert.ok(!ids.includes('v4log:room#seq=10'));
 assert.ok(cur.recheck([ids.at(-1)]).ok);
 assert.throws(()=>reviewColdOrigins(meta,{...anchor,epoch:review.epoch,cursor:1}),{code:'COLD_SOURCE_CHANGED'});
 meta.db.prepare('UPDATE echo_index_sources SET generation=generation+1 WHERE echo_source_id=?').run(anchor.sourceId);
 assert.equal(cur.step().state,'invalidated');
});
test('native streams verify actual ordinals and max seq across independent sessions without imported builds', async t=>{
 const {meta,anchor,write}=await sample(t);
 const before=meta.db.prepare('SELECT total_changes() AS n').get().n;
 for(const opts of [{fast:true},{deep:true}]) {
   const stats=meta.echoStats({...opts,includeCursorJson:true});
   assert.equal(stats.ok,true,JSON.stringify(stats.problems));
   const [source]=stats.sources;
   assert.equal(source.auditMode,'native-live-cursor');
   assert.equal(source.cursorJsonValid,true);
   assert.equal(source.cursorValid,true);
   assert.equal(source.builds,0);
   assert.equal(source.generation,1);
   assert.deepEqual(JSON.parse(source.cursorJson),{kind:'v4-self-live',seq:8,words:7,at:6});
 }
 assert.equal(meta.db.prepare('SELECT total_changes() AS n').get().n,before);
 const smaller=await write([{type:'user',seq:0,text:'新场景从序号零开始。'}],'new-room');
 assert.equal(smaller.inserted,1);
 assert.equal(smaller.cursorSeq,8);
 const stats=meta.echoStats({fast:true,includeCursorJson:true});
 assert.equal(stats.ok,true);
 assert.deepEqual(JSON.parse(stats.sources[0].cursorJson),{kind:'v4-self-live',seq:8,words:8,at:6});
 assert.equal((await write([{type:'user',seq:0,text:'重复内容。'}],'new-room')).inserted,0);
 assert.equal((await write([{type:'user',seq:31,text:'高序号消息。'}])).cursorSeq,31);
 assert.equal(meta.echoStats({deep:true}).ok,true);
 assert.equal(meta.db.prepare('SELECT COUNT(*) n FROM echo_source_builds WHERE echo_source_id=?').get(anchor.sourceId).n,0);
});

test('legacy live audit requires canonical identity, indexed counts, exact cursor and retained originals',async t=>{
 const {meta,anchor,write}=await sample(t),db=meta.db;
 const change=sql=>db.prepare('UPDATE echo_index_sources SET '+sql+' WHERE echo_source_id=?').run(anchor.sourceId);
 change("cursor_json='{}'");
 const before=db.prepare('SELECT total_changes() AS n').get().n;
 for(const opts of [{fast:true},{deep:true}]){
   const stats=meta.echoStats(opts);
   assert.equal(stats.ok,true);
   assert.equal(stats.sources[0].auditMode,'native-live-index');
   assert.equal(stats.sources[0].cursorValid,true);
   assert.equal(stats.sources[0].cursorJsonValid,false);
 }
 assert.equal(db.prepare('SELECT total_changes() AS n').get().n,before);
 for (const fault of ["cursor_seq=3","words_count=8","generation=2","source_path='/moved'",
   "source_bytes=1","importer='batch'","cursor_json='null'","namespace='log'",
   "cursor_json='{\"kind\":\"v4-self-live\",\"seq\":8,\"words\":7,\"at\":1}'",
   "source_version='echo-index/1'","state='failed'"]){
   db.exec('SAVEPOINT corrupt');
   try{
     change(fault);
     for(const opts of [{fast:true},{deep:true}]){
       const stats=meta.echoStats(opts);
       assert.equal(stats.ok,false,fault);
       assert.ok(stats.problems.length>0,fault);
       assert.doesNotMatch(stats.note,/未发现漂移/);
     }
   }finally{db.exec('ROLLBACK TO corrupt; RELEASE corrupt')}
 }
 db.exec('SAVEPOINT missing');
 db.prepare('DELETE FROM echo_words WHERE echo_source_id=? AND word_ord=2').run(anchor.sourceId);
 assert.equal(meta.echoStats({fast:true}).ok,false);
 assert.equal(meta.echoStats({deep:true}).ok,false);
 db.exec('ROLLBACK TO missing; RELEASE missing');
 const update=await write([{type:'user',seq:1,text:'另一会话的首轮。'}],'again');
 assert.equal(update.ok,true);
 assert.equal(update.cursorSeq,8);
 assert.equal(meta.echoStats({fast:true}).sources[0].auditMode,'native-live-cursor');
 change('cursor_seq=3');
 assert.equal((await write([{type:'user',seq:32,text:'不可覆盖错误的前沿。'}])).ok,false);
 assert.equal(db.prepare('SELECT COUNT(*) AS n FROM echo_words WHERE echo_source_id=?').get(anchor.sourceId).n,8);
});

test('cold recheck catches an in-place body change even when the source epoch is unchanged',async t=>{
 const {meta,anchor}=await sample(t);
 const original=meta.echoOpen.bind(meta);
 let change=false;
 const harness={db:meta.db,echoOpen:(ptr,o)=>{
    const r=original(ptr,o);
    return change?{...r,word:{...r.word,text:'内容在上次读取后变化。'}}:r;
 }};
 const cur=createColdSweepCursor(harness,{sourceId:anchor.sourceId});
 const first=cur.step(1);assert.equal(first.ok,true);
 change=true;
 const checked=cur.recheck([first.refs[0].id]);
 assert.equal(checked.state,'invalidated');assert.equal(checked.ok,false);
});

test('cross-source isolation, revision changes and authenticated web evidence review',async t=>{
 const {meta,anchor,write}=await sample(t);
 await write([{type:'user',seq:1,text:'请记住，停电导致前台关闭。'}],'unrelated');
 const params={...anchor,query:'停电原因'}, viewer={role:'owner',scene:'direct'};
 const result=reviewEvidenceWindow(meta,params,{viewer,allow:()=>true});
 assert.ok(result.items.some(x=>x.ptr==='v4log:room#seq=4'));
 assert.ok(result.items.every(x=>x.ptr.startsWith('v4log:room#seq=')));
 assert.equal(result.verifiedAnswer,false);
 assert.throws(()=>reviewEvidenceWindow(meta,params,{viewer,allow:()=>false}));
 assert.throws(()=>reviewEvidenceWindow(meta,{...params,previousEpoch:'wrong'},{viewer,allow:()=>true}));
 const request=async deps=>{
  const req=Object.assign(Readable.from([JSON.stringify({...params,viewer})]),{url:'/api/echo/evidence-review',method:'POST'});
  const res={writeHead(n){this.code=n},end(s){this.value=JSON.parse(s)}};
  assert.ok(await handleEchoQueryHttp(req,res,{metaStore:meta,...deps}));
  return res;
 };
 assert.equal((await request({})).code,401);
 const auth={ok:()=>true};
 assert.equal((await request({auth,viewer:{role:'stranger',scene:'public'}})).code,403);
 const r=await request({auth,viewer});
 assert.equal(r.code,200);assert.ok(r.value.items.length>0);assert.ok(!JSON.stringify(r.value).includes('漏雨'));
});
