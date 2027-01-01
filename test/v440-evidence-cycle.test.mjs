import assert from 'node:assert/strict';
import test from 'node:test';
import {readFileSync} from 'node:fs';
import {auditOpportunities} from '../src/memory/research/echo-shadow.mjs';
import {createTurnRecheck} from '../src/memory/echo-recheck.mjs';
import {applyHuanqiCompactionFidelityGate as gate} from '../src/agent/context-manager.mjs';
import {inspectExcerpt} from '../src/memory/echo-answer-chain.mjs';

const read=()=>JSON.parse(readFileSync(new URL('../examples/echo-review/synthetic.json',import.meta.url)));
test('R05 R11 R16 R17 R18 R20 exclude induced and protected requests, keep unknown windows',()=>{
  const input=read(),r=auditOpportunities(input);
  assert.equal(r.productionUpdates,0);
  assert.equal(r.preparation.competition.settled,1);
  assert.equal(r.preparation.excluded,1);
  assert.equal(r.preparation.competition.unknown,1);
  assert.equal(r.preparation.forecastCount,1);
  assert.deepEqual(r.preparation.proofs[0].bounds,[3,3]);
  assert.equal(r.preparation.proofs[0].separation,.8);
  assert.deepEqual(r.preparation.proofs[0].split.map(p=>p.credit),[3,1]);
  input.assignments[3].utility=input.assignments[2].utility;
  assert.equal(auditOpportunities(input).reminder.effects[2].delta,0);
  input.assignments[3].observed=false;
  assert.equal(auditOpportunities(input).reminder.effects[2].state,'unidentified');
  input.assignments[3].protected=true;
  assert.equal(auditOpportunities(input).reminder.perArm[3].n,0);
  assert.equal(auditOpportunities(input).reminder.effects[2].state,'unidentified');
});
test('R06 R22 receipt replay does not add votes, newer version replaces old comparison',()=>{
  const input=read();
  input.preparation.push(...Array(100).fill(input.preparation[0]));
  assert.equal(auditOpportunities(input).preparation.competition.settled,1);
  input.preparation.push({...input.preparation[0],revision:2,overhead:6});
  const r=auditOpportunities(input);
  assert(r.preparation.competition.readyShare<.5);
  assert.equal(r.preparation.competition.settled,1);
});
test('R02 versioned list and selected clause travel together across generations',()=>{
  const a={seq:1,type:'user',text:'清单第7版\n1. 拍照留底\n2. 由林岚把收据交给江澄。'};
  const b={seq:2,type:'user',text:'同意 #seq=1 第7版第2条。'};
  const options={sessionId:'test',summaryText:'继续处理交接。'};
  const first=gate({...options,frames:[a,b]});
  assert(first.fidelity.pass);
  assert.match(first.summaryText,/由林岚把收据交给江澄/);
  assert.match(first.summaryText,/同意 #seq=1 第7版第2条/);
  const again=gate({...options,frames:[{type:'summary',seq:3,compactionFidelity:first.fidelity}],opts:{originFrames:[a,b]}});
  assert(again.fidelity.pass);
  assert.deepEqual(again.fidelity.origins.refs,first.fidelity.origins.refs);
  for(const wrong of [{...b,text:b.text.replace('7版','8版')},{...b,text:b.text.replace('2条','3条')},{...b,actorId:'other'}])
    assert.equal(gate({...options,frames:[a,wrong]}).fidelity.pass,false);
});
test('recheck only once within one exposed session; withdraw just the affected line',async()=>{
  const a={sourceId:'s',ptr:'v4log:lab#seq=1',rendered:'A'},b={...a,ptr:'v4log:lab#seq=2',rendered:'B'};
  const pending=new Map([['t',{sessionId:'x',query:'试点月价多少钱？',items:[a,b]}]]);
  const service=createTurnRecheck(pending);
  const ask={traceId:'t',sessionId:'x',ptr:a.ptr,sourceId:a.sourceId,issue:'role'};
  let reads=0;
  const lookup=async(ptr,echoSourceId)=>{reads++;return {ok:true,source:{echoSourceId},ptr,word:{role:'user',text:'初期试点12元，中期18元。'}}};
  assert.equal((await service.recheck(ask,lookup)).code,'NOT_PRESENTED');
  assert(!service.present('t','x',{...a,sourceId:'other'}));
  assert(service.present('t','x',a));
  assert.equal((await service.recheck({...ask,sessionId:'y'},lookup)).code,'NOT_PRESENTED');
  assert.equal((await service.recheck(ask,lookup)).excerpt,'初期试点12元');
  assert.equal((await service.recheck({...ask,issue:'version'},lookup)).code,'REVIEW_BUDGET');
  assert.equal(reads,1);
  assert.equal(service.filterSection('t','x',{text:'header\n A\n B'},[a,b]).text,'header\n B');
  assert.equal(service.filterSection('t','x',{text:'header\n A'},[a]),null);
});
test('do not use a delayed response once the turn ceases to exist',async()=>{
  const row={sourceId:'one',ptr:'v4log:lab#seq=3'};
  const pending=new Map([['t',{sessionId:'s',query:'收据由谁递出？',items:[row]}]]);
  const service=createTurnRecheck(pending);
  service.present('t','s',row);
  const result=await service.recheck({traceId:'t',sessionId:'s',...row,issue:'role'},async()=>{
    pending.clear();
    return {ok:true,source:{echoSourceId:'one'},ptr:row.ptr,word:{role:'user',text:'由甲把收据交给乙。'}};
  });
  assert.equal(result.verdict,'unknown');
});
test('hold generic type-only relocation behind an explicit research option',()=>{
  const source='The event was discussed. '.repeat(20)+'The event costs $35 per ticket.';
  const q='How much did the event cost?';
  assert.equal(inspectExcerpt(q,source,220,{repairTyped:false}).state,'ordinary');
  assert.equal(inspectExcerpt(q,source,220,{repairTyped:true}).repaired,true);
});
