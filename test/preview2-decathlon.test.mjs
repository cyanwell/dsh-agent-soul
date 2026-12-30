import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {generate,sha} from '../benchmarks/decathlon/season2/generate.mjs';
import {spec,canonicalEvidence,proofComplete,correctTuple,grade,renderTask} from '../benchmarks/decathlon/season2/rules.mjs';
import {bootstrap,compareRows,modelReceipt} from '../benchmarks/decathlon/season2/score.mjs';
const sample=generate({rooms:2,seed:'independent-unit-test-only-9'});
test('One primary configuration per project, matched answer model and independent named controls',()=>{
 const data=JSON.parse(readFileSync(new URL('../benchmarks/decathlon/season2/registry.json',import.meta.url),'utf8'));
 assert.equal(data.length,37);
 assert.equal(new Set(data.filter(x=>x.group==='main').map(x=>x.repo)).size,25);
 assert.deepEqual(data.map(x=>x.id),[...spec.activeArms,...spec.additionalModes]);
 assert.deepEqual(spec.weights,new Array(10).fill(10));
 assert.equal(data.filter(x=>x.group==='control').length,4);
});
test('Rebuild all 10k questions and independently named histories, preserve all pre-run hashes',()=>{
 const {docs,questions,judge,sizes}=generate();
 assert.equal(docs.length,15000);assert.equal(questions.length,10000);
 for(const [name,data]of Object.entries({documents:docs,queries:questions,judge})){
  assert.equal(sha(data.map(x=>JSON.stringify(x)).join('\n')+'\n'),spec.hashes[name]);
 }
 assert.ok(sizes.every(x=>x.n===1000));
 const rooms=new Map();
 for(const row of docs){
   if(!rooms.has(row.scope))rooms.set(row.scope,new Map());
   const m=rooms.get(row.scope);
   assert.equal(row.order,m.size+1);
   assert(row.text.trim().length<=160);m.set(row.order,row.session);
 }
 assert.equal(rooms.size,100);
 for(const group of rooms.values())assert.equal(new Set(group.values()).size,3);
 const terms=new Map(docs.map(x=>[x.id,x])),keys=new Map(judge.map(x=>[x.id,x]));
 for(const q of questions){
   assert.deepEqual(Object.keys(q),['id','scope','query']);
   const key=keys.get(q.id);assert(key);
   for(const proof of [key.required,...key.alternatives||[]]){
     const list=canonicalEvidence(q,proof,terms);
     assert.equal(proofComplete(key,proof),true);
     assert.equal(grade(key,proof,key.answer).ok,true);
     if(key.dimension==='D09')assert.ok(new Set(list.map(x=>x.session)).size>=2);
   }
 }
});
test('Evidence and answer are separately necessary, truth from any complete proof, never cross scope',()=>{
 const q=sample.questions[0],foreign=sample.docs.at(-1);
 const map=new Map(sample.docs.map(d=>[d.id,d]));
 const k={required:['a','c'],alternatives:[['b','d']],answer:['8','?']};
 assert(!grade(k,['a','b'],['8','?']).ok);
 assert(grade(k,['b','d'],'8|?').ok);
 assert(!grade(k,['a','b','d'],'8|? 或者 6').ok);
 assert(!correctTuple(['17'],['17|18']));
 assert(!correctTuple(['王林'],['并非王林']));
 assert(!correctTuple(['东','7'],['7','东']));
 assert.throws(()=>canonicalEvidence(q,[foreign.id],map));
 assert.throws(()=>canonicalEvidence(q,sample.docs.slice(0,7).map(d=>d.id),map));
 const text=renderTask(q,canonicalEvidence(q,[sample.docs[1].id,sample.docs[0].id],map));
 const payload=JSON.parse(text);
 assert.deepEqual(Object.keys(payload),['q','e']);
 assert.equal(payload.e[0][0],1);assert.equal(payload.e[1][0],2);
 assert(!text.includes(q.id)&&!text.includes('required')&&!text.includes('dimension'));
});
test('Paired confidence resamples history blocks and does not change the original denominator',()=>{
 assert.deepEqual(bootstrap(Array(100).fill(38)),[38,38]);
 const rows=Array.from({length:1000},(_,i)=>({id:i,room:Math.floor(i/10),ok:false}));
 const diff=compareRows(rows,rows.map(x=>({...x,ok:(x.id%10)===0})));
 assert.equal(diff.rescued,100);assert.equal(diff.regressed,0);
 assert.equal(diff.delta,10);assert.deepEqual(diff.interval,[10,10]);
});

test('Only the recorded response labels are eligible. No heterogeneous revision is reported as a single label',()=>{
 const formal='deepseek-v4.1-flash',alias='deepseek-flash';
 assert.equal(spec.answerer,formal);
 for(const lane of ['shared','local']){
  const a=modelReceipt(lane,[formal,alias,alias]);
  assert.deepEqual(a,{requested:formal,returned:null,responseLabels:{[formal]:1,[alias]:2}});
  assert.equal(modelReceipt(lane,[alias]).returned,alias);
  for(const v of ['unrelated','gpt-6.3-astra','',null,undefined])assert.throws(()=>modelReceipt(lane,[formal,v]));
 }
 assert.throws(()=>modelReceipt('actual',[alias]));
 assert.throws(()=>modelReceipt('local',[]));
 assert.throws(()=>modelReceipt('invalid',[formal]));
 assert.deepEqual(modelReceipt('actual',['gpt-6.3-astra']).responseLabels,{'gpt-6.3-astra':1});
});
