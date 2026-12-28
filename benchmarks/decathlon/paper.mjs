// Parent evaluator. No keys, original corpus or answer path is passed to the arm.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import assert from 'node:assert/strict';
import { evaluatePaperReconstruction } from '../v4/paper-reconstruct-eval.mjs';
const here=path.dirname(fileURLToPath(import.meta.url)),root=path.resolve(here,'../..');
const sha=t=>createHash('sha256').update(t).digest('hex');
const rows=f=>fs.readFileSync(f,'utf8').trim().split(/\r?\n/u).map(JSON.parse);
export function runPaper(corpus,work,{permutation=null,maskGroup=null}={}){
  const dir=path.resolve(corpus,'tracks'),dest=path.resolve(work);
  fs.mkdirSync(dest,{recursive:true});
  const task=path.join(dir,'t6_paper_shuffled_chunks.jsonl');
  const original=rows(task);
  const positions=original.map((_,i)=>i);
  if(permutation!==null){
    assert.match(permutation,/^S1-isolation-[0-3]$/u);
    const ordering=positions.map(i=>sha(permutation+'/'+i));
    positions.sort((a,b)=>ordering[a]<ordering[b]?-1:ordering[a]>ordering[b]?1:a-b);
  }
  if(maskGroup!==null)assert.ok(permutation!==null && Number.isInteger(maskGroup)&&maskGroup>=0&&maskGroup<4);
  const inputs=positions.map(i=>original[i]);
  const hidden=i=>maskGroup!==null && positions[i]%4===maskGroup;
  const labelsPath=path.join(dir,'t6_paper_primary_gold.jsonl');
  const target=inputs.find(x=>x.paperRole==='primary');
  const question={paperId:target.paperId,paperTitle:target.paperTitle,
     chunks:inputs.map(({paperId,paperTitle,text},i)=>hidden(i)
       ? {paperId:'unattributed',paperTitle:'untitled',text} : {paperId,paperTitle,text})};
  const scratch=fs.mkdtempSync(path.join(dest,'ags-memory-eval-'));
  const allowed=[path.join(root,'src'),path.join(root,'benchmarks','v4'),path.join(here,'paper-arm.mjs'),path.join(root,'package.json'),scratch];
  // First audit caught the lazy snapshot writer opening its own cache.
  // Keep the all-files monitor and disable the optional disk cache.
  const env={AGENT_SOUL_ECHO_VECTOR_SNAPSHOT:'off'};for(const key of ['SystemRoot','WINDIR','TEMP','TMP','PATH','USERPROFILE'])if(process.env[key])env[key]=process.env[key];
  const res=spawnSync(process.execPath,['--no-warnings','--permission',...allowed.map(x=>'--allow-fs-read='+x),
     '--allow-fs-write='+scratch,path.join(here,'paper-arm.mjs'),scratch,dir],
     {input:JSON.stringify(question),env,cwd:scratch,encoding:'utf8',windowsHide:true,maxBuffer:6*1024*1024,timeout:300000});
  if(!fs.readdirSync(scratch).length)fs.rmdirSync(scratch);
  if(res.status!==0)throw Error('Paper runner failed: '+String(res.stderr||res.error?.message||res.status).slice(0,1000));
  const {prediction,guard}=JSON.parse(res.stdout);
  const keys=rows(labelsPath),mapping=new Map(inputs.map((x,i)=>['log:paper-memory-pool#seq='+(i+1),
      {...x,storedText:'[Paper: '+question.chunks[i].paperTitle+' ('+question.chunks[i].paperId+')]\n'+x.text}]));
  const report=evaluatePaperReconstruction(prediction,keys,mapping);
  assert.equal(guard.wordCount,inputs.length);
  assert.equal(guard.readAttempts,0);
  const {openedPtrs,...use}=prediction.telemetry;
  const emitted=prediction.sections.map(({ptr,text})=>({ptr,sha256:sha(text),chars:text.length}));
  return {protocol:'v4.T6-memory-only',title:question.paperTitle,identity:question.paperId,
    inputsHash:sha(fs.readFileSync(task)),goldHash:sha(fs.readFileSync(labelsPath)),guard,
    ...(permutation!==null?{experiment:{permutation,maskGroup,orderDigest:sha(JSON.stringify(positions)),
      inputDigest:sha(JSON.stringify(question)),masked:inputs.filter((_,i)=>hidden(i)).length,
      maskedPrimary:inputs.filter((x,i)=>hidden(i)&&x.paperRole==='primary').length}}:{}),
    cost:{...use,opened:openedPtrs?.length??0,elapsedMs:prediction.elapsedMs},results:report,emitted};
}
// Post-season diagnostic. The scorer still gets original labels, while
// the isolated answer process only sees the stated version of each envelope.
export function runPaperStress(corpus,work){
  const pairs=[];
  const summarize=run=>({
    masked:run.experiment.masked, maskedPrimary:run.experiment.maskedPrimary,
    inputDigest:run.experiment.inputDigest, guard:run.guard,
    score:run.results.compositeFiveDim,
    metrics:run.results.metrics, counts:run.results.counts,
    reads:run.cost.sourceFileReadsAttempted, opened:run.cost.opened,
    steps:run.cost.retrievalSteps
  });
  for(let i=0;i<4;i++){
    const permutation='S1-isolation-'+i;
    const full=runPaper(corpus,work,{permutation});
    const masked=runPaper(corpus,work,{permutation,maskGroup:i});
    assert.equal(full.experiment.orderDigest,masked.experiment.orderDigest);
    assert.notEqual(full.experiment.inputDigest,masked.experiment.inputDigest);
    pairs.push({permutation,orderDigest:full.experiment.orderDigest,full:summarize(full),masked:summarize(masked)});
  }
  assert.equal(new Set(pairs.map(p=>p.orderDigest)).size,pairs.length);
  assert.equal(pairs.reduce((n,p)=>n+p.masked.masked,0),pairs[0].full.guard.wordCount);
  assert.equal(pairs.reduce((n,p)=>n+p.masked.maskedPrimary,0),pairs[0].full.counts.goldChunks);
  return {protocol:'paper-robustness/1', countsTowardSeason:false,
    condition:'Four fixed permutations. In each paired run hide the added title and identifier for one residue class of source positions. No text edits.',
    pairs};
}
if(process.argv[1]&&path.resolve(process.argv[1])===fileURLToPath(import.meta.url)){
  const dest=path.resolve(process.argv[3]);
  if(process.argv[4]==='--stress'){
    const stress=runPaperStress(process.argv[2],dest);
    fs.writeFileSync(path.join(dest,'paper-stress.json'),JSON.stringify(stress,null,2)+'\n');
    console.log(stress.pairs.map(p=>[p.permutation,p.full.score,p.masked.score]));
  }else{
  const r=runPaper(process.argv[2],dest);
 fs.writeFileSync(path.join(dest,'paper.json'),JSON.stringify(r,null,2)+'\n');
  console.log({guard:r.guard,score:r.results.compositeFiveDim,metrics:r.results.metrics,counts:r.results.counts});
  }
}
