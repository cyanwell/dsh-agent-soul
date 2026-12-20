import {test} from 'node:test';
import {comparePaired} from '../benchmarks/v4/cn-ecosystem/echo-route-paired.mjs';
import {gradeStd} from '../benchmarks/v4/cn-ecosystem/run-echo-v432-elastic-bench.mjs';
import assert from 'node:assert/strict';
import {compileQueryCoverage,scoreQueryCoverage,extractInformationUnits,auditHuanqiCompression} from '../src/memory/echo-information-inheritance.mjs';
import {compileDeliveryRequirement,missingDeliveryEvidence,answerRequirement,compileSelectors,checkSelectors,compileEvidenceQuery,planVectorUse} from '../src/memory/echo-evidence-policy.mjs';
import {speakerEvidence,conflictingSpeaker} from '../src/memory/echo-speaker-evidence.mjs';
import {classifyQueryIntent,evaluateTextOverlap,fuseHybridCandidates,evaluateCragGate} from '../src/db/echo-hybrid-search.mjs';

function inspect(q,docs) {
  const intent=classifyQueryIntent(q);
  const ftsItems=docs.map((text,i)=>({key:'key-'+i,ptr:'log:field#seq='+(i+11),text,overlap:evaluateTextOverlap(text,intent),bm25:-1}));
  const evidencePlan=planVectorUse(compileEvidenceQuery(q,intent),ftsItems);
  const candidates=fuseHybridCandidates({query:q,intent,ftsItems,evidencePlan});
  const gate=evaluateCragGate({query:q,intent,candidates,evidenceRoute:evidencePlan.route});
  return {gate,candidates};
}
test('separate speakers keep first-person ownership in labeled turns',()=>{
  for(const [q,f,ok] of [
    ['林夏的登山鞋在哪里？','乔木：我的登山鞋放在玄关。\n林夏：我今天去散步。','乔木：今天去散步。\n林夏：我的登山鞋放在书架下。'],
    ['Where is Viola’s telescope?', 'Claire: My telescope is in my attic.\nViola: Cool, thank you!', 'Claire: Nice!\nViola: My telescope is in my car.'],
  ]) {
    const signals=speakerEvidence(q,[f,ok]);
    assert.ok(conflictingSpeaker([signals[0]]),q);
    assert.equal(conflictingSpeaker(signals),false);
    assert.equal(inspect(q,[f]).gate.abstained,true);
    assert.equal(inspect(q,[ok]).gate.abstained,false);
  }
  assert.deepEqual(speakerEvidence('What did Nora and Ruth both say?', ['Nora: Nice.\nRuth: Me too.']),[]);
  assert.deepEqual(speakerEvidence('Where is Violet?', ['Topic: garden']),[]);
});
test('same-unit, version and sequence references guard against nearby but incorrect evidence',()=>{
  for(const [q,right,wrong] of [
    ['工作室 64GB 的剪辑机配置？','工作室的剪辑机 64 GB','工作室的剪辑机 16GB'],
    ['Which files changed in v9.10.1?', 'v9.10.1 changes', 'v9.10.10 changes'],
    ['log:studio#seq=15 具体说了什么？', {ptr:'log:studio#seq=15'},{ptr:'log:studio#seq=151'}],
    ['How full is my 25-liter tank?', '25 litres of water','45-liter tank'],
  ]) {
    const refs=compileSelectors(q);
    assert.ok(refs.length,q);
    assert.equal(checkSelectors(refs,right).matched,1,q);
    assert.equal(checkSelectors(refs,wrong).conflict,1,q);
  }
  assert.deepEqual(compileSelectors('对比 v2.0 和 v2.1'),[]);
  assert.deepEqual(compileSelectors('大于 24 GB 的电脑'),[]);
  assert.equal(inspect('工作室 64GB 的剪辑机配置？',['工作室 16GB 的剪辑机配置。']).gate.abstained,true);
});
test('raw and prepared asymmetric coverage agree on arbitrary repeated text',()=>{
 for(const q of ['启用小夜灯','改为 19:20 签到','V9_PATCH 优先级','What did I change?','']){
   for (const skipReverse of [true,false]){
     const opts={skipReverse,neutralQueryPropositions:false};
     const score=compileQueryCoverage(q,opts);
     for(const doc of ['19:30 输入。','请勿启用小夜灯。','What I changed was V9_PATCH.','',q]){
       assert.deepEqual(score(doc),scoreQueryCoverage(q,doc,opts));
     }
   }
 }
});
test('unlabeled questions and duplicate pointers cannot manufacture recall',()=>{
 const questions=[{id:'a'},{id:'b'}];
 const results=[{queryId:'a',hits:[{id:'x'},{id:'x'}]},{queryId:'b',hits:[{id:'junk'}]}];
 const metrics=gradeStd(questions,{results},new Map(),{
   goldSetFn:q=>q.id==='a'?new Set(['x','y']):new Set(),
   isAbstainFn:()=>false,k:5,
 });
 assert.equal(metrics.recallAtK,.25);
 assert.equal(metrics.missingReferenceCount,1);
 assert.equal(metrics.labeledRecallAtK,.5);
});
test('typed time roles survive compaction independently of token overlap',()=>{
  const original='蓝湾放映会签到 19:20，开场 19:30。';
  const swapped='签到 19:30，开场 19:20。';
  const result=auditHuanqiCompression(original,swapped);
  assert.equal(result.pass,false);
  assert.equal(result.hardPinnedPassed,false);
  assert.ok(result.reasons.some(x=>x.startsWith('conflicts_detected:2>')));
  assert.equal(auditHuanqiCompression(original,'签到 19:20，开场 19:30。').hardPinnedPassed,true);
});

