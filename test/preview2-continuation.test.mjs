import test from 'node:test';
import assert from 'node:assert/strict';
import {isContinuationQuery,planContinuation} from '../src/memory/echo-continuation.mjs';
import {ContextIndex,proposeContext,scheduleContext} from '../src/memory/echo-context-scheduler.mjs';
const record=(n,text,extra={})=>({wordOrd:n,role:'user',kind:'echo_word',text,session:'chatA',echoSourceId:'source',ptr:'log:chatA#seq='+n,score:1/(n+1),...extra});
function examples(){
 return [
  record(0,'桥面维修的公开手续，工单 VT-815，审批负责人郑小姐。'),
  record(1,'桥面维修的公开手续请保留一份。'),
  record(2,'请核对桥面维修的公开手续。'),
  record(3,'桥面维修的公开手续已经提交。'),
  record(4,'展馆维修的负责人不变。'),
  record(5,'工单 VT-815 的验收日已改为下周一。',{session:'chatB',ptr:'log:chatB#seq=5'}),
 ];
}
const query='接着核对桥面维修的审批负责人和验收日。';
const opts={limit:3,verify:()=>'/project'};
test('Promotion is a stable permutation of eligible originals and coverage includes the dated amendment',()=>{
 const rows=examples();
 const copy=structuredClone(rows);
 const {items,summary}=planContinuation(query,rows,opts);
 assert.equal(items[0],rows[0]);
 assert.ok(items.slice(0,3).includes(rows[5]));
 assert(summary.active&&summary.changed);
 assert.deepEqual(rows,copy);
 assert.deepEqual(new Set(items),new Set(rows));
 assert.equal(items.length,rows.length);
});
test('No change to non-continuations, refusal to resume, small result sets or one session',()=>{
 for(const q of ['找出桥面维修的图纸','不要继续这个话题','do not resume this task','hello']){
  assert(!isContinuationQuery(q));const sample=examples();assert.equal(planContinuation(q,sample,opts).items,sample);
 }
 const set=examples();assert.equal(planContinuation(query,set,{...opts,limit:1}).items,set);
 assert.equal(planContinuation(query,set.map(s=>({...s,session:'room'})),opts).summary.changed,false);
});
test('No cross-source, cross-workspace, revoked, protected, private or synthetic evidence promotion',()=>{
 for (const disallow of [{echoSourceId:'x'},{role:'assistant'},{truncated:true},{private:true},{revoked:true},{superseded:true},{kind:'mo_ledger'},{readable:false},{accessDenied:true},{deleted:true},{text:'<!-- memory-system:echo-aside --> 维修 VT-815'}]){
  const list=examples();Object.assign(list[5],disallow);
  assert(!planContinuation(query,list,opts).items.slice(0,3).includes(list[5]),JSON.stringify(disallow));
 }
 const items=examples();const v=planContinuation(query,items,{...opts,verify:t=>t.session});
 assert.equal(v.items,items);
 assert.equal(planContinuation(query,items,{...opts,protectedPtr:items[2].ptr}).items[2],items[2]);
});
test('Bound work, no authority from an identifier-only near miss',()=>{
 const a=examples();a[5].text='任务 VT-8150 调整到明年。';
 assert(!planContinuation(query,a,opts).items.slice(0,3).includes(a[5]));
 let count=0;const all=Array.from({length:3000},(_,n)=>record(n,'项目交接确认'));
 planContinuation(query,all,{limit:50,verify:()=>{count++;return 'u'}});
 assert(count<=64);
});
function proposal(window){
 const src={id:'src',sessionId:'s',identity:'local',title:'园艺展筹备',terms:[]};
 const index=new ContextIndex();index.update(src);
 const lookup=id=>id===src.id?src:null;
 const args={index,topicId:'other',lookup,readWindow:()=>window,readFrames:()=>{throw Error('stale fallback')}};
 const ans=proposeContext('继续园艺展筹备，核对手推车和防风绳',args);
 return {ans,args,src};
}
test('OneChat can offer an older original without auto-attaching or resurrecting an expired item',()=>{
 const frames=Array.from({length:152},(_,i)=>({seq:i+1,type:'user',text:i?'今天记录茶点 '+i:'园艺展筹备请先留两辆手推车和防风绳。'}));
 const {ans,src,args}=proposal({frames});
 assert.equal(ans.scanned,152);assert.equal(ans.requiresSelection,true);assert.equal(ans.grantsPermission,false);assert.equal(ans.consumed,0);
 const item=ans.items.find(v=>v.seq===1);assert(item);
 assert.equal(scheduleContext([item],{...args,readFrames:()=>frames}).ok,true);
 frames[0].revoked=true;
 assert.equal(proposal({frames}).ans.items.some(v=>v.seq===1),false);
 assert.equal(scheduleContext([item],{...args,readFrames:()=>frames}).ok,false);
 assert.equal(proposal(null).ans.items.length,0);
 assert.equal(proposal({frames:new Array(1025)}).ans.partial,true);
 assert.equal(src.sessionId,'s');
});

