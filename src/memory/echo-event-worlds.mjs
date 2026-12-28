// Offline research. There are no corpus or application imports. Authority
// tags describe the fixture's source contract, never a lexical similarity.
export const OMITTED = 'unresolved';
const tuple=(...xs)=>JSON.stringify(xs);

function validKey(k) {
  return !!k && typeof k.scope==='string' && k.scope.trim().length>0 &&
    typeof k.key==='string' && k.key.trim().length>0;
}
function different(a,b){
  return validKey(a)&&validKey(b)&&a.scope===b.scope&&a.key!==b.key;
}
function same(a,b) {
  return validKey(a)&&validKey(b)&&a.scope===b.scope&&a.key===b.key;
}
function blockers(a,b){
  const out=[];
  if(different(a.atom,b.atom))out.push('incompatible-atom-keys');
  if(different(a.episode,b.episode))out.push('incompatible-episode-keys');
  if(different(a.phase,b.phase))out.push('exclusive-phases');
  return out;
}
function idIndex(mentions){
  const ids=new Map();
  for(const [i,m]of mentions.entries()){
    if(!m||typeof m.id!=='string'||!m.id||ids.has(m.id))throw new Error('missing or duplicate mention');
    for(const key of ['atom','phase','episode'])if(m[key]!=null&&!validKey(m[key]))throw new Error('incomplete scoped key');
    ids.set(m.id,i);
  }
  return name=>{if(!ids.has(name))throw new Error('unknown mention');return ids.get(name);};
}

