// ECHO 4.4. Callers derive authority from the original source. Scores, heat,
// number of citations and sequence order never confer authority.
const STR = v => typeof v === 'string' && v.trim() && v.length <= 512;
const unique = xs => [...new Set(xs)];
export const proofKey = x => JSON.stringify([x.echoSourceId ?? x.sourceId ?? '', x.ptr ?? x.id ?? '', x.revision ?? '']);

// Evaluate an immutable stream of typed decisions in ONE scope. A replaced
// identity stays retired after a later withdrawal, expiry or erasure. Keep
// tombstones, never the unavailable body, in the projection.
export function decisionAt(events, { scope, owner, validAt, knownAt, readable = () => true }) {
  if (!STR(scope) || !STR(owner) || !Number.isFinite(validAt) || !Number.isFinite(knownAt))
    throw new TypeError('scope, owner and both clocks are required');
  const byId = new Map(), retired = new Set(), issues = [];
  const rows = events.filter(e => e && e.scope === scope && e.owner === owner &&
    e.authorized === true && Number.isFinite(e.recorded) && e.recorded <= knownAt &&
    Number.isFinite(e.effective) && e.effective <= validAt)
    .sort((a,b) => a.recorded-b.recorded || (a.sequence || 0)-(b.sequence || 0));
  for (const e of rows) {
    if (!STR(e.id) || byId.has(e.id) || !['assert','correct','withdraw'].includes(e.action)) {
      issues.push('invalid-identity'); continue;
    }
    if (e.action !== 'withdraw' && !STR(e.value) && !e.erased) {
      issues.push('missing-value'); continue;
    }
    const targets = unique(e.targets || []);
    if (e.action !== 'assert') {
      if (!targets.length || !targets.every(t => byId.has(t) && byId.get(t).action !== 'withdraw' && !retired.has(t))) {
        issues.push('unbound-change'); continue;
      }
      for (const target of targets) retired.add(target);
    } else if (targets.length) { issues.push('unexpected-target'); continue; }
    byId.set(e.id, e);
  }
  const current = [], blocked = [];
  for (const e of byId.values()) {
    if (e.action==='withdraw' || retired.has(e.id)) continue;
    if (e.expires != null && (!Number.isFinite(e.expires) || e.expires<=validAt)) { blocked.push(e.id); continue; }
    if (e.erased || !readable(e)) { blocked.push(e.id); continue; }
    current.push({id:e.id,value:e.value});
  }
  const values = unique(current.map(e=>e.value));
  const state = issues.length || blocked.length ? 'unknown' : values.length>1 ? 'conflict'
    : values.length ? 'active' : retired.size ? 'withdrawn' : 'unknown';
  return {state, value:state==='active'?values[0]:null, current, retired:[...retired], blocked, issues};
}

