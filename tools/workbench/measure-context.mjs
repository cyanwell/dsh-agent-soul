// Deterministic local workload. Scores below measure a routing primitive,
// not answer accuracy, model throughput or the size of a supported workspace.
import {performance} from 'node:perf_hooks';
import {ContextIndex,topicTerms,usableAnchors} from '../../src/memory/echo-context-scheduler.mjs';
const sizes=[16,256,10000];
const queries=80;
function elapsed(fn){const before=performance.now();const value=fn();return [value,performance.now()-before];}
function percent(values,p){return +[...values].sort((a,b)=>a-b)[Math.ceil(p*values.length)-1].toFixed(4);}
function workload(count) {
  const common=topicTerms('共用条件');
  const topics=Array.from({length:count},(_,k)=>({id:'t_'+k,title:'case'+String(k+100000).padStart(6,'0'),terms:common}));
  const index=new ContextIndex();
  const [,build]=elapsed(()=>topics.forEach(t=>index.update(t)));
  const probes=Array.from({length:queries},(_,k)=>topics[(k*701+17)%count]);
  for(const q of probes.slice(0,12))index.route(q.title);
  const visit=[],latency=[],simple=[],walk=[];
  let accepted=0,incorrect=0;
  for(const topic of probes){
    const q='回到 '+topic.title+' 继续';
    const [answer,ms]=elapsed(()=>index.route(q));
    latency.push(ms);visit.push(answer.visits||0);
    if(answer.decision==='resume'){accepted++;if(topic.id!==answer.topic)incorrect++;}
    const terms=topicTerms(q);
    // Same candidate ID set, measured separately from the scoring pipeline.
    const [direct,lookupMs]=elapsed(()=>{const hit=new Set();for(const term of terms)for(const row of index.postings.get(term)||[])hit.add(row);return hit;});
    const [linear,scanMs]=elapsed(()=>{const hit=new Set();for(const row of index.rows.values()){
      if(terms.some(term=>row.keys.has(term)))hit.add(row.id);
    }return hit;});
    if(direct.size!==linear.size||![...direct].every(id=>linear.has(id)))throw Error('candidate set mismatch');
    simple.push(lookupMs);walk.push(scanMs);
  }
  const broad=index.route('共用条件');
  if(!common.length||broad.visits>2048||broad.decision!=='choose')throw Error('common cue chose a topic or exceeded budget');
  if(incorrect||accepted!==queries)throw Error('unique topic mismatch');
  return {topics:count,queries,accepted,incorrect,unresolved:queries-accepted,buildMs:+build.toFixed(3),
    routeMs:{p50:percent(latency,.5),p95:percent(latency,.95),p99:percent(latency,.99)},
    candidateMs:{postingP50:percent(simple,.5),scanP50:percent(walk,.5),postingP95:percent(simple,.95),scanP95:percent(walk,.95)},
    visitsP95:percent(visit,.95),broad:{decision:broad.decision,visits:broad.visits,exhausted:broad.exhausted}};
}
const references=Array.from({length:96},(_,i)=>({type:'user',seq:i+1,text:'虚构原话 '+(i+1)}));
const latencies=Array.from({length:128},()=>elapsed(()=>usableAnchors(references))[1]);
const results=sizes.map(workload);
console.log(JSON.stringify({schema:'agentsoul.context-measurement/1',node:process.version,platform:process.platform,queries,
  source:'synthetic-unique-names-and-one-shared-cue',referenceWindow:96,projectMsP95:percent(latencies,.95),results},null,2));