test('A second project with an equally good identifier cannot win by date or by room count',()=>{
 const q='继续检查装修施工的开工日与预算。';
 const rows=[
  record(0,'装修施工，合同 WD-109。'),
  record(1,'装修施工，合同 ZX-415。'),
  record(2,'这是临时对照记录。'),
  record(3,'WD-109 的预算改为 8 万。',{session:'second'}),
  record(4,'ZX-415 的预算改为 11 万。',{session:'third'}),
 ];
 const got=planContinuation(q,rows,opts);
 assert.equal(got.items,rows);
 const yes=planContinuation('继续检查 WD-109 装修施工的开工日与预算。',rows,opts);
 assert(yes.items.slice(0,3).includes(rows[3]));
 assert(!yes.items.slice(0,3).includes(rows[4]));
});
test('A unique requested detail cannot be sacrificed to diversity, even if a related correction exists',()=>{
 const rows=[
  record(0,'延期条款，工单 P-315。'),
  record(1,'必须留下采购凭单。'),
  record(2,'报销单第一期有审批签名。'),
  record(3,'工单 P-315 退款金额改为 234。',{session:'extra'}),
 ];
 const got=planContinuation('接着找 P-315 的退款金额、采购凭单和报销单。',rows,opts);
 assert.equal(got.items,rows);
});