export function compileWorlds(input,{limit=96}={}){
  const m=input.mentions;
  if(!Array.isArray(m))throw new Error('mentions required');
  const n=m.length;
  const unresolved=reason=>({state:reason,compare:()=>({identity:OMITTED,order:OMITTED,reason})});
  if(!n||n>limit||input.truncated||m.some(r=>r?.allowed===false))return unresolved('incomplete');
  const index=idIndex(m),parent=m.map((_,i)=>i);
  const labels=m.map(x=>x.id),episodes=m.map(x=>x.episode?{scope:x.episode.scope,key:x.episode.key}:null);
  function find(i){
    while(i!==parent[i]){parent[i]=parent[parent[i]];i=parent[i]}
    return i;
  }
  function join(i,j) {parent[find(j)]=find(i)}
  const keys=new Map();
  for(const [i,r]of m.entries()){
    if(!r.atom)continue;
    const id=tuple(r.atom.scope,r.atom.key);
    if(keys.has(id))join(keys.get(id),i);else keys.set(id,i);
  }
  for(const [a,b] of input.equal??[])join(index(a),index(b));
  const component=m.map((_,i)=>find(i));
  const componentKey=(i,j)=>tuple(Math.min(component[i],component[j]),Math.max(component[i],component[j]));
  const cuts=new Map();
  function separate(i,j,reasons) {
    const key=componentKey(i,j);
    if(!cuts.has(key))cuts.set(key,new Set());
    for(const reason of reasons)cuts.get(key).add(reason);
  }
  for(let i=0;i<n;i++)for(let j=0;j<i;j++){
    const reasons=blockers(m[i],m[j]);
    if(reasons.length)separate(i,j,reasons);
  }
  for(const [a,b]of input.different??[])separate(index(a),index(b),['asserted-distinct']);
  for(let i=0;i<n;i++)if(cuts.has(componentKey(i,i)))return unresolved('identity-conflict');

  // D[i][j] bounds t[j]-t[i]. Node n is a reference clock, not a mention.
  // Each distinct clock contributes ONE offset, shared by its readings.
  // Without a calibration, retain the offset as an unconstrained variable.
  const domains=new Map();
  for(const r of m)if(r.clock!=null){
    if(typeof r.clock!=='string'||!r.clock)throw Error('missing clock domain');
    if(!domains.has(r.clock))domains.set(r.clock,n+1+domains.size);
  }
  const size=n+1+domains.size;
  if(size>limit+1)return unresolved('incomplete');
  const D=Array.from({length:size},(_,i)=>Array.from({length:size},(_,j)=>i===j?0:Infinity));
  const maxBound=Math.floor(Number.MAX_SAFE_INTEGER/(2*size));
  function range(i,j,x){
    if(!Array.isArray(x)||x.length!==2||!x.every(t=>Number.isSafeInteger(t)&&Math.abs(t)<=maxBound)||x[0]>x[1])
      throw new Error('invalid interval; normalize clocks and units first');
    D[i][j]=Math.min(D[i][j],x[1]);D[j][i]=Math.min(D[j][i],-x[0]);
  }
  for(const [clock,node]of domains){
    if(Object.hasOwn(input.clockOffsets??{},clock))range(n,node,input.clockOffsets[clock]);
  }
  for(const [i,row]of m.entries()){
    range(i,component[i],[0,0]);
    // Notes, plans, estimates and uncertified reported times never become event times;
    // certified timestamps and explicitly clocked recorded_ts timestamps enter their own clock domain.
    if(row.occurred!=null&&(row.timeBasis==='certified'||(row.timeBasis==='recorded_ts'&&row.clock!=null)))range(domains.get(row.clock)??n,i,row.occurred);
  }
  for(const [a,b,lo,hi]of input.lags??[])range(index(a),index(b),[lo,hi]);
  for(let k=0;k<size;k++){
    for(let i=0;i<size;i++){
      if(!Number.isFinite(D[i][k]))continue;
      for(let j=0;j<size;j++){
        D[i][j]=Math.min(D[i][j],D[i][k]+D[k][j]);
        if(i===j&&D[i][i]<0)return unresolved('time-conflict');
      }
    }
  }
  function compare(left,right){
    const i=index(left),j=index(right);
    const hi=D[i][j],lo=-D[j][i];
    const order=lo>0?'before':hi<0?'after':lo===0&&hi===0?'coincident':OMITTED;
    const withheld=[...(cuts.get(componentKey(i,j))??[])];
    if(lo>0||hi<0)withheld.push('disjoint-time');
    const identity=component[i]===component[j]?'same':withheld.length?'different':OMITTED;
    return {identity,order,sameEpisode:same(episodes[i],episodes[j])?true:different(episodes[i],episodes[j])?false:null,
      lag:[lo,hi].map(z=>Number.isFinite(z)?z||0:null),blockers:withheld};
  }
  // A cheapest potential from a virtual source with zero-cost entry to
  // every node. Minima of feasible potentials also obey all upper bounds.
  const potential=Array.from({length:size},(_,v)=>Math.min(...D.map(row=>row[v])));
  function examples(left,right,{preferLag}={}){
    const pair=compare(left,right),i=index(left),j=index(right);
    function realize(together){
      if(together?pair.identity==='different':pair.identity==='same')return null;
      // Choose a visible separation if the requested example allows it.
      // This preference is only for display, never used in compare().
      const wish=together?0:preferLag;
      let p=potential;
      if(Number.isSafeInteger(wish)&&Math.abs(wish)<=maxBound&&-D[j][i]<=wish&&wish<=D[i][j]){
        const z=Math.min(potential[i],potential[j]-wish);
        p=potential.map((v,k)=>Math.min(v,z+D[i][k],z+wish+D[j][k]));
      }
      const relative=k=>p[k]-p[n]||0;
      const actors=new Map();
      const events=labels.map((ref,k)=>{
        const root=together&&component[k]===component[j]?component[i]:component[k];
        if(!actors.has(root))actors.set(root,actors.size+1);
        return {ref,event:actors.get(root),time:relative(k)};
      });
      const clocks=[...domains].map(([device,k])=>({device,offset:relative(k)}));
      return {events,clocks};
    }
    return {together:realize(true),apart:realize(false)};
  }
  return {state:'feasible',compare,examples};
}

