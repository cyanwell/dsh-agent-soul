// Build a balanced historical practice index and a separate, entirely
// synthetic paired comparison. Shared IDs are counted once per pool.
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import {fileURLToPath} from 'node:url';
import {sha,labels,PROTOCOL,SEED} from './generate.mjs';
import {loadFile,spec} from './rules.mjs';
const legacyHash='6088d0b078f6ba769a810015ba92dcb8fe5aeb28ed89258d07f621cf40ae4766';
const headers=['id','dimension','source','line','rule'];
const csv=xs=>[headers.join(','),...xs.map(row=>headers.map(k=>row[k]).join(','))].join('\r\n')+'\r\n';
const keep=(dir,name,content)=>{
 const f=path.join(dir,name);
 if(fs.existsSync(f))assert.equal(sha(fs.readFileSync(f)),sha(content),'different published artifact: '+name);
 else fs.writeFileSync(f,content,{flag:'wx'});
};
function supplement(pool,number) {
 const bins=new Map();
 for(const x of pool){
  const key=x.family+'|'+x.variant;
  if(!bins.has(key))bins.set(key,[]);
  bins.get(key).push(x);
 }
 const groups=[...bins].sort((a,b)=>a[0].localeCompare(b[0],'en')).map(([,xs])=>xs.sort((a,b)=>a.id<b.id?-1:1));
 const out=[];
 while(out.length<number){
  const next=groups.filter(group=>group.length);
  assert(next.length);
  for(const group of next){if(out.length===number)break;out.push(group.pop())}
 }
 return out;
}
export function build(legacyFile,input,target){
 const legacyRaw=fs.readFileSync(legacyFile,'utf8').replaceAll('\r\n','\n');
 assert.equal(sha(legacyRaw),legacyHash);
 const legacy=JSON.parse(legacyRaw);
 const practice=legacy.questions.filter(x=>x.pool==='core').map(x=>({id:x.id,dimension:x.dimension,source:x.track,line:x.line,rule:x.rule}));
 const cat=legacy.questions.filter(x=>x.pool==='cat5').map(x=>({id:x.id,dimension:x.dimension,source:x.track,line:x.line,rule:x.rule}));
 assert.equal(practice.length,2554);assert.equal(cat.length,446);
 const inputs=loadFile(input,'queries'),truth=loadFile(input,'judge'),documents=loadFile(input,'documents');
 const map=new Map(truth.map(x=>[x.id,x])), lookup=new Map(documents.map(x=>[x.id,x]));
 assert.equal(inputs.length,10000);assert.equal(map.size,10000);assert.equal(lookup.size,15000);
 const publicRows=inputs.map((q,i)=>{
  const key=map.get(q.id);
  assert(key);
  assert(!('answer'in q)&&!('dimension'in q));
  assert([key.required,...key.alternatives||[]].every(s=>s.length>0&&s.every(ptr=>lookup.get(ptr)?.scope===q.scope)));
  return {id:q.id,dimension:key.dimension,source:'S2',line:i+1,rule:key.family,lang:key.lang,variant:key.variant,query:q.query,scene:Math.floor(i/100)+1};
 });
 const dims=[];
 for(const [i,title]of labels.entries()){
   const id='D'+String(i+1).padStart(2,'0');
   const pool=publicRows.filter(x=>x.dimension===id);
   const prior=practice.filter(x=>x.dimension===id).length;
   assert.equal(pool.length,1000);
   assert.equal(pool.filter(x=>x.lang==='zh').length,800);
   assert.equal(pool.filter(x=>x.lang==='en').length,200);
   const fill=supplement(pool,1000-prior);
   practice.push(...fill);
   dims.push({id,title,prior,added:fill.length,practice:1000,challenge:pool.length,weight:10});
 }
 const inPractice=new Set(practice.map(x=>x.id));
 const all=new Set([...practice,...publicRows,...cat].map(x=>x.id));
 assert.equal(inPractice.size,10000);
 assert.equal(all.size,13000);
 assert.equal(publicRows.filter(x=>inPractice.has(x.id)).length,7446);
 const copyColumns=x=>Object.fromEntries(headers.map(k=>[k,x[k]]));
 const index={
   protocol:PROTOCOL,seed:SEED,original:legacyHash,source:spec.hashes,distinctQuestions:all.size,
   practice:10000,commonChallenge:10000,overlap:7446,separateAdversarial:446,
   dimensions:dims,trackNames:Object.fromEntries(legacy.tracks.map(x=>[x.id,x.title])),
   legacy:[...practice.filter(q=>q.source!=='S2'),...cat].map(copyColumns),
   entries:publicRows.map(q=>[q.id,q.dimension,q.lang,q.scene,q.rule,Number(inPractice.has(q.id)),q.query]),
 };
 fs.mkdirSync(target,{recursive:true});
 const files={'practice.csv':csv(practice),'challenge.csv':csv(publicRows),'adversarial.csv':csv(cat),'index.json':JSON.stringify(index)+'\n',
    'protocol.json':JSON.stringify(spec,null,2)+'\n'};
 for(const name of ['documents','queries','judge']){
  const raw=fs.readFileSync(path.join(input,name+'.jsonl'),'utf8').replaceAll('\r\n','\n');
  assert.equal(sha(raw),spec.hashes[name]);files[name+'.jsonl']=raw;
 }
 for(const [name,data]of Object.entries(files))keep(target,name,data);
 keep(target,'SHA256SUMS.txt',Object.entries(files).sort(([a],[b])=>a<b?-1:1).map(([name,data])=>sha(data)+' *'+name).join('\n')+'\n');
 return {hash:sha(files['index.json']),dimensions:dims,questions:all.size};
}
if(process.argv[1]&&path.resolve(process.argv[1])===fileURLToPath(import.meta.url)){
 console.log(JSON.stringify(build(...process.argv.slice(2))));
}
