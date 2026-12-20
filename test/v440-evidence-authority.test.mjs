import test from 'node:test';
import assert from 'node:assert/strict';
import {reviewDelivery} from '../src/memory/echo-answer-chain.mjs';
import {compileAnswerInheritance} from '../src/memory/echo-information-inheritance.mjs';
import {formatReflexTailSection} from '../src/memory/echo-kernel.mjs';
import {renderRecallReceipt} from '../src/web/shared/echo-v3-observatory.js';

const examples=[
  ['When was the station founded?','The station closed in 2012.'],
  ['When was the station founded?','The station was established in 1999.'],
  ['Who founded North School?', 'North School founded a company.'],
  ['Who bought Amber Lane?', 'A musician bought Amber Lane.'],
  ['Who won the Spring Cup?', 'A guard won the Spring Shield. The Lion Cup closed in May.'],
  ['Which route takes 2 hours?', 'Tram 2 takes 2 minutes.'],
  ['Who approved the application?', 'The committee would approve the application if costs fell.'],
  ['Who did not sign?', 'Lin signed.'],
  ['What work predated 1920?', 'The book was published in 2010.'],
  ['哪个小组在东门集合？','西门集合的是舞蹈组。'],
  ['哪一届展会在2019年举行？','首届展会在2018年举行。'],
  ['海湾设计院何时成立？','海湾设计院在2020年关闭。'],
  ['谁拟采购新设备？','工作室已登记。'],
];
const row=(snip,i)=>({key:'r'+i,ptr:'v4log:review#seq=4',echoSourceId:'set-'+i,score:1-i/10,
                       snippet:snip,text:snip,rawScore:.03-i/1000});
function outcome(query,items,opts){
  const d=reviewDelivery(query,items,opts);
  const evidenceOut=[];
  const receipt=formatReflexTailSection({results:d.items,verdict:'high',stage:'L1'}, {evidenceOut});
  const facts=d.items.map(it=>({ptr:it.ptr,src:it.echoSourceId,score:it.score,raw:it.rawScore,
    hint:it.hintOnly,text:it.text,snippet:it.snippet}));
  return {d,body:receipt.text,
    invariant:{facts,receipts:evidenceOut.map(({ptr,sourceId,body,rendered})=>[ptr,sourceId,body,rendered.split(': ').at(-1)])}};
}

test('changing graph analysis cannot remove an ordinary record, change rank, or credit a pointer as a body',()=>{
  let cautions=0;
  for(const [q] of examples)for(const [,a]of examples)for(const [,b]of examples){
    const input=[row(a,0),row(b,1),{...row('not visible',2),hintOnly:true}];
    const saved=structuredClone(input);
    const ref=outcome(q,input,{verifyPremise:false});
    const now=outcome(q,input,{answerGuard:'review'});
    assert.deepEqual(now.invariant,ref.invariant,q);
    assert.deepEqual(saved,input);
    assert.equal(now.invariant.receipts.at(-1)[2],false);
    if(now.d.items.some(it=>it.answerCaution)){
      cautions++;
      assert.match(now.body,/待核实/);
    }
  }
  assert(cautions>0);
});

test('the normal policy preserves direct access and makes uncertainty visible in the web receipt',()=>{
  const [q,body]=examples[0];
  const {d}=outcome(q,[row(body,0)],{answerGuard:'review'});
  assert.equal(d.report.held,0);
  assert.equal(d.items[0].answerCaution,'event');
  assert.equal(compileAnswerInheritance(q,{guard:'review'}).inspect(body).deliveryCeiling,0);
  const markup=renderRecallReceipt({stage:'L1',verdict:'high',results:d.items},s=>String(s));
  for(const word of ['已找到原文，部分关系待核实','核对原文','事件',body,'v4log:review#seq=4'])assert(markup.includes(word));
  const strict=reviewDelivery(q,[row(body,0)],{answerGuard:'experimental'});
  assert.equal(strict.items[0].hintOnly,true);
  assert.equal(strict.items[0].snippet,undefined);
});
test('an existing role conflict remains unresolved under the review policy',()=>{
  const {items}=reviewDelivery('试点月价多少？',[row('试点月价12元。',0),row('试点月价9元。',1)],{answerGuard:'review'});
  assert(items.every(it=>it.hintOnly&&!it.text&&!it.snippet));
});