// Claim status is orthogonal to event identity. Only explicit, accepted
// record revisions retire a claim. A revision of a successor never restores
// a predecessor. Copies reference the same root and do not create votes.
export function projectRole(worlds,anchor,role,claims,revisions=[]) {
  const unresolved={state:OMITTED,roots:[],possible:[]};
  if(worlds.state!=='feasible')return {...unresolved,state:worlds.state};
  const index=new Map();
  for(const row of claims){
    if(row.allowed===false)return unresolved;
    if(!row.root||!row.mention||!row.role||row.value==null||row.value===''||
       !['string','boolean','number'].includes(typeof row.value)||(typeof row.value==='number'&&!Number.isFinite(row.value)))
      throw Error('incomplete claim');
    const key=tuple(row.mention,row.role,row.value,row.status);
    const old=index.get(row.root);
    if(old && old.key!==key)return {...unresolved,state:'provenance-conflict'};
    index.set(row.root,{row,key});
  }
  const retired=new Set(),edges=new Map();
  for(const change of revisions){
    const before=index.get(change.old)?.row,after=index.get(change.by)?.row;
    if(change.verified!==true || !before || !after || before.role!==after.role ||
       !['asserted','withdrawal'].includes(after.status) ||
       worlds.compare(before.mention,after.mention).identity!=='same')
      return {...unresolved,state:'revision-unresolved'};
    retired.add(change.old);
    const dests=edges.get(change.old)??[];
    dests.push(change.by);edges.set(change.old,dests);
  }
  const visiting=new Set(),done=new Set();
  const cyclic=x=>{
    if(visiting.has(x))return true;
    if(done.has(x))return false;
    visiting.add(x);
    if((edges.get(x)??[]).some(cyclic))return true;
    visiting.delete(x); done.add(x); return false;
  };
  if([...edges.keys()].some(cyclic))return {...unresolved,state:'revision-conflict'};
  const roots=[],possible=[],values=new Set();
  for(const {row} of index.values()){
    if(retired.has(row.root)||row.role!==role||row.status!=='asserted')continue;
    const same=worlds.compare(anchor,row.mention).identity;
    if(same==='different')continue;
    if(same==='same'){roots.push(row.root);values.add(row.value)}
    else possible.push(row);
  }
  const maybe=possible.map(x=>x.root).sort();
  const state=values.size>1?'claim-conflict':values.size===0||possible.some(r=>!values.has(r.value))?OMITTED:'unique-in-scope';
  return {state,roots:roots.sort(),possible:maybe,...(state==='unique-in-scope'?{value:[...values][0]}:{})};
}

// The choice set must explicitly include a fresh event and unlinked
// explanations when feasible. Repetition of a possible world has no weight.
// A missing read is a possible outcome: it cannot be counted as certain gain.
export function nextRead(worlds,reads,{maxWorlds=4096,maxActions=128}={}) {
  if(!Array.isArray(worlds)||!Array.isArray(reads)||worlds.length>maxWorlds||reads.length>maxActions)return null;
  const answers=new Set(worlds.map(w=>w.answer));
  if(!worlds.length||answers.size<2)return null;
  const offers=[];
  for(const a of reads){
    if(a.allowed!==true||!Number.isFinite(a.cost)||a.cost<=0)continue;
    const buckets=new Map();
    for(const w of worlds){
      const options=w.outcomes?.[a.id]??[null];
      if(!Array.isArray(options)||options.length===0)throw Error('enumerate missing replies explicitly');
      for(const reply of options){
        if(!buckets.has(reply))buckets.set(reply,new Set());
        buckets.get(reply).add(w.answer);
      }
    }
    const worst=Math.max(...[...buckets.values()].map(x=>x.size));
    const gain=answers.size-worst;
    if(gain>0)offers.push({id:a.id,cost:a.cost,gain,worst});
  }
  offers.sort((a,b)=>b.gain*a.cost-a.gain*b.cost||a.cost-b.cost||a.id.localeCompare(b.id));
  return offers[0]??null;
}

