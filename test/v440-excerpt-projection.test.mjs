import test from 'node:test';
import assert from 'node:assert/strict';
import { compileAnswerInheritance, evaluateAnswerInheritance } from '../src/memory/echo-information-inheritance.mjs';
import { inspectExcerpt, reviewDelivery } from '../src/memory/echo-answer-chain.mjs';
import { formatReflexTailSection } from '../src/memory/echo-kernel.mjs';

test('a projected topic cannot inherit the rest of a sentence by proximity alone',()=>{
  for(const [q,v,h]of[
    ['Which team directed the harbor documentary?', 'The harbor is quiet today.', 'The sound team directed the harbor documentary.'],
    ['Who illustrated the atlas?', 'The archive closes at noon.', 'Lee illustrated the atlas.'],
    ['Who signed the report?', 'The report is on display.', 'The clerk signed the report.'],
    ['哪个小组制作了海湾短片？','海湾今天风和日丽。','摄影小组制作了海湾短片。'],
    ['哪位导演拍摄了海岛纪录片？','灯光组正在彩排。','林冉导演拍摄了海岛纪录片。'],
  ]){
    const full=v+' '+h;
    const check=evaluateAnswerInheritance(q,v,full);
    assert.equal(check.reason,'projection',q);
    assert.equal(check.eligibleMass,0);
    assert.equal(compileAnswerInheritance(q).inspect(full,full).state,'defer',q);
    assert.equal(inspectExcerpt(q,full,v.length).reason,'projection',q);
    const signal=reviewDelivery(q,[{ptr:'p',sourceId:'s',snippet:v}],{limit:v.length,
      lookup:()=>({ptr:'p',sourceId:'s',text:full})});
    assert.equal(signal.items[0].answerCaution,'projection');
    assert.equal(signal.items[0].snippet,v);
    assert.equal(signal.items[0].ptr,'p');
    assert.equal(signal.report.held,0);
    assert.equal(signal.report.advisories.projection,1);
  }
});

test('independent evidence survives compression and lookup never imports a foreign record',()=>{
  for(const [q,v,h]of[
    ['Who illustrated the atlas?', 'The first drafts were by Nora.', 'Nora illustrated the atlas.'],
    ['Who approved the site?', 'Jo signed the plan.', 'The plan was then approved for the site.'],
    ['Who approved the site?', 'Jo approved the site.', 'A lawyer documented the decision.'],
    ['When was a concert held?', 'December 2018.', 'An outdoor concert was held.'],
    ['Who left?', 'The team broke camp.', 'A storm approached.'],
    ['Which exhibition reopened?', 'The blue exhibition reopened.', 'The exhibition was rebuilt.'],
    ['谁拍摄了音乐短片？','短片作者是林冉。','林冉在海湾拍摄了音乐短片。'],
    ['请保留原话，哪些人发现了故障？','气温降低。','讨论过故障的发现者。'],
  ])assert.equal(compileAnswerInheritance(q).inspect(v,v+' '+h).state,'defer',q);
  const q='Who signed the report?',v='The report is on display.',h=' The clerk signed the report.';
  const row={ptr:'p',sourceId:'s',snippet:v};
  for(const options of [
    {lookup:()=>({ptr:'p',sourceId:'other',text:v+h})},
    {lookup:()=>({ptr:'other',sourceId:'s',text:v+h})},
    {lookup:()=>({ptr:'p',sourceId:'s',text:v+h}),verifyPremise:false},
    {lookup:()=>({ptr:'p',sourceId:'s',text:h+v})},
  ])assert.deepEqual(reviewDelivery(q,[row],{limit:v.length,...options}).items,[row]);
});

test('contrary statements and proposals can correct a premise; the body is flagged and counted',()=>{
  for(const [q,source] of [
    ['Which documents did Jo sign?', 'Jo did not sign the permits.'],
    ['Who approved the proposal?', 'The board would approve the proposal if funding arrived.'],
    ['美术馆何时开业？','美术馆预计2028年开业。'],
  ]){
    const original={ptr:'v4log:demo#seq=1',echoSourceId:'fixture',score:.96,snippet:source};
    const {items,report}=reviewDelivery(q,[original]);
    assert.equal(report.held,0,q);
    assert.ok(items[0].answerCaution,q);
    const evidenceOut=[];
    const result=formatReflexTailSection({results:items,verdict:'high',stage:'L1',ms:1,confidence:.9},{evidenceOut});
    assert.equal(evidenceOut[0].body,true);
    assert.ok(result.text.includes(source));
    assert.match(result.text,/待核实/);
    assert.deepEqual(reviewDelivery(q,[original],{verifyPremise:false}).items,[original]);
  }
});

test('maximal support considers independent alternatives and all tied carriers',()=>{
  const q='Who signed the harbor contract for the festival?';
  const prefix='Festival volunteers arrived. ';
  const x='The harbor contract was signed today.';
  const y='The festival organizers received the contract.';
  const z='The volunteers signed the contract for the festival.';
  function check(...parts){
    return compileAnswerInheritance(q).inspect(prefix,prefix+parts.join(' ')).reason;
  }
  assert.equal(check(x,y),'projection');
  assert.equal(check(y,x),'projection');
  assert.equal(check(y,x,x),'projection');
  assert.equal(check(x,z),null);
  assert.equal(check(z,x),null);
  assert.equal(check(x,y,'Festival volunteers received the contract.'),null);
  assert.equal(check(x),null); // festival is exclusive to the visible window
  assert.equal(check(x,y,'The volunteers signed the harbor contract today.'),null);
});
test('an unobserved suffix, a clipped structured request or a literal original is never fabricated',()=>{
  const q='Who helped with the festival budget?';
  const text='The festival is open. Another team helped with the festival budget.';
  const first='The festival is open.';
  assert.equal(compileAnswerInheritance(q).inspect(first).reason,null);
  assert.equal(compileAnswerInheritance(q).inspect(first,'Unrelated. '+text).reason,null);
  assert.equal(compileAnswerInheritance(q,{enabled:false}).inspect(first,text).reason,null);
  assert.equal(compileAnswerInheritance('Quote the original: '+q).inspect(first,text).reason,null);
  const late={ptr:'p',sourceId:'s',snippet:first,pagedInFromCold:true};
  const {items}=reviewDelivery(q,[late],{limit:first.length,lookup:()=>({...late,text})});
  assert.deepEqual(items,[late]);
});
