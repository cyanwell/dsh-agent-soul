// Carry original references (no duplicated private body). Resolve every reference
// against the authorised session at each read, including exact role + contents.
import { createHash } from 'node:crypto';
import { decisionAt } from '../echo-proof.mjs';
import { resolveReplyBundle } from '../echo-answer-chain.mjs';

const MAX_ORIGINS = 192;
const MAX_BYTES = 160_000;
const protect = /(?:必须|不要|禁止|不允许|不再|严禁|仅限|只允许|不得|务必|未获|确认后|约定|取消|撤回|更正|一律|试点|测试基准|基准测试|应当|记住|下次|许可|端口|版本号|地址|截止|开场|签到|接收者|递出者|#seq[=:#]|\b(?:must|never|do not|cannot|unless|without permission|port|version|deadline|revoke|supersede|remember)\b|(?:[A-Z][A-Z_]{2,}|\p{Script=Han}{2,8})\s*[=:：]\s*[a-z0-9./_-]+|\bv?\d+\.\d+\.\d+\b|\d{1,2}[:：]\d{2}|\d+(?:\.\d+)?\s*(?:%|元))/iu;
const change = /(?:撤回|撤销|取消|更正|修正|改为|替换|作废|replace|correct|withdraw|revoke)/iu;
const withdrawal = /(?:撤回|撤销|取消|作废|withdraw|revoke)/iu;
const badChange = /(?:没有|并未|别|不再|不要|不许|尚未|是否|能否|假设|提议|建议|计划|如果|[?？]|请问|do not|don't|without|if |should |could |would |not )/iu;
const stamp = (type,text,actor)=>createHash('sha256').update(JSON.stringify([type,text,actor])).digest('hex');
const actorOf = f => JSON.stringify([f.actorId??f.userId??f.participantId??null,f.echoSourceId??f.sourceId??null]);
const choice = /^(?:明确)?(?:同意|批准|采用|确认)\s*#seq[=:：](\d+)\s*[,，]?\s*第(\d+)版\s*第(\d+)条[。.]?$/u;
function readList(text) {
  const lines=text.trim().split(/\n+/u);
  const version=lines.shift().trim().match(/^(?:清单\s*)?第(\d+)版[：:]?$/u)?.[1];
  if(!version||!lines.length||lines.length>48)return null;
  const entries=[];
  for(const line of lines){
    const match=line.trim().match(/^(\d+)[.、)）]\s*(.{1,320})$/u);
    if(!match||Number(match[1])!==entries.length+1)return null;
    entries.push(match[2]);
  }
  return {revision:version,entries};
}
export const normalizeLedgerVisibleText = (s) => String(s || '').replace(/\s+/g, ' ').trim();
const trim = normalizeLedgerVisibleText;
export function originSeqs(checkpoint) {
  const refs=checkpoint?.compactionFidelity?.origins?.refs;
  return new Set(Array.isArray(refs)?refs.slice(0,MAX_ORIGINS).map(x=>x?.seq).filter(Number.isSafeInteger):[]);
}

function typedBindings(text) {
  const data=[];
  // A narrow, explicit key/value grammar. Free text and qualified uncertainty
  // are not promoted to authoritative assertions by the parser.
  for (const clause of text.split(/[。；;\n!?！？]/u)) {
    for(const a of clause.matchAll(/(?:^|[，,。:：\s])([\p{Script=Han}\w.-]{0,16}?(?:端口号?|版本号?|port|version)|[A-Z][A-Z_]{2,})\s*(?:为|是|改为|设为|[:：=])?\s*(v?\d+(?:\.\d+){0,4})(?![\d.])/gu)) {
      const key=a[1].replace(/^(?:当前|现在|新的|使用|部署到|设置|服务的)+/u,'').toLowerCase();
      data.push([key,a[2]]);
    }
  }
  return data;
}
const goodFrame = f => f && f.type==='user' && !f.deleted && !f.redacted && f.accessDenied!==true && f.readable!==false && f.revoked!==true;
export function verifyOrigins(origins, frames, sid, clean, permit) {
  const fail=reason=>({ok:false,reason,entries:[]});
  if(!origins) return {ok:true,entries:[]};
  if(origins.version!==1 || origins.sid!==sid || !Array.isArray(origins.refs) ||
      origins.refs.length>MAX_ORIGINS) return fail('invalid_origin_manifest');
  const bySeq=new Map(),needed=new Set(origins.refs.map(r=>r?.seq));
  for (const f of frames||[]) if(f && needed.has(f.seq)){
    if(bySeq.has(f.seq)&&bySeq.get(f.seq)!==f) return fail('ambiguous_origin');
    bySeq.set(f.seq,f);
  }
  const entries=[];
  for(const ref of origins.refs) {
    if(!Number.isSafeInteger(ref?.seq) || ref.seq<0 || ref.type!=='user') return fail('invalid_origin');
    const f=bySeq.get(ref.seq);
    if(!goodFrame(f) || (permit && !permit(f)))return fail('origin_unavailable');
    const text=clean(f.text??f.content);
    if(!text || stamp(f.type,text,actorOf(f))!==ref.digest) return fail('origin_changed');
    entries.push({seq:ref.seq,text,type:'user',actor:actorOf(f)});
  }
  return {ok:true,entries};
}

// Never treat a summary as its own witness. Only explicit, same-user changes
// targeted to an earlier frame can retire a previous identity in this projection.
export function prepareOriginLedger({frames,available,entries,sid,clean,permit}) {
  const previous=frames.find(f=>f?.type==='summary' && f.kind!=='dejavu-continuity')?.compactionFidelity?.origins;
  const checked=verifyOrigins(previous,available,sid,clean,permit);
  const fail=reason=>({ok:false,reason});
  if(!checked.ok) return checked;
  const all=new Map(checked.entries.map(e=>[e.seq,e]));
  const activeFrames = new Map(frames.filter(f=>f?.type==='user').map(f=>[f.seq,f]));
  for(const e of entries){
    if(e.type!=='user'|| !Number.isSafeInteger(e.seq) || e.seq<0 ||
      (!protect.test(e.text)&&!readList(e.text))) continue;
    const f=activeFrames.get(e.seq);
    if(!goodFrame(f) || (permit && !permit(f))) return fail('origin_unavailable');
    if(all.has(e.seq)&&all.get(e.seq).text!==e.text)return fail('ambiguous_origin');
    all.set(e.seq,{...e,actor:actorOf(f)});
  }
  if(all.size>MAX_ORIGINS || [...all.values()].reduce((n,e)=>n+Buffer.byteLength(e.text),0)>MAX_BYTES)
    return fail('origin_budget');
  const records=[...all.values()].sort((a,b)=>a.seq-b.seq);
  const changes=[],values=new Map(),removed=new Set();
  for(const e of records){
    const text=e.text, targets=[...text.matchAll(/#seq[=:：](\d+)(?![\d-])/gu)].map(m=>Number(m[1]));
    if(targets.length&&change.test(text)&&!badChange.test(text)){
      if(targets.length!==1||targets[0]>=e.seq||!all.has(targets[0])||removed.has(targets[0]))
        return fail('change_unbound');
      const old=all.get(targets[0]);
      if(old.actor!==e.actor) return fail('change_actor_mismatch');
      // Only replace specific facts. Do not silently retire a multi-part
      // instruction, another session's reference, or an unrelated slot.
      const from=typedBindings(old.text), to=typedBindings(text);
      if(!/^(?:明确|现|现在|请)?(?:撤回|撤销|取消|更正|修正|替换|作废|replace|correct|withdraw|revoke)\s*#seq[=:：]/iu.test(text)) continue;
      const retireChoice=withdrawal.test(text)&&choice.test(old.text);
      if(!retireChoice && (from.length!==1 || /[。；;\n]\s*\S/u.test(old.text) ||
         (withdrawal.test(text)?to.length>0:to.length!==1||to[0][0]!==from[0][0])))
        return fail('change_ambiguous');
      removed.add(old.seq);
      changes.push({id:String(e.seq),target:String(old.seq),withdrawn:withdrawal.test(text)});
    }
    if(!/[?？]/.test(text)) for(const [slot,value] of typedBindings(text)){
      if(!values.has(slot))values.set(slot,[]);
      values.get(slot).push({seq:e.seq,value});
    }
  }
  const rejected=new Map(),current=new Map();
  for(const [slot,rows] of values) {
    const facts=rows.map(({seq,value})=>{
      const edit=changes.find(x=>x.id===String(seq));
      return {scope:sid,owner:'user',id:String(seq),value,action:edit?'correct':'assert',
        targets:edit?[edit.target]:[],authorized:true,effective:seq,recorded:seq};
    });
    for(const c of changes) if(c.withdrawn && facts.some(f=>f.id===c.target))facts.push({
      scope:sid,owner:'user',action:'withdraw',id:c.id,targets:[c.target],
      authorized:true,effective:Number(c.id),recorded:Number(c.id)});
    const verdict=decisionAt(facts,{scope:sid,owner:'user',validAt:Number.MAX_SAFE_INTEGER,knownAt:Number.MAX_SAFE_INTEGER});
    if(verdict.state==='conflict'||verdict.state==='unknown')return fail('unresolved_binding');
    current.set(slot,verdict.value);
    for(const row of rows) if(removed.has(row.seq)&&row.value!==verdict.value) rejected.set(slot+'|'+row.value,true);
  }
  const refs=records.map(e=>({seq:e.seq,type:e.type,digest:stamp(e.type,e.text,e.actor)}));
  const origins=refs.length?{version:1,sid,refs,generation:(previous?.generation||0)+1,retired:[...removed]}:null;
  const originals=records.filter(e=>!removed.has(e.seq));
  const remainder=entries.filter(e=>!(all.has(e.seq) && (e.type==='user'||e.type==='conserved')));
  const obligations=[], seenObligations=new Set(), forbidden=[];
  const pushObligation=(seq,raw)=>{
    const norm=trim(raw);
    if(!norm||seenObligations.has(norm))return;
    seenObligations.add(norm);
    obligations.push({seq,raw:norm});
  };
  for (const e of records) {
    const reply=choice.exec(e.text.trim());
    if(!reply)continue;
    if(removed.has(e.seq)) {forbidden.push(trim(e.text).replace(/[。.]$/u,'')); continue;}
    const source=all.get(Number(reply[1]));
    if(!source || source.seq>=e.seq || source.actor!==e.actor || removed.has(source.seq)) return fail('unverified_list');
    const list=readList(source.text);
    if(!list)return fail('invalid_list');
    const proof=resolveReplyBundle({
      ptr:'v4log:'+sid+'#seq='+e.seq,scope:sid,sourceId:sid,revision:reply[2],
      ordinal:Number(reply[3]),replyTo:'v4log:'+sid+'#seq='+source.seq,authorized:true,active:true,text:e.text
    },[{...list,ptr:'v4log:'+sid+'#seq='+source.seq,sourceId:sid,scope:sid,available:true}]);
    if(!proof.complete)return fail('list_binding_missing');
    pushObligation(e.seq,proof.parts[0]);
    pushObligation(source.seq,proof.parts[1]);
  }
  for(const e of originals){
    for(const clause of e.text.split(/[。；;!?！？\n]/u)) {
      const raw=trim(clause);
      if(raw.length>0 && raw.length<=180 && /(?:必须|禁止|仅允许|不得|未经.*不|不再|严禁|不要|仅限|记住|务必|试点.*元|\b(?:never|must not|do not|only after|without permission)\b)/iu.test(raw)){
        pushObligation(e.seq,raw);
      }
    }
  }
  const inspect=(text)=>{
    const visible=trim(text);
    const missing=obligations.filter(o=>!visible.includes(o.raw));
    const missingObligationSeqs=[...new Set(missing.map(o=>o.seq).filter(Number.isSafeInteger))];
    let failure=null;
    if(forbidden.some(clause=>visible.includes(clause))) failure='retired_decision';
    else if(missing.length>0) failure='condition_missing';
    else {
      for (const [slot,value] of typedBindings(text)) if(rejected.has(slot+'|'+value)||
        current.has(slot)&&current.get(slot)!==value) { failure='reverse_binding_conflict'; break; }
      if(!failure) {
        for(const x of changes) if(x.withdrawn && !visible.includes(trim(all.get(Number(x.id)).text))) {
          failure='withdrawal_missing';
          break;
        }
      }
    }
    return {
      failure,
      obligationCount:obligations.length,
      missingObligationCount:missing.length,
      missingObligationSeqs,
    };
  };
  return {ok:true,origins,obligations,entries:[...originals,...remainder],inspect,check(text) {
    return inspect(text).failure;
  }};
}
