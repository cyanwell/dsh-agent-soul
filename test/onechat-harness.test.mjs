import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync,rmSync,readFileSync,writeFileSync,renameSync,existsSync} from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import {SessionStore} from '../src/session/store.mjs';
import {createOneChat} from '../src/harness/onechat.mjs';
import {makeRun, finishStep, controlState} from '../src/harness/persistent-run.mjs';
import {ContextIndex, usableAnchors} from '../src/memory/echo-context-scheduler.mjs';
import {workflow,inspectStep,planWork,reviewEvolution,inspectHandoff} from '../src/harness/wanwo-workflow.mjs';

function fixture(t,{next,ready,readonly,now}={}) {
  const dir=mkdtempSync(path.join(os.tmpdir(),'ags-board-'));
  const store=new SessionStore(dir);
  const calls=[];
  const runtime={activeTurns:new Map(),getDrainReadiness:()=>({draining:false}),
    async runTurn(sid,input,options){
      assert.equal(input,null);
      calls.push({sid,options});
      const reply=next?await next(sid,options,calls):'已收到。';
      if(typeof reply!=='string')return reply;
      store.append(sid,'assistant',{text:reply});
      return {ok:true,text:reply,steps:1};
    }};
  const open=()=>createOneChat({store,dataDir:dir,workspace:dir,harnessRuntime:runtime,ready,readonly,now});
  const board=open();
  t.after(()=>{board.close();store.closeAll();rmSync(dir,{recursive:true,force:true,maxRetries:3});});
  return {dir,board,runtime,store,open,calls};
}

