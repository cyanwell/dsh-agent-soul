// Shadow-only measurement. The 15k document stress pool deliberately ignores
// story boundaries ONLY here: this is a geometric top-k fidelity experiment.
import fs from 'node:fs';
import {execFileSync} from 'node:child_process';
import {join} from 'node:path';
import assert from 'node:assert/strict';
import {fitSketch,encode,open,bits} from './erb1.mjs';
import {percentile} from './score.mjs';
import {sha} from './generate.mjs';
const [folder,lane,bin]=process.argv.slice(2);
const dir=join(folder,'vec',lane), dest=join(folder,'erblab',lane);
fs.mkdirSync(dest,{recursive:true});
const config=JSON.parse(fs.readFileSync(join(dir,'encoder.json'),'utf8'));
const dim=config.dim;
function load(k,per){
 const data=[];
 for(let room=0;room<100;room++){
   const raw=fs.readFileSync(join(dir,k+'-'+String(room).padStart(3,'0')+'.f32'));
   const values=new Float32Array(raw.buffer,raw.byteOffset,raw.length/4);
   assert.equal(values.length,per*dim);
   for(let i=0;i<per;i++)data.push(values.subarray(i*dim,(i+1)*dim));
 }
 return data;
}
const docs=load('documents',150),q=load('queries',100).filter((x,i)=>i%25===11);
const started=performance.now();
const hash=fitSketch(docs,config.sha256);
const opts={tier:2,epoch:1n,rotation:hash.rotation};
const requests=q.map(x=>hash.encode(x));
const queries=Buffer.alloc(16+requests.length*32);
queries.writeBigUInt64LE(hash.rotation);queries.writeBigUInt64LE(1n,8);
requests.forEach((row,i)=>row.forEach((n,k)=>queries.writeUInt32LE(n,16+i*32+k*4)));
const records=docs.map((d,id)=>({words:hash.encode(d),id,flags:id%101===0?bits.SUPERSEDED:0}));
const data=encode(records,opts);
const ref=open(data,opts);
const compileMs=performance.now()-started;
const test={frame:opts.rotation,revision:opts.epoch};
console.log('packed',dim,records.length,compileMs.toFixed(1),'ms');
const plain=[],filter=[],rerank=[],overlap=[],zeroScores=[];
const exact=(vec,ids)=>{
 const candidates=[];
 for(const id of ids){
  const d=docs[id];let score=0;
  for(let j=0;j<dim;j++)score+=d[j]*vec[j];
  candidates.push([id,score]);
 }
 return candidates.sort((a,b)=>b[1]-a[1]||a[0]-b[0]).slice(0,10).map(x=>x[0]);
};
const valid=records.filter(x=>!(x.flags&12)).map(x=>x.id);
const packed=Buffer.alloc(requests.length*256*6);
for(const [i,x] of q.entries()){
 const start=performance.now(),base=exact(x,valid);
 const a=performance.now(),c=ref.query(requests[i],test),b=performance.now();
 const selected=exact(x,c.map(y=>y.id)),end=performance.now();
 assert.equal(c.length,256);
 plain.push(a-start);filter.push(b-a);rerank.push(end-b);
 assert(!c.some(t=>t.id%101===0));
 const kept=base.filter(id=>selected.includes(id)).length;overlap.push(kept);
 c.forEach((v,k)=>{
   const at=(i*256+k)*6;
   packed.writeUInt32LE(v.id,at);
   packed.writeUInt16LE(v.distance,at+4);
 });
}
for(const [name,val] of [['cache.erb',data],['probe.bin',queries]])fs.writeFileSync(join(dest,name),val);
const result=execFileSync(bin,[join(dest,'cache.erb'),join(dest,'probe.bin'),join(dest,'rust.bin')],{encoding:'utf8',windowsHide:true}).trim().split(/\s+/).map(Number);
const other=fs.readFileSync(join(dest,'rust.bin'));assert(packed.equals(other),'Rust/Candidate mismatch');
const first=ref.query(requests[0],test)[0];
assert(ref.retire(first.id));assert(!ref.query(requests[0],test).some(x=>x.id===first.id));
assert(!ref.retire(first.id));
const stats=times=>({medianMs:percentile(times,.50),p99Ms:percentile(times,.99)});
const out={schema:'erb1-shadow/1',lane,dim,model:config.model,frame:hash.rotation.toString(16),bytes:data.length,documents:docs.length,queries:q.length,sketchMs:Math.round(compileMs),
   recallAt10:overlap.reduce((x,y)=>x+y,0)/(q.length*10),topK:256,wordPairsVerified:q.length*256,byteIdentical:true,hash:sha(packed),excluded:docs.length-valid.length,invalidAfterRetire:true,
   exactJs:stats(plain),scanJs:stats(filter),rerankJs:stats(rerank),nativeScanOnly:{medianMs:result[1]/1e6,p99Ms:result[2]/1e6},deployment:'lab-only',limitations:['synthetic corpus','concurrent workload','no idle/L3 or concurrent revocation certification','not a four-axis trained encoder']};
fs.writeFileSync(join(dest,'results.json'),JSON.stringify(out,null,2));
console.log(JSON.stringify(out));
