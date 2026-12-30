// Official evaluator. This process has access to the judge file. None of the
// ranking adapters or external answer prompts are given access to its contents.
import {DatabaseSync} from 'node:sqlite';
import {readFileSync,existsSync,writeFileSync,mkdirSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
import {sha} from './generate.mjs';
import {loadFile,spec,canonicalEvidence,grade} from './rules.mjs';
const read=f=>JSON.parse(readFileSync(f,'utf8'));
const pad=i=>String(i).padStart(3,'0');
const round=x=>Math.round(x*10000)/10000;
export function percentile(arr,p){
  const a=arr.slice().sort((x,y)=>x-y);
  return a.length?round(a[Math.max(0,Math.ceil(a.length*p)-1)]):null;
}
export function bootstrap(rooms,seed=271828){
 // Pair the same resampled histories across arms and dimensions.
 assert.equal(rooms.length,100);
 const draws=[];
 for(let r=0;r<2000;r++){
   let total=0;
   for(let a=0;a<100;a++){
     seed=(Math.imul(1664525,seed)+1013904223)>>>0;
     total+=rooms[Math.floor(seed*100/4294967296)];
   }
   draws.push(total/100);
 }
 return [percentile(draws,.025),percentile(draws,.975)];
}
function tallies(group){
 const n=group.length;
 const count=key=>group.reduce((z,x)=>z+Number(!!x[key]),0);
 const latency=group.map(x=>x.ms);
 const abstention=group.filter(r=>r.unknown);
 const empty=group.filter(x=>x.count===0).length;
 return {n,passed:count('ok'),score:round(count('ok')*100/n),proof:count('proof'),hit:count('hit'),
    textOnly:count('hit')-count('ok'),wrongWithProof:count('proof')-count('ok'),
    missing:n-count('parsed'),empty,unknown:abstention.length,unknownHit:abstention.filter(r=>r.ok).length,
    meanExposed:round(group.reduce((x,y)=>x+y.count,0)/n),p50:percentile(latency,.50),p95:percentile(latency,.95)};
}
function buildStats(items){
 const rooms=Array.from({length:100},()=>0);
 for(const x of items)rooms[x.room]+=Number(x.ok);
 return {...tallies(items),interval:bootstrap(rooms),roomPass:rooms,
   dimensions:spec.weights.map((w,i)=>({id:'D'+String(i+1).padStart(2,'0'),...tallies(items.filter(v=>v.dim===i))})),
   zh:tallies(items.filter(v=>v.lang==='zh')),en:tallies(items.filter(v=>v.lang==='en'))};
}
export function compareRows(a,b){
 assert.equal(a.length,b.length);
 const loops=Array.from({length:100},()=>0);
 let rescued=0,regressed=0,both=0,untouched=0;
 for(const [i,old] of a.entries()){
   const fresh=b[i];
   assert(old.id===fresh.id&&old.room===fresh.room);
   if(!old.ok&&fresh.ok)rescued++;else if(old.ok&&!fresh.ok)regressed++;
   else if(old.ok&&fresh.ok)both++;else untouched++;
   loops[old.room]+=Number(fresh.ok)-Number(old.ok);
 }
 assert.equal(a.length%100,0);
 const div=a.length/10000;
 return {n:a.length,rescued,regressed,both,untouched,delta:round(100*(rescued-regressed)/a.length),interval:bootstrap(loops.map(x=>x/div))};
}
// Validate the fixed request policy, and retain every provider-reported
// spelling separately. A spelling is not a verified model revision.
export function modelReceipt(lane,labels){
 assert(['shared','local','actual'].includes(lane));
 const requested=lane==='actual'?'gpt-6.3-astra':spec.answerer;
 const allowed=new Set(lane==='actual'?[requested]:[requested,'deepseek-flash']);
 const counts=new Map();
 for(const label of labels){
    assert(allowed.has(label),'Unregistered response model');
    counts.set(label,(counts.get(label)||0)+1);
 }
 assert(counts.size>0,'Missing response models');
 const responseLabels=Object.fromEntries([...counts].sort(([a],[b])=>a.localeCompare(b)));
 return {requested,returned:counts.size===1?[...counts.keys()][0]:null,responseLabels};
}
export function report(work,lane,ids,{dest,strict=true}={}){
 const phase=lane==='actual'?'local':lane;
 const files=join(work,lane==='actual'?'windows':'results',phase);
 const output=join(dest||join(work,'analysis'),lane);
 mkdirSync(output,{recursive:true});
 const base=join(work,'corpus');
 const qs=loadFile(base,'queries');
 const docs=new Map(loadFile(base,'documents').map(x=>[x.id,x]));
 const judge=new Map(loadFile(base,'judge').map(x=>[x.id,x]));
 const db=new DatabaseSync(join(work,'answers/responses.sqlite'),{readOnly:true});
 db.exec('PRAGMA query_only=ON; PRAGMA busy_timeout=30000');
 const done=[],pairs=new Map(),pending=[];
 const rows=db.prepare('SELECT t.q,t.sig,r.prediction,r.batch,r.parse,c.returned,c.rule FROM tasks t LEFT JOIN responses r ON r.sig=t.sig AND r.question=t.q AND r.lane=t.lane LEFT JOIN calls c ON c.batch=r.batch AND c.lane=t.lane WHERE t.lane=? AND t.arm=?');
 const encoder=read(join(work,'vec',phase,'encoder.json'));
 const prop=readFileSync(new URL('answering.py',import.meta.url),'utf8').match(/RULE="""([^"]+)"""/)[1];
 const answerModel=lane==='actual'?'gpt-6.3-astra':spec.answerer;
 const rule=sha(JSON.stringify([spec.schema,prop,lane,answerModel]));
 const trial=db.prepare('SELECT manifest FROM trials WHERE lane=? AND arm=?');
 try{
 for(const arm of ids){
   const binding=trial.get(lane,arm);
   if(!binding){pending.push([arm,0]);continue}
   const all=rows.all(lane,arm);
   const n=all.filter(r=>r.batch).length;
   if(n!==10000){pending.push([arm,n]);continue}
   const map=new Map(all.map(x=>[x.q,x]));assert.equal(map.size,qs.length);
   const measured=[],table=[],hashes=[];let count=0;
   const models=[];
   const composite={vectors:0,fts:0,continuation:0,changes:0,abstained:0};
   for(let i=0;i<100;i++){
    const slice=read(join(files,arm,pad(i)+'.json'));
    assert.equal(slice.arm,arm);assert.equal(slice.room,i);assert.equal(slice.lane,phase);
    assert.equal(slice.model,encoder.sha256);assert.deepEqual(slice.source,spec.hashes);
    if(lane==='actual')assert.equal(slice.retrieval,'echo-native-window-adaptive');
    assert.equal(slice.results.length,100);
    hashes.push(sha(JSON.stringify(slice.results.map(([k,x])=>[k,x]))));
    if(slice.diagnostics)for(const k of Object.keys(composite))composite[k]+=slice.diagnostics[k]||0;
    for(const [k,corpusIds,ms] of slice.results){
      const query=qs[count++];assert.equal(query.id,k);
      const key=judge.get(k),prediction=map.get(k);
      const visible=canonicalEvidence(query,corpusIds,docs);
      const input={q:query.query,e:visible.map(d=>[d.order,d.text])};
      const sig=sha(JSON.stringify([rule,k,input]));
      assert.equal(prediction.sig,sig,'answer/evidence mismatch');
      assert.equal(prediction.rule,rule);
      models.push(prediction.returned);
      assert(Number.isFinite(ms)&&ms>=0);
      const {ok,proof,hit}=grade(key,corpusIds,prediction.prediction);
      measured.push({id:k,room:i,dim:Number(key.dimension.slice(1))-1,lang:key.lang,ms,ok,proof,hit,unknown:key.answer.includes('?'),parsed:prediction.parse==='parsed',count:visible.length});
      table.push([corpusIds.map(id=>docs.get(id).order),prediction.prediction,Number(proof)+2*Number(hit),Math.round(ms*1000)]);
    }
   }
   assert.equal(binding.manifest,sha(JSON.stringify([rule,hashes])));
   assert.equal(measured.length,10000);assert.equal(models.length,measured.length);
   const ledger=JSON.stringify(table)+'\n';
   const summary={arm,lane,...modelReceipt(lane,models),...buildStats(measured),receipt:sha(ledger),seen:binding.manifest};
   if(arm.startsWith('echo_')){summary.diagnostics=composite;pairs.set(arm,measured)}
   assert(summary.dimensions.every(x=>x.n===1000));
   assert.equal(summary.passed,summary.dimensions.reduce((s,x)=>s+x.passed,0));
   writeFileSync(join(output,arm+'.json'),ledger);
   done.push(summary);
 }
 const m=pairs.get('echo_preview1'),n=pairs.get('echo_preview2');
 const paired=m&&n?{overall:compareRows(m,n),handoff:compareRows(m.filter(q=>q.dim===8),n.filter(q=>q.dim===8))}:null;
 const usage=db.prepare('SELECT returned, COUNT(*) calls, SUM(sent) answered, SUM(input) inputTokens, SUM(output) outputTokens FROM calls WHERE lane=? GROUP BY returned').all(lane);
 const data={protocol:spec.schema,lane,source:spec.hashes,encoder,usage,ranking:done.sort((a,b)=>b.passed-a.passed||a.arm.localeCompare(b.arm)),paired,pending};
 writeFileSync(join(output,'summary.json'),JSON.stringify(data,null,2)+'\n');
 if(strict&&pending.length)throw Error('Unfinished submissions '+pending.map(x=>x.join('=')).join(','));
 return data;
 }finally{db.close()}
}
if(process.argv[1]&&resolve(process.argv[1])===fileURLToPath(import.meta.url)){
 const [base,lane,arms]=process.argv.slice(2);
 const ids=lane==='actual'?['echo_preview2']:[...spec.activeArms,...spec.additionalModes];
 const result=report(base,lane,arms&&arms!=='--progress'?arms.split(','):ids,{strict:arms!=='--progress'});
 console.log(JSON.stringify({completed:result.ranking.length,unfinished:result.pending.length,paired:result.paired}));
}