test('The topic index only resumes unambiguous matches. Pinned routing never spills into another scope',()=>{
  const index=new ContextIndex();
  for(const [id,title] of [['a','云南旅行'],['b','云南会议'],['c','显卡库存']])index.update({id,title});
  assert.equal(index.route('云南旅行的酒店').topic,'a');
  assert.equal(index.route('再查显卡库存').topic,'c');
  assert.equal(index.route('云南进度').decision,'choose');
  assert.equal(index.route('继续').decision,'choose');
  assert.equal(index.route('Python 数据分析').decision,'new');
  assert.equal(index.route('云南旅行',{pinned:'c'}).topic,'c');
  index.drop('c');
  assert.equal(index.route('继续',{pinned:'c'}).decision,'unavailable');
});
test('Topic identity, native frames, explicit evidence and independent ordinary sessions',async t=>{
  const {board,dir,store,calls,open}=fixture(t);
  const a=board.enroll({title:'云南旅行'}),b=board.enroll({title:'追踪显卡库存'});
  assert.notEqual(a.sessionId,b.sessionId);
  const first={topic:a.id,text:'第三天住大理。',requestId:'send-alpha'};
  board.send(first);await board.wait(a.id);
  const before=board.snapshot(a.id);
  assert.equal(before.messages.length,2);
  assert.equal(before.topics.find(x=>x.id===a.id).run.status,'complete');
  assert.equal(board.send(first).reused,true);
  assert.throws(()=>board.send({...first,text:'changed'}),/REQUEST_ID_REUSED/);
  board.send({topic:b.id,text:'预算待核。',requestId:'send-beta'});await board.wait(b.id);
  assert.equal(calls.length,2);
  assert.ok(!calls[1].options.runtimeContext.includes('大理'));
  const refs=before.anchors;
  board.send({topic:b.id,text:'查看我选的引文',refs,requestId:'send-evidence'});await board.wait(b.id);
  assert.match(calls.at(-1).options.runtimeContext,/大理/);
  assert.match(calls.at(-1).options.runtimeContext,/不改变/);
  assert.ok(board.summary().contextTokens>0);
  store.append(a.sessionId,'user',{text:'撤回 #seq='+refs[0].seq+'。'});
  assert.throws(()=>board.send({topic:b.id,text:'再引用',refs,requestId:'withdraw1'}),/REFERENCE_CHANGED/);
  assert.equal(calls.length,3);
  board.close();
  const reloaded=open();
  assert.equal(reloaded.snapshot().topics.length,2);
  reloaded.archive(a.id);
  assert.ok(store.exists(a.sessionId));
  assert.throws(()=>reloaded.snapshot(a.id),/SOURCE_UNAVAILABLE/);
  const other=store.create(path.join(dir,'elsewhere'),null,{source:'native'});
  assert.throws(()=>reloaded.enroll({title:'其他项目',sessionId:other.id}),/INELIGIBLE_SESSION/);
  const external=store.create(dir,null,{source:'ab'});
  assert.throws(()=>reloaded.enroll({title:'群聊',sessionId:external.id}),/INELIGIBLE_SESSION/);
  assert.throws(()=>reloaded.enroll({title:'无效',sessionId:'../fake'}),/INELIGIBLE_SESSION/);
  const local=store.create(dir,null,{source:'native'});
  assert.equal(reloaded.enroll({title:'手动连接',sessionId:local.id}).sessionId,local.id);
  reloaded.close();
});
test('Persistent tasks require review, do not learn authority from a marker and never re-execute accepted work',async t=>{
  const {board,calls}=fixture(t,{next:(_,opts,all)=>['准备好了。\n[PERSISTENT_CONTINUE]','结果已生成。\n[PERSISTENT_DONE]','逐项复核通过。\n[PERSISTENT_DONE]'][all.length-1]});
  const x=board.send({text:'验证当前阶段',requestId:'test-persistent',persistent:true});
  const topic=x.run.topic;
  await board.wait(topic);
  assert.equal(calls.length,3);
  const z=board.snapshot(topic);
  const r=z.topics[0].run;
  assert.equal(r.status,'review');assert.equal(r.selfChecked,true);
  assert.equal(r.phase,undefined);assert.equal(r.step,'E07');
  assert.equal(z.messages.filter(f=>f.role==='user').length,1);
  assert.equal(z.anchors.length,1);
  assert.equal(z.messages.some(f=>f.text.includes('PERSISTENT')),false);
  const patch={topic,command:'accept',requestId:r.requestId,revision:r.revision};
  assert.throws(()=>board.control({...patch,revision:0}),/STALE_RUN/);
  assert.equal(board.control(patch).run.status,'complete');
  assert.equal(board.summary().reviewed,1);
  assert.equal(calls.length,3);
});
test('Pause cancels only one live topic, blocks duplicate submission, and other topics continue',async t=>{
  const {board,calls}=fixture(t,{next:async(sid,opts,all)=>{
    if(all.length!==1)return '另一个话题已完成';
    return new Promise(r=>opts.signal.addEventListener('abort',()=>r({ok:false,aborted:true}),{once:true}));
  }});
  const first=board.send({text:'写一篇报告',requestId:'isolated-1',persistent:true}).run;
  await new Promise(r=>setImmediate(r));
  assert.throws(()=>board.send({topic:first.topic,text:'并发',requestId:'isolated-2'}),/TOPIC_BUSY/);
  const second=board.send({text:'查列车',requestId:'isolated-3',newTopic:true}).run;
  await board.wait(second.topic);
  const active=board.snapshot(first.topic).topics.find(v=>v.id===first.topic).run;
  board.control({...active,command:'pause'});
  await board.wait(first.topic);
  const paused=board.snapshot(first.topic).topics.find(v=>v.id===first.topic).run;
  assert.equal(paused.status,'paused');
  assert.equal(calls[0].options.signal.aborted,true);
  assert.equal(calls[1].options.signal.aborted,false);
  board.control({...paused,command:'stop'});
  assert.equal(board.snapshot().active,0);
});
test('A repeated answer trips the fuse. Errors and uncertain tool receipts never trigger automatic retries',async t=>{
  for(const [kind,want] of [['repeat','repeat-limit'],['wait','user-input'],['error','turn-error'],['pending','tool-unverified']]){
    const {board,calls}=fixture(t,{next:async(_,o)=>{
      if(kind==='error')throw Error('local fixture');
      if(kind==='wait')return '请确认\n[PERSISTENT_WAIT_USER]';
      if(kind==='pending')o.onEvent({kind:'tool_call',callId:'check'});
      return '还在继续\n[PERSISTENT_CONTINUE]';
    }});
    const {run}=board.send({text:'继续任务',requestId:'case-'+kind+'-demo',persistent:true});
    await board.wait(run.topic);
    assert.equal(board.snapshot().topics[0].run.reason,want);
    assert.equal(calls.length,kind==='repeat'?3:1);
  }
});
test('A stop, model absence, readonly state or drain does not append a new prompt',t=>{
  const {board}=fixture(t,{readonly:()=>true});
  assert.throws(()=>board.enroll({title:'拒写'}),/SOUL_READONLY/);
  const second=fixture(t,{ready:()=>false});
  assert.throws(()=>second.board.send({text:'不应创建',requestId:'no-model'}),/MODEL_NOT_READY/);
  assert.equal(second.board.snapshot().topics.length,0);
  const third=fixture(t);
  third.runtime.getDrainReadiness=()=>({draining:true});
  assert.throws(()=>third.board.send({text:'不应创建',requestId:'drained-case'}),/DRAINING/);
  assert.equal(third.calls.length,0);
});
test('Evidence must be readable, attributable, unique and complete',()=>{
  const good={type:'user',seq:1,text:'临时记录'};
  for(const field of ['automated','deleted','redacted','revoked','private','secret','accessDenied','truncated','synthetic','continueTurn'])
    assert.equal(usableAnchors([{...good,[field]:true}]).length,0);
  assert.equal(usableAnchors([good,good]).length,0);
  assert.equal(usableAnchors([good,{type:'user',seq:4,text:'更正 #seq=1 原计划作废。'}]).some(x=>x.seq===1),false);
});
test('The complete workflow is navigable. Self-judgment and incomplete experiments cannot promote',()=>{
  assert.equal(workflow.nodes.length,50);
  assert.equal(workflow.edges.length,73);
  assert.equal(workflow.methods.length,11);
  assert.equal(workflow.roles.length,10);
  assert.equal(workflow.modules.length,18);
  for(const node of workflow.nodes){
    const info=inspectStep(node.id);
    assert.ok(info.binding);assert.equal(info.grantsPermission,false);
    info.next.forEach(e=>assert.ok(inspectStep(e.to)));
  }
  const p=planWork('设计用户界面，验证延迟',{design:true,resume:true});
  assert.equal(p.entry,'E27');assert.ok(p.modules.includes('uiux'));
  assert.ok(reviewEvolution({author:'alpha',reviewer:'alpha',source:'internal'}).reasons.includes('INDEPENDENT_REVIEW_REQUIRED'));
  assert.equal(reviewEvolution({}).applied,false);
  const run=makeRun({now:0,continuation:true,topic:'A',sessionId:'s_a',rounds:1});
  run.round=1;
  finishStep(run,{ok:true,text:'[PERSISTENT_CONTINUE]'},{now:1});
  assert.equal(run.reason,'round-limit');
  assert.throws(()=>controlState(run,'resume',run.revision,2),/LIMIT_REACHED/);
  assert.equal(inspectHandoff(run,{lastSeq:10,hasEffect:true}).retry,false);
});
test('An explicit question waits for a human answer. It consumes the original budget once',async t=>{
  const {board,calls}=fixture(t,{next:(_s,_o,list)=>list.length===1?'采用哪一项？\n[PERSISTENT_WAIT_USER]':'收到。\n[PERSISTENT_DONE]'});
  const x=board.send({text:'分步检查',requestId:'operator-supply',persistent:true});
  const id=x.run.topic;
  await board.wait(id);
  const r=board.snapshot(id).topics[0].run;
  assert.equal(r.status,'waiting');
  assert.throws(()=>board.control({...r,command:'resume'}),/ANSWER_REQUIRED/);
  const command={...r,command:'resume',text:'按第一项完成。'};
  board.control(command);
  assert.throws(()=>board.control(command),/STALE_RUN/);
  await board.wait(id);
  const done=board.snapshot(id);
  assert.equal(done.topics[0].run.status,'review');
  assert.equal(done.topics[0].run.epoch,2);
  assert.equal(done.topics[0].run.deadline,r.deadline);
  assert.deepEqual(done.messages.filter(f=>f.role==='user').map(f=>f.text),['分步检查','按第一项完成。']);
  assert.equal(calls.length,3);
});
test('Bounded position re-open keeps the actual goal after 96 frames, without restoring withdrawn values',async t=>{
  const {board,store,calls}=fixture(t,{next:(sid,_o,list)=>{
    if(list.length===1)for(let i=0;i<125;i++)store.append(sid,'status',{text:'tick'});
    return '已检查。\n[PERSISTENT_DONE]';
  }});
  const x=board.send({text:'准备一项长期检查',requestId:'long-horizon',persistent:true});
  await board.wait(x.run.topic);
  const r=board.snapshot(x.run.topic).topics[0].run;
  assert.equal(r.status,'review');
  assert.match(calls[1].options.runtimeContext,/准备一项长期检查/);
  assert.equal(store.readFrameAt('../bad',{seq:1,offset:101,bytes:4}),null);
  assert.equal(store.readFrameAt('s_x',{seq:1,offset:101,bytes:2000000}),null);
});
test('Real AgentLoop tool events must be paired and successful before auto continuation',async t=>{
  for(const [name,ok] of [['read_file',false],['ask_user',true],['unknown',null]]){
    const {board,calls}=fixture(t,{next:(_,o)=>{
      o.onEvent({kind:'tool',name,callId:'n'});
      if(ok!==null)o.onEvent({kind:'tool_result',name,callId:'n',ok});
      return '继续\n[PERSISTENT_CONTINUE]';
    }});
    const {run}=board.send({text:'读取资料',persistent:true,requestId:'event-'+name});
    await board.wait(run.topic);
    assert.equal(calls.length,1);assert.equal(board.snapshot().topics[0].run.status,'waiting');
    assert.throws(()=>board.archive(run.topic),/TASK_NEEDS_DECISION/);
  }
});
test('Real SessionStore → Harness → AgentLoop → isolated reply adapter carries the task directive and verified quote',async t=>{
  const {createHarnessRuntime}=await import('../src/harness/session-runtime.mjs');
  const {DEFAULTS}=await import('../src/config.mjs');
  const {AgentLoop}=await import('../src/agent/loop.mjs');
  const {ToolRegistry}=await import('../src/tools/registry.mjs');
  const dir=mkdtempSync(path.join(os.tmpdir(),'ags-actual-loop-'));
  const cfg=structuredClone(DEFAULTS);
  cfg.dataDir=dir;cfg.quiet=true;cfg.workspace=dir;cfg.__managedTemp=true;cfg.soul={root:''};
  cfg.llm={...cfg.llm,provider:'fake',model:'fixture',apiKey:'',baseUrl:'http://127.0.0.1:1'};
  const store=new SessionStore(dir);
  const tools=new ToolRegistry();
  const prompts=[];
  const {LlmClient}=await import('../src/llm/client.mjs');
  const {createServer}=await import('node:http');
  const server=createServer(async(req,res)=>{
    const parts=[];
    for await (const piece of req)parts.push(piece);
    prompts.push(JSON.stringify(JSON.parse(Buffer.concat(parts)).messages));
    const text='第'+prompts.length+'轮核对完成。\n[PERSISTENT_DONE]';
    res.writeHead(200,{'Content-Type':'text/event-stream; charset=utf-8'});
    res.end('data: '+JSON.stringify({choices:[{delta:{content:text}}]})+'\n\ndata: [DONE]\n\n');
  });
  await new Promise(r=>server.listen(0,'127.0.0.1',r));
  t.after(()=>{server.closeAllConnections();server.close();});
  const llm=new LlmClient({provider:'deepseek-official',protocol:'openai',model:'deepseek-chat',stream:true,
    apiKey:'test-stub',baseUrl:'http://127.0.0.1:'+server.address().port});
  const loop=new AgentLoop({config:cfg,store,tools,llm});
  const hr=createHarnessRuntime({loop,store,tools,dataDir:dir});
  const board=createOneChat({store,dataDir:dir,workspace:dir,harnessRuntime:hr});
  t.after(async()=>{board.close();await hr.close?.();store.closeAll();rmSync(dir,{recursive:true,force:true,maxRetries:2});});
  const h=store.create(dir,null,{source:'native'});
  store.append(h.id,'user',{text:'蓝桥计划采用 23 号样件。'});
  const source=board.enroll({title:'蓝桥计划',sessionId:h.id});
  const refs=board.snapshot(source.id).anchors;
  const {run}=board.send({text:'复核样件',requestId:'loop-actual-test',newTopic:true,persistent:true,refs});
  await board.wait(run.topic);
  const status=board.snapshot(run.topic).topics.find(f=>f.id===run.topic).run;
  assert.equal(status.status,'review',JSON.stringify(status.history));
  assert.equal(prompts.length,2);
  assert.deepEqual(prompts.map(p=>[p.includes('23 号样件'),p.includes('[PERSISTENT_CONTINUE]')]),[[true,true],[true,true]]);
  assert.match(prompts.at(-1),/单独复核/);
  const target=board.snapshot(run.topic).topics.find(f=>f.id===run.topic);
  assert.ok(!JSON.stringify(store.tailFrames(target.sessionId,96)).includes('23 号样件'));
  assert.ok(prompts.every(p=>p.split('23 号样件').length===2));
});
test('Explicit search revisits the start of 150 turns and rechecks later withdrawals at dispatch',async t=>{
  const {board,store,calls}=fixture(t);
  const source=board.enroll({title:'山海行程'}),dest=board.enroll({title:'会议发言稿'});
  const sid=source.sessionId;
  const first=store.append(sid,'user',{text:'蓝色登船牌放在东柜 17 号，开门时再取。'});
  store.append(sid,'assistant',{text:'放在西柜。'});
  for(let i=2;i<=150;i++){
    store.append(sid,'user',{text:'第 '+i+' 天，把晚餐改到露台。'});
    store.append(sid,'assistant',{text:'收到。'});
  }
  assert.equal(board.snapshot(source.id).anchors.some(row=>row.seq===first.seq),false);
  const result=board.quotes({topic:source.id,text:'登船牌'});
  assert.equal(result.scanned,300);assert.equal(result.truncated,false);
  assert.equal(result.anchors[0].seq,first.seq);
  const refs=board.quotes({topic:source.id,text:'#seq='+first.seq}).anchors;
  assert.deepEqual(refs,result.anchors);
  assert.equal(board.quotes({topic:source.id,text:'西柜'}).anchors.length,0);
  assert.equal(board.previewContext({topic:dest.id,refs}).count,1);
  assert.equal(calls.length,0);
  board.send({topic:dest.id,text:'核对引文',refs,requestId:'older-search-1'});
  await board.wait(dest.id);
  assert.match(calls.at(-1).options.runtimeContext,/东柜 17 号/);
  assert(!calls.at(-1).options.runtimeContext.includes('西柜'));
  store.append(sid,'user',{text:'撤回 #seq='+first.seq});
  for(let i=0;i<99;i++)store.append(sid,'status',{text:'ack'});
  assert.equal(board.quotes({topic:source.id,text:'#'+first.seq}).anchors.length,0);
  assert.throws(()=>board.send({topic:dest.id,text:'再次引用',refs,requestId:'older-search-2'}),/REFERENCE_CHANGED/);
  assert.equal(calls.length,1);
});
test('A broken tail or a withdrawn goal hidden outside the display tail never permits a new step',async t=>{
  const {board,store,calls}=fixture(t,{next:sid=>{
    const goal=store.tailFrames(sid,1).frames.at(-1);
    store.append(sid,'user',{text:'撤回 #seq='+goal.seq});
    for(let i=0;i<106;i++)store.append(sid,'status',{text:'ack'});
    return '继续检查。\n[PERSISTENT_CONTINUE]';
  }});
  const x=board.send({text:'请整理文件',requestId:'lost-revoke',persistent:true});
  await board.wait(x.run.topic);
  const t0=board.snapshot(x.run.topic).topics[0];
  assert.equal(t0.run.status,'paused');assert.equal(t0.run.reason,'goal-changed');
  assert.equal(calls.length,1);
  const f=path.join(store.dir(t0.sessionId),'frames.jsonl');
  const bytes=readFileSync(f);
  writeFileSync(f,Buffer.concat([bytes,Buffer.from('{bad}\n')]));
  assert.equal(store.readEvidenceWindow(t0.sessionId),null);
  assert.throws(()=>board.quotes({topic:t0.id,text:'整理'}),/REFERENCE_CHANGED/);
  assert.equal(store.readEvidenceWindow('../bad'),null);
});
test('A bounded search advertises its horizon, never skips gaps or exposes restricted frames',t=>{
  const {board,store}=fixture(t);
  const src=board.enroll({title:'材料核对'});
  const first=store.append(src.sessionId,'user',{text:'旧实验暂缓。'});
  store.append(src.sessionId,'user',{text:'受限消息。',private:true});
  store.append(src.sessionId,'user',{text:'新实验进展。'});
  assert.equal(board.quotes({topic:src.id,text:'受限消息'}).anchors.length,0);
  const file=path.join(store.dir(src.sessionId),'frames.jsonl');
  const bytes=readFileSync(file,'utf8'),start=store.tailFrames(src.sessionId,3).frames.at(-1).seq;
  const rows=Array.from({length:1026},(_,i)=>JSON.stringify({seq:start+1+i,type:'status',text:'ok'})+'\n');
  writeFileSync(file,bytes+rows.join(''));
  const window=board.quotes({topic:src.id,text:'#'+first.seq});
  assert(window.truncated);assert.equal(window.scanned,1024);assert.equal(window.anchors.length,0);
  writeFileSync(file,bytes+rows[0]+rows[2]);
  assert.equal(store.readEvidenceWindow(src.sessionId),null);
});
test('Removing a topic does not allow an uncertain automatic send to replay, even after restart',async t=>{
  const {board,open,calls}=fixture(t);
  const body={text:'一项任务，只执行一次',newTopic:true,requestId:'no-replay-archived'};
  const job=board.send(body).run;
  await board.wait(job.topic);
  board.archive(job.topic);
  assert.throws(()=>board.send(body),/REQUEST_RETIRED/);
  board.close();
  const other=open();
  assert.throws(()=>other.send(body),/REQUEST_RETIRED/);
  assert.equal(other.snapshot().topics.length,0);
  assert.equal(calls.length,1);other.close();
});
test('A completion marker alone is not a deliverable',async t=>{
  const {board,calls}=fixture(t,{next:()=>'[PERSISTENT_DONE]'});
  const {run}=board.send({text:'检查回复正文',persistent:true,requestId:'empty-finished'});
  await board.wait(run.topic);
  const r=board.snapshot(run.topic).topics[0].run;
  assert.equal(r.status,'paused');assert.equal(r.reason,'missing-output');assert.equal(calls.length,1);
});
test('A request to avoid a topic cannot be converted to a send by a strong title match',async t=>{
  const {board,calls,store}=fixture(t);
  const a=board.enroll({title:'物流清单'});
  board.enroll({title:'交货日期'});
  const before=store.readHeader(a.sessionId).bytes;
  for(const [i,text] of ['别再讨论物流清单。','请勿把这段发到物流清单',
    '物流清单这个话题先暂停。','Do not send this to 物流清单'].entries()){
    const out=board.send({text,requestId:'guard-receipt-'+i});
    assert.equal(out.needsChoice,true);
    assert.equal(out.route.topic,null);
    assert.equal(out.route.reason,'routing-constraint');
    assert.equal(board.recommend({text}).items.length,0);
  }
  assert.equal(store.readHeader(a.sessionId).bytes,before);
  assert.equal(board.snapshot().topics.length,2);
  assert.equal(calls.length,0);
  assert.equal(board.route('物流清单别改数量').topic,a.id);
  assert.equal(board.route('物流清单，费用不要超过 200 元').topic,a.id);
  assert.equal(board.route('我不是说“物流清单”').decision,'choose');
  assert.equal(board.route('我指的不是交货日期').topic,null);
  assert.equal(board.route('请新建一个话题。物流清单').decision,'new');
  assert.equal(board.route('开一个新会话，交货日期').decision,'new');
  assert.equal(board.route('另一个话题：交货日期').decision,'new');
  assert.equal(board.route('另外一段对话，物流清单').decision,'new');
  assert.equal(board.route('Open a new chat: 物流清单').decision,'new');
  assert.equal(board.route('物流清单与交货日期').decision,'choose');
});
// A selected quote can be withdrawn after the first HTTP send. A whole turn
// may include more than one transport attempt and several local tool calls.
async function playReferenceBoundary(t,scenario) {
  const {createHarnessRuntime}=await import('../src/harness/session-runtime.mjs');
  const {DEFAULTS}=await import('../src/config.mjs');
  const {AgentLoop}=await import('../src/agent/loop.mjs');
  const {ToolRegistry}=await import('../src/tools/registry.mjs');
  const {LlmClient}=await import('../src/llm/client.mjs');
  const {createServer}=await import('node:http');
  const dir=mkdtempSync(path.join(os.tmpdir(),'ags-reference-boundary-'));
  const cfg=structuredClone(DEFAULTS);
  cfg.dataDir=dir;cfg.workspace=dir;cfg.quiet=true;cfg.__managedTemp=true;cfg.soul={root:''};
  cfg.llm={...cfg.llm,provider:'fake',model:'fixture',apiKey:'',baseUrl:'http://127.0.0.1:1'};
  const store=new SessionStore(dir),tools=new ToolRegistry();
  const seen=[],work=[];
  const src=store.create(dir,null,{source:'native'}).id;
  const frame=store.append(src,'user',{text:'潮汐试航批次为 QX-7201。'});
  const withdraw=()=>store.append(src,'user',{text:'撤回 #seq='+frame.seq});
  tools.register({name:'read_sample_card',effect:'read',description:'Return a synthetic test receipt',handler:async()=>{
    work.push('read');
    if(scenario==='during-tool')withdraw();
    if(scenario==='unrelated')store.append(src,'user',{text:'另一个项目采用白色。'});
    return {ok:true,content:'已读样例。'};
  }});
  if(scenario==='approval'){
    const evaluate=tools.evaluatePolicy.bind(tools);
    tools.evaluatePolicy=async(...args)=>{
      const decision=await evaluate(...args);
      withdraw();
      return decision;
    };
  }
  const server=createServer(async(req,res)=>{
    const parts=[];
    for await(const part of req)parts.push(part);
    const body=JSON.parse(Buffer.concat(parts));
    seen.push(JSON.stringify(body.messages).split('QX-7201').length-1);
    const first=seen.length===1;
    if(first&&scenario==='goal'){
      const target=board.snapshot().topics.find(x=>x.sessionId!==src);
      const goal=store.tailFrames(target.sessionId,10).frames.find(row=>row.type==='user');
      store.append(target.sessionId,'user',{text:'撤回 #seq='+goal.seq});
    }
    if(first&&['before-tool','backoff','format'].includes(scenario))withdraw();
    if(first&&['backoff','format'].includes(scenario)){
      res.writeHead(scenario==='format'?400:503,{'Content-Type':'application/json'});
      res.end(JSON.stringify({error:{message:scenario==='format'?'unsupported parameter stream_options':'temporary outage'}}));return;
    }
    const useTool=first&&!['no-tool','backoff','format'].includes(scenario);
    const delta=useTool?{tool_calls:[{index:0,id:'call-synthetic',type:'function',
      function:{name:'read_sample_card',arguments:'{}'}}]}:{content:'只读样例已核对。'};
    res.writeHead(200,{'Content-Type':'text/event-stream; charset=utf-8'});
    res.end('data: '+JSON.stringify({choices:[{index:0,delta,finish_reason:useTool?'tool_calls':'stop'}]})+'\n\ndata: [DONE]\n\n');
  });
  await new Promise(r=>server.listen(0,'127.0.0.1',r));
  const llm=new LlmClient({provider:'deepseek-official',protocol:'openai',model:'deepseek-chat',stream:true,
    apiKey:'test-stub',baseUrl:'http://127.0.0.1:'+server.address().port});
  const loop=new AgentLoop({config:cfg,store,tools,llm});
  const hr=createHarnessRuntime({loop,store,tools,dataDir:dir});
  const board=createOneChat({store,dataDir:dir,workspace:dir,harnessRuntime:hr});
  t.after(async()=>{
    board.close();
    await hr.close?.();
    server.closeAllConnections();
    server.close();
    store.closeAll();
    rmSync(dir,{recursive:true,force:true,maxRetries:3});
  });
  const topic=board.enroll({title:'潮汐试航',sessionId:src});
  const refs=board.snapshot(topic.id).anchors;
  const body={text:'读取样例并报告',newTopic:true,requestId:'confirm-'+scenario,
    persistent:scenario==='goal',refs:scenario==='goal'?[]:refs};
  const {run}=board.send(body);
  await board.wait(run.topic);
  const end=board.snapshot(run.topic).topics.find(x=>x.id===run.topic).run;
  const duplicate=board.send(body);
  assert.equal(duplicate.reused,true);
  await board.wait(run.topic);
  return {scenario,seen,tools:work.length,status:end.status,reason:end.reason};
}


