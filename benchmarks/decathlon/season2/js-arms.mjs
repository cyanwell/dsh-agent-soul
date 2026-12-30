import fs from 'node:fs';
import path from 'node:path';
import {pathToFileURL,fileURLToPath} from 'node:url';
import module from 'node:module';
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {spec,loadFile,canonicalEvidence} from './rules.mjs';
import {sha} from './generate.mjs';
import {buildVectorSpecFromFingerprint} from '../../../tools/echo-embed.mjs';
process.env.AGENTSOUL_BENCH_STRICT='1';
module.register(new URL('../../v4/cn-ecosystem/ts-resolve-hook.mjs',import.meta.url));
const [base,lane,arms,countText,subdir,runtime,prior]=process.argv.slice(2);
const n=Number(countText);
assert(['shared','local'].includes(lane)&&n>0&&n<=100&&/^[\w.-]+$/.test(subdir));
const meta=JSON.parse(fs.readFileSync(path.join(base,'vec',lane,'encoder.json')));
assert.deepEqual(meta.source,spec.hashes);
const windows=subdir==='windows';
if(windows)assert(arms.split(',').every(v=>v==='echo_preview1'||v==='echo_preview2'));
const kernel=JSON.parse(fs.readFileSync(path.join(runtime,'models',lane==='shared'?'bge-small-zh':'qwen3-embedding-0.6b','.embedder-fingerprint-cache.json'))).fp;
assert.equal(kernel.modelSha256,meta.sha256);assert.equal(kernel.dimension,meta.dim);
const inputs=path.join(base,'corpus');
const docs=loadFile(inputs,'documents'),prompts=loadFile(inputs,'queries');
const dir=path.join(base,subdir,lane);
const {JS_CN_RUNNERS}=await import('../../v4/cn-ecosystem/js_cn_adapters.mjs');
const makeId=z=>String(z).padStart(3,'0');
function fill(src,k,width,i){
 const raw=fs.readFileSync(path.join(base,'vec',lane,k+'-'+makeId(i)+'.f32'));
 assert.equal(raw.length,width*4*meta.dim);
 const floats=new Float32Array(raw.buffer,raw.byteOffset,raw.byteLength/4);
 const results=src.slice(i*width,(i+1)*width).map((row,a)=>{
  const vector=Array.from(floats.subarray(a*meta.dim,(a+1)*meta.dim));
  assert(Math.abs(Math.hypot(...vector)-1)<.025);
  return {...row,...(k==='queries'?{topK:6}:{}),vector};
 });
 assert.equal(new Set(results.map(d=>d.scope)).size,1);
 return results;
}
async function vectorService(documents,queries,serve){
 const Q=new Map(queries.map(x=>[x.query,x.vector])),D=new Map(documents.map(x=>[x.text,x.vector]));
 const errors=[];let requests=0;
 function embedOne(text,isQuery){
  const t=String(text).trim();
  // The vault requests vectors for a synthetic title plus the original body.
  // Rebind only an exact generated title and byte-identical source in this room.
  const card=!isQuery&&t.match(/^M(\d+) [^\n]+\n([\s\S]+)$/);
  const original=card&&documents[Number(card[1])]?.text===card[2]?card[2]:t;
  const r=(isQuery?Q:D).get(original);
  if(!r){errors.push([sha(t),isQuery]);throw Error('unregistered input');}
  return r;
 }
 let server=null,baseUrl=null;
 if(serve){
  server=createServer(async(req,res)=>{
   try {
    if(req.method==='GET'&&req.url?.endsWith('/models')){res.setHeader('content-type','application/json');res.end(JSON.stringify({data:[{id:meta.model}]}));return}
    if(req.method!=='POST'||!req.url?.endsWith('/embeddings')){res.writeHead(404);res.end();return}
    const buf=[];for await(const chunk of req)buf.push(chunk);
    const {input}=JSON.parse(Buffer.concat(buf).toString());
    const batch=Array.isArray(input)?input:[input];
    const data=batch.map((t,index)=>({object:'embedding',index,embedding:embedOne(t,Q.has(t))}));
    requests+=data.length;res.setHeader('content-type','application/json');res.end(JSON.stringify({object:'list',model:meta.model,data}));
   }catch{res.writeHead(400);res.end('unregistered');}
  });await new Promise((ok,fail)=>server.listen(0,'127.0.0.1',ok).once('error',fail));
  baseUrl='http://127.0.0.1:'+server.address().port+'/v1';
 }
 return {baseUrl,meta:{modelId:meta.model,dimension:meta.dim},dim:meta.dim,shared:{modelSpec:buildVectorSpecFromFingerprint(kernel)},embedOne:async(t,q)=>embedOne(t,q),errors,count:()=>requests,close:()=>server?new Promise(ok=>{server.close(ok);server.closeAllConnections()}):null};
}
for(const arm of arms.split(',')){
 let i=-1;
 try{
  assert([...spec.activeArms,...spec.additionalModes].includes(arm),'unknown arm');
  const dest=path.join(dir,arm);fs.mkdirSync(dest,{recursive:true});
  const t=performance.now();
  let fn=JS_CN_RUNNERS[arm];
  if(arm==='echo_preview1'||arm==='echo_preview2'){
   const {echoRunner}=await import('./echo-run.mjs');
   fn=await echoRunner(arm==='echo_preview1'?prior:fileURLToPath(new URL('../../../',import.meta.url)),{windows});
  }
  if(!fn)fn=(await import('./extra.mjs')).adapters[arm];
  assert.equal(typeof fn,'function',arm);
  for(i=0;i<n;i++){
   const target=path.join(dest,makeId(i)+'.json');
   if(fs.existsSync(target))continue;
   const documents=fill(docs,'documents',150,i),queries=fill(prompts,'queries',100,i);
   assert.equal(documents[0].scope,queries[0].scope);
   const index=new Map(documents.map(d=>[d.id,d]));
   const hub=await vectorService(documents,queries,arm==='memory_eternal');
   let res;
   try {
    res=await fn({documents,queries,scopeMode:'scoped_to_target_doc',defaultTopK:6,bgeHub:hub,base,arm});
    if(hub.errors.length)throw Error('Embedding lookup failed for '+hub.errors.length+' calls');
   }finally{await hub.close();}
   const mapping=new Map(res.results.map(x=>[x.queryId,x]));
   assert.equal(mapping.size,queries.length);
   assert.equal(res.results.length,queries.length);
   const results=queries.map(q=>{
     const item=mapping.get(q.id), ids=item.hits.map(h=>h.id);
     canonicalEvidence(q,ids,index);
     return [q.id,ids,Number(item.latencyMs||0)];
   });
   const summary={arm,lane,room:i,source:spec.hashes,model:meta.sha256,embedRequests:hub.count(),indexMs:res.indexMs,elapsedMs:res.elapsedMs,results};
   if(windows)summary.retrieval='echo-native-window-adaptive';
   if(res.diagnostics)summary.diagnostics=res.diagnostics;
   fs.writeFileSync(target+'.tmp',JSON.stringify(summary));fs.renameSync(target+'.tmp',target);
   if(!i||!((i+1)%5))console.log(arm,lane,i+1,'nonempty',results.filter(x=>x[1].length).length,'elapsed',Math.round(performance.now()-t)/1e3);
  }
  console.log('COMPLETE',arm,lane,n);
 }catch(err){
  console.error('ERROR',arm,lane,i,String(err.message).slice(0,180),err.stack?.split('\n').slice(1,5).join('\n'));
  process.exitCode=1;
 }
}
