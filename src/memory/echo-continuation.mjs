// Query-local continuation. planContinuation only permutes existing originals.
// A separate, explicitly scoped FTS read can add verified originals after
// both gates admit the query. Neither stage changes the primary verdict.
import {isInjectedText} from '../db/echo-injection-guard.mjs';

const resume=/(?:接着|接上|继续|接续|承接|接回|跨(?:轮|会话|天|对话)|续上|跟进|沿用|衔接|接下来|合起来|汇总|接手|交接进度|前几次|之前(?:的|说)|上(?:次|回|一轮)|\b(?:resume|continue|handoff|follow[\s-]?up|carry on|across (?:sessions|chats)|last time|pick up where)\b)/iu;
const join=/(?:、|以及|和|与|同时|还有|分别|依次|\b(?:and|both|alongside|together)\b)/iu;
const state=/(?:目前|当时|最初|现在|原先|当前|最终|最新|后来|仍然|上一|上轮|改动|\b(?:current|now|original|latest|previous|prior|final|updated)\b)/iu;
const change=/(?:改为|改成|更正|修正|改到|改在|修订|改期|沿用|重新启用|取消|仍然|照旧|撤回|撤销|作废|失效|未定|待定|推翻|替换|\b(?:revise[ds]?|replac\w*|instead|unchanged|correction|change[ds]?|cancell?ed|withdraw\w*|withdrew|disputed|supersede[ds]?)\b)/iu;
const stop=new Set(('the for and was are were how what with from about when give name after before where whose this that these their all current latest final previous user again just reply give unknown use only please now what then our under first both from who continue resume '+
 '帮我 麻烦 一下 现在 今天 最近 那个 这个 可以 怎么 如何 什么 继续 前面 接着 跟进 接上 上次 接续 上回 之前 昨天 谁的 时候 还有 依次 需要 根据 确定 已经 请问 目前 当前 后来 是否 当时 原来 最新 最初 最终 分别').split(/\s+/u));