// This surface recognizer is illustrative; never substitute an extracted
// temporal expression or reported claim for an authenticated event key.
export function inspectUtterance(row){
  if(row.allowed===false)return {state:'not-in-scope'};
  const s=String(row.text??'').normalize('NFKC').trim();
  const clocks=[...s.matchAll(/(?<!\d)(?:[01]?\d|2[0-3]):[0-5]\d(?!\d)/gu)].map(m=>m[0]);
  const actions=[...s.matchAll(/签到|开场|散场|改址|提交|批准|撤回|恢复|回滚|重试|发布|切换|重启|报警|确立|设立|变更|改为|转为|调整|改回|退回|撤销|废弃|废止|退役|下线|停用|更名|改名|并存|冲突|未决|搁置|暂定/gu)];
  const terms=actions.map(m=>m[0]);
  const question=/[?？]|是不是|是否|为何|为什么/u.test(s);
  const negative=/没|不|未曾|未能|未必|并非|无关|否认|无法/u.test(s);
  const denied=negative||actions.some(a=>/未(?:再|被|完成|正常|成功|及时|按时)?$/u.test(s.slice(0,a.index)))||
    /未(?:导致|造成|引发|触发|完成|执行|成功)/u.test(s);
  const uncertain=/可能|也许|或许|怀疑|据说|猜测|似乎|未确认|假如|如果|计划|打算|预计|预期|准备|提议/u.test(s);
  const claim=/因为|因此|导致|使得|从而|引发|造成|归因于|起因是|源于|致使/u.test(s);
  const sequence=/之后|之前|以前|随后|先.+再|然后|后来|接着|后.*才/u.test(s)||actions.some((action,i)=>{
    if(i+1===actions.length)return false;
    const middle=s.slice(action.index+action[0].length,actions[i+1].index);
    return /^\s*(?:以|之)?后(?!勤|台|备|果|者|端)/u.test(middle);
  });
  const attribution=question?'question':denied?'denied':uncertain?'tentative':claim?'attributed':sequence?'narrated-order':'no-link';
  return {ref:row.ref, speaker:row.speaker,terms,clocks,attribution,
    causalEffect:'unidentified',hardConstraints:[]};
}

const ZH_STATE_WITHDRAWN_RE=/(?:被?撤销|已?撤回|已?废弃|已?废止|已?退役|已?下线|已?停用|不再适用|不再有效|已?取消|已?移除|\b(?:withdrawn|revoked|retired|deprecated|cancelled|canceled)\b)/iu;
const ZH_STATE_UNRESOLVED_RE=/(?:两种并存|并存的?取值|存在冲突|未决|待定|暂未确定|搁置|悬而未决|争议|尚无定论|\b(?:unresolved|disputed|conflicting|pending|tbd)\b)/iu;
const ZH_STATE_REVISED_RE=/(?:变更为|调整为|改为|转为|改回为?|回退为|更新为|更名为|改名为|改称为|替换为|取代为|\b(?:changed to|updated to|reverted to|renamed to|replaced by)\b)/iu;
const ZH_STATE_ESTABLISHED_RE=/(?:首次确立为|此后确立为|确立为|设立为|设为|正式启用|正式上线|\b(?:established as|set to|initialized to)\b)/iu;

/**
 * Pure read-only Chinese/English state transition classifier for evolution timeline projections.
 * Never mutates records and never upgrades textual attribution to causal identification.
 */
export function classifyChineseStateTransition(text){
  const s=String(text??'').normalize('NFKC').trim();
  if(!s)return {status:'active',transition:'none',causalEffect:'unidentified'};
  if(ZH_STATE_WITHDRAWN_RE.test(s))return {status:'withdrawn',transition:'withdraw',causalEffect:'unidentified'};
  if(ZH_STATE_UNRESOLVED_RE.test(s))return {status:'unresolved',transition:'conflict',causalEffect:'unidentified'};
  if(ZH_STATE_REVISED_RE.test(s))return {status:'active',transition:'revise',causalEffect:'unidentified'};
  if(ZH_STATE_ESTABLISHED_RE.test(s))return {status:'active',transition:'establish',causalEffect:'unidentified'};
  return {status:'active',transition:'none',causalEffect:'unidentified'};
}

