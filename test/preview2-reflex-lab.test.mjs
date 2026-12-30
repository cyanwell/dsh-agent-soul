import test from 'node:test';
import assert from 'node:assert/strict';
import {open,encode,bits,fitSketch,eligibleTier} from '../benchmarks/decathlon/season2/erb1.mjs';
const epoch=5n,rotation=8n;
const query=new Uint32Array(8);
const opts={revision:epoch,frame:rotation};
const row=(id,n,flags=0)=>({id,words:Uint32Array.from([n,0,0,0,0,0,0,0]),flags});
test('L0 and L1 keep 64 byte stride. Exact lexical-only rows must not masquerade as perfect vectors',()=>{
 for(const tier of [0,1]){
  const lock=tier===0;
  const rows=[row(2,7,lock?bits.LOCK:0),row(1,0,bits.LEXICAL),row(0,0,bits.SUPERSEDED),{...row(3,0),untilDay:7}];
  const s=encode(rows,{tier,epoch,rotation,pinned:Number(lock)});
  assert.equal(s.length,64*5);
  const view=open(s,{tier,epoch,rotation});
  assert.deepEqual(view.query(query,{...opts,day:7}),[{id:2,distance:3}]);
  assert.equal(view.query(query,{...opts,day:6})[0].id,3);
  assert.throws(()=>view.query(query,{...opts,axes:2}));
 }
});
test('Cold vector-only stream is 32 bytes per item, ID and retirement columns use another 6',()=>{
 const meta={tier:2,rotation,epoch};
 const units=Array.from({length:400},(_,i)=>row(399-i,i%5));
 const blob=encode(units,meta);
 assert.equal(blob.length,64+38*units.length);
 const cache=open(blob,meta);
 assert.equal(cache.query(query,opts).length,256);
 const matches=cache.query(query,{...opts,k:2});
 assert.deepEqual(matches.map(x=>x.id),[4,9]);
 assert.equal(cache.retire(4),true);
 assert.equal(cache.retire(4),false);
 assert.equal(cache.query(query,opts)[0].id,9);
 assert.throws(()=>cache.query(query,{...opts,revision:epoch+1n}));
 assert.equal(cache.needsRebuild(),false);
 for(let i=0;i<61;i++)cache.retire(i);
 assert.equal(cache.needsRebuild(),true);
 const corrupt=Buffer.from(blob);corrupt[65]^=1;
 assert.throws(()=>open(corrupt,meta));assert.throws(()=>open(blob,{...meta,rotation:1000n}));
 assert.throws(()=>open(blob.subarray(0,94),meta));
 assert.throws(()=>encode([row(0,3),row(0,0)],meta));
});
test('Only true axis-native rows may be masked. No implicit center-free fallback',()=>{
 assert.throws(()=>fitSketch([query],'model'));
 assert.equal(eligibleTier({tier:'L0_reflex',fitness:.7,missStreak:0}),0);
 assert.equal(eligibleTier({tier:'L0_reflex',fitness:1,missStreak:3}),2);
 const native=encode([row(33,1,bits.NATIVE)],{mode:2,tier:2,rotation,epoch});
 const v=open(native,{tier:2,rotation,epoch});
 assert.equal(v.query(query,{...opts,axes:2})[0].distance,0);
 assert.equal(v.query(query,{...opts,axes:1})[0].distance,1);
});