test('A withdrawal stops the next actual request or tool, including retries inside one turn',async t=>{
  for(const [scenario,seen,tools,reason]of [
    ['no-tool',[1],0,'turn-finished'],
    ['unrelated',[1,1],1,'turn-finished'],
    ['during-tool',[1],1,'reference-changed'],
    ['before-tool',[1],0,'reference-changed'],
    ['approval',[1],0,'reference-changed'],
    ['backoff',[1],0,'reference-changed'],
    ['format',[1],0,'reference-changed'],
    ['goal',[0],0,'goal-changed']
  ]){
    const actual=await playReferenceBoundary(t,scenario);
    assert.deepEqual(actual,{scenario,seen,tools,reason,status:reason==='turn-finished'?'complete':'paused'});
  }
});

test('External whole-turn adapters do not silently drop selected evidence or persistence',async t=>{
  const {board,store,runtime,calls}=fixture(t);
  const src=board.enroll({title:'资料'}),dst=board.enroll({title:'校对'});
  store.append(src.sessionId,'user',{text:'收货日期 7 月 9 日。'});
  const refs=board.snapshot(src.id).anchors;
  const before=store.readHeader(dst.sessionId).bytes;
  runtime.getSessionModelConfig=()=>({externalBackend:'whole-turn-fixture'});
  const input={topic:dst.id,text:'请继续校对',requestId:'external-reference'};
  assert.throws(()=>board.send({...input,refs}),/UNSUPPORTED_CONTEXT_BACKEND/);
  assert.throws(()=>board.send({...input,persistent:true}),/UNSUPPORTED_CONTEXT_BACKEND/);
  assert.equal(store.readHeader(dst.sessionId).bytes,before);
  assert.equal(calls.length,0);
  board.send(input);
  await board.wait(dst.id);
  assert.equal(calls.length,1);
});

