import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {SessionStore} from '../src/session/store.mjs';
import {FRAME} from '../src/session/frame.mjs';
import {AgentLoop} from '../src/agent/loop.mjs';
import {ToolRegistry} from '../src/tools/registry.mjs';
import {once} from 'node:events';
import {createServer} from 'node:http';
import {createMobileServer} from '../src/chat/mobile.mjs';
import {handleEchoQueryHttp} from '../src/web/echo-query-http.mjs';
import {createPulseReview,inspectDraft,pulseReply} from '../src/memory/echo-pulse-review.mjs';
import {reviewDelivery,resolveReplyBundle} from '../src/memory/echo-answer-chain.mjs';
let n=0;
const goal=(extra={})=>({action:'create',op:'create-'+(++n),scope:'发布校对',title:'核对简介',checks:['入口','测试说明'],...extra});
const cmd=(action,r,extra={})=>({action,id:r.id,rev:r.rev,op:'op-'+(++n),...extra});
function fixture(t){
  const dir=fs.mkdtempSync(path.join(tmpdir(),'as44-review-'));
  let time=1_790_000_000_000;
  const board=createPulseReview({dataDir:dir,now:()=>time});
  t.after(()=>{board.close();fs.rmSync(dir,{recursive:true,force:true});});
  return {board,dir,advance:()=>{time+=86400001;}};
}
test('R01 R12 R13 missing vs unobserved and qualified, coverage does not imply completion',()=>{
  const keys=['入口','测试说明'];
  assert.equal(inspectDraft(keys,'入口').state,'unknown');
  assert.equal(inspectDraft(keys,'入口。',{complete:true}).state,'gap');
  assert.equal(inspectDraft(keys,'入口。有测试说明吗？',{complete:true}).state,'unknown');
  assert.equal(inspectDraft(keys,'入口。尚未写测试说明。',{complete:true}).state,'unknown');
  const p=inspectDraft(keys,'官网入口。测试说明见第二页。',{complete:true});
  assert.equal(p.state,'covered');assert.equal(p.proof.lines.length,2);
  assert.equal(inspectDraft(keys,'入口。测试说明。',{budget:1}).state,'budget');
});
test('R02 stage, transfer direction, explicit abstention, one local repair and conflict',()=>{
  const query='当时试点的费用是多少？';
  const records=[{echoSourceId:'x',ptr:'p',snippet:'初期试点10元，中期15元，后期19.9元。'}];
  const specific=reviewDelivery(query,records);
  for(const text of ['试点原价10元改成15元。','试点不是10元。','初期价10元。','试用期15元。','试点10元？']){
    assert(reviewDelivery(query,[{ptr:'sample',snippet:text}]).items[0].hintOnly,text);
  }
  assert.equal(specific.items[0].snippet,'初期试点10元');
  const swapped=reviewDelivery(query,[...records,{ptr:'p2',snippet:'试点19元。'}]);
  assert(swapped.report.conflict);assert(swapped.items.every(r=>r.hintOnly&&!r.snippet));
  const who='收据由谁递出？';
  const bad=reviewDelivery(who,[{ptr:'p',snippet:'是否由车宁把收据交给金安？'}]);
  assert(bad.items[0].hintOnly);
  const late=reviewDelivery(who,[{ptr:'p',snippet:'仅有收据。'}],{lookup:()=>({ptr:'p',text:'收据照片。'.repeat(60)+'由江澜把收据交给黄毓。'})});
  assert.equal(late.report.repaired,1);
  assert.equal(late.items[0].snippet,'由江澜把收据交给黄毓。');
  const mismatch=reviewDelivery(who,[{ptr:'p',snippet:'仅有收据。'}],{lookup:()=>({ptr:'p',echoSourceId:'y',text:'由江澜把收据交给黄毓。'})});
  assert(mismatch.items[0].hintOnly);
  const receipt={authorized:true,active:true,scope:'release',revision:'7',sourceId:'x',replyTo:'list',ordinal:2,ptr:'reply',text:'批准第二项。'};
  const list={...receipt,ptr:'list',entries:['一','二'],available:true};
  assert.deepEqual(resolveReplyBundle(receipt,[list]).parts,['批准第二项。','二']);
  assert.equal(resolveReplyBundle(receipt,[list],{budget:1}).state,'budget');
});
test('R03 R05 R06 R07 R08 R11 R14 R19 cold rotation, duplicate operations, visibility, restart and scope',t=>{
  const {board:b,advance}=fixture(t);
  const c=goal({sessionId:'s'});
  const one=b.dispatch(c).items[0];
  assert.equal(b.dispatch(c).replayed,true);
  assert.equal(b.snapshot().stats.total,1);
  assert.equal(b.nominate('another',one.scope,'turn'),null);
  assert.equal(b.nominate('s','别的话题','turn'),null);
  assert.ok(b.nominate('s',one.scope,'turn'));
  for(let i=0;i<100;i++)assert.equal(b.nominate('s',one.scope,'turn'),null);
  assert.equal(b.snapshot().items[0].displayed,0);
  assert.equal(pulseReply(b,cmd('shown',one)).status,409);
  const audit=cmd('inspect',one,{text:'只有入口。',complete:true});
  assert.equal(b.dispatch(audit).review.state,'gap');
  b.dispatch(cmd('shown',one)); b.dispatch(cmd('shown',one));
  assert.equal(b.snapshot().items[0].displayed,1);
  const deferred=b.dispatch(cmd('later',one)).items[0];
  b.close();
  assert.equal(b.snapshot().items[0].state,'later');
  assert.equal(b.nominate('s',one.scope,'retry'),null);
  assert.equal(pulseReply(b,cmd('done',one)).status,409);
  advance();assert.equal(b.snapshot().items[0].state,'open');
  const stopped=b.dispatch(cmd('stop',deferred)).items[0];
  b.close();assert.equal(b.nominate('s',one.scope,'next'),null);
  const edited=b.dispatch(cmd('edit',stopped,{title:'改名',scope:'海报',checks:'新要求'})).items[0];
  assert.equal(edited.state,'stopped');
  for(let i=0;i<17;i++) b.dispatch(goal({title:'冷项 '+i}));
  const check=new Set();
  for(let i=0;i<3;i++) for(const id of b.dispatch({action:'rotate',op:'round'+i}).cold) check.add(id);
  assert.equal(check.size,17); assert(!check.has(one.id));
});
test('R09 R10 R15 R17 R21 R22 subjective signal, revision, isolated host, explicit human intent',t=>{
  const {board:b}=fixture(t);
  const v=b.dispatch(goal()).items[0];
  assert.equal(pulseReply(b,cmd('done',v),{mobile:true}).status,404);
  assert.equal(b.snapshot({mobile:true}).items.length,0);
  const subjective=b.dispatch(cmd('helpful',v)).items[0];
  assert.equal(subjective.state,'open');assert.equal(b.snapshot().stats.done,0);
  const done=b.dispatch(cmd('done',subjective,{actor:'assistant'})).items[0];
  assert.equal(done.actor,'assistant');
  const updated=b.dispatch(cmd('done',done,{actor:'other'}));
  assert.equal(updated.stats.done,1);assert.equal(updated.items[0].actor,'other');
  const separate=b.dispatch(goal({title:'新想法'}));
  assert.equal(separate.stats.open,1);assert.equal(separate.stats.done,1);
  assert.equal(separate.stats.effect,'unidentified');
  assert.equal(pulseReply(createPulseReview({readonly:()=>true}),goal()).status,403);
});
test('R06 real Web + mobile route, same shared revision, lost-response replay and withdrawn sharing',async t=>{
  const {board}=fixture(t);
  const echoKernel={pulseReview:board};
  const web=createServer((req,res)=>handleEchoQueryHttp(req,res,{echoKernel,auth:{ok:()=>true}}));
  const phone=createMobileServer({store:{},loop:{__echoKernel:echoKernel},config:{dataDir:fixture(t).dir,chat:{host:'127.0.0.1',port:0,auth:'off'}}});
  async function start(server) {
    server.listen(0,'127.0.0.1');await once(server,'listening');
    t.after(()=>{server.closeAllConnections();server.close();});
    return 'http://127.0.0.1:'+server.address().port;
  }
  const w=(await start(web))+'/api/echo/pulse-review',p=(await start(phone))+'/api/memory/pulse';
  async function call(url,body){
    const r=await fetch(url,body?{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(body)}:{});
    return {status:r.status,...await r.json()};
  }
  await call(w,goal({title:'仅电脑'}));
  const remote=goal({title:'共享',shared:true});
  const id=(await call(w,remote)).changedId;
  const listed=await call(p);
  assert.equal(listed.items.length,1);assert.equal(listed.items[0].id,id);
  assert(!('sessionId' in listed.items[0]));
  const act=cmd('done',listed.items[0]);
  assert.equal((await call(p,act)).stats.done,1);
  assert.equal((await call(p,act)).replayed,true);
  assert.equal((await call(w,cmd('later',listed.items[0]))).status,409);
  const current=(await call(w)).items.find(r=>r.id===id);
  await call(w,cmd('edit',current,{shared:false,scope:'A',title:'改为私有',checks:['链接']}));
  assert.equal((await call(p)).items.length,0);
  assert.equal((await call(p,cmd('reopen',current))).status,404);
});
test('R07 actual loop delivers only the registered session cue to its model without crediting human display',async t=>{
  const {board,dir}=fixture(t);
  const store=new SessionStore(dir);
  try{
    const sid=store.create(dir,'example').id, tails=[];
    const llm={provider:'local',protocol:'openai',model:'mock',async chatRetry(m,s,onDelta,n,opts){
      tails.push(opts.runtimeTail.text);return {text:'收到。',toolCalls:[]};
    }};
    const loop=new AgentLoop({store,llm,tools:new ToolRegistry(),config:{huanqi:{processGuard:false},persona:{files:[]},context:{maxTokens:80000}}});
    loop.__echoKernel={pulseReview:board,recall:async()=>({ok:true,results:[],abstained:true})};
    const row=board.dispatch(goal({sessionId:sid})).items[0];
    for(let i=0;i<2;i++){
      store.append(sid,FRAME.USER,{text:'请继续发布校对，检查一下当前的资料。'});
      await loop.turn(sid,()=>{},{maxSteps:2});
      if(!i)board.dispatch(cmd('stop',row));
    }
    assert.equal(tails.length,2);assert.match(tails[0],/测试说明/);assert.doesNotMatch(tails[1],/测试说明/);
    assert.equal(board.snapshot().items[0].displayed,0);
  }finally{store.closeAll();}
});
