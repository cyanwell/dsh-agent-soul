// Run on sealed submissions only. Never import this module from the retrieval arm.
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {createHash} from 'node:crypto';
import assert from 'node:assert/strict';
const here=path.dirname(fileURLToPath(import.meta.url));
const read=p=>fs.readFileSync(p,'utf8').replaceAll('\r','');
const hash=p=>createHash('sha256').update(read(p)).digest('hex');
const rows=p=>read(p).trim().split('\n').map(JSON.parse);
const from=k=>path.join(here,k);
export const tasks=[
 ['时间回溯',8,'隔了三晚，哪一次约定仍然有效？','时间模糊'],
 ['语义转述',8,'不用原来的称呼，找回话里说过的那件事。','语义模糊'],
 ['关系绑定',9,'分清同名客人、师徒、亲属和实际经手人。','人物关系'],
 ['空间定位',8,'方位、层数、容器与移动后的新位置。','位置变化'],
 ['概念边界',8,'还原自定义规则，避免照字面猜意思。','概念模糊'],
 ['数值约束',9,'保住精度、口径、单位和例外条件。','数值模糊'],
 ['更正与拒答',12,'区分被撤回的旧值、有效现值和从未提过的事。','状态治理'],
 ['因果多跳',12,'原话能逐段支撑解释吗？时间先后不能充当原因。','推理链'],
 ['跨会话接续',12,'经历三个会话，回到早先的人物与下一步任务。','长期记忆'],
 ['论文重拼',14,'入库后不读源文件，从混排记忆恢复论文。','科研记忆']
];
const normalize=s=>String(s||'').normalize('NFKC').replace(/\s+/gu,'').toLowerCase();
const avg=x=>x.length?+(x.reduce((a,b)=>a+b,0)/x.length).toFixed(3):null;
const q95=x=>x.length?x.slice().sort((a,b)=>a-b)[Math.ceil(.95*x.length)-1]:null;
export function grade(record,{paper=from('records/paper-s1.json')}={}){
 const fixture=from('fixtures/island.jsonl'),sheet=from('judge/island-key.json');
 const locked=JSON.parse(read(from('island-lock.json')));
 for(const f of [fixture,sheet])assert.equal(hash(f),locked.files['benchmarks/decathlon/'+path.relative(here,f).replaceAll('\\','/')]);
 const prompts=rows(fixture),keys=JSON.parse(read(sheet)),sub=rows(record),study=paper?JSON.parse(read(paper)):null;
 assert.equal(keys.length,90);assert.equal(prompts.length,150);assert.equal(sub.length,150);
 assert.equal(new Set(keys.map(k=>k.turn)).size,90);
 const papers=study?.results;
 const by=tasks.map(([label,weight,subtitle,category],j)=>({id:j+1,label,weight,subtitle,category,items:[]}));
 const model=sub[0]?.model;
 for(const [i,row]of sub.entries()){
   assert.equal(row.model,model);assert.equal(row.turn,i+1);assert.equal(row.scene,createHash('sha256').update(prompts[i].text).digest('hex'));
   assert.ok([row.base,row.extra,row.recent].every(Array.isArray)&&row.base.length<=6&&row.extra.length<=3&&row.recent.length<=3);
   assert.ok([...row.base,...row.extra,...row.recent].every(x=>Number.isSafeInteger(x)&&x>=0&&x<row.turn));
 }
 for(const k of keys){
   const x=sub[k.turn-1];const a=normalize(x.text);const must=k.support;
   assert.equal(x.night,prompts[k.turn-1].night);
   assert.ok(must.every(n=>n>0&&n<k.turn));
   const before=new Set([...x.base,...x.recent]),seen=new Set([...before,...x.extra]);
   const support=must.every(n=>seen.has(n));
   const old=must.every(n=>before.has(n));
   const correct=Boolean(!x.failure&&a&&k.accept.some(group=>group.every(term=>normalize(term)&&a.includes(normalize(term)))));
   const ok=correct&&support;
   const verdict=x.failure?'运行异常':ok?'通过':!support?'依据不全':'回答未命中';
   const ids=Array.from(new Set([...x.base,...x.extra,...x.recent].filter(Boolean)));
   const item={turn:x.turn,session:x.night,query:prompts[x.turn-1].text,answer:String(x.text||'').slice(0,500),
    verdict,ok,correct,support:k.unanswerable?null:support,baseSupport:k.unanswerable?null:old,
    unanswerable:k.unanswerable,needed:must,visible:ids,base:x.base,extra:x.extra,recent:x.recent,
    matched:must.filter(x=>seen.has(x)),threshold:k.accept,
    evidence:must.map(t=>({turn:t,text:prompts[t-1].text,seen:seen.has(t)})),
    latencyMs:x.elapsed??null,input:x.input??null,output:x.output??null};
   by[k.track-1].items.push(item);
 }
 for(const group of by.slice(0,9)){
   const bag=group.items;
   assert.equal(bag.length,10);group.completed=bag.filter(q=>q.ok).length;group.n=bag.length;
   group.score=group.completed*10;
   group.textHit=bag.filter(q=>q.correct).length;
   group.evidenceCount=bag.filter(q=>q.support!==null).length;
   group.fullEvidence=bag.filter(q=>q.support===true).length;
   group.originalEvidence=bag.filter(q=>q.baseSupport===true).length;
   group.contribution=+(group.weight*group.score/100).toFixed(4);
 }
 const last=by[9];last.score=null;last.contribution=null;
 if(study){
   assert.equal(study.guard.permissionDenied,true);
   assert.equal(study.guard.negativeControl,1);
   assert.equal(study.guard.readAttempts,0);
   assert.equal(study.cost.sourceFileReadsAttempted,0);assert.equal(study.guard.noOrderFields,true);
   assert.equal(papers.compositeAvailableDims,5);
   assert.ok(Number.isFinite(papers.compositeFiveDim)&&papers.compositeFiveDim>=0&&papers.compositeFiveDim<=1);
   last.score=+(100*papers.compositeFiveDim).toFixed(4);
   last.contribution=+(last.weight*papers.compositeFiveDim).toFixed(4);
   last.completed=papers.counts.fullVerbatimPrimaryChunks;last.n=papers.counts.goldChunks;
   last.paper=study;
 }
 const all=by.slice(0,9).flatMap(g=>g.items);
 assert.equal(by.reduce((t,x)=>t+x.weight,0),100);
 const measured=by.every(g=>g.score!==null);
 return {format:'agentsoul-memory-decathlon/1',season:'回声湾 · 01',model,source:hash(fixture),recordHash:hash(record),
   total:measured?+by.reduce((a,b)=>a+b.contribution,0).toFixed(2):null,
   turns:sub.length,replies:sub.filter(x=>x.text&&!x.failure).length,probes:all.length,
   hit:all.filter(x=>x.ok).length,answerHit:all.filter(x=>x.correct).length,
   old:all.filter(x=>x.baseSupport===true).length,evidence:all.filter(x=>x.support===true).length,
   supported:all.filter(x=>!x.unanswerable).length,refusal:all.filter(x=>x.unanswerable&&x.ok).length,
   unanswerable:all.filter(x=>x.unanswerable).length,memoryRows:2590,sessions:3,
   tokenIn:sub.reduce((a,b)=>a+(b.input||0),0),tokenOut:sub.reduce((a,b)=>a+(b.output||0),0),
   usageRecords:sub.filter(x=>Number.isFinite(x.input)&&Number.isFinite(x.output)).length,
   providerMs:sub.reduce((a,b)=>a+(b.elapsed||0),0),retrievalAvg:avg(sub.map(x=>x.prepareMs)),retrievalP95:q95(sub.map(x=>x.prepareMs)),
   responseP95:q95(sub.map(x=>x.elapsed)),tracks:by};
}
if(process.argv[1]&&path.resolve(process.argv[1])===fileURLToPath(import.meta.url)){
 const data=grade(process.argv[2]||from('records/luna-s1.jsonl'));
 if(process.argv[3])fs.writeFileSync(path.resolve(process.argv[3]),JSON.stringify(data,null,1)+'\n');
 console.log(JSON.stringify({...data,tracks:data.tracks.map(x=>[x.label,x.score,x.originalEvidence,x.fullEvidence,x.textHit])}));
}