test('receipt truth follows the named operation, headers do not create time or path atoms',()=>{
  const bad='ok=false | phase=run | err=tool "delta" timed out';
  const alsoBad='ok=false | phase=run | err=tool "omega" timed out';
  const good='ok=true | phase=run | tool "delta" finished';
  const conflicts=(a,b)=>auditHuanqiCompression(a,b).reasons.some(x=>x.startsWith('conflicts_detected:'));
  assert.equal(conflicts(bad,alsoBad),false);
  assert.equal(conflicts(bad,good),true);
  const getUnits=t=>{const x=extractInformationUnits(t);return x.units||x;};
  const counters=getUnits('turn=1 step=1 msgs=2');
  assert.deepEqual(counters.map(c=>c.key).sort(),['metric:msgs:2','metric:step:1','metric:turn:1']);
  assert.ok(!getUnits('L1-4/4 153B/1L').some(c=>c.type==='path'));
});

test('a topic match cannot promote an unsupported answer to the automatic context',()=>{
 const scenarios=[
  ["白露茶会几点签到？","白露茶会 17:15 签到，17:45 开场。","白露茶会只公布了开场时间 17:45。"],
  ["早班车几点出发？","早班车 8:05 从南门出发。","早班车到达时间是 10:05，出发前请集合。"],
  ["蓝湾放映会几点开场？","蓝湾放映会开场时间是晚上七点半。","蓝湾放映会 19:20 签到。"],
  ["When does the Ridge Parade start?","The Ridge Parade starts at 8:45 in the morning.","The Ridge Parade ends at 11:30. Remember the start gate."],
  ["星野讲座几点开始？","星野讲座开始时间已取消，等待另行通知。","星野讲座几点开始？"],
  ["明天月桥排练几点截止？","明天月桥排练截止 18:40。","[2036-07-21 18:40] 讨论明天月桥排练截止时间。"],
  ["北门画展门票多少钱？","北门画展门票 45 元一张。","北门画展门票钱在服务台交。"],
  ["How much did the linen jacket cost?","The linen jacket cost 50 dollars.","I talked about the linen jacket cost with my friend."],
  ["图集导出器的版本号是多少？","图集导出器当前版本号是 v2.7.8。","图集导出器的版本号请在设置里查看。"],
  ["海岛音频服务监听哪个端口？","海岛音频服务监听端口 8751。","海岛音频服务监听端口在配置表里。"],
  ["Which port does CascadeGateway listen on?","CascadeGateway listens on port 8050.","The CascadeGateway port configuration is stored on disk."],
  ["Which version of MarbleToolkit powers the project?","The project uses MarbleToolkit version 8.4.2.","The project needs a supported version of MarbleToolkit."],
  ["边境巡展一共多少天？","边境巡展一共二十天。","边境巡展按天气调整方案。"],
  ["How many violin lessons did I take?","I took twelve violin lessons.","I took violin lessons."],
  ["Which year did Westline Observatory open?","Westline Observatory opened in 2011.","Westline Observatory is open to guests."],
  ["How long was the Maple Creek workshop?","The Maple Creek workshop lasted three hours.","The Maple Creek workshop was held at the library."],
  ["白星画廊哪一天闭馆？","白星画廊每周二闭馆。","白星画廊闭馆前发了提醒。"],
  ["蓝湾放映会几点签到？","签到时间尚未确定，蓝湾放映会主办方会发通知。","蓝湾放映会的签到处在前台。"],
  ["书海项目是哪年上线的？","书海项目是 2023 年上线的。","书海项目已经顺利上线了。"],
  ["飞鲸系统现在用的版本号是什么？","飞鲸系统版本号是 4.3.8。","飞鲸系统现在用的版本号是什么？"]
 ];
 for(const [q,reference,nearby] of scenarios) {
   const yes=answerRequirement(q,reference);
   const no=answerRequirement(q,nearby);
   assert.ok(yes && yes.state!=='missing',q);
   assert.equal(no?.state,'missing',q);
   const exact=inspect(q,[reference]).gate;
   const weak=inspect(q,[nearby]).gate;
   assert.equal(exact.verdict,'high',q);
   assert.notEqual(weak.verdict,'high',q);
   if (!weak.abstained) assert.equal(weak.needsVerification,true,q);
 }
 for(const [query,text,present] of [
   ['What time did the concert end?','The concert started at 10 p.m.',false],
   ['How many sculptures did Mira sell?','Mira sold twenty-four sculptures.',true],
   ['How many sculptures did Mira sell?','Her room is at 28 Hillside Drive. She displayed sculptures.',false],
   ['会场有多少张座位？','去年三月会场更换了座位。',false],
   ['沙滩电影节几点散场？','沙滩电影节 18:40 入场后等待散场安排。',false],
   ['港口音乐节几号开始？','港口音乐节 6 月 2 日开始。',true],
   ['When did the hiking trip happen?', 'We went hiking last summer.',true],
 ]) assert.equal(answerRequirement(query,text)?.state!=='missing',present,query);
 assert.equal(answerRequirement('看看原文中问过的“几点签到？”','没有时间'),null);
 assert.equal(answerRequirement('这里有几点意见。','没有时间'),null);
 assert.equal(answerRequirement('我有几个朋友。','没有时间'),null);
 // A computed interval can have two pieces of supporting evidence.
 assert.equal(answerRequirement('How many days between the trip and my move?', 'We travelled in May.'),null);
 assert.equal(answerRequirement('从立项到首映间隔多久？','去年 3 月立项。'),null);
 assert.equal(answerRequirement('What year did it open?', 'The museum opened last year.')?.state,'witness');
});