import {DatabaseSync} from 'node:sqlite';
import {createReflexArcEngine} from '../src/db/echo-reflex.mjs';
import {continuationViewer,localRecallRequest} from '../src/memory/echo-local-turn.mjs';
import {createHash} from 'node:crypto';
import {migrate} from '../src/db/migrate.mjs';
import {buildSearchText} from '../src/db/index.mjs';
import {echoHybridSearch} from '../src/db/echo-hybrid-search.mjs';
import {ensureHygieneTable} from '../src/memory/echo-hygiene.mjs';
const digest=v=>createHash('sha256').update(v).digest('hex');
const handoff='接着整理雾岸造船厂的检测计划，谁负责验收，配件运去哪，费用多少？';
const target='log:warehouse#seq=1';
function conversation({ticket='HUL-778',workspace='dock',role='user',quarantine=false,
   amendment,duplicate=false,assistant=false,second=false,origin='captain',remote=false,sideProject=false}={}){
 const db=new DatabaseSync(':memory:');
 migrate(db);
 const stamp=i=>new Date(Date.UTC(2035,6,1+i,9)).toISOString();
 const source=id=>db.prepare('INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)')
   .run(id,'/synthetic/'+id,'echo-index/1','log',1,'committed',80,'{}',80,0,80,digest(id),4096,stamp(3),stamp(3),'isolated');
 source('home');
 if(remote||duplicate)source('other');
 const word=db.prepare('INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)');
 const fts=db.prepare('INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)');
 const add=(i,session,seq,text,ws='dock',speaker='user',src='home')=>{
   word.run(src,i,i+1,stamp(session==='warehouse'?2:0),session,ws,seq,seq,'log',speaker,'say',text.length,0,text,digest(text),'dialogue');
   fts.run(buildSearchText(text).searchText,text,src,i,session,seq);
 };
 const subject='雾岸造船厂的检测计划委托江师傅负责验收。';
 if(sideProject)add(4,'dry-dock',1,subject+'材料到齐后再签字。');
 add(0,origin,1,(sideProject?'别家的检测计划是临时验收。':subject)+'受理编号 '+ticket+'。','dock',assistant?'assistant':'user');
 if(second)add(2,'office',1,subject+'受理编号 JNW-576。');
 add(1,'warehouse',1,amendment||ticket+' 的配件发到四号泵房，装箱前请找韩师傅。',workspace,role,remote?'other':'home');
 add(3,'ledger',1,'已确认 '+ticket+' 的支出改为六百元。');
 if(duplicate)add(4,'warehouse',1,'另一个用户的音乐会通知。','other','user','other');
 for(let i=1;i<=36;i++){
  add(10+i,'notes',i,'资料'+i+' 雾岸造船厂的检测计划仅涉及备份，配件运输没有更新。');
 }
 if(quarantine){
  ensureHygieneTable(db);
  db.prepare("INSERT INTO echo_hygiene_quarantine(ptr,kind,reason,quarantined_at) VALUES(?,'injection','isolated',?)").run(target,stamp(3));
 }
 return db;
}
const owner={viewer:{role:'owner',scene:'direct'},echoSourceId:'home',limit:6,enableVector:false,offload:false,includeCold:false,preferMetaOnly:true};
async function inspectCase(opts={},extra={},prompt=handoff){
 const db=conversation(opts);
 try{
  const ask=x=>echoHybridSearch(db,prompt,{...owner,...extra,...x});
  const before=await ask({continuation:false}),after=await ask({});
  assert.equal(before.crag.verdict,after.crag.verdict);
  assert.equal(before.abstained,after.abstained);
  assert.equal(after.results[0]?.ptr,before.results[0]?.ptr);
  assert.equal(after.results.length,new Set(after.results.map(x=>x.ptr)).size);
  assert(after.results.length<=owner.limit);
  return {before,after};
 }finally{db.close()}
}
test('An implicit identifier can fetch original words left out of the shortlist, without rewriting gate or leader',async()=>{
 const {before,after}=await inspectCase();
 assert(!before.results.some(x=>x.ptr===target));
 const extra=after.results.filter(x=>x.retrievalRole==='continuation_original');
 assert.equal(extra.length,2,JSON.stringify(after.results.map(x=>[x.ptr,x.retrievalRole])));
 assert(extra.some(x=>x.ptr===target));
 assert(extra.every(x=>x.continuationAnchor==='log:captain#seq=1'&&x.channels.includes('fts')));
 assert.equal(after.continuation.linkedOriginals,2);
});
test('Scoped secondary retrieval cannot turn a blocked or inexact location into a witness',async()=>{
 for(const opts of [
   {workspace:'other'},{role:'assistant'},{quarantine:true},{duplicate:true},{assistant:true},{remote:true},
   {amendment:'HUL-7781 的配件发到一号库。'},{amendment:'HUL-778 的配件发到后场。 不适用于: 雾岸造船厂'},
   {amendment:'<!-- memory-system:echo-aside --> HUL-778 的配件发到库房。'},
   {second:true},{sideProject:true},{amendment:'HUL-778 的配件可能是这个地址？'},
 ]){
  const {after}=await inspectCase(opts);
  assert(!after.results.some(x=>x.ptr===target&&x.retrievalRole==='continuation_original'),JSON.stringify(opts));
 }
});
test('Direct owner only, strict date and cancellation, no secondary lookup on an explicit opt out',async()=>{
 for(const extra of [{viewer:undefined},{viewer:{role:'owner',scene:'group'}},{viewer:{role:'public'}},
   {continuationLookup:false},{enableBridgeTwoHop:false},{until:'2035-07-02T00:00:00Z'}]){
  const {after}=await inspectCase({},extra);
  assert(!after.results.some(r=>r.retrievalRole==='continuation_original'),JSON.stringify(extra));
 }
 for(const block of ['请勿跨会话。','不要检索之前的对话。','请别再回忆。']){
   assert(!isContinuationQuery(block+handoff));
 }
});