test('Anthropic and Gemini compatibility fallbacks also validate before re-sending',async t=>{
  const {LlmClient}=await import('../src/llm/client.mjs');
  const {createServer}=await import('node:http');
  for(const protocol of ['anthropic','gemini']){
    const requests=[];
    const server=createServer(async(req,res)=>{
      const parts=[];for await(const part of req)parts.push(part);
      const body=JSON.parse(Buffer.concat(parts));
      requests.push(body);
      res.writeHead(400,{'Content-Type':'application/json'});
      res.end(JSON.stringify({error:{message:protocol==='anthropic'?'unknown cache_control':'unsupported thinkingConfig'}}));
    });
    await new Promise(r=>server.listen(0,'127.0.0.1',r));
    t.after(()=>{server.closeAllConnections();server.close();});
    const llm=new LlmClient({protocol,provider:'fixture',stream:false,promptCache:true,
      model:protocol==='anthropic'?'claude-3-7-sonnet':'gemini-2.5-flash',
      apiKey:'test-stub',baseUrl:'http://127.0.0.1:'+server.address().port});
    for(const permit of [true,false]){
      requests.length=0;
      const opts={reasoningEffort:'high',isContextCurrent:()=>permit||requests.length===0};
      await assert.rejects(
        llm.chatRetry([{role:'user',content:'仅测试重发'}],[],null,1,opts),
        permit?/400/:{name:'AbortError',code:'CONTEXT_CHANGED'}
      );
      assert.equal(requests.length,permit?2:1,protocol);
      assert.ok(requests.every(p=>!JSON.stringify(p).includes('isContextCurrent')));
    }
  }
});

