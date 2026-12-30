// Shared, read-only memory surface. Missing capabilities remain unknown.
// Do not read raw logs, open the ledger or spin up an embedder to draw this.
import {compileAnswerInheritance, compileQueryCoverage, estimateTokensLite} from './echo-information-inheritance.mjs';
import {evaluateClusterPromotionGate} from './echo-offline-rsi.mjs';

export const memoryLayers=Object.freeze([
  {id:'sources',name:'来源',tabs:['ledger','diary','sync'],about:'从已接入的原话、日记与账本核实出处。'},
  {id:'recall',name:'检索',tabs:['search','starmap'],about:'按原文、关系与主题找候选。命中相关内容仍要核对证据。'},
  {id:'evidence',name:'证据',tabs:['review','inheritance'],about:'区分更正、矛盾和缺答，核对一个结论依赖的原话。'},
  {id:'delivery',name:'上下文',tabs:['delivery','hmm'],about:'图脉冲提出线索。有向继承检查依据，换气和会话调度限制本轮占用。'},
  {id:'quality',name:'评估',tabs:['observatory','evolution','doctor'],about:'分开查看运行回执、离线配对结果和系统状态。'},
].map(l=>Object.freeze({...l,tabs:Object.freeze(l.tabs)})));

const metric=n=>typeof n==='number'&&Number.isFinite(n)&&n>=0?n:null;
const only=(obj,keys)=>Object.fromEntries(keys.map(k=>[k,metric(obj?.[k])]));
export function memoryOverview({kernel,hasSource,ledger,hmm,dispatcher,context}={}){
  let status=null,board=null;
  try{status=kernel?.getStatus?.();}catch{}
  try{board=context?.();}catch{}
  return {schema:'agentsoul.echo-hub/1',layers:memoryLayers,
    ports:{source:!!hasSource,ledger:!!ledger,graph:!!hmm,dispatcher:!!dispatcher,
      retrieval:typeof kernel?.recall==='function',context:typeof kernel?.createContextScope==='function',
      verification:!!kernel?.turnRecheck,pulseReview:!!kernel?.pulseReview,
      handoff:typeof kernel?.commitPageIns==='function',onechat:!!board},
    process:only(status?.counters,['totalRecalls','cragHigh','cragAmbiguous','cragAbstain','coldPageIns',
      'acceptedEchoItems','stagedColdPageIns','committedColdPageIns','revokedColdPageIns','rejectedColdPageIns',
      'duplicateInjectionCount','selfEchoFiltered','outcomesObserved','citationsRecorded','ignoresRecorded']),
    latest:only(status?.latestTrace,['returnedCount','elapsedMs']),
    workspace:only(board,['topics','active','waiting','paused','pendingReview','admitted','reviewed','rejected','contextTokens','window']),
    telemetryOnly:true,grantsPermission:false,applied:false};
}
function invalid(){
  throw Object.assign(new RangeError('Invalid read-only input'),{code:'INVALID_SAMPLE'});
}
export function inspectEvidence(input){
  const {query,passage}=input||{};
  if(typeof query!=='string'||query.length>768||!query.trim()||
    typeof passage!=='string'||passage.length>3600||!passage.trim())invalid();
  const support=compileQueryCoverage(query,{skipReverse:true,maxTextChars:3600})(passage);
  const gate=compileAnswerInheritance(query).inspect(passage,passage);
  return {effectiveScore:support.effectiveScore,contradiction:support.hasPureContradiction,
    correction:support.hasSupersessionOrCorrection,reason:gate.reason||null,
    suggestion:support.hasPureContradiction?'compare':gate.reason?'reopen':'verify',
    estimatedTokens:estimateTokensLite(passage),proven:false,automaticDelivery:false,
    evidenceOnly:true,grantsPermission:false};
}

// Rows are explicitly paired by unique independent cluster. Do not present
// a series of turns in one session as independent experiments.
export function compareMemoryTrials(input,reviewEvolution){
  if(!Array.isArray(input?.pairs)||!input.pairs.length||input.pairs.length>512)invalid();
  const sources=new Set(),domains=new Map();
  const baseline=[],candidate=[];
  for(const row of input.pairs){
    const {cluster,domain,before,after}=row??{};
    if(typeof cluster!=='string'||!cluster.trim()||cluster.length>72||sources.has(cluster.trim())||
       typeof domain!=='string'||!domain.trim()||domain.length>40||
       [before,after].some(v=>metric(v)===null||v>1))invalid();
    sources.add(cluster.trim());baseline.push(before);candidate.push(after);
    const group=domains.get(domain.trim())||{total:0,delta:0};
    group.total++;group.delta+=after-before;domains.set(domain.trim(),group);
  }
  const domainBreakdown=[...domains].map(([domain,item])=>({domain,delta:item.delta/item.total}));
  const stats=evaluateClusterPromotionGate(baseline,candidate,{domainBreakdown});
  // An interactive preview has no independent reviewer or signed holdout.
  const review=reviewEvolution({source:'interactive',baseline,candidate,domainBreakdown});
  return {count:sources.size,domains:domains.size,meanDelta:stats.meanDelta,
    confidenceFloor:stats.jointLowerBound??null,regressions:stats.regressedDomains.length,
    statisticalReasons:stats.reasons,status:review.status,step:review.step,
    reasons:review.reasons,applied:false,autoPublish:false,grantsPermission:false};
}