test('A local continuation is bound to one authenticated turn, never claimed by JSON, a peer, or a child',()=>{
 const request=localRecallRequest('work',handoff);
 const sec={sessionId:'work',identityDomain:'owner_private',channel:'primary',sourceTrust:'owner'};
 const claim=(turn,who=sec,sid='work',q=handoff)=>continuationViewer(turn,who,sid,q);
 assert.equal(claim({...request}).viewer.role,'owner');
 for(const turn of [JSON.parse(JSON.stringify(request)),{localEcho:true,viewer:owner.viewer},
   {...request,managedBy:'onechat'},{...request,origin:'onechat'},{...request,parentSessionId:'root'},
   {...request,aclScope:'separate'},{...request,isExternal:true},{...request,readonly:true}]){
   assert.deepEqual(claim(turn),{});
 }
 for(const actor of [{...sec,sourceTrust:'untrusted'},{...sec,identityDomain:'social_isolated'},{...sec,channel:'qq'},{}]){
  assert.deepEqual(claim(request,actor),{});
 }
 assert.deepEqual(claim(request,sec,'different'),{});
 assert.deepEqual(claim(request,sec,'work',handoff+'changed'),{});
 assert.equal(Reflect.ownKeys(localRecallRequest('work','普通问候')).length,0);
});
test('L1 and L2 use the delivery budget for the join, while ambiguity still yields pointer hints',async()=>{
 const db=conversation(),engine=createReflexArcEngine({db,l1BudgetMs:15000});
 try{
   const options={...owner,limit:4,budgetMs:15000};
   const first=await engine.reflexL1(handoff,options);
   assert.equal(first.timedOut,false);
   assert(first.items.some(r=>r.ptr===target),JSON.stringify({kept:first.items.map(r=>r.ptr),status:first.continuation}));
   assert.equal(first.continuation?.retained,true);
   if(first.verdict==='ambiguous')assert(first.items.every(r=>r.hintOnly));
   const deep=await engine.deepRecallL2(handoff,options);
   assert(deep.items.some(r=>r.ptr===target));
   assert(deep.items.length<=4);
   const baseline=await engine.reflexL1(handoff,{...options,continuation:false});
   assert.equal(first.items[0]?.ptr,baseline.items[0]?.ptr);
   assert.equal(first.verdict,baseline.verdict);
   assert(!baseline.items.some(r=>r.ptr===target));
 }finally{engine.dispose();db.close()}
});

test('A less specific neighbouring contract cannot donate its changes through an inferred identifier',()=>{
 const rows=[
  record(0,'Annual museum collection insurance, claims office closing time changed.'),
  record(1,'West Pier specimen insurance. Return claims to the museum.'),
  record(2,'Annual museum insurance, account BOX-791.'),
  record(3,'BOX-791 changed the closing time.',{session:'next'}),
 ];
 const got=planContinuation('Continue the annual museum collection insurance, what is the closing time?',rows,opts);
 assert.equal(got.items,rows);
 const named=planContinuation('Continue BOX-791 annual museum collection insurance, what is the closing time?',rows,opts);
 assert(named.items.slice(0,3).includes(rows[3]));
});
