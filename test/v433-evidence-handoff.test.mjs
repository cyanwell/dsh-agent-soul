import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {SessionStore} from '../src/session/store.mjs';
import {FRAME} from '../src/session/frame.mjs';
import {AgentLoop} from '../src/agent/loop.mjs';
import {ToolRegistry} from '../src/tools/registry.mjs';
import {compactNativeSession, applyHuanqiCompactionFidelityGate} from '../src/agent/context-manager.mjs';
import {createHuanqiAuditor,computeDirectedInheritance,auditHuanqiCompression} from '../src/memory/echo-information-inheritance.mjs';
import {compileEvidenceQuery,planVectorUse,assessEvidence} from '../src/memory/echo-evidence-policy.mjs';
import {reconcileHandoff} from '../src/memory/huanqi/context-compiler.mjs';
import {DEFAULTS} from '../src/config.mjs';
import {isMemoryCitedInReply,formatReflexTailSection} from '../src/memory/echo-kernel.mjs';

test('clock bindings, numeric polarity and explicit preferences survive transfer',()=>{
  const ref='签到 19:20，开场 19:30。';
  const inspect=createHuanqiAuditor(ref,{requireCompression:false,minNetEfficiency:0,minDensityGain:0});
  const ok=inspect('19:20 签到。19:30 准时开始。');
  assert.equal(ok.criticalRetention,1);
  const bad=inspect('签到 19:30。开场 19:20。');
  assert.equal(bad.pass,false);
  assert.equal(bad.conflicts.filter(x=>x.type==='clock_binding').length,2);
  assert.equal(computeDirectedInheritance('签 到 8:00','').tokensB,0);
  assert.equal(computeDirectedInheritance('budget_ms = 50','budget_ms = 50，不要开启自动同步。').conflicts.length,0);
  for (const [src,rev] of [['我不喜欢香菜','我喜欢香菜'],['禁止自动付款','允许自动付款']]) {
    const r=computeDirectedInheritance(src,rev);
    assert.ok(r.conflictRate>0);
    assert.ok(r.conflicts.some(v=>v.reason==='predicate_polarity_flip'));
    assert.equal(computeDirectedInheritance(src,src).inheritance,1);
  }
  assert.equal(computeDirectedInheritance('我喜欢香菜','他不喜欢香菜').conflicts.filter(x=>x.type==='preference').length,0);
  assert.equal(applyHuanqiCompactionFidelityGate({originalText:ref,summaryText:''}).fidelity.pass,false);
  assert.deepEqual(inspect(ref),auditHuanqiCompression(ref,ref,{requireCompression:false,minNetEfficiency:0,minDensityGain:0}));
});

test('compaction cannot commit a rejected summary, even when a forced request ignores the savings threshold',()=>{
 const root=fs.mkdtempSync(path.join(tmpdir(),'evidence-compact-'));
 const store=new SessionStore(root);
 try{
  const id=store.create(root,'fixture').id;
  for(let j=0;j<28;j++){
   store.append(id,FRAME.USER,{text:'保留 src/task/phase-'+j+'.mjs，render_ms_'+j+' = '+(100+j)+'ms。错误码 ERR_DEMO_'+j+'。'});
   store.append(id,FRAME.ASSISTANT,{text:'已记录。'});
  }
  const before=store.load(id).frames;
  const opt={store,sessionId:id,force:true,ratio:.75,keepTailFrames:4,checkpointOpts:{maxRestoreAnchors:1,minRetention:1}};
  const proposed=compactNativeSession({...opt,dryRun:true});
  assert.equal(proposed.wouldCommit,false);
  const result=compactNativeSession(opt);
  assert.equal(result.fidelity.pass,false);
  assert.equal(result.compacted,false);
  assert.equal(result.skippedReason,'fidelity-blocked');
  assert.equal(result.savedTokens,0);
  assert.deepEqual(store.load(id).frames,before);
 }finally {store.closeAll();fs.rmSync(root,{recursive:true,force:true});}
});

