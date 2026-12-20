// Same corpus, questions and embedding space across arms. Outputs only metrics,
// checksums, question IDs and ranks. No conversation bodies or model weights.
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {createSharedBgeHub} from './bge-embedding-server.mjs';
import {buildTrackDatasets,EXPECTED_MANIFEST_SHA256,gradeStd} from './run-echo-v432-elastic-bench.mjs';
import {runEchoV43GenericTrack} from './echo-v43-runner.mjs';
import {loadCorpusManifest} from '../competitors/arm-registry.mjs';
import {DEFAULT_CORPUS_ROOT} from '../v4-utils.mjs';
import {buildBenchmarkEnv,evaluateMode} from '../../../tools/echo-golden-benchmark.mjs';

const arg=(name,otherwise)=>process.argv.slice(2).find(v=>v.startsWith('--'+name+'='))?.slice(name.length+3)??otherwise;
const repo=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'../../..');
const tracks=arg('tracks','t4,t2,t1,t5').split(',');
const methods=arg('routes','hybrid,lexical,proposal,adaptive').split(',');
const dir=path.resolve(arg('out',path.join(repo,'_selftest_logs','echo-route')));
const baseline=arg('baseline-root','');
const dbRef=baseline?await import(pathToFileURL(path.resolve(baseline,'src/db/echo-hybrid-search.mjs'))):null;
const goldRef=baseline?await import(pathToFileURL(path.resolve(baseline,'tools/echo-golden-benchmark.mjs'))):null;
if (baseline&&!methods.includes('v432')) methods.unshift('v432');
const {corpusHash}=loadCorpusManifest(DEFAULT_CORPUS_ROOT,{verifyTracks:['t1','t2','t3','t4','t5','t6'],verifyInputFiles:true});
if (corpusHash!==EXPECTED_MANIFEST_SHA256) throw Error('Frozen manifest mismatch');
const holdout=process.argv.includes('--holdout');
if(holdout && tracks.some(x=>!['t1','t2'].includes(x)))throw Error('Only T1 and T2 have a separate query holdout');
const sets=buildTrackDatasets(DEFAULT_CORPUS_ROOT,{holdout});
const hub=await createSharedBgeHub({mode:'real'});
const results={corpusHash,holdout,questionSampleSeed:holdout?20261220:20261217,spaceId:hub.spaceId,model:hub.meta,method:'strict gate, wall time excludes model inference in cached runs',tracks:{}};
if (hub.dim!==512||hub.meta.isSynthetic)throw Error('Requires real 512d model');
fs.mkdirSync(dir,{recursive:true});
const dump=(name,v)=>fs.writeFileSync(path.join(dir,name+'.json'),JSON.stringify(v,null,2)+'\n');
const countRoles=rows=>Object.fromEntries(['off','proposal','hybrid'].map(role=>[role,rows.filter(x=>(x.vectorRole||x.evidencePlan?.role||'hybrid')===role).length]));
const ratio=(n,d)=>d?Math.round(n/d*10000)/10000:null;
try {
 const embedder={modelSpec:hub.shared.modelSpec,embedDocuments:async arr=>(await hub.embedDocuments(arr)).map(x=>Float32Array.from(x)),embedQuery:async q=>Float32Array.from((await hub.embedQueries([q]))[0])};
 for(const id of tracks){
  const tr=sets[id], track=results.tracks[id]={};
  if(id==='t4'){
   const fixture=tr.fixture;
   const env=await buildBenchmarkEnv(fixture,embedder);
   try{
    for(const arm of methods){
      const run=await (arm==='v432'?goldRef.evaluateMode:evaluateMode)(env,fixture,'hybrid',{topK:10,includePerQuery:true,evidenceRoute:arm});
      if(!run.implementation.startsWith('real:'))throw Error('Fallback engine not allowed');
      const rows=run.perQuery;
      track[arm]={...run.metrics,roles:countRoles(rows),fail:rows.filter(r=>(r.shouldAbstain?!r.abstained:!r.top1Hit)).map(x=>x.id)};
      dump(id+'-'+arm,rows.map(({id,category,abstained,topIds,top1Hit,recallAt5,shouldAbstain,evidencePlan})=>({id,category,abstained,topIds,top1Hit,recallAt5,shouldAbstain,evidencePlan})));
      console.log(id,arm,JSON.stringify(track[arm]));
    }
   }finally{env.cleanup()}
  }else{
    if(!['t1','t2','t5'].includes(id))throw Error(id);
    const {questions,rawDocs,docTextMap,goldMap}=tr;
    const k=id==='t5'?8:5;
    const abstain=q=>id==='t2'?tr.cat5.includes(q):!!q.isUnanswerable;
    const embeddings=await hub.embedDocuments(rawDocs.map(d=>d.text));
    const qvecs=await hub.embedQueries(questions.map(q=>q.question));
    const documents=rawDocs.map((d,i)=>({...d,vector:embeddings[i]}));
    const queries=questions.map((q,i)=>({id:q.id,query:q.question,scope:id==='t1'?q.id:(id==='t2'?'conv-'+q.conversationIndex:'beam-'+q.conversationId),vector:qvecs[i],topK:k}));
    for(const arm of methods) {
      const armResult=await runEchoV43GenericTrack({documents,queries,scopeMode:'scoped_to_target_doc',defaultTopK:k,bgeHub:hub,evidenceRoute:arm==='v432'?'hybrid':arm,scoreEngine:arm==='v432'?dbRef:null});
      const score=gradeStd(questions,armResult,docTextMap,{goldSetFn:q=>goldMap.get(q.id)||new Set(),isAbstainFn:abstain,k});
      const qMap=new Map(questions.map(q=>[q.id,q]));
      const rows=armResult.results.map(r=>{
       const gold=goldMap.get(r.queryId)||new Set(),test=qMap.get(r.queryId),unanswerable=abstain(test);
       const ids=r.hits.slice(0,k).map(h=>h.id);
       const cluster=id==='t1'?r.queryId:(id==='t2'?'conv-'+test.conversationIndex:'beam-'+test.conversationId);
       return {id:r.queryId,cluster,weakReference:tr.weakLabels?.has(r.queryId)&&gold.size>0,unanswerable,abstained:r.abstained,topIds:ids,verdict:r.verdict,top1:ids.length>0 && gold.has(ids[0]),
         hit:ids.some(p=>gold.has(p)),candidateHit:r.poolIds?.some(p=>gold.has(p))??false,
         mrr:ids.some(p=>gold.has(p))?1/(1+ids.findIndex(p=>gold.has(p))):0,
         recall:gold.size ? new Set(ids.filter(p=>gold.has(p))).size/gold.size : null,role:r.vectorRole,reason:r.reason};
      });
      const pos=rows.filter(r=>!r.unanswerable);
      const negative=rows.filter(r=>r.unanswerable);
      const high=rows.filter(r=>r.verdict==='high'&&!r.abstained);
      const gate={high:high.length,ambiguous:rows.filter(r=>r.verdict==='ambiguous').length,
        positiveHighTop1:ratio(high.filter(r=>r.top1&&!r.unanswerable).length,pos.length),
        top1PrecisionHigh:ratio(high.filter(r=>r.top1&&!r.unanswerable).length,high.length),
        unanswerableHigh:ratio(high.filter(r=>r.unanswerable).length,negative.length)};
      const exact=pos.filter(r=>r.recall!==null&&!r.weakReference);
      track[arm]={...score,gate,weakLabels:pos.filter(r=>r.weakReference).length,
        explicitReferenceRecall:ratio(exact.reduce((n,r)=>n+r.recall,0),exact.length),
        candidateHit:ratio(pos.filter(r=>r.candidateHit).length,pos.length),roles:countRoles(armResult.results)};
      dump(id+'-'+arm,rows);
      console.log(id,arm,JSON.stringify(track[arm]));
    }
  }
  dump('summary',results);
 }
}finally{await hub.close();await hub.shared.rawEmbedder?.dispose?.()}
