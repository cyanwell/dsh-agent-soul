// Counterfactuals from paired per-question outputs. No model calls or writes.
// Run: node echo-decision-frontier.mjs DEV_DIR OTHER_DIR [--excerpts]
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { DEFAULT_HMM_CONFIG as H } from '../../../src/db/echo-graph-hmm.mjs';
import { compileDeliveryRequirement, missingDeliveryEvidence } from '../../../src/memory/echo-evidence-policy.mjs';

const check = (ok, message) => { if (!ok) throw new Error(message); };
const round6 = x => Math.round(x*1e6)/1e6;
const clean = x => Math.round(x*1e9)/1e9;

// Uniform single increment in one epoch, no competing node, no cooldown.
// split is the share supplied by a seed before the separate graph addition.
// Returns weight eligibility, never a prediction that a message was sent.
export function dwell(delta, damping=1, horizon=128, split=1) {
  check([delta,damping,split].every(Number.isFinite) && delta>=0 && delta<=H.fastTrackMaxTurnDelta &&
    damping>=.15 && damping<=1 && split>=0 && split<=1 &&
    Number.isInteger(horizon) && horizon>0 && horizon<=10000, 'Invalid pulse parameters');
  const d=H.stayDecay, target=H.pushThreshold/damping;
  const equilibrium=delta/(1-d);
  const survives=round6(d*round6(delta))>H.evictFloor;
  const idealCross=target<=H.maxWeight && equilibrium>target
    ? Math.max(H.minTurnsForPush,Math.ceil(Math.log1p(-target/equilibrium)/Math.log(d))) : null;
  const out={delta,damping,horizon,survives,idealCross,equilibrium:clean(Math.min(H.maxWeight,equilibrium)),
    firstDwell:null,peak:0};
  let x=0,visits=0;
  for(let t=1;t<=horizon;t++) {
    x=round6(d*x);
    if(x<=H.evictFloor){x=0;visits=0}
    x=round6(Math.min(H.maxWeight,x+delta*split));
    x=round6(Math.min(H.maxWeight,x+delta*(1-split)));
    if(delta>0)visits++;
    const effective=round6(damping*x);
    out.peak=Math.max(out.peak,effective);
    if(out.firstDwell===null && effective>=H.pushThreshold && visits>=H.minTurnsForPush)out.firstDwell=t;
  }
  return out;
}

export function worstCaseDecision(lo,hi,{miss=1,verify=.4,wrong=4}={}) {
  check([lo,hi,miss,verify,wrong].every(Number.isFinite) && 0<=lo && lo<=hi && hi<=1 &&
    miss>0 && verify>=0 && wrong>0, 'Invalid interval or cost');
  const risks={silent:miss*hi,pointer:verify,body:wrong*(1-lo)};
  // Prefer less exposure on ties. Do not promote a lexical score to a probability.
  const action=Object.keys(risks).reduce((a,b)=>risks[b]<risks[a]-1e-12?b:a);
  return {risks,action};
}

export function memoryPressure(turns,folds,arrival,perFold,initial,limit) {
  check([turns,folds,arrival,perFold,initial,limit].every(Number.isFinite) &&
    Number.isInteger(turns) && turns>0 && Number.isInteger(folds) && folds>=0 &&
    Math.min(arrival,perFold,initial)>=0 && limit>0,'Invalid budget');
  const f=folds/turns, drift=arrival-f*perFold;
  return {breakEvenPerFold:f ? clean(arrival/f) : null,drift:clean(drift),
    turnsToLimit:initial>=limit?0:drift>0?Math.ceil((limit-initial)/drift):null};
}

// Tight lower bound for exact sets with shared, nonnegative weights only.
// Applying it to soft term matches without a common atom identity is invalid.
export function crispBound(ab,bc,massA,massB) {
  check([ab,bc,massA,massB].every(Number.isFinite)&&ab>=0&&ab<=1&&bc>=0&&bc<=1&&
    massA>0&&massB>0&&ab*massA<=massB+1e-12,'Inconsistent masses');
  return Math.max(0,ab-(1-bc)*massB/massA);
}

function index(rows) {
  const m=new Map(rows.map(x=>[x.id,x]));
  check(m.size===rows.length && rows.length>0 && rows.every(x=>typeof x.id==='string' && x.id),'Invalid IDs');
  return m;
}

function compare(ref,arm) {
  const byId=index(arm);
  check(index(ref).size===byId.size,'Unpaired rows');
  const r={n:ref.length,positive:0,missing:0,wins:0,losses:0,changedClusters:0,
    mass:0,rank:0,savedFalseAbstentions:0,savedUnanswerable:0,extraNegativeHigh:0,extraVectors:0};
  const clusters=new Set();
  const high=x=>x.verdict==='high'&&!x.abstained;
  for(const a of ref){
    const b=byId.get(a.id);
    check(b && a.cluster===b.cluster && a.unanswerable===b.unanswerable &&
      (a.recall==null)===(b.recall==null) && [a,b].every(x=>['off','proposal','hybrid'].includes(x.role)),
      'Incompatible query or routing data');
    r.extraVectors+=(b.role!=='off')-(a.role!=='off');
    if(a.unanswerable) {
      r.savedUnanswerable+=b.abstained-a.abstained;
      r.extraNegativeHigh+=high(b)-high(a);
      continue;
    }
    r.positive++;
    if(a.recall==null)r.missing++; // fixed denominator, null contributes no gain
    const delta=(b.recall??0)-(a.recall??0);
    r.mass+=delta;r.rank+=b.mrr-a.mrr;r.savedFalseAbstentions+=a.abstained-b.abstained;
    r.wins+=delta>0;r.losses+=delta<0;
    if(delta!==0)clusters.add(a.cluster);
  }
  return {...r,mass:clean(r.mass),rank:clean(r.rank),changedClusters:clusters.size};
}