function timelineOrderKey(row){
  if(!row||typeof row!=='object')return null;
  if(Number.isFinite(Number(row.seq)))return {kind:'seq',val:Number(row.seq)};
  const ptrMatch=/#seq=(\d+)/i.exec(String(row.ptr??row.key??row.id??''));
  if(ptrMatch)return {kind:'seq',val:Number(ptrMatch[1])};
  const rawTs=row.ts??row.t??row.createdAt;
  if(rawTs!=null&&rawTs!==''){
    if(typeof rawTs==='number'&&Number.isFinite(rawTs))return {kind:'ts',val:rawTs>=1e11?rawTs:rawTs*1000};
    const ms=Date.parse(String(rawTs));
    if(Number.isFinite(ms))return {kind:'ts',val:ms};
  }
  return null;
}

/**
 * Build a pure read-only, same-source chronological evolution timeline projection.
 * Enforces non-resurrection semantics: once a later record in the same source withdraws or marks
 * unresolved, earlier states in the projection are tagged superseded/historical without mutating originals.
 */
export function buildReadOnlyEvolutionTimeline(records,{maxEntries=6}={}){
  const rows=(Array.isArray(records)?records:[]).filter(r=>r&&typeof r==='object'&&r.allowed!==false);
  if(rows.length<2)return null;
  const keyed=[];
  const sources=new Set();
  const orderKinds=new Set();
  for(let i=0;i<rows.length;i++){
    const r=rows[i];
    const src=String(r.echoSourceId??r.sourceId??'').trim();
    const ord=timelineOrderKey(r);
    if(!src||!ord)return null;
    sources.add(src);
    orderKinds.add(ord.kind);
    const cls=classifyChineseStateTransition(r.snippet??r.text??'');
    keyed.push({index:i,ptr:String(r.ptr??r.key??r.id??`item:${i}`),sourceId:src,ord,cls});
  }
  if(sources.size!==1||orderKinds.size!==1)return null;
  const sorted=[...keyed].sort((a,b)=>a.ord.val-b.ord.val||a.index-b.index);
  const distinctOrders=new Set(sorted.map(x=>x.ord.val));
  if(distinctOrders.size<2)return null;
  const hasTransition=sorted.some(x=>x.cls.transition!=='none');
  const cap=Number.isSafeInteger(maxEntries)?Math.max(2,maxEntries):6;
  // Keep a bounded view of the most recent states. Display truncation
  // must never turn a superseded row into the terminal decision.
  const entries=sorted.slice(-cap).map(x=>{
    const isLatest=x.ord.val===sorted.at(-1).ord.val;
    let effectiveStatus=x.cls.status;
    if(!isLatest&&x.cls.status==='active'&&hasTransition)effectiveStatus='historical';
    return {
      index:x.index,
      ptr:x.ptr,
      orderValue:x.ord.val,
      orderKind:x.ord.kind,
      transition:x.cls.transition,
      status:effectiveStatus,
    };
  });
  const latest=entries[entries.length-1];
  return {
    readOnly:true,
    affectsRecall:false,
    causalEffect:'unidentified',
    sourceId:[...sources][0],
    hasTransition,
    terminalStatus:sorted.some(x=>x.ord.val===latest.orderValue && x.cls.status!==latest.status)
      ? 'ambiguous' : (latest?.status??'active'),
    truncated:entries.length<sorted.length,
    orderedIndices:sorted.map(x=>x.index),
    entries,
  };
}

// No side-effects on application ranking, record identity, or context
// construction. Metadata for review is returned in a separate object.
export function annotateSidecar(records,requests,options){
  try {
    const graph=compileWorlds(records,options);
    return {scope:graph.state,annotations:requests.map(({left,right})=>({left,right,...graph.compare(left,right)}))};
  }catch{
    return {scope:'invalid-observations',annotations:[]};
  }
}