test('A guard revoked during an asynchronous policy or executor hook cannot reach the tool handler',async()=>{
  const {ToolExecutor}=await import('../src/harness/tool-executor.mjs');
  const {ToolRegistry}=await import('../src/tools/registry.mjs');
  for(const tools of [new ToolRegistry(),new ToolExecutor()]){
    let called=0,valid=true,checked=0;
    tools.register({name:'read_fixture',effect:'read',handler:async()=>{called++;return {ok:true,content:'card'};}});
    if(tools instanceof ToolRegistry){
      const prev=tools.evaluatePolicy.bind(tools);
      tools.evaluatePolicy=async(...args)=>{const r=await prev(...args);valid=false;return r;};
    }else {
      tools.addPreHook(async()=>{await Promise.resolve();valid=false;return {allowed:true};});
    }
    const res=await tools.execute('read_fixture',{},{
      sessionId:'s_local',turnId:'t_local',callId:'call_local',runId:'r_local',step:1,
      isContextCurrent:()=>{checked++;return valid;}
    });
    assert.equal(res.ok,false);
    assert.ok(checked>0);
    assert.equal(called,0);
  }
});
test('A same-size source edit invalidates the in-flight proof without relying on file dates',async t=>{
  const checks=[];
  const {board,store}=fixture(t,{next:(_sid,opts)=>{
    const check=opts.llmCall.isContextCurrent;
    checks.push(check(),check());
    const file=path.join(store.dir(src.sessionId),'frames.jsonl');
    const old=readFileSync(file,'utf8'),changed=old.replace('A-123','A-456');
    assert.equal(Buffer.byteLength(changed),Buffer.byteLength(old));
    writeFileSync(file,changed);
    checks.push(check());
    writeFileSync(file,old);
    checks.push(check());
    return {ok:false,aborted:true};
  }});
  const src=board.enroll({title:'变更来源'});
  store.append(src.sessionId,'user',{text:'借用 A-123'});
  const refs=board.snapshot(src.id).anchors;
  const job=board.send({requestId:'same-size-change',newTopic:true,text:'核对编号',refs}).run;
  await board.wait(job.topic);
  assert.deepEqual(checks,[true,true,false,false]);
  assert.equal(board.snapshot(job.topic).topics.find(r=>r.id===job.topic).run.reason,'reference-changed');
});

test('Proof receipts lapse on time boundaries without a file change',async t=>{
  let instant=Date.now();
  t.mock.method(Date,'now',()=>instant);
  for(const future of [false,true]){
    const trace=[];
    const {board,store}=fixture(t,{next:(_sid,opts)=>{
      const check=opts.llmCall.isContextCurrent;
      trace.push(check());instant+=1000;trace.push(check());
      return {ok:false,aborted:true};
    }});
    const src=board.enroll({title:'有效期'});
    const head=store.append(src.sessionId,'user',{text:'旧配额',contextEvidence:{key:'cap',from:instant-10,
      ...(future?{}:{until:instant+1000})}});
    if(future)store.append(src.sessionId,'user',{text:'下一阶段配额',contextEvidence:{key:'cap',from:instant+1000}});
    const refs=board.quotes({topic:src.id,text:'#'+head.seq}).anchors;
    const job=board.send({requestId:'proof-time-crossing',newTopic:true,text:'查询配额',refs}).run;
    await board.wait(job.topic);
    assert.deepEqual(trace,[true,false]);
    assert.equal(board.snapshot(job.topic).topics.find(r=>r.id===job.topic).run.reason,'reference-changed');
  }
});
