// Offline estimands. These functions do not edit truth, ranking or human approval.
const mean = xs => xs.reduce((a,b)=>a+b,0)/xs.length;
const prob = x => Number.isFinite(x) && x>=0 && x<=1;
const nonnegative = x => Number.isFinite(x) && x>=0;
export const progress = (remaining, costs=[]) => {
  if(!remaining.length || !remaining.every(nonnegative) || !costs.every(nonnegative)) throw new TypeError('invalid certificate cost');
  return remaining[0]-remaining.at(-1)-costs.reduce((a,b)=>a+b,0);
};
export function preparationBound([lo0,hi0],[lo1,hi1],cost=0) {
  if (![lo0,hi0,lo1,hi1,cost].every(nonnegative) || lo0>hi0 || lo1>hi1) return null;
  return [lo0-hi1-cost, hi0-lo1-cost];
}
export function predictionGain(baseline,forecast,outcome,{unprompted,observed}={}) {
  if(!unprompted || !observed || !prob(baseline)||!prob(forecast)||![0,1].includes(outcome)) return null;
  return (baseline-outcome)**2 - (forecast-outcome)**2;
}
export function attributionBounds(internal,reminded) {
  if(!prob(internal)||!prob(reminded)) return null;
  const benefit=[Math.max(0,reminded-internal),Math.min(reminded,1-internal)];
  return {net:reminded-internal,benefit,
    harm:[Math.max(0,internal-reminded),Math.min(internal,1-reminded)],
    necessaryAmongSuccesses:reminded ? benefit.map(v=>v/reminded) : null};
}
export function observedRange({opportunities:n,successes:s,unknown:m}) {
  if (![s,m,n].every(Number.isSafeInteger) || n<=0 || s<0 || m<0 || s+m>n) return null;
  return [s/n,(s+m)/n];
}

// Score a comparison of eligible decisions under a common, externally defined
// measurement plan only. No opportunistic deletion of failed delivery rows.
export function compareAssignments(rows, left='internal', right='specific') {
  const eligible=rows.filter(r=>r.eligible===true);
  const unknown=reason=>({state:'unidentified',reason,count:eligible.length});
  if(!eligible.length || left===right) return unknown('no-comparison');
  const seen=new Set(), plans=new Set(), scores=[], byGroup=new Map(), arms=new Set();
  for(const row of eligible) {
    const {key,plan,group,action,utility,probabilities:p,prior={}}=row;
    if(!key||seen.has(key)||!group||!plan) return unknown('unbound-opportunity');
    seen.add(key);plans.add(plan);arms.add(action);
    if(!row.preassigned || !row.comparable || !p || ![left,right,action].every(a=>prob(p[a])&&p[a]>0)
        || !Object.values(p).every(prob) || Math.abs(Object.values(p).reduce((a,b)=>a+b,0)-1)>1e-8)
      return unknown('no-overlap');
    if(!prob(utility) || row.observed!==true) return unknown('missing-outcome');
    if(![left,right].every(a=>prob(prior[a]??0))) return unknown('invalid-prior');
    function one(a) {
      const base=prior[a]??0;
      return base+(action===a?(utility-base)/p[a]:0);
    }
    const diff=one(right)-one(left);
    if (!Number.isFinite(diff)) return unknown('numerical');
    scores.push(diff);
    byGroup.set(group,(byGroup.get(group)||0)+diff);
  }
  if(plans.size!==1||![left,right].every(a=>arms.has(a))) return unknown('incomparable');
  const sum=scores.reduce((a,b)=>a+b,0);
  return {state:'estimate',delta:mean(scores),count:scores.length,groups:byGroup.size,
    // sensitivity of sign, not a confidence interval
    worstTotalRemovingOne:sum-Math.max(0,...byGroup.values())};
}

// Permutations are exact only on small, de-duplicated root sets. Presenting a
// summary twice cannot create an extra player. Additional roots require group
// attribution rather than unbounded factorial work.
export function allocateContribution(roots,value) {
  const all=[...new Set(roots)];
  if (!all.length || all.length>10) return null;
  const n=all.length, facts=[1], v=[], credit=Array(n).fill(0);
  for (let i=1;i<=n;i++) facts.push(facts.at(-1)*i);
  for (let mask=0;mask<1<<n;mask++) {
    const subset=all.filter((_,j)=>mask&(1<<j));
    const x=value(subset);
    if(!Number.isFinite(x))return null;
    v.push(x);
    const k=subset.length;
    if(!k)continue;
    for(let j=0;j<n;j++) if(mask&(1<<j)) credit[j]+=(x-v[mask^(1<<j)])*facts[k-1]*facts[n-k]/facts[n];
  }
  return all.map((root,j)=>({root,credit:credit[j]}));
}

// One completed shadow opportunity per original task/version. Gaps are never
// imputed as zero successes. Whole feasible strategies compete, not facts.
export function replayCompetition(receipts,{eta=Math.log(2)}={}) {
  if(!nonnegative(eta) || eta===0 || eta>20) throw new RangeError('invalid learning rate');
  const events=new Map();
  for(const r of receipts) {
    if(!r?.event || !Number.isSafeInteger(r.revision) || r.revision<1) continue;
    const old=events.get(r.event);
    if(!old || old.revision<r.revision) events.set(r.event,r);
    else if(old.revision===r.revision&&JSON.stringify([old.cold,old.ready,old.scale,old.measured,old.group])!==
      JSON.stringify([r.cold,r.ready,r.scale,r.measured,r.group])) throw new Error('conflicting replay');
  }
  const groups=new Map(), totals=[0,0]; let n=0, mix=0, lead=0;
  const share=()=>1/(1+Math.exp(-eta*lead));
  for(const r of events.values()){
    if(!r.measured || !r.group || !nonnegative(r.cold) || !nonnegative(r.ready) ||
       !Number.isFinite(r.scale) || r.scale<=0 || r.cold>r.scale || r.ready>r.scale)continue;
    const c=1-r.cold/r.scale, p=1-r.ready/r.scale;
    mix+=c+(p-c)*share();
    totals[0]+=c; totals[1]+=p; lead+=p-c;n++;
    groups.set(r.group,(groups.get(r.group)||0)+p-c);
  }
  const unknown=events.size-n, positive=[...groups.values()].filter(v=>v>0).sort((a,b)=>b-a);
  let still=lead, remove=0;
  while(still>1e-10&&remove<positive.length) still-=positive[remove++];
  return {settled:n,unknown,groups:groups.size,readyShare:share(),coldShare:1-share(),
    cumulative:lead,overallRange:[lead-unknown,lead+unknown],removeToLoseLead:remove,
    regret:Math.max(...totals)-mix,regretBound:n?Math.log(2)/eta+eta*n/8:null,mode:'shadow'};
}
