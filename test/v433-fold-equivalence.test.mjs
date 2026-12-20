import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {selectFramesToFoldToVctx,resolveFoldedFrame} from '../src/vctx/huanqi-math-packer.mjs';

// Independent, intentionally exhaustive oracle. Features in this fixture are
// unique per frame. Visit survivors in the same order as the contract.
function oracle(frames, budget, preserve) {
  const head = frames.slice(0,preserve);
  const tail = frames.slice(preserve);
  const folded = [];
  let used = frames.reduce((t,f)=>t+f.cost,0);
  while (used > budget) {
    let best;
    for (const f of tail) {
      const saved = f.cost-f.pointerTokenCost;
      if (saved<=0 || f.ptr == null || f.locked || f.activeTool || f.highSurprise || f.unsettledDecision || !f.foldable) continue;
      const rest = [...tail,...head].filter(o=>o!==f);
      let loss=0;
      for (const x of f.features) {
        let v=0;
        for (const o of rest) v=Math.min(1,v+(o.features.find(u=>u.key===x.key)?.amount??0));
        loss+=x.weight*(Math.min(1,v+x.amount)-v);
      }
      if (!rest.some(o=>o.id===f.id)) loss+=f.privateValue;
      loss=f.conditionalInfoGain??loss;
      const score=loss/saved;
      if (!best || score<best.score || (score===best.score && (loss<best.loss || (loss===best.loss && f.ptr<best.f.ptr)))) {
        best={f,loss,score,saved};
      }
    }
    if (!best) break;
    tail.splice(tail.indexOf(best.f),1);
    used-=best.saved;
    folded.push(best);
  }
  return {used,kept:[...head,...tail],folded};
}

test('VCTX preserves exhaustive density order with duplicate objects, shared IDs, fractions and protected prefix',()=>{
  let seed=487327;
  const rand=n=>((seed=(Math.imul(seed,1664525)+1013904223)>>>0)>>>8)%n;
  for(let run=0;run<420;run++){
    const list=[];
    const n=3+rand(22);
    for(let i=0;i<n;i++){
      if(i>0 && rand(9)===0){list.push(list[rand(i)]);continue;}
      const f={
        ptr:rand(17)===0?null:'row'+rand(15),text:'参考片段🙂'+i,cost:1+rand(11),
        pointerTokenCost:rand(4),id:'id'+rand(9),privateValue:rand(10)/10,
        features:Array.from({length:rand(7)},(_,key)=>({
          key:String((key+i)%9),amount:run%2 ? [0,.1,.33,.001,.7,1,2][rand(7)]:rand(3),weight:rand(8)/7,
        })),
        activeTool:rand(19)===0,foldable:rand(21)!==0,highSurprise:rand(27)===0,
        unsettledDecision:rand(25)===0,locked:rand(15)===0,
      };
      if(rand(5)===0)f.conditionalInfoGain=rand(9)/5;
      list.push(f);
    }
    const budget=rand(7*n),p=rand(5)%n;
    const truth=oracle(list,budget,p);
    const out=selectFramesToFoldToVctx(list,budget,{preservePrefixCount:p});
    assert.deepEqual(out.keptFrames,truth.kept,'survivors run '+run);
    assert.deepEqual(out.foldedFrames.map(x=>[x.pointer,x.conditionalMutualInformation]),
      truth.folded.map(x=>[x.f.ptr,x.loss]),'order run '+run);
    assert.equal(out.usedTokens,truth.used);
    assert.equal(out.budgetSatisfied,truth.used<=budget);
    assert.equal(out.blockedFrames.length,truth.used<=budget?0:truth.kept.length-p);
    for(const [i,d] of out.foldedFrames.entries()){
      const bytes=Buffer.from(truth.folded[i].f.text);
      assert.deepEqual(resolveFoldedFrame(d,()=>bytes),bytes);
      assert.equal(d.byteLength,bytes.length);
    }
  }
});

test('VCTX checks every eligible digest before choosing, including non-saving pointers',()=>{
  const a={ptr:'a',text:'a',cost:7};
  const b={ptr:'b',text:'b',cost:1,sha256:createHash('sha256').update('c').digest('hex')};
  assert.throws(()=>selectFramesToFoldToVctx([a,b],3),/digest mismatch/);
  assert.equal(selectFramesToFoldToVctx([a,b],10).usedTokens,8);
});
