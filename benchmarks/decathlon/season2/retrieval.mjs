// Independent, offline retrieval report. A complete proof is a diagnostic,
// not a correct answer. This file never opens the model-response database.
import fs from 'node:fs';
import {join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
import {canonicalEvidence,proofComplete,loadFile,spec} from './rules.mjs';
import {sha} from './generate.mjs';
import {bootstrap,compareRows,percentile} from './score.mjs';
const read=f=>JSON.parse(fs.readFileSync(f,'utf8'));
const round=x=>Math.round(x*10000)/10000;
export function measure(group){
 const n=group.length;
 assert(n>0);
 const proof=group.reduce((s,row)=>s+Number(row.ok),0);
 const lat=group.map(x=>x.ms);
 return {n,proof,coverage:round(100*proof/n),empty:group.filter(x=>!x.count).length,
   meanExposed:round(group.reduce((s,x)=>s+x.count,0)/n),
   p50:percentile(lat,.5),p95:percentile(lat,.95)};
}
function stats(items){
 const roomPass=Array.from({length:100},()=>0);
 for(const row of items)roomPass[row.room]+=Number(row.ok);
 const dimensions=spec.weights.map((_,k)=>{
   const id='D'+String(k+1).padStart(2,'0');
   const rows=items.filter(x=>x.dimension===id);
   assert.equal(rows.length,1000);
   assert.equal(rows.filter(x=>x.lang==='zh').length,800);
   return {id,...measure(rows)};
 });
 return {...measure(items),interval:bootstrap(roomPass),roomPass,dimensions,
   zh:measure(items.filter(x=>x.lang==='zh')),en:measure(items.filter(x=>x.lang==='en'))};
}
export function retrievalReport(work,lane,arms,{requireAll=true}={}){
 const windows=lane==='actual'||lane==='windows-shared';
 const phase=windows?(lane==='actual'?'local':'shared'):lane;
 assert(['shared','local'].includes(phase));
 const corpus=join(work,'corpus'),files=join(work,windows?'windows':'results',phase);
 const out=join(work,'retrieval',lane);
 fs.mkdirSync(out,{recursive:true});
 const queries=loadFile(corpus,'queries');
 const docs=new Map(loadFile(corpus,'documents').map(x=>[x.id,x]));
 const judge=new Map(loadFile(corpus,'judge').map(x=>[x.id,x]));
 const enc=read(join(work,'vec',phase,'encoder.json'));
 assert.deepEqual(enc.source,spec.hashes);
 const expected=windows?['echo_preview2','echo_preview1']:[...spec.activeArms,...spec.additionalModes];
 const done=[],pending=[],pairs=new Map();
 assert.equal(new Set(arms).size,arms.length);
 if(requireAll)assert.deepEqual(arms.slice().sort(),expected.slice().sort());
 for(const arm of arms){
  assert(expected.includes(arm));
  const parts=Array.from({length:100},(_,room)=>join(files,arm,String(room).padStart(3,'0')+'.json'));
  const avail=parts.filter(f=>fs.existsSync(f)).length;
  if(avail<100){pending.push([arm,avail]);continue}
  const table=[],rows=[],hashes=[];
  const diag={vectors:0,fts:0,abstained:0,continuation:0,changes:0};
  for(const [room,file] of parts.entries()){
   const obj=read(file);
   assert.deepEqual(obj.source,spec.hashes);
   assert.deepEqual([obj.arm,obj.lane,obj.room,obj.model,obj.results.length],
                    [arm,phase,room,enc.sha256,100]);
   if(windows)assert.equal(obj.retrieval,'echo-native-window-adaptive');
   else assert(!obj.retrieval);
   if(obj.diagnostics)for(const k of Object.keys(diag))diag[k]+=obj.diagnostics[k]||0;
   hashes.push(sha(JSON.stringify(obj.results.map(([id,keys])=>[id,keys]))));
   for(const [id,keys,ms] of obj.results){
    const q=queries[rows.length],truth=judge.get(id);
    assert(q&&q.id===id&&truth);
    assert(Number.isFinite(ms)&&ms>=0);
    canonicalEvidence(q,keys,docs);
    const proof=proofComplete(truth,keys);
    rows.push({id,room,dimension:truth.dimension,lang:truth.lang,ok:proof,ms,count:keys.length});
    table.push([keys.map(k=>docs.get(k).order),Number(proof),Math.round(ms*1000)]);
   }
  }
  assert.equal(rows.length,10000);
  const bytes=JSON.stringify(table)+'\n';
  const result={arm,lane,...stats(rows),receipt:sha(bytes),source:sha(JSON.stringify(hashes))};
  if(arm.startsWith('echo_')){result.diagnostics=diag;pairs.set(arm,rows)}
  done.push(result);
  fs.writeFileSync(join(out,arm+'.json'),bytes);
 }
 const a=pairs.get('echo_preview1'),b=pairs.get('echo_preview2');
 const paired=a&&b?{overall:compareRows(a,b),handoff:compareRows(a.filter(x=>x.dimension==='D09'),b.filter(x=>x.dimension==='D09'))}:null;
 const result={protocol:spec.schema,metric:'proof-coverage',lane,source:spec.hashes,encoder:enc,paired,
   ranking:done.sort((a,b)=>b.proof-a.proof||a.arm.localeCompare(b.arm)),pending};
 if(requireAll)assert.equal(pending.length,0,'Incomplete retrieval run. Scores withheld.');
 fs.writeFileSync(join(out,'summary.json'),JSON.stringify(result,null,2)+'\n');
 return result;
}
if(process.argv[1]&&resolve(process.argv[1])===fileURLToPath(import.meta.url)){
 const [work,lane,flag]=process.argv.slice(2);
 const arms=lane==='actual'||lane==='windows-shared'?['echo_preview2','echo_preview1']:[...spec.activeArms,...spec.additionalModes];
 const out=retrievalReport(work,lane,arms,{requireAll:flag!=='--progress'});
 console.log(JSON.stringify({complete:out.ranking.length,remaining:out.pending,paired:out.paired}));
}