test('typed completion skips geometry, while uncertainty falls back to candidate search',()=>{
 const q=compileEvidenceQuery('src/memory/tide.mjs budget_ms = 50');
 assert.ok(q.constrained);
 assert.equal(planVectorUse(q,[{text:q.text,overlap:{weightedLexicalCoverage:1}}]).role,'off');
 assert.equal(planVectorUse(q,[{text:'budget_ms = 80',overlap:{weightedLexicalCoverage:.4}}]).role,'proposal');
 const lexical=compileEvidenceQuery('paper envelope',{}, {enableVector:false});
 assert.equal(planVectorUse(lexical).role,'off');
 assert.equal(assessEvidence(compileEvidenceQuery('PanelBuilder 能不能再快一些'), 'PanelBuilder 使用首屏缓存。').contradiction,false);
});

test('handoff deduplicates evidence without merging different source or pointer namespaces',()=>{
 const slot={id:'hmm-chain',sourceId:'a',ptr:'v4log:papers#seq=2',text:'a'};
 const other={id:'runtime-state',text:'state'};
 const sections=[slot,other];
 assert.deepEqual(reconcileHandoff(sections,[slot]),[other]);
 assert.deepEqual(reconcileHandoff(sections,[],[slot]),[other]);
 assert.deepEqual(reconcileHandoff(sections,[],[],[slot]),[other]);
 for(const different of [{...slot,sourceId:'b'},{...slot,ptr:'log:papers#seq=2'},{...slot,ptr:'v4log:papers#seq=21'}]){
  assert.deepEqual(reconcileHandoff(sections,[different]),sections);
 }
 const selected=[];
 const r=formatReflexTailSection({stage:'L1',verdict:'ambiguous',results:[{ptr:slot.ptr,snippet:'not-visible'}]},{evidenceOut:selected});
 assert.ok(!r.text.includes('not-visible'));
 assert.equal(selected[0].body,false);
});

test('real two-step AgentLoop sees each memory once; no exposure credit for the truncated fourth or a hint',async()=>{
 const dir=fs.mkdtempSync(path.join(tmpdir(),'ion-turn-'));
 const store=new SessionStore(dir);
 try{
  const sid=store.create(dir,'fixture').id;
  const tools=new ToolRegistry();
  tools.register({name:'demo_fetch',description:'offline fixture',parameters:{type:'object',properties:{}},handler:()=> 'ok'});
  const requests=[];let receipt=null;
  const llm={provider:'local',protocol:'openai',model:'test-model',async chatRetry(messages,specs,onDelta,tries,opts){
   requests.push({body:JSON.stringify(messages),tail:opts.runtimeTail.text});
   return requests.length===1?{text:'',toolCalls:[{id:'tool-1',name:'demo_fetch',args:{}}]}:{text:'已整理。',toolCalls:[]};
  }};
  const loop=new AgentLoop({store,llm,tools,config:{huanqi:{processGuard:false},persona:{files:[]},context:{maxTokens:80000}}});
  const items=[1,2,3,4].map(i=>({ptr:'v4log:history#seq='+i,echoSourceId:'books',snippet:'灯塔复核样本'+i}));
  loop.__hmmDispatcher={getLoadedChainBlock:()=>items[0].snippet,getLoadedChainEvidence:()=>({text:items[0].snippet,sourceId:'books',ptr:items[0].ptr})};
  loop.__echoKernel={recall:async()=>({ok:true,traceId:'trace-turn',stage:'L1',verdict:'high',results:items}),
   observeOutcome:o=>{receipt=o;return {observed:true}}};
  store.append(sid,FRAME.USER,{text:'请复查周六的灯塔站开放计划，再用工具核对。'});
  const result=await loop.turn(sid,()=>{},{maxSteps:4,approvedTools:['demo_fetch']});
  assert.equal(result.error,undefined);assert.equal(requests.length,2);
  for(const r of requests) {
   assert.equal(r.body.includes('灯塔复核样本'),false);
   assert.ok(r.tail.includes('分数表示检索匹配度'));
   for(let j=1;j<4;j++)assert.equal(r.tail.split('灯塔复核样本'+j).length,2);
   assert.equal(r.tail.includes('灯塔复核样本4'),false);
  }
  assert.deepEqual(receipt.deliveredIds,items.slice(0,3).map(x=>x.ptr));
 }finally{store.closeAll();fs.rmSync(dir,{recursive:true,force:true});}
});