// One missing reference. "complete" is a verified finite enumeration
// obligation, not a top-k list. It is independent of clock consistency.
export function bindOneReference(worlds,mention,candidates,{complete=false}={}){
  if(worlds.state!=='feasible')return {state:OMITTED,reason:worlds.state};
  const reps=[];
  for(const item of new Set(candidates)){
    if(item===mention)throw Error('self-reference');
    if(!reps.some(x=>worlds.compare(item,x).identity==='same'))reps.push(item);
  }
  const options=reps.map(ref=>({ref,relation:worlds.compare(mention,ref).identity}));
  const fixed=options.find(c=>c.relation==='same');
  const viable=options.filter(c=>c.relation!=='different').map(c=>c.ref);
  if(fixed)return {state:'same',ref:fixed.ref,basis:'fixed-key'};
  if(complete===true&&viable.length===0)return {state:'reference-conflict'};
  if(complete===true&&viable.length===1)return {state:'same',ref:viable[0],basis:'unique-in-closed-set'};
  return {state:OMITTED,viable,freshAllowed:complete!==true};
}

// Conservative proposal frontier. "Unknown" does not count as disagreement.
// Duplicate root identities yield one proposal. No probability/threshold.
export function localFrontier(query,proposals) {
  const fields=['action','agent','object','recipient','place','episode','timeLabel'];
  const grouped=new Map();
  for(const p of proposals){
    if(p.allowed!==true||!p.root)continue;
    const pos=new Set(),neg=new Set();
    for(const f of fields){
      if(query[f]==null||p[f]==null||query[f]===''||p[f]==='')continue;
      if(query[f]===p[f])pos.add(f);else neg.add(f);
    }
    const seen=grouped.get(p.root);
    if(seen){
      // Copies cannot add evidence. Contradictory copies retain uncertainty.
      if(fields.some(f=>p[f]!==seen.raw[f]))seen.conflict=true;
    }else grouped.set(p.root,{root:p.root,raw:p,pos,neg,conflict:false});
  }
  const rows=[...grouped.values()].filter(p=>!p.conflict&&p.pos.size);
  const contains=(a,b)=>[...b].every(x=>a.has(x));
  const better=(x,y)=>contains(x.pos,y.pos)&&contains(y.neg,x.neg)&&
    (x.pos.size>y.pos.size||x.neg.size<y.neg.size);
  return {front:rows.filter(p=>!rows.some(x=>better(x,p))).map(p=>p.root).sort(),
    inconsistentCopies:[...grouped.values()].filter(p=>p.conflict).map(p=>p.root).sort()};
}

