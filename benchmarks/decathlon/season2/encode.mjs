import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import {createEchoEmbedder,EMBEDDER_PROFILES} from '../../../tools/echo-embed.mjs';
import {sha} from './generate.mjs';
const [input,output,models,lane='shared',device='dml']=process.argv.slice(2);
assert(['shared','local'].includes(lane));
const file=n=>path.join(input,n);
const out=path.join(output,lane);
fs.mkdirSync(out,{recursive:true});
const meta=JSON.parse(fs.readFileSync(file('manifest.json'),'utf8'));
const tier=lane==='shared'?'bge-small-zh':'qwen3-0.6b';
const profile=EMBEDDER_PROFILES[tier],model=path.join(models,profile.dirName);
const hash=sha(fs.readFileSync(path.join(model,profile.onnxFile)));
if(lane==='shared')assert.equal(hash,'15b717c382bcb518ba457b93ea6850ede7f4f1cd8937454aa06972366cd19bcc');
const encoder=await createEchoEmbedder({tier,device,modelDir:model,runtimeModelDir:path.join(models,'bge-small-zh'),useFingerprintCache:false,maxBatchSize:lane==='shared'?24:10});
const dim=encoder.dimension;
assert.equal(dim,profile.dimension);
const data={tier,dim,model:profile.modelId,sha256:hash,pooling:profile.pooling,device:String(encoder.device()).split('(')[0],protocol:meta.protocol,source:meta.hashes};
const lock=path.join(out,'encoder.json');
if(fs.existsSync(lock))assert.deepEqual(JSON.parse(fs.readFileSync(lock)),data);
else fs.writeFileSync(lock,JSON.stringify(data,null,2)+'\n',{flag:'wx'});
console.log('encoder',tier,dim,data.device,hash);
for(const k of ['documents','queries']){
 const raw=fs.readFileSync(file(k+'.jsonl'),'utf8');assert.equal(sha(raw),meta.hashes[k]);
 const samples=raw.trim().split('\n').map(row=>JSON.parse(row));
 const scopes=[...new Set(samples.map(x=>x.scope))];
 const width=samples.length/scopes.length; assert(Number.isInteger(width));
 for(let z=0;z<scopes.length;z++){
  const dest=path.join(out,k+'-'+String(z).padStart(3,'0')+'.f32');
  if(fs.existsSync(dest)&&fs.statSync(dest).size===width*dim*4)continue;
  const examples=samples.slice(z*width,(z+1)*width);assert(examples.every(x=>x.scope===scopes[z]));
  const t=performance.now(),arr=examples.map(x=>x.text||x.query);
  const vec=new Float32Array(arr.length*dim);
  const batch=lane==='shared'?24:10;
  for(let p=0;p<arr.length;p+=batch){
   const input=arr.slice(p,p+batch),rows=await (k==='documents'?encoder.embedDocuments(input):encoder.embedQueries(input));
   assert.equal(rows.length,input.length);
   for(const [i,x]of rows.entries()){
    assert.equal(x.vector.length,dim);
    const norm=Math.sqrt(x.vector.reduce((n,a)=>n+a*a,0));
    assert(Math.abs(norm-1)<0.025);
    vec.set(x.vector,(i+p)*dim);
   }
  }
  const tmp=dest+'.tmp-'+process.pid;
  fs.writeFileSync(tmp,new Uint8Array(vec.buffer));fs.renameSync(tmp,dest);
  console.log(k,z+1,'/',scopes.length,'ms',Math.round(performance.now()-t));
 }
}
await encoder.dispose();
console.log('ENCODER COMPLETE');
