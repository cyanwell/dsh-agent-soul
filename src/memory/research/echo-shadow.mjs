// Offline measurements: each stream has a different denominator. No production
// data, settings or learned parameters are mutated, and no judge is called.
import {allocateContribution, attributionBounds, compareAssignments, predictionGain,
  observedRange, preparationBound, replayCompetition} from './echo-competition.mjs';
import {minimumProof, separation} from '../echo-proof.mjs';

function latest(rows,field) {
  const events=new Map();
  for(const r of rows){
    if(typeof r?.[field]!=='string'||!r[field]||!Number.isSafeInteger(r.revision)||r.revision<1)throw Error('unversioned event');
    const k=r[field], old=events.get(k);
    if(!old||old.revision<r.revision)events.set(k,r);
    else if(old.revision===r.revision&&JSON.stringify(old)!==JSON.stringify(r))throw Error('two outcomes for one revision');
  }
  return Array.from(events.values());
}

function residual(e,ready){
  const items=e.units.map(unit=>{
    const free=ready.has(unit.root??unit.id);
    return {...unit,cost:free?0:unit.cost};
  });
  const r=minimumProof(e.needs,items);
  return r.complete&&r.optimal?r.cost:null;
}

function compareProof(e){
  const n=e.prepared;
  if(!Array.isArray(n)||!Array.isArray(e.needs)||!Array.isArray(e.units)||
    e.coverage!=='verified'||!Number.isSafeInteger(e.overhead)||e.overhead<0)return null;
  const roots=new Set(e.units.map(u=>u.root??u.id));
  if(n.some(k=>!roots.has(k)))return null;
  const cold=residual(e,new Set()), warm=residual(e,new Set(n));
  if(cold==null||warm==null)return null;
  const bounds=preparationBound([cold,cold],[warm,warm],e.overhead);
  const split=Array.from(new Set(n)).length<=8?allocateContribution(n,subset=>{
    const r=residual(e,new Set(subset));
    return r==null?null:cold-r;
  }):null;
  return {cold,ready:warm+e.overhead,bounds,split};
}

function compareOutcome(available,left,right) {
  const check=compareAssignments(available,left,right);
  if(check.state!=='estimate')return check;
  // Design-corrected differences need not lie in [-1,1]. Do not use
  // them as success probabilities or manufacture an individual attribution.
  return {...check,estimand:'assignment-effect',left,right};
}

export function auditOpportunities(report) {
  if(report?.version!=='echo-opportunities/1')throw Error('expected echo-opportunities/1');
  const proofs=[],assess=[],forecasts=[],opportunities=latest(report.preparation??[],'event');
  for(const e of opportunities){
    const result=compareProof(e);
    const valid=!!result && e.completeWindow===true && e.independent===true &&
       !e.derivedFromPush && e.protected!==true && !!e.group &&
       Number.isFinite(e.scale) && e.scale>0 && result.cold<=e.scale && result.ready<=e.scale;
    if(result)proofs.push({event:e.event,revision:e.revision,...result,
      separation:Array.isArray(e.worlds)?separation(e.worlds,{closed:e.closed===true}):null});
    // A system-induced echo is outside the unprompted demand population.
    if(!e.derivedFromPush && !e.protected){
      assess.push({event:e.event,revision:e.revision,group:e.group,cold:result?.cold,
        ready:result?.ready,measured:valid,scale:e.scale});
      const g=predictionGain(e.baseline,e.forecast,e.need,{observed:e.completeWindow===true,unprompted:e.independent===true});
      if(g!=null)forecasts.push(g);
    }
  }
  const assigned=latest(report.assignments??[],'key').filter(x=>x.eligible&&!x.protected);
  const perArm=['base','internal','generic','specific'].map(action=>{
    const rows=assigned.filter(x=>x.action===action);
    const n=rows.length, yes=rows.filter(r=>r.observed&&r.success===true).length;
    const unknown=rows.filter(r=>!r.observed||typeof r.success!=='boolean').length;
    return {action,n,yes,unknown,descriptionOnly:observedRange({opportunities:n,successes:yes,unknown})};
  });
  const contrasts=[['base','internal'],['internal','generic'],['generic','specific'],['internal','specific']];
  const effects=contrasts.map(([a,b])=>({a,b,...compareOutcome(assigned,a,b)}));
  const simulated=report.hypotheticalRates;
  return {version:'echo-opportunities/result-1',productionUpdates:0,
    preparation:{opportunities:opportunities.length,excluded:opportunities.length-assess.length,proofs,
      competition:replayCompetition(assess),forecastCount:forecasts.length,
      meanForecastGain:forecasts.length?forecasts.reduce((a,b)=>a+b,0)/forecasts.length:null},
    reminder:{perArm,effects,illustrativeOnly:simulated?attributionBounds(simulated.internal,simulated.specific):null}};
}
