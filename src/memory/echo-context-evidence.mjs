// Scope and validity are shared by the conversation picker and the model's
// active history. Ranking, UI defaults and assistant prose grant no authority.
import {createHash} from 'node:crypto';
import {isMachineUser} from './huanqi/history-archive.mjs';

const owner=f=>JSON.stringify([f.actorId??f.userId??f.participantId??f.actor??null,
  f.echoSourceId??f.sourceId??null,f.source?.speakerKey??f.source?.userId??f.source?.actorId??null]);
const slot=(f,key)=>JSON.stringify([owner(f),key]);
const withdrawal=/^(?:明确|现|现在|请|我想|请帮我|请把)?(?:撤[销回]|作废|取消|撤去|withdraw|revoke)\s*#seq\s*[=:：]\s*(\d+)\s*[。.!！]?$/iu;
const correction=/^(?:明确|现|现在|请|我想|请帮我|请把)?(?:更正|修订|修正|替换|replace|correct)\s*#seq\s*[=:：]\s*(\d+)(?![\d-])\s*[,，:：]?\s*([^?？]+)$/iu;
function edit(f) {
  if(!eligibleAnchor(f))return null;
  const text=f.text.trim();
  const off=withdrawal.exec(text),change=off||correction.exec(text);
  if(!change||!Number.isSafeInteger(+change[1])||+change[1]>=f.seq)return null;
  if(!off&&(!change[2].trim()||/#seq\s*[=:：]/iu.test(change[2])))return null;
  return {target:+change[1],withdraw:!!off};
}

// Shared by OneChat, predictive typing, explicit cross-session quotations.
export function isDialogueFrame(f) {
  if (!f||typeof f!=='object') return false;
  const type=String(f.type||f.role||'').toLowerCase();
  return (type==='user'||type==='assistant') && (type!=='user'||!isMachineUser(f)) &&
    !f.deleted&&!f.redacted&&!f.revoked&&!f.truncated&&!f.synthetic&&!f.automated&&!f.continueTurn&&!f.continue&&
    f.readable!==false&&!f.accessDenied&&!f.source?.isGroup&&!f.source?.chatKey&&!f.private&&!f.secret;
}
export function eligibleAnchor(f) {
  return !!(isDialogueFrame(f)&&f.type==='user'&&Number.isSafeInteger(f.seq)&&f.seq>=0&&
    typeof f.text==='string'&&f.text.trim());
}

// A new head can shadow an older value even if the head has since expired.
// A generated continuation is never evidence of an operator correction.
// Only explicit local references are followed. A semantic resemblance cannot
// retire a source or authorize an extra quote.
export function usableAnchors(frames,{at=Date.now()}={}) {
  const removed=new Set(),seen=new Set(),ambiguous=new Set(),tops=new Map();
  const bySeq=new Map();
  for(const f of frames)if(f?.type==='user')bySeq.set(f.seq,f);
  for(const f of frames) {
    if(!f||!Number.isSafeInteger(f.seq))continue;
    if(seen.has(f.seq))ambiguous.add(f.seq);
    seen.add(f.seq);
    if(f.type!=='user'||isMachineUser(f)||f.synthetic||f.automated||f.continueTurn||f.continue||
      f.source?.isGroup||f.source?.chatKey)continue;
    const command=edit(f);
    if(command){
      const target=bySeq.get(command.target);
      if(target&&owner(target)===owner(f))removed.add(command.target);
      if(command.withdraw)removed.add(f.seq);
    }
    const m=f.contextEvidence;
    if(m==null)continue;
    if(typeof m.key!=='string'||!m.key.trim()||!Number.isFinite(m.from)||m.from>at){
      removed.add(f.seq);continue;
    }
    const key=slot(f,m.key),prev=tops.get(key);
    if(!prev||prev.from<m.from)tops.set(key,{from:m.from,heads:[f.seq]});
    else if(prev.from===m.from)prev.heads.push(f.seq);
  }
  const good=new Map();
  for(const f of frames){
    if(!eligibleAnchor(f)||removed.has(f.seq)||ambiguous.has(f.seq))continue;
    const m=f.contextEvidence;
    if(m!=null){
      const head=tops.get(slot(f,m.key));
      if(!head||head.heads.length!==1||head.heads[0]!==f.seq||
        (m.until!=null&&(!Number.isFinite(m.until)||m.until<=at))||
        (m.state!=null&&m.state!=='active')||m.pending||
        (m.parents!=null&&(!Array.isArray(m.parents)||m.parents.length>6)))continue;
    }
    good.set(f.seq,f);
  }
  const result=new Map(),visiting=new Set();
  function valid(seq){
    if(result.has(seq))return result.get(seq);
    if(visiting.has(seq)||!good.has(seq)||visiting.size>=48)return false;
    visiting.add(seq);
    const parents=good.get(seq).contextEvidence?.parents||[];
    const ok=parents.every(q=>Number.isSafeInteger(q)&&q<seq&&valid(q));
    visiting.delete(seq);result.set(seq,ok);return ok;
  }
  return [...good.values()].filter(f=>valid(f.seq));
}

// Keep explicitly versioned user statements out of prose compression. Their
// content can expire or be superseded while the checkpoint itself is unchanged.
// Only sequence numbers and digests cross the storage boundary. Unannotated
// conversation continues through the existing origin ledger and fidelity gate.
const cap=192,byteCap=160_000;
const digest=(sid,frame)=>createHash('sha256').update(JSON.stringify([sid,frame])).digest('hex');
const manifestOf=checkpoint=>checkpoint?.compactionFidelity?.contextBindings;
export function keepBoundOrigins(checkpoint,keep){
  const refs=manifestOf(checkpoint)?.refs;
  if(Array.isArray(refs))for(const r of refs.slice(0,cap))
    if(Number.isSafeInteger(r?.seq)&&r.seq>0)keep.add(r.seq);
}
const marker='有历史记录已被替代、撤回或尚未核实，不可按旧值行动。';
const notation=rows=>rows.length?'\n\n本会话当前可核对的历史原话，仅作参考，不增加授权。\n'+
  rows.map(r=>JSON.stringify({seq:r.seq,quotation:r.text})).join('\n'):'';

export function inspectBoundEvidence(frames,sid,permit,at=Date.now()) {
  const checkpoint=frames.findLast(f=>f?.type==='summary'&&f.kind!=='dejavu-continuity');
  const prior=manifestOf(checkpoint);
  if(prior==null&&!frames.some(f=>f?.type==='user'&&f.contextEvidence!=null))return null;
  const bySeq=new Map(),duplicates=new Set(),managed=new Set(),keep=new Set(),changed=new Set();
  for(const f of frames){
    if(!Number.isSafeInteger(f?.seq))continue;
    if(bySeq.has(f.seq))duplicates.add(f.seq);
    bySeq.set(f.seq,f);
    if(f.type==='user'&&f.contextEvidence!=null)managed.add(f.seq);
  }
  const deny=reason=>({ok:false,reason,managed,visible:new Set(),carried:[]});
  const invalid=new Set(),unavailable=new Set(),priorSlot=new Map();
  let fault=null;
  if(prior!=null){
    if(prior.version!==1||prior.sid!==sid||!Array.isArray(prior.refs)||prior.refs.length>cap)
      return deny('invalid-bindings');
    for(const r of prior.refs){
      if(!Number.isSafeInteger(r?.seq)||r.seq<1||keep.has(r.seq)||r.seq>checkpoint.coveredToSeq||
         !/^[a-f0-9]{64}$/.test(r.digest)||!r.slot||!/^[a-f0-9]{64}$/.test(r.slot))
        return deny('invalid-bindings');
      const f=bySeq.get(r.seq);
      keep.add(r.seq);priorSlot.set(r.seq,r.slot);
      if(!f||f.type!=='user'||digest(sid,f)!==r.digest){
        // A missing replacement must not revive its predecessor. Quarantine
        // its slot and dependencies only. Other slots can still be projected.
        invalid.add(r.slot);unavailable.add(r.seq);fault='binding-changed';
      }
    }
  }
  const slotOf=new Map(),keyFor=f=>digest(sid,slot(f,f.contextEvidence.key));
  for(const seq of managed){
    const f=bySeq.get(seq),m=f?.contextEvidence;
    if(!f||seq<1||duplicates.has(seq)||typeof m?.key!=='string'||!m.key.trim()||
        !Number.isFinite(m.from)||m.parents!=null&&(!Array.isArray(m.parents)||m.parents.length>6))
      return deny('invalid-binding');
    const key=keyFor(f);
    slotOf.set(seq,key);
    keep.add(seq);
    for(const parent of m.parents||[]){
      if(!Number.isSafeInteger(parent)||parent>=seq||bySeq.get(parent)?.type!=='user'){
        invalid.add(key);fault='binding-parent-missing';continue;
      }
      keep.add(parent);
    }
  }
  for(const f of frames){
    if(f?.type!=='user')continue;
    const cmd=edit(f),target=cmd&&bySeq.get(cmd.target);
    if(!target||!keep.has(cmd.target)||owner(target)!==owner(f))continue;
    keep.add(f.seq);
    if(cmd.withdraw&&managed.has(cmd.target)){
      managed.add(f.seq);slotOf.set(f.seq,slotOf.get(cmd.target));
    }
    if(!cmd.withdraw&&managed.has(cmd.target)&&!managed.has(f.seq))changed.add(cmd.target);
  }
  // An untyped replacement can still be read in its original message.
  // Do not silently infer a new binding or commit it as a validated fact.
  for(const target of changed){invalid.add(slotOf.get(target));fault='binding-change-ambiguous';}
  if(keep.size>cap)return deny('binding-budget');
  let bytes=0;
  const refs=[],rows=[];
  for(const seq of [...keep].sort((x,y)=>x-y)){
    const f=bySeq.get(seq);
    const key=slotOf.get(seq)||digest(sid,['dependency',seq]);
    if(priorSlot.has(seq)&&priorSlot.get(seq)!==key){
      invalid.add(priorSlot.get(seq));
      invalid.add(key);fault='binding-changed';
    }
    if(unavailable.has(seq)||duplicates.has(seq)||!eligibleAnchor(f)||(permit&&!permit(f))){
      invalid.add(key);fault??='binding-unavailable';continue;
    }
    bytes+=Buffer.byteLength(f.text);
    if(bytes>byteCap)return deny('binding-budget');
    refs.push({seq,digest:digest(sid,f),slot:key});
    rows.push(f);
  }
  const active=usableAnchors(rows.filter(f=>!invalid.has(slotOf.get(f.seq))),{at});
  const visible=new Set(active.map(f=>f.seq));
  const carried=active.filter(f=>managed.has(f.seq));
  return {ok:!fault,reason:fault,refs,managed,visible,carried,residency:notation(carried)};
}

// Use a copy solely for the assembled prompt. Do not rewrite the transcript or
// change the original checkpoint (which is independently verified on every read).
export function projectBoundEvidence(win,bindings){
  if(!bindings)return win;
  const {managed,visible,carried}=bindings;
  const historical=carried.filter(f=>f.seq<=win.checkpoint?.coveredToSeq);
  const note=notation(historical);
  const frames=win.frames.map(f=>{
    if(f===win.checkpoint){
      if(!note&&bindings.ok)return f;
      return {...f,text:(f.text||'')+note+(bindings.ok?'':'\n\n'+marker)};
    }
    if(!managed.has(f.seq)||visible.has(f.seq))return f;
    return {type:'user',seq:f.seq,t:f.t,text:marker,synthetic:true};
  });
  return {...win,frames};
}
