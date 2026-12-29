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

// ── AgentSoul 4.5.1 · Codex Issue 07 (Revision: Reverse Proof Invalidation, Bounded Replay, Conservative Aside) ──

/**
 * Transitive root-to-claim reverse invalidation index (Codex Issue 07 branch.py::Supports).
 * Implements S_q = OR_{P in P_q} AND_{r in P} valid(r).
 * Rejects empty proofs and cyclic claim self-support.
 * Positive support alone never overrides permissions, counter-evidence, or validity clocks.
 */
export function createProofSupportIndex(alternatives = {}) {
  const entries = alternatives instanceof Map
    ? [...alternatives.entries()]
    : (alternatives && typeof alternatives === 'object' ? Object.entries(alternatives) : []);
  const deps = new Map();
  const reverse = new Map();
  const withdrawn = new Set();

  for (const [claimId, rawParts] of entries) {
    if (!STR(claimId)) throw new TypeError('claim id must be a non-empty string');
    const partsArr = Array.isArray(rawParts) ? rawParts : [];
    if (!partsArr.length) throw new Error('empty proof');
    const normalizedParts = [];
    for (const part of partsArr) {
      const roots = [...new Set(Array.isArray(part) ? part : (part instanceof Set ? [...part] : []))];
      if (!roots.length || !roots.every(STR)) throw new Error('empty proof');
      const rootSet = new Set(roots);
      normalizedParts.push(rootSet);
      for (const r of rootSet) {
        if (!reverse.has(r)) reverse.set(r, new Set());
        reverse.get(r).add(claimId);
      }
    }
    deps.set(claimId, normalizedParts);
  }

  // Kahn's traversal validates even 50k-deep chains without exhausting
  // the JS call stack. Each alternative is a separate AND dependency.
  const pending = new Map(), ready = [], dependents = new Map(), alive = new Map();
  for (const [claim, alternatives] of deps) {
    const prior = new Set();
    alive.set(claim, new Set(alternatives));
    for (const proof of alternatives) for (const root of proof) {
      if (deps.has(root)) prior.add(root);
      if (!dependents.has(root)) dependents.set(root, []);
      dependents.get(root).push({claim, proof});
    }
    pending.set(claim, prior.size);
    if (!prior.size) ready.push(claim);
  }
  for (let i=0; i<ready.length; i++) {
    for (const to of reverse.get(ready[i]) || []) {
      const degree=pending.get(to)-1;
      pending.set(to,degree);
      if (degree===0) ready.push(to);
    }
  }
  if (ready.length !== deps.size) throw new Error('cyclic proof support');

  function surviving(claimId) {
    return Array.from(alive.get(claimId) || [], proof=>[...proof]);
  }

  function isSupported(claimId) {
    return (alive.get(claimId)?.size || 0)>0;
  }

  function invalidate(origin) {
    if (!STR(origin)) throw new TypeError('origin root key required');
    if (withdrawn.has(origin)) return {};
    withdrawn.add(origin);
    const touched=new Set(), queue=[origin];
    if (alive.has(origin)) {
      alive.get(origin).clear();
      touched.add(origin);
    }
    // Only a last surviving proof can change the truth of a derived dependency.
    // A backup proof cuts off traversal at its claim. No unrelated scan.
    for (let i=0; i<queue.length; i++) {
      for (const {claim,proof} of dependents.get(queue[i]) || []) {
        const alternatives=alive.get(claim);
        if (!alternatives.delete(proof)) continue;
        touched.add(claim);
        if (!alternatives.size) queue.push(claim);
      }
    }
    return Object.fromEntries([...touched].sort().map(k=>[k,isSupported(k)?'other-proof':'review']));
  }

  function affectedBy(origin) {
    return [...(reverse.get(origin) || [])].sort();
  }

  function snapshot() {
    let supportedClaims = 0;
    for (const alternatives of alive.values()) if (alternatives.size) supportedClaims++;
    const reviewClaims = deps.size-supportedClaims;
    return {
      claims: deps.size,
      withdrawnCount: withdrawn.size,
      supportedClaims,
      reviewClaims,
    };
  }

  return {
    surviving,
    isSupported,
    invalidate,
    affectedBy,
    withdrawnRoots: () => [...withdrawn],
    snapshot,
  };
}

/**
 * Bounded sequential paired replay with worst-single-group replacement lower bound
 * (Codex Issue 07 evidence.py::scores & barrier).
 * Computes E_n = prod(1 + lambda * g_t), lower = E_n * (1 - lambda) / max_t(1 + lambda * g_t),
 * and Ville barrier B_j = j*(j+1) / alphaBudget.
 */