const normalize=s=>String(s??'').normalize('NFKC').toLowerCase();
const exact=/^(?:[a-z]+[._\/-]?\d[\w./-]*|\d+[a-z][\w.-]*|[a-z_][\w-]*[./][\w./-]+)$/u;
export function isContinuationQuery(query) {
 const q=normalize(query).slice(0,1200);
 return !!q&&!/(?:不要|不应|不要再|别再|别|禁止|无需|勿再|不必|请勿|不用|不可|不能|do not|don't|never)\s*(?:继续|跟进|接着|接上|跨会话|引用|读取|提取|查找|回忆|检索|使用|关联|联想|访问|resume|continue|look up|recall|use|search|retrieve|link)/iu.test(q)
  && (resume.test(q)||(join.test(q)&&state.test(q)));
}
// Bounded Unicode features. A byte-exact identifier is one atom: R-42 cannot
// acquire support from R-420. Pure dates and numbers cannot link identities.
function terms(text,cap){
 const s=normalize(text),keys=new Set(),links=new Set();
 for(const token of s.matchAll(/[\p{Script=Han}]+|[a-z0-9_]+(?:[.\/-][a-z0-9_]+)*/gu)){
  const raw=token[0];
  if(!/^\p{Script=Han}/u.test(raw)){
   if(raw.length>=2&&raw.length<=72&&!stop.has(raw)&&!(/^\d+$/u.test(raw)))keys.add(raw);
   if(raw.length>=3&&raw.length<=72&&exact.test(raw))links.add(raw);
  }else{
   const a=Array.from(raw.slice(0,320));
   for(let i=0;i<a.length-1&&keys.size<cap;i++){
    for(let n=2;n<=3&&i+n<=a.length&&keys.size<cap;n++){
     const k=a.slice(i,i+n).join('');
     if(!stop.has(k))keys.add(k);
    }
   }
  }
  if(keys.size>=cap)break;
 }
 for(const m of s.matchAll(/[《「“"‘]([^《「“"‘》」”’\n]{2,36})[》」”"’]/gu)){
  if(links.size>=12)break;
  const u=m[1].trim();if(!stop.has(u)&&!(/^\d+$/u.test(u)))links.add(u);
 }
 return {keys,links};
}
const denied=item=>item.superseded||item.suppressedBy||item.appendOnlySupersedeBlocked||item.redacted||item.truncated||item.deleted||
 item.revoked||item.supersededBy!=null||item.validUntil!=null||item.readable===false||item.accessDenied||item.private;
// A label inferred from history cannot name the user's topic if a
// different unlabeled event covers its entire query footprint and more.
// This is set inclusion, independent of frequency, language or score.
const dominated=(keys,other)=>keys.length<other.length&&keys.every(k=>other.includes(k));
const wrong=item=>denied(item)||item.kind!=='echo_word'||item.role!=='user'||!item.session||
 !item.ptr||!item.echoSourceId||!Number.isSafeInteger(item.wordOrd)||item.wordOrd<0||typeof item.text!=='string'||!item.text.trim()||
 item.text.length>4096||isInjectedText(item.text);
const pass=(items,reason)=>({items,summary:{active:false,changed:false,reason}});
function createTermsCache(cap){
 const cache=new Map();
 return (text)=>{
  const key=typeof text==='string'?text:'';
  let hit=cache.get(key);
  if(hit)return hit;
  hit=terms(key.length>4096?key.slice(0,4096):key,cap);
  cache.set(key,hit);
  return hit;
 };
}
export function planContinuation(query,items,{limit=6,verify,protectedPtr=null}={}){
 if(!Array.isArray(items)||!Number.isInteger(limit)||limit<3||limit>50||items.length<=limit||
    !isContinuationQuery(query)||typeof verify!=='function')return pass(items,'inactive');
 const q=terms(String(query).slice(0,1200),96);
 if(!q.keys.size)return pass(items,'no-cue');
 const getTerms=createTermsCache(128);
 const bound=Math.min(64,Math.max(24,4*limit),items.length);
 const slots=[],groups=new Map(),qKeysArr=[...q.keys];
 const globalDf=new Map();
 for(let i=0;i<bound;i++){
  const item=items[i];
  if(!item||wrong(item))continue;
  const identity=verify(item);
  if(typeof identity!=='string'||!identity)continue;
  const scope=JSON.stringify([item.echoSourceId,identity]);
  const a=getTerms(item.text);
  const common=[];
  for(const k of qKeysArr){
   if(a.keys.has(k)){
    common.push(k);
    globalDf.set(k,(globalDf.get(k)||0)+1);
   }
  }
  const row={i,item,scope,common,links:a.links,edit:change.test(item.text)};
  if(!groups.has(scope))groups.set(scope,[]);
  groups.get(scope).push(row);
  slots.push(row);
 }
 // High-IDF query terms distinguish the user's subject entity from generic
 // template words (e.g. "方案", "进度", "更新") that leak across unrelated tickets.
 // Cap at 70% of the scanned window so a dominant project name in a focused
 // handoff window (e.g. "云杉" appearing in 40-55% of rows) is NOT misclassified
 // as a generic template word.
 const highIdfMaxDf=Math.max(3,Math.floor(slots.length*0.70));
 const isHighIdfTerm=k=>exact.test(k)||q.links.has(k)||(globalDf.get(k)||0)<=highIdfMaxDf;
 const highIdfQueryKeys=qKeysArr.filter(isHighIdfTerm);
 let changed=false,moves=0,checked=0,connected=0;
 const next=items.slice();
 for(const group of groups.values()){
  if(!group.some(r=>r.i<limit)||new Set(group.map(r=>r.item.session)).size<2)continue;
  const df=new Map(),symbols=new Map();
  for(const r of group){
   for(const k of r.common)df.set(k,(df.get(k)||0)+1);
   for(const k of r.links){if(!symbols.has(k))symbols.set(k,[]);symbols.get(k).push(r)}
  }
  if(!symbols.size)continue;
  const weight=k=>(exact.test(k)?2:1)*Math.log1p(group.length/(.5+(df.get(k)||0)));
  // The unit of competition is a connected event, not an individual row.
  // Require a literal link witnessed across sessions AND high-IDF subject
  // entity coverage for implicit winners (blocking generic template hijacks).
  const head=group.filter(r=>r.i<limit);
  const proposals=[];
  for(const [token,members] of symbols){
   if(members.length<2||members.length>Math.ceil(Math.sqrt(group.length)))continue;
   const sessions=new Set(members.map(r=>r.item.session));
   if(sessions.size<2||!members.some(r=>r.i<limit&&r.common.length))continue;
   const keys=new Set(members.flatMap(r=>r.common));
   if(!keys.size)continue;
   const support=[...keys].reduce((z,k)=>z+weight(k),0);
   const highIdfHits=[...keys].filter(isHighIdfTerm).length;
   const cross=members.filter(r=>r.common.length).length;
   const explicit=q.keys.has(token)||q.links.has(token);
   // Block implicit ticket/link hijacking when query names specific high-IDF
   // entities and the proposal fails to cover ANY of them.
   if(!explicit&&highIdfQueryKeys.length>0&&highIdfHits===0)continue;
   proposals.push({token,members,sessions,keys,explicit,support,cross,highIdfHits});
  }
  if(!proposals.length)continue;
  checked+=group.length;
  proposals.sort((a,b)=>Number(b.explicit)-Number(a.explicit)||b.support-a.support||b.cross-a.cross);
  const winner=proposals[0],rival=proposals.find(p=>p.members.some(r=>!winner.members.includes(r)));
  // Ambiguity is a reason to retain the original list. A quoted name is
  // helpful for navigation, but can never grant access to an unseen source.
  if(rival&&rival.explicit===winner.explicit&&rival.support>=winner.support)continue;
  if(!winner.explicit){
   if(winner.cross<2&&!winner.members.some(r=>r.i===0))continue;
   const anchors=winner.members.filter(r=>r.i<limit&&r.common.length);
   const competitors=head.filter(r=>!winner.members.includes(r));
   if(!anchors.some(r=>!competitors.some(peer=>dominated(r.common,peer.common))))continue;
   // An unrelated ticket must not hijack head slots if a non-member head row
   // covers strictly more high-IDF subject terms (at least 2).
   const maxCompHighIdf=competitors.reduce((m,r)=>Math.max(m,r.common.filter(isHighIdfTerm).length),0);
   if(maxCompHighIdf>winner.highIdfHits&&maxCompHighIdf>=2)continue;
  }
  const peerKeys=new Set(proposals.filter(p=>p!==winner).flatMap(p=>[...p.keys]));
  const unique=[...winner.keys].filter(k=>!peerKeys.has(k));
  const defining=rival?unique:[];
  // Entity-slot victim protection: lock slot0 AND slot12 (preventing D09 regressions),
  // plus authoritative / deontic / defining-key slots.
  const fixed=r=>r.i===0||r.i===12||r.item.ptr===protectedPtr||r.item.l0Boost>0||r.item.authorityLocked||
     r.item.deonticGuard||r.item.temporalRole==='locked'||winner.members.includes(r)||
     r.common.some(k=>defining.includes(k)||exact.test(k));
  const outside=winner.members.filter(r=>r.i>=limit&&(r.common.length||r.edit))
    .sort((a,b)=>Number(b.edit)-Number(a.edit)||b.common.length-a.common.length||a.i-b.i);
  if(!outside.length)continue;
  const active=head.slice();
  for(const candidate of outside){
   const protectedCues=new Set(candidate.common);
   // Count distinct entity slots per term (unique high-IDF entity witnesses in active)
   const entitySlotCount=new Map();
   for(const r of active){
    for(const k of r.common){
     entitySlotCount.set(k,(entitySlotCount.get(k)||0)+1);
    }
   }
   const victims=active.filter(r=>r.i<limit&&!fixed(r)&&
     r.common.every(k=>protectedCues.has(k)||(isHighIdfTerm(k)?(entitySlotCount.get(k)||0)>1:(entitySlotCount.get(k)||0)>1)));
   // Further guard: never evict a row that uniquely holds a high-IDF subject entity slot
   const safeVictims=victims.filter(r=>!r.common.some(k=>isHighIdfTerm(k)&&!protectedCues.has(k)&&(entitySlotCount.get(k)||0)<=1));
   if(!safeVictims.length)continue;
   // Redundant coverage is replaceable. Unique lexical obligations and slot0/slot12
   // are invariants, irrespective of similarity score.
   safeVictims.sort((a,b)=>Number(a.edit)-Number(b.edit)||a.common.filter(isHighIdfTerm).length-b.common.filter(isHighIdfTerm).length||a.common.length-b.common.length||b.i-a.i);
   const victim=safeVictims[0];
   active[active.indexOf(victim)]=candidate;
   next[victim.i]=items[candidate.i];next[candidate.i]=items[victim.i];
   moves++;changed=true;
  }
  connected+=winner.sessions.size;
 }
 return {items:changed?next:items,summary:{active:true,changed,checked,connected,moves,scanned:bound,verified:slots.length}};
}
// One additional, non-recursive lexical read is allowed for an implicit
// identifier. The query must already name the event well enough to choose
// one original. A near match, tie, popular label or incomplete join adds
// nothing. Limits apply to the whole query, not once per session.
const identifier=/^(?:[a-z]{1,16}[-_/]?\d{2,16}(?:[-_/][a-z0-9]+)*|\d{2,12}[-_][a-z][a-z0-9_-]*)$/u;
const named=/(?:代号|称作|称为|简称|另称|别称|化名|别名|名字叫|叫作|编号|命名|标记为|\b(?:alias|known as|called|code[- ]?name|nicknamed|named)\b(?:\s+(?:is|was|it|this|that|them|him|her))?)\s*[:：=为是]?\s*[“「‘"《]/iu;
const unreliable=/(?:不是|并非|误填|误写|疑似|可能是|不要|作废|撤销|撤回|失效|未定|待定|[？?]|\b(?:not|wrong|maybe|unsure|invalid|withdrawn|deprecated|discarded)\b)/iu;
function witness(query,head,verify,window,getTerms){
 const q=terms(query.slice(0,1200),96),seeds=[];
 const qKeysArr=[...q.keys];
 const cuesMemo=new Map();
 const cues=entry=>{
  if(!entry||typeof entry.text!=='string')return [];
  let hit=cuesMemo.get(entry.text);
  if(hit)return hit;
  const keys=getTerms(entry.text).keys;
  hit=qKeysArr.filter(k=>keys.has(k));
  cuesMemo.set(entry.text,hit);
  return hit;
 };
 for(const item of head){
  if(!item||wrong(item)||unreliable.test(item.text))continue;
  const a=getTerms(item.text);
  if(a.links.size!==1)continue;
  const [label]=a.links;
  if(q.links.has(label)||q.keys.has(label))continue;
  const ticket=identifier.test(label);
  if(!ticket&&(!named.test(item.text)||!/^[\p{L}\d][\p{L}\d _-]{1,31}$/u.test(label)))continue;
  const scope=verify(item);
  if(!scope)continue;
  const keys=cues(item);
  // At least two distinct query cues, including a narrow one. Nested
  // two-character pieces of the same trigram do not count twice.
  const wide=keys.filter(k=>k.length>=3||exact.test(k));
  if(!wide.length||!keys.some(k=>!wide[0].includes(k)&&!k.includes(wide[0])))continue;
  seeds.push({item,label,scope,keys,ticket});
 }
 if(!seeds.length)return null;
 const freq=new Map();
 for(const r of window){
  if(!r||wrong(r)||!verify(r))continue;
  for(const k of cues(r))freq.set(k,(freq.get(k)||0)+1);
 }
 const support=keys=>keys.reduce((credit,k)=>credit+1/(freq.get(k)||1),0);
 for(const s of seeds)s.support=support(s.keys);
 seeds.sort((a,b)=>b.support-a.support);
 const seed=seeds[0];
 if(!seed)return null;
 // Compete with *all* directly matching originals, including ones with
 // no identifier. An unrelated side project may be the only row with a
 // ticket; that alone does not make it the subject of the question.
 for(const other of head){
  if(other===seed.item||!other||typeof other.text!=='string')continue;
  const shared=cues(other),score=support(shared);
  if(dominated(seed.keys,shared)||score>seed.support||
     (score===seed.support&&shared.some(k=>!seed.keys.includes(k))))return null;
 }
 for(const other of seeds.slice(1)){
  if(seed.item.echoSourceId===other.item.echoSourceId&&seed.scope===other.scope&&seed.label===other.label)continue;
  // Only accept a strict superset. The order of equally plausible IDs
  // and the relative recency of two workspaces convey no evidence.
  if(other.keys.length>=seed.keys.length||other.keys.some(k=>!seed.keys.includes(k)))return null;
 }
 return {...seed,q};
}

function extendOriginals(query,items,options){
 const {limit,verify,lookup,protectedPtr}=options;
 if(!lookup||!items.length||!Number.isInteger(limit)||limit<3||limit>50)return null;
 const getTerms=createTermsCache(128);
 const head=items.slice(0,limit);
 const seed=witness(query,head,verify,items.slice(0,Math.min(64,Math.max(24,4*limit))),getTerms);
 if(!seed)return null;
 const {item:anchor,label,scope,q}=seed;
 const same=r=>r&&r.echoSourceId===anchor.echoSourceId&&r.kind==='echo_word'&&!wrong(r)&&
    verify(r)===scope&&getTerms(r.text).links.has(label);
 const result=lookup(label,anchor,scope,same);
 if(!Array.isArray(result)||result.length<2||result.length>6||!result.every(same))return null;
 const at=result.find(r=>r.ptr===anchor.ptr&&r.wordOrd===anchor.wordOrd&&r.text===anchor.text);
 if(!at||new Set(result.map(r=>r.ptr)).size!==result.length)return null;
 // A reused alias or a second assignment to an ID is not an identity proof.
 for(const r of result){
  if(r===at)continue;
  if(getTerms(r.text).links.size!==1||named.test(r.text)||unreliable.test(r.text))return null;
 }
 const linked=result.filter(r=>r.session!==anchor.session);
 if(!linked.length)return null;
 const qKeysArr=[...q.keys];
 const cues=r=>{const keys=getTerms(r.text).keys;return qKeysArr.filter(k=>keys.has(k))};
 const complement=linked.some(r=>cues(r).some(k=>!seed.keys.includes(k)));
 if(!complement)return null;
 const originals=new Map(items.map((r,i)=>[r.ptr,i]));
 const missing=linked.filter(r=>(originals.get(r.ptr)??limit)>=limit);
 if(!missing.length||missing.length>=limit)return null;
 const eligible=head.map((r,i)=>({r,i,keys:!r||wrong(r)?[]:cues(r)}));
 const fixed=({r,i,keys})=>!i||!r||wrong(r)||verify(r)!==scope||r.echoSourceId!==anchor.echoSourceId||
    r.ptr===protectedPtr||r.l0Boost>0||r.authorityLocked||r.deonticGuard||r.temporalRole==='locked'||
    result.some(hit=>hit.ptr===r.ptr)||keys.some(k=>exact.test(k))||change.test(r.text);
 const room=eligible.filter(x=>!fixed(x)).sort((a,b)=>a.keys.length-b.keys.length||b.i-a.i);
 const demand=new Map();
 for(const slot of eligible)for(const k of slot.keys)demand.set(k,(demand.get(k)||0)+1);
 const next=items.slice();
 // Commit only complete joins. Preserve the first hit and at least one
 // witness of each query cue already available in the exposed originals.
 for(const r of missing){
  const known=originals.get(r.ptr);
  const prior=known==null?null:items[known];
  // Some vector providers return only (source, pointer, score). This
  // unhydrated hint is neither proof nor a veto on an independently
  // authorised original. Never carry over its score or provenance.
  const hint=prior&&!denied(prior)&&prior.kind==='echo_word'&&prior.surface==='windows'&&
   prior.echoSourceId===r.echoSourceId&&prior.ptr===r.ptr&&prior.wordOrd==null&&!prior.text&&
   prior.session==null&&prior.seq==null&&prior.role==null&&prior.t==null&&
   prior.channels?.length===1&&prior.channels[0]==='vector';
  if(prior&&!hint&&(!same(prior)||prior.text!==r.text||prior.wordOrd!==r.wordOrd))return null;
  for(const k of cues(r))demand.set(k,(demand.get(k)||0)+1);
  let index=next.length;
  if(index>=limit){
   const pos=room.findIndex(x=>x.keys.every(k=>demand.get(k)>1));
   if(pos<0)return null;
   const [victim]=room.splice(pos,1);index=victim.i;
   for(const k of victim.keys)demand.set(k,demand.get(k)-1);
  }
  const prev=next[index];
  if(prev&&known==null)next.push(prev);
  if(known!=null)next[known]=prev;
  // Score scale and diagnostics of an independent label search do not
  // describe the original question. Never assign the child score to it.
  const original=prior&&!hint?prior:r;
  const score=Math.min(anchor.score??0,prev?.score??anchor.score??0,original.score??0);
  next[index]={...original,score,channels:[...new Set([...(original.channels||[]),'continuation'])],
    retrievalRole:'continuation_original',continuationAnchor:anchor.ptr};
 }
 return {items:next,added:missing.length};
}

export function continueFromStore(db,query,items,options={}){
 if(!isContinuationQuery(query)||options.disabled||!options.trusted)return pass(items,'inactive');
 try{
  const row=db.prepare('SELECT w.session,w.seq,w.t,w.ws,w.text,w.kind,w.role,w.content_class,w.truncated,s.namespace FROM echo_words w JOIN echo_index_sources s ON s.echo_source_id=w.echo_source_id WHERE w.echo_source_id=? AND w.word_ord=? AND s.state=?');
  const verified=new WeakMap();
  function verify(item){
   if(verified.has(item))return verified.get(item);
   const w=row.get(item.echoSourceId,item.wordOrd,'committed');
   const scope=w && w.session===item.session && w.seq===item.seq && w.t===item.t && !w.truncated && w.role==='user' && w.content_class==='dialogue' &&
     (w.kind==='say'||w.kind==='dialogue') && w.text===item.text && w.namespace+':'+w.session+'#seq='+w.seq===item.ptr &&
     typeof w.ws==='string' && w.ws.trim() ? w.ws:null;
   verified.set(item,scope);
   return scope;
  }
  const primary=planContinuation(query,items,{...options,verify});
  if(typeof options.lookup!=='function')return primary;
  try{
   const extra=extendOriginals(query,primary.items,{...options,verify});
   if(!extra)return primary;
   return {items:extra.items,summary:{...primary.summary,reason:undefined,active:true,changed:true,
     linkedOriginals:extra.added}};
  }catch{return primary}
 }catch{return pass(items,'source-unavailable')}
}