// A deliberately small surface grammar. Captured phrases are proposed
// roles only. A transfer identifier typed in a quote is never a hard key.
export function proposeTransfer(line){
  const s=String(line??'').normalize('NFKC').trim().replace(/[。.!！]$/u,'');
  if(/否认|不是|待定|计划|预计|想把|也许|如果|可能|据说|声称|没有|并非|未|不|没|应当|[?？。!！,，;；:“”「」"\n]/u.test(s))return null;
  const pattern=/^([\p{Script=Han}A-Za-z·]{2,12}?)(?:把|将)([\p{Script=Han}A-Za-z0-9_-]{1,24}?)(?:递给|交给|转交给)了?([\p{Script=Han}A-Za-z·]{2,12})$/u;
  const inverse=/^([\p{Script=Han}A-Za-z·]{2,12}?)收到了?([\p{Script=Han}A-Za-z·]{2,12}?)(?:递来|交来|转交)的([\p{Script=Han}A-Za-z0-9_-]{1,24})$/u;
  const a=pattern.exec(s),b=inverse.exec(s);
  if(!a&&!b)return null;
  const [agent,object,recipient]=a?[a[1],a[2],a[3]]:[b[2],b[3],b[1]];
  if([agent,object,recipient].some(w=>/^(?:他|她|他们|她们|对方|某人|自己|谁|这次|那个|什么)$/u.test(w)))return null;
  return {action:'transfer',agent,object,recipient};
}

// Keep certified metadata on a separate input. The caller must have resolved
// permissions before loading the text. A hard link never comes from a quote.
export function inspectPair(left,right,metadata=new Map(),{clockOffsets={},truncated=false,examples=false,preferLag}={}){
  if(left.allowed!==true||right.allowed!==true)return {state:'not-in-scope'};
  if(left.ref===right.ref)return {state:'same-reference',identity:OMITTED};
  const scope=[left,right].map(x=>({...metadata.get(x.ref),id:x.ref}));
  const world=compileWorlds({mentions:scope,clockOffsets,truncated});
  const pair=world.compare(left.ref,right.ref);
  const a=proposeTransfer(left.text),b=proposeTransfer(right.text);
  const fields=['action','agent','object','recipient'];
  const shared=[],opposed=[];
  if(a&&b)for(const field of fields)(a[field]===b[field]?shared:opposed).push(field);
  return {state:world.state,...pair,shared,opposed,
    ...(examples&&world.state==='feasible'?{examples:world.examples(left.ref,right.ref,{preferLag})}:{}),
    roleStatus:!a||!b?'unparsed':opposed.length?(pair.identity==='same'?'claim-conflict':'different-roles'):'compatible-only',
    readings:[inspectUtterance(left),inspectUtterance(right)]};
}

// Multiple authorized mentions. Keep raw text, retrieval order and weights
// outside the output. Never copy the speaker's words into a structural key.
export function inspectBatch(rows,metadata=new Map(),{limit=96,truncated=false,clockOffsets={}}={}){
  if(!Array.isArray(rows)||!rows.length||truncated||rows.length>limit)return {state:'incomplete',pairs:[]};
  if(rows.some(r=>r.allowed!==true))return {state:'not-in-scope',pairs:[]};
  const mentions=rows.map(r=>({...metadata.get(r.ref),id:r.ref}));
  const graph=compileWorlds({mentions,clockOffsets},{limit});
  if(graph.state!=='feasible')return {state:graph.state,pairs:[]};
  const frames=rows.map(r=>proposeTransfer(r.text));
  const pairs=[];
  for(let i=0;i<rows.length;i++)for(let j=i+1;j<rows.length;j++){
    const left=rows[i].ref,right=rows[j].ref;
    const judge=graph.compare(left,right);
    const known=frames[i]&&frames[j];
    const mismatch=known?Object.keys(frames[i]).filter(k=>frames[i][k]!==frames[j][k]):[];
    const roleStatus=!known?'unparsed':!mismatch.length?'compatible-only':
      judge.identity==='same'?'claim-conflict':'different-roles';
    pairs.push({left,right,...judge,roleStatus,mismatch});
  }
  return {state:graph.state,pairs};
}

// Separate textual assertions from constraints on actual occurrences.
// The recognizer deliberately abstains on multiple predicates and scope.
export function proposedEdge(row){
  const parsed=inspectUtterance(row);
  if(parsed.state==='not-in-scope')return parsed;
  const base={attribution:parsed.attribution,reported:null,causalEffect:'unidentified'};
  if(!['attributed','narrated-order'].includes(parsed.attribution)||parsed.terms.length!==2)return base;
  const [a,b]=parsed.terms;
  if(a===b)return base;
  const text=String(row.text??'').normalize('NFKC').trim();
  const i=text.indexOf(a),j=text.indexOf(b,i+a.length);
  const before=text.slice(0,i),between=text.slice(i+a.length,j),after=text.slice(j+b.length);
  if(/[“”「」"；;!?。]/u.test(before+between)||/但是|不一定|并未|没有证据|否认|未必|不代表|不能|反驳|不说明|无法证明|更正/u.test(text))return base;
  const arrow=(from,to,type)=>({...base,reported:{from,to,type}});
  if(parsed.attribution==='attributed'){
    const forward=/导致|因此|使得|从而|引发|造成|致使/u.test(between)||/因为/u.test(before)&&/所以/u.test(between);
    const reverse=/因为|归因于|起因是|源于/u.test(between);
    if(forward===reverse)return base;
    return forward?arrow(a,b,'speaker-cause'):arrow(b,a,'speaker-cause');
  }
  if(/先/u.test(before)&&/再/u.test(between))return arrow(a,b,'speaker-before');
  if(/之前|以前/u.test(between)&&!/后/u.test(between))return arrow(b,a,'speaker-before');
  if(/^(?:之|以)?后|随后|接着|然后/u.test(between)&&!/前/u.test(between+after))
    return arrow(a,b,'speaker-before');
  return base;
}