export function scoreBoundedReplay(
  gains,
  { stake = 0.5, candidateIndex = 1, alphaBudget = 0.05 } = {},
) {
  if (!Number.isFinite(stake) || stake <= 0 || stake >= 1) {
    throw new RangeError('stake outside (0,1)');
  }
  if (!Number.isSafeInteger(candidateIndex) || candidateIndex <= 0) {
    throw new RangeError('preassigned candidate index required');
  }
  if (!Number.isFinite(alphaBudget) || alphaBudget <= 0 || alphaBudget >= 1) {
    throw new RangeError('alphaBudget outside (0,1)');
  }
  if (!Array.isArray(gains)) {
    throw new TypeError('gains array required');
  }
  let raw = 1;
  let largest = null;
  for (const g of gains) {
    if (typeof g !== 'number' || !Number.isFinite(g) || g < -1 || g > 1) {
      throw new RangeError('bounded paired gain in [-1,1] required');
    }
    const term = 1 + stake * g;
    raw *= term;
    largest = largest === null ? term : Math.max(largest, term);
  }
  const lower = largest === null ? 1 : (raw * (1 - stake)) / largest;
  const threshold = (candidateIndex * (candidateIndex + 1)) / alphaBudget;
  const allowed = gains.length > 0 && lower >= threshold;
  return {
    state: allowed ? 'eligible-for-sandbox' : 'hold',
    count: gains.length,
    raw,
    lower,
    threshold,
    allowed,
    automaticFactWrite: false,
  };
}

/**
 * Conservative worst-case expected net gain L_m for ONE optional proactive aside slot
 * (Codex Issue 07 §9 & branch.py::surface).
 * Hard pre-filter: unauthorized/expired/withdrawn items must be excluded from `available`;
 * when `disputed === true`, single-sided choices are strictly removed so a dispute can never
 * be packaged as settled truth. Tie-breaking strictly prefers quiet > contrast > single.
 */
export function evaluateAsideSurfaceValue({
  relevance = 0,
  interval = [0, 1],
  disturbance = 0,
  available = ['single', 'contrast'],
  disputed = false,
  utility = null,
} = {}) {
  const r = Number(relevance);
  const d = Number(disturbance);
  const lo = Array.isArray(interval) ? Number(interval[0]) : NaN;
  const hi = Array.isArray(interval) ? Number(interval[1]) : NaN;
  if (!Number.isFinite(r) || r < 0 || r > 1 || !Number.isFinite(d) || d < 0 || !Number.isFinite(lo) || !Number.isFinite(hi) || lo < 0 || hi > 1 || lo > hi) {
    throw new RangeError('invalid interval, relevance, or disturbance cost');
  }
  const avail = new Set(Array.isArray(available) ? available : []);
  const uOk = Number.isFinite(Number(utility?.correct)) ? Number(utility.correct) : 4;
  const uErr = Number.isFinite(Number(utility?.wrong)) ? Number(utility.wrong) : 6;
  const uPair = Number.isFinite(Number(utility?.contrast)) ? Number(utility.contrast) : 2;
  const cCtx = Number.isFinite(Number(utility?.contextCost)) ? Number(utility.contextCost) : 1;

  const bounds = { quiet: 0 };
  if (avail.has('contrast')) {
    bounds.contrast = uPair * r - cCtx - d;
  }
  if (!disputed) {
    if (avail.has('single')) {
      // Worst-case probability p in [lo, hi] for a single-sided claim: uOk*p - uErr*(1-p) is increasing in p.
      bounds.single = r * (uOk * lo - uErr * (1 - lo)) - cCtx - d;
    }
    if (avail.has('foreground')) {
      // Two-arm formulation matching revision.md §9 where interval=[lo, hi] is Pr(cache | need):
      bounds.foreground = r * (uOk - (uOk + uErr) * hi) - cCtx - d;
    }
    if (avail.has('cache')) {
      bounds.cache = r * ((uOk + uErr) * lo - uErr) - cCtx - d;
    }
  }

  // Deterministic tie-breaking: quiet > contrast > single > foreground > cache.
  const priority = ['quiet', 'contrast', 'single', 'foreground', 'cache'];
  let choice = 'quiet';
  let bestVal = bounds.quiet;
  for (const key of priority) {
    if (!Object.hasOwn(bounds, key)) continue;
    if (bounds[key] > bestVal + 1e-12) {
      bestVal = bounds[key];
      choice = key;
    }
  }
  return {
    choice,
    netValue: bestVal,
    bounds,
    disputed: Boolean(disputed),
    writeFacts: false,
    notify: false,
    alterBaseline: false,
  };
}
export { DURABILITY_LEVELS, resolveDurabilityOverlay, createDerivedHandleRegistry } from './echo-durability-handles.mjs';