function summarize(rows) {
  const pos=rows.filter(x=>!x.unanswerable);
  const count=role=>rows.filter(x=>x.role===role).length;
  return {n:rows.length,positive:pos.length,off:count('off'),proposal:count('proposal'),hybrid:count('hybrid'),
    recall:clean(pos.reduce((s,x)=>s+(x.recall??0),0)/pos.length),
    mrr:clean(pos.reduce((s,x)=>s+x.mrr,0)/pos.length),
    falseAbstentions:pos.filter(x=>x.abstained).length,
    unanswerableSilent:rows.filter(x=>x.unanswerable&&x.abstained).length};
}

// An intentionally fixed excerpt model. Actual snippet selection, late
// reranking, evidence binding and tool calls can change the visible text.
export function projectExcerpts(rows,track,chars=220) {
  const inputs=index(track.questions);
  const groups={};
  for(const row of rows) {
    if(row.verdict!=='high'||row.abstained)continue;
    const q=inputs.get(row.id)?.question;
    check(typeof q==='string','Question absent in frozen input');
    const requirement=compileDeliveryRequirement(q);
    const key=row.unanswerable?'unanswerable':row.top1?'positiveFirstCorrect':'positiveOther';
    const g=groups[key]??={n:0,topPointer:0,allPointers:0};
    g.n++;
    const flags=row.topIds.slice(0,3).map(id=>{
      const doc=track.docTextMap.get(id);
      check(typeof doc==='string','Candidate absent in frozen input');
      return missingDeliveryEvidence(requirement,doc.replace(/\s+/g,' ').slice(0,chars),{
        sourceLength:doc.length,dispersed:row.reason==='long-context-ambiguity',
      });
    });
    check(flags.length>0,'Empty high verdict');
    g.topPointer+=+flags[0];
    g.allPointers+=+flags.every(Boolean);
  }
  return groups;
}

export async function analyze(dev,other,excerpts=false) {
  const read=(base,name)=>JSON.parse(fs.readFileSync(path.join(base,name+'.json'),'utf8'));
  const a=read(dev,'summary'),b=read(other,'summary');
  check(a.holdout===false && b.holdout===true && a.corpusHash && a.corpusHash===b.corpusHash &&
    a.spaceId && a.spaceId===b.spaceId && a.model?.isSynthetic===false && b.model?.isSynthetic===false &&
    a.questionSampleSeed===20261217 && b.questionSampleSeed===20261220,'Incompatible experiments');
  let sets;
  if(excerpts){
    const {buildTrackDatasets,EXPECTED_MANIFEST_SHA256}=await import('./run-echo-v432-elastic-bench.mjs');
    const {loadCorpusManifest}=await import('../competitors/arm-registry.mjs');
    const {DEFAULT_CORPUS_ROOT}=await import('../v4-utils.mjs');
    const {corpusHash}=loadCorpusManifest(DEFAULT_CORPUS_ROOT,{verifyTracks:['t1','t2','t3','t4','t5','t6'],verifyInputFiles:true});
    check(corpusHash===a.corpusHash && corpusHash===EXPECTED_MANIFEST_SHA256,'Frozen corpus mismatch');
    sets=buildTrackDatasets(DEFAULT_CORPUS_ROOT,{holdout:false});
  }
  const cohorts={};
  for(const [base,tag] of [[dev,'dev'],[other,'other']]){
    for(const task of tag==='dev'?['t2','t1','t5']:['t2','t1']){
      const [lexical,proposal,adaptive]=['lexical','proposal','adaptive'].map(k=>read(base,task+'-'+k));
      const text=index(lexical);
      check(!adaptive.some(x=>x.reason==='named-subject-budget'),'Expected ordinary adaptive control');
      const focused=adaptive.map(x=>x.reason==='named-subject-located'?text.get(x.id):x);
      cohorts[tag+'-'+task]={lexical:summarize(lexical),proposal:summarize(proposal),
        adaptive:summarize(adaptive),projectedFocused:summarize(focused),
        proposalOverLexical:compare(lexical,proposal),adaptiveOverLexical:compare(lexical,adaptive),
        savedByKeepingNames:compare(focused,adaptive),
        ...(sets&&tag==='dev'?{projectedExcerpts:projectExcerpts(adaptive,sets[task])}:{})};
    }
  }
  return {corpusHash:a.corpusHash,spaceId:a.spaceId,cohorts,
    pulse:[.07,.12,.18,.25,.30,.18*H.hopDecay,.18*H.hopDecay**2].map(d=>dwell(d)),
    dwellHalfLife:Math.log(.5)/Math.log(H.stayDecay),residualAtShift:H.maxWeight*H.shiftReclaimFactor,
    pressure:[[240,51],[200,18]].map(([n,c])=>memoryPressure(n,c,120,900,4200,6000)),
    minimax:[[0,1],[.1,.25],[.92,.98]].map(([l,u])=>worstCaseDecision(l,u))};
}

if(process.argv[1] && import.meta.url===pathToFileURL(process.argv[1]).href){
  const [dev,other,...extra]=process.argv.slice(2);
  check(dev&&other&&extra.every(x=>x==='--excerpts'),'Expected DEV_DIR OTHER_DIR [--excerpts]');
  process.stdout.write(JSON.stringify(await analyze(dev,other,extra.includes('--excerpts')),null,2)+'\n');
}