test('non-locating method qualifiers preserve semantic search only for ambiguous long passages',()=>{
 const docs=Array.from({length:4},()=>({text:'An example of a long paragraph about the same subject. '.repeat(19)}));
 const plan=(q,records=docs)=>planVectorUse(compileEvidenceQuery(q,classifyQueryIntent(q)),records);
 const q='How can I fit the pieces without a grid?';
 assert.equal(plan(q).reason,'long-context-ambiguity');
 assert.equal(plan(q).constrained,true);
 assert.equal(plan(q,docs.slice(0,2)).role,'proposal');
 for (const hard of ['How do I work without approval?', 'Do not release without approval', '禁止自动付款，如何处理？',
                     'How do I open v2.3 without another tool?']) {
   assert.notEqual(plan(hard).role,'hybrid',hard);
 }
});

test('focused budget needs a scoped lexical anchor and respects explicit requests',()=>{
 const q='Where does Amelia keep her maps?';
 const rows=[{text:'Amelia keeps maps in her bag.',overlap:{weightedLexicalCoverage:.6}}];
 const plan=(opts={},items=rows)=>planVectorUse(compileEvidenceQuery(q,{}, {evidenceRoute:'adaptive',...opts}),items,[],{vectorBudget:'focused',...opts});
 assert.equal(plan({vectorBudget:'normal'}).role,'proposal');
 assert.equal(plan().reason,'named-subject-budget');
 assert.equal(plan().role,'off');
 assert.equal(plan({evidenceRoute:'proposal'}).role,'proposal');
 assert.equal(plan({forceDeep:true}).role,'hybrid');
 assert.equal(plan({preserveSemanticSearch:true}).role,'hybrid');
 assert.equal(plan({},[]).role,'hybrid');
 assert.equal(plan({},[{...rows[0],superseded:true}]).role,'hybrid');
 assert.equal(plan({},Array(3).fill({...rows[0],text:rows[0].text.repeat(32)})).role,'hybrid');
});