// Exact minimum-cost union of small sets of local obligations. A candidate
// can require a bundle of other atoms. Charge each shared original only once.
// Limit search explicitly, so a cheap incomplete prefix is never a certificate.
export function minimumProof(requirements, units, {budget=Infinity, maxStates=4096, maxItems=64}={}) {
  const need = unique(requirements), count = need.length;
  const fail=(why,missing=need)=>({state:why,complete:false,optimal:false,selected:[],cost:null,missing});
  if (!count || need.some(x=>!STR(x))) return fail('no-requirements');
  if (count>16 || units.length>Math.min(128,maxItems) || !Number.isInteger(maxStates) || maxStates<1) return fail('limit');
  const bits=new Map(need.map((x,i)=>[x,1<<i])), all=(1<<count)-1;
  const byId=new Map();
  for(const x of units) {
    if (!x || !STR(x.id) || !Number.isSafeInteger(x.cost) || x.cost<0 || byId.has(x.id))
      return fail('invalid-unit');
    byId.set(x.id,x);
  }
  const closures = new Map(), visiting = new Set();
  function close(id) {
    if (closures.has(id)) return closures.get(id);
    const u=byId.get(id);
    if (!u || u.available!==true || visiting.has(id)) return null;
    visiting.add(id);
    const ids = new Set([id]);
    for(const other of u.requires??[]) {
      const branch=close(other);
      if(!branch) {visiting.delete(id); closures.set(id,null);return null;}
      for(const key of branch) ids.add(key);
    }
    visiting.delete(id);
    closures.set(id,ids);
    return ids;
  }
  const options = [], covered = new Set();
  for (const u of units) {
    const ids=close(u.id);
    if (!ids) continue;
    let mask=0;
    for(const id of ids) for(const role of byId.get(id).covers??[]) if(bits.has(role)) {
      mask |= bits.get(role); covered.add(role);
    }
    if (mask) options.push({mask,ids});
  }
  if (covered.size!==count) return fail('missing',need.filter(k=>!covered.has(k)));
  const choices=need.map((_,i)=>options.filter(o=>o.mask&(1<<i)));
  let best=null, visits=0, exhausted=false, exceeded=false;
  const seen = new Map(), shared = new Set();
  for(const u of units) for(const dep of u.requires??[]) shared.add(dep);
  // Only dependency ids can be free in a later selection. Mark the selected
  // providers as well when referenced as shared prerequisites.
  function search(mask,selected,cost) {
    if(exhausted || best && cost>=best.cost) return;
    if(cost>budget) { exceeded=true; return; }
    if(mask===all){best={selected:[...selected],cost};return;}
    const state=shared.size?JSON.stringify([mask,[...selected].filter(x=>shared.has(x)).sort()]):mask;
    if(seen.has(state)&&seen.get(state)<=cost) return;
    if(++visits>Math.min(65536,maxStates)){exhausted=true;return;}
    seen.set(state,cost);
    let fewest=null;
    for(let i=0;i<count;i++) if(!(mask&(1<<i))&&(!fewest || choices[i].length<fewest.length)) fewest=choices[i];
    for(const {mask:more,ids} of fewest) {
      const next=new Set(selected);let add=0;
      for(const id of ids) if(!next.has(id)){next.add(id); add+=byId.get(id).cost;}
      if(!Number.isSafeInteger(cost+add)){exhausted=true;return;}
      search(mask|more,next,cost+add);
      if(exhausted) break;
    }
  }
  search(0,new Set(),0);
  if(!best) return fail(exhausted?'limit':exceeded?'budget':'missing');
  return {...best,state:'supported',complete:true,optimal:!exhausted,visits,missing:[]};
}

// No implicit cross-source or cross-version joins. Bind an approved ordinal
// only to the exact list and version identified by the reply.
export function bindApprovedEntry({sourceId,scope,replyTo,revision,ordinal,authorized,active}, lists) {
  if (authorized!==true || active!==true) return {state:'unknown',missing:['approval']};
  if (![sourceId,scope,replyTo,revision].every(STR) || !Number.isInteger(ordinal) || ordinal<1)
    return {state:'unknown',missing:['binding']};
  const matches=lists.filter(u=>u.sourceId===sourceId&&u.scope===scope&&u.ptr===replyTo&&
    u.revision===revision && u.available===true);
  if(matches.length!==1) return {state:matches.length?'conflict':'unknown',missing:['original']};
  const row=matches[0].entries?.[ordinal-1];
  if(!STR(row)) return {state:'unknown',missing:['ordinal']};
  return {state:'supported',sourceId,scope,ptr:replyTo,revision,ordinal,text:row};
}

// Weighted unresolved pairs, grouped by observation and answer. Accept only a
// declared, closed local support. A zero denominator says nothing about truth.
export function separation(masses,{closed=false}={}) {
  if(!closed||!masses.length) return null;
  const joint=new Map(), totals=new Map();
  for(const {observation,answer,mass=1} of masses) {
    if(!Number.isFinite(mass)||mass<=0||answer==null||observation==null) return null;
    if(!joint.has(observation)) joint.set(observation,new Map());
    const cell=joint.get(observation);
    cell.set(answer,(cell.get(answer)||0)+mass);
    totals.set(answer,(totals.get(answer)||0)+mass);
  }
  const cross=group=>{let s=0,k=0;for(const x of group.values()){k+=s*x;s+=x;}return k;};
  const denom=cross(totals);
  if(!denom || !Number.isFinite(denom)) return null;
  return 1-[...joint.values()].reduce((a,b)=>a+cross(b),0)/denom;
}