test('a pointer prefix or an explicit hint cannot count as a delivered body',()=>{
 const card={ptr:'log:library#seq=1',snippet:'',hintOnly:true};
 assert.equal(isMemoryCitedInReply(card,'见 v4log:library#seq=1'),false);
 assert.equal(isMemoryCitedInReply(card,'见 log:library#seq=11'),false);
 assert.equal(isMemoryCitedInReply(card,'见 log:library#seq=1..15'),false);
 assert.equal(isMemoryCitedInReply(card,'见 log:library#seq=1。'),true);
 const lines=[];
 const tail=formatReflexTailSection({stage:'L1',verdict:'high',results:[{...card,snippet:'private payload'}]},{evidenceOut:lines});
 assert.equal(lines[0].body,false);
 assert.ok(!tail.text.includes('private payload'));
});

test('AgentLoop overflow retry commits the accepted cold page once and never rewards a rejected attempt',async()=>{
 for(const repeatFailure of [false,true]){
 const dir=fs.mkdtempSync(path.join(tmpdir(),'ion-retry-'));
 const store=new SessionStore(dir);
 try{
  const sid=store.create(dir,null).id;
  for(let i=1;i<=10;i++){
   store.append(sid,FRAME.USER,{text:'模块排查第 '+i+' 轮：'+'核心架构分析与模块日志详情。'.repeat(12)});
   store.append(sid,FRAME.ASSISTANT,{text:'排查结论第 '+i+' 轮：'+'确认缓存策略与接口契约。'.repeat(12)});
  }
  store.append(sid,FRAME.USER,{text:'请给出最终修复建议'});
  const cfg=structuredClone(DEFAULTS);
  cfg.huanqi={processGuard:false};cfg.context.checkpoint.modelFill=false;
  const req=[],commits=[];let receipt;
  const llm={protocol:'openai',provider:'mock',model:'test-32k',maxTokens:4096,ready:()=>true,
    resolveModelInfo:()=>({id:'test-32k',contextWindow:128000,contextWindowSource:'user'}),
    async chatRetry(messages,specs,delta,n,opts){
      req.push(opts.runtimeTail?.text || '');
      if(req.length===1||repeatFailure)throw Object.assign(new Error('HTTP 400: maximum context length exceeded (context_length_exceeded)'),{status:400});
      return {text:'重试成功',toolCalls:[]};
    }};
  const loop=new AgentLoop({store,llm,tools:new ToolRegistry(),config:cfg});
  const p={sourceId:'east',ptr:'v4log:reading#seq=1',text:'本轮回页内容',tokens:8};
  loop.__echoKernel={
    recall:({generationId})=>({ok:true,traceId:'overflow',stage:'L1',verdict:'high',stagedPageIns:[{...p,generationId}],
     results:[{...p,pagedInFromCold:true},{ptr:'v4log:reading#seq=11',echoSourceId:'west',snippet:'本轮背景'}]}),
    commitPageIns:arg=>{commits.push({n:req.length,ptrs:arg.settlement.committedPageIns.map(p=>p.ptr)});return {committed:true}},
    observeOutcome:o=>{receipt=o;return {observed:true}},
  };
  const result=await loop.turn(sid,()=>{});
  assert.equal(req.length,2,result.error);
  assert.ok(req.every(x=>x.split(p.text).length===2),'page included once on each attempt');
  if(repeatFailure){assert.ok(result.error);assert.equal(receipt,undefined);assert.deepEqual(commits,[]);}
  else {
   assert.equal(result.error,undefined);
   assert.deepEqual(commits,[{n:2,ptrs:[p.ptr]}]);
   assert.deepEqual(receipt.deliveredEvidence,[{ptr:'v4log:reading#seq=11',sourceId:'west'},{ptr:p.ptr,sourceId:'east'}]);
  }
 }finally{store.closeAll();fs.rmSync(dir,{recursive:true,force:true});}
 }
});