test('an automatic excerpt must carry the evidence itself, even when the whole page scored highly',()=>{
 const q='Which paintings did Nadia display at the gallery?';
 const req=compileDeliveryRequirement(q);
 const local='Nadia displayed three paintings at the gallery, including Lake and Tides.';
 const elsewhere='Nadia was invited to visit the gallery. '.repeat(6);
 const check=(text,p={sourceLength:1400})=>missingDeliveryEvidence(req,text,p);
 assert.ok(check(elsewhere));
 assert.ok(check(q));
 assert.ok(check(elsewhere,{dispersed:true}));
 assert.equal(check(local),false);
 assert.equal(check(elsewhere,{sourceLength:120}),false);
 const show=compileDeliveryRequirement('哪种乐器在放映会开场表演？');
 assert.ok(missingDeliveryEvidence(show,'放映会开场 19:30，有一段表演。'));
 assert.equal(missingDeliveryEvidence(show,'放映会开场演奏的乐器是小提琴。'),false);
 assert.ok(missingDeliveryEvidence(compileDeliveryRequirement('几点签到？'),'开场 19:30。'));
 assert.equal(compileDeliveryRequirement('原文里当时问了什么？'),null);
});

test('paired route audit preserves conversation clusters and never scores missing labels',()=>{
 const row=(id,cluster,recall)=>({id,cluster,recall,mrr:recall??0,unanswerable:false,abstained:false});
 const a=[row('x','a',0),row('y','a',0),row('z','b',1),row('u','b',null)];
 const b=[row('z','b',0),row('y','a',1),row('u','b',null),row('x','a',1)];
 const r=comparePaired(a,b,{draws:1000});
 assert.equal(r.positive,4);
 assert.equal(r.missing,1);
 assert.equal(r.recall.delta,.25);
 assert.equal(r.explicitRecall.after,.6666667);
 assert.deepEqual(r.recall.ci95,[-.5,1]);
 assert.equal(r.recall.clusters,2);
 assert.equal(r.abstainOnMissing,null);
 assert.deepEqual(r,comparePaired(a.slice().reverse(),b,{draws:1000}));
 assert.throws(()=>comparePaired(a,[...b.slice(0,3),b[0]]),/duplicate/);
 assert.throws(()=>comparePaired(a,[...b.slice(0,3),row('x','b',1)]),/Unpaired/);
 assert.equal(comparePaired(a.slice(0,2),b.filter(q=>q.cluster==='a')).recall.ci95,null);
});
