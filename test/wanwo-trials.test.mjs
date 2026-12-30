import test from 'node:test';
import assert from 'node:assert/strict';
import {contrast,evaluateTrialBlocks,pairedRetentionLoss} from '../src/harness/wanwo-trials.mjs';
import {reviewEvolution} from '../src/harness/wanwo-workflow.mjs';

const set=(modify={})=>Array.from({length:120},(_,i)=>({
  cluster:'b'+i,S:.25,h:0,D_F:.25,D_T:.25,I:.25,A:.25,J:.25,J_plus:.25,A_K:.25,...modify,
}));

test('Retention remains paired, losses cannot be offset by unrelated gains',()=>{
  assert.equal(pairedRetentionLoss([[1,0],[0,1]]),.5);
  assert.equal(contrast(Array(84).fill(0),-.05).passed,false);
  assert.equal(contrast(Array(85).fill(0),-.05).passed,true);
  assert.throws(()=>pairedRetentionLoss([]));
  for(const bad of [NaN,Infinity,-2,null,undefined,'0',true])assert.throws(()=>contrast([bad],0));
  assert.throws(()=>contrast([0],-1));
});
test('A failed gate limits the claim even with strong downstream metrics',()=>{
  for(const [diff,high] of [[{h:.25},'NONE'],[{D_T:-1},'G1'],[{A:-.05},'G2'],[{J_plus:-.05},'G3'],[{},'G4']]){
    const out=evaluateTrialBlocks({blocks:set(diff)});
    assert.equal(out.highestPassedGate,high);
    assert.equal(out.status,'provisional');assert.equal(out.applied,false);
    assert.equal(out.grantsPermission,false);assert.equal(out.autoPublish,false);
    if(high!=='G4')assert(out.gates.slice(out.gates.findIndex(g=>!g.passed)+1).every(g=>g.state==='blocked'));
  }
  const partial=evaluateTrialBlocks({blocks:set().map(({cluster,S,h})=>({cluster,S,h}))});
  assert.equal(partial.highestPassedGate,'G1');assert.equal(partial.gates[1].state,'missing');
});
test('Missing infrastructure stays in the denominator and a repeated group never counts twice',()=>{
  const base={cluster:'Ａ01',S:.5,h:0};
  const missing={cluster:'b',infra_missing:true};
  const out=evaluateTrialBlocks({blocks:[base,missing]});
  assert.equal(out.gates[0].metrics.S.mean,-.25);
  assert.equal(out.missing,1);assert.equal(out.count,2);
  assert(!JSON.stringify(out).includes(base.cluster));
  for(const blocks of [[],[base,{...base,cluster:'a01 '}],[{...missing,h:0}],[{...base,h:-1}],
     [{...base,rawText:'private'}],[{...base,D_T:NaN}],Array(4097).fill(missing)])
    assert.throws(()=>evaluateTrialBlocks({blocks}));
});
test('A broken blind, self-review or shared state invalidates the whole study',()=>{
  for(const key of ['changed_denominator','broken_blinding','same_family_self_judge','cross_arm_state',
    'scorer_drift','unauthorized_intervention','mutable_test_suite','leakage','invalid_judge']){
    const out=evaluateTrialBlocks({blocks:set(),integrity:{[key]:true}});
    assert.equal(out.status,'invalid');assert.deepEqual(out.gates,[]);
  }
  for(const [author,reviewer] of [['Ａ','a'],['  ','other'],[{},'other']]){
    assert(reviewEvolution({author,reviewer}).reasons.includes('INDEPENDENT_REVIEW_REQUIRED'));
  }
});
