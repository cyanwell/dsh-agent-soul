import fs from 'node:fs';
import {join} from 'node:path';
import {loadFile,proofComplete,spec} from './rules.mjs';
import assert from 'node:assert/strict';
const [base,lane,sub='results']=process.argv.slice(2);
const dir=join(base,sub,lane);
const answers=new Map(loadFile(join(base,'corpus'),'judge').map(x=>[x.id,x]));
const pack=[];
for(let room=0;room<100;room++){
 const [a,b]=['echo_preview1','echo_preview2'].map(arm=>JSON.parse(fs.readFileSync(join(dir,arm,String(room).padStart(3,'0')+'.json'),'utf8')));
 const rows=[];
 for(const [i,[q,prev]]of a.results.entries()){
  const key=answers.get(q);
  const [q2,next]=b.results[i];
  assert.equal(q,q2);
  assert.deepEqual(a.source,spec.hashes);assert.deepEqual(b.source,spec.hashes);
  assert.equal(prev[0],next[0],'top one regression');
  rows.push({q,dimension:key.dimension,prev:proofComplete(key,prev),next:proofComplete(key,next),changed:JSON.stringify(prev)!==JSON.stringify(next),emptyBefore:!prev.length,emptyAfter:!next.length});
 }
 pack.push(rows);
}
const result=Array.from({length:10},(_,n)=>{
 const k='D'+String(n+1).padStart(2,'0');
 const q=pack.flat().filter(x=>x.dimension===k);
 return {dimension:k,before:q.filter(a=>a.prev).length,after:q.filter(a=>a.next).length,gain:q.filter(a=>a.next&&!a.prev).length,loss:q.filter(a=>!a.next&&a.prev).length,reordered:q.filter(a=>a.changed).length,empty:q.filter(x=>x.emptyBefore).length,emptyAfter:q.filter(x=>x.emptyAfter).length};
});
fs.writeFileSync(join(base,'paired-'+lane+'.json'),JSON.stringify(result,null,2));
console.table(result);
