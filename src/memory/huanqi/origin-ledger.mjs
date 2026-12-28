// Carry original references (no duplicated private body). Resolve every reference
// against the authorised session at each read, including exact role + contents.
import { createHash } from 'node:crypto';
import { decisionAt } from '../echo-proof.mjs';
import { isMachineUser } from './history-archive.mjs';
import { resolveReplyBundle } from '../echo-answer-chain.mjs';

const MAX_ORIGINS = 192;
const MAX_BYTES = 160_000;
const protect = /(?:必须|不要|禁止|不允许|不再|严禁|仅限|只允许|不得|务必|未获|确认后|约定|取消|撤回|更正|一律|试点|测试基准|基准测试|应当|记住|下次|许可|端口|版本号|地址|截止|开场|签到|接收者|递出者|#seq[=:：#]|\b(?:must|never|do not|cannot|unless|without permission|port|version|deadline|revoke|supersede|remember)\b|(?:[A-Z][A-Z_]{2,}|\p{Script=Han}{2,8})\s*[=:：]\s*[a-z0-9./_-]+|\bv?\d+\.\d+\.\d+\b|\d{1,2}[:：]\d{2}|\d+(?:\.\d+)?\s*(?:%|元))/iu;
const change = /(?:撤回|撤销|取消|更正|修正|改为|替换|作废|replace|correct|withdraw|revoke)/iu;
const withdrawal = /(?:撤回|撤销|取消|作废|withdraw|revoke)/iu;
const badChange = /(?:没有|并未|别|不再|不要|不许|尚未|是否|能否|假设|提议|建议|计划|如果|[?？]|请问|do not|don't|without|if |should |could |would |not )/iu;
const stamp = (type,text,actor,authored=text)=>{
  const proof=[type,text,actor];
  if(authored!==text)proof.push(authored);
  return createHash('sha256').update(JSON.stringify(proof)).digest('hex');
};
const actorOf = f => {
  const base=[f.actorId??f.userId??f.participantId??null,f.echoSourceId??f.sourceId??null];
  const s=f.source;
  // Keep the v1 digest on plain single-user frames. A legacy digest lacking
  // group attribution cannot be silently promoted to an attributed witness.
  if(s && (s.userId!=null||s.speakerKey!=null||s.chatKey!=null||s.isGroup===true||s.actorId!=null)){
    base.push(s.kind??null,s.chatKey??null,s.userId??null,s.actorId??null,
      s.speakerKey??null,s.isGroup??null,s.isOwner??null);
  }
  return JSON.stringify(base);
};
const canBind = f => {
  const s=f.source;
  if(!s?.isGroup && !/^group:/iu.test(String(s?.chatKey??'')))return true;
  const id=s.speakerKey??s.userId??s.actorId??f.actorId??f.userId??f.participantId;
  return (typeof id==='string'||Number.isSafeInteger(id)) &&
    !/^(?:|0|-1|unknown|null|undefined|anonymous)$/iu.test(String(id).trim());
};
const authoredText = (f,text) => {
  // Only the adapter can mark a display prefix. Never infer group authority
  // from a bracketed nickname, including a nickname typed in a normal message.
  const s=f.source, size=s?.speakerPrefixChars;
  if(s?.kind==='aurabot-rust' && s?.managedBy==='agentsoul' && s.isGroup===true &&
      /^[0-9a-f]{64}$/u.test(s.speakerKey??'') && Number.isSafeInteger(size) &&
      size>0 && size<=2048 && size<text.length &&
      String(f.text??f.content??'').trim()===text)return text.slice(size).trim();
  return text;
};
function member(f,text) {
  const authored=authoredText(f,text);
  const nativeGroup=f.source?.kind==='aurabot-rust' && f.source?.managedBy==='agentsoul' && f.source?.isGroup;
  return {actor:actorOf(f),canBind:canBind(f)&&(!nativeGroup||authored!==text),authored};
}
const sameSpeaker=(a,b)=>a.canBind&&b.canBind&&a.actor===b.actor;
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
// A target may carry a value plus a separate directive. Only the value is
// superseded. Keep the directive as an exact obligation of the same source.
// Reject ambiguity instead of inferring a new scope from surrounding prose.
const directedEdit = /^(?:明确|现|现在|请)?(撤回|撤销|取消|更正|修正|替换|作废|replace|correct|withdraw|revoke)\s*#seq[=:：]\d+\s*[,，:：]?\s*/iu;
const atomicBinding = /^(?:[\p{Script=Han}\w.-]{0,16}?(?:端口号?|版本号?|port|version)|[A-Z][A-Z_]{2,})\s*(?:为|是|改为|设为|[:：=])?\s*v?\d+(?:\.\d+){0,4}$/u;
const directive = /^(?:必须|禁止|仅允许|不得|严禁|不要|仅限|记住|务必|只允许|不允许|未经.{1,64}不|\b(?:never|must|do not|only after|without permission)\b)/iu;
function splitClaim(text, earlierEdit) {
  const body=(earlierEdit?text.replace(directedEdit,''):text).trim().replace(/[。.]\s*$/u,'');
  const [fact,...rest]=body.split(/[，,。；;\n]/u).map(trim);
  if(!atomicBinding.test(fact) || /(?:如果|若|除非|可能|原来|以前|上次|请勿|必须|不得|禁止|不允许|不要|暂时|仅在|只有|不能|不是|未曾)/u.test(fact))return null;
  if(rest.some(s=>!directive.test(s)||s.length>180||
      /(?:上述|上面|这个|那个|(?:该|此)(?:项|值|版本|端口)|它|#seq|[?？!！]|\b(?:that|this|it|these|those)\b)/iu.test(s)))return null;
  return rest;
}
// Verbatim presence is necessary, but the same sentence can be quoted,
// cancelled or contradicted elsewhere in a proposed summary. Only bind
// explicit, short commands and exact action spans. Never infer permission
// from a near match, a different object or merely the most recent line.
const simpleRule=/^(?:请\s*)?(不允许|不得|不要|禁止|严禁|不可(?:以)?|不能|请勿|必须|务必|只允许|仅允许|允许|must not\b|do not\b|never\b|must\b|allow\b)\s*(.{2,90})$/iu;
const negativeRule=/^(?:不|禁止|严禁|请勿|never|do not|must not)/iu;
function ruleOf(raw) {
  const m=simpleRule.exec(trim(raw).replace(/[.]$/u,''));
  if(!m || /[，,。！？;；?]|\b(?:if|unless|except)\b|(?:除非|如果|仅当|否则)/iu.test(m[2]))return null;
  const key=trim(m[2]).toLowerCase();
  return key.length>=2 ? {key,negative:negativeRule.test(m[1])}:null;
}
function compileConditionAudit(rows) {
  const rules=new Map();
  for(const row of rows) {
    const rule=ruleOf(row.raw);
    if(!rule)continue;
    if(rules.has(rule.key)&&rules.get(rule.key)!==rule.negative)return ()=>'condition_conflict';
    rules.set(rule.key,rule.negative);
  }
  if(!rules.size)return ()=>null;
  return visible=>{
    const s=visible.toLowerCase();
    for(const [key,negative] of rules){
      let at=-1;
      while((at=s.indexOf(key,at+1))!==-1){
        const before=s.slice(Math.max(0,at-50),at).replace(/["'“”‘’「」\s]+$/u,'');
        const after=s.slice(at+key.length,at+key.length+35).replace(/^["'“”‘’「」\s]+/u,'');
        // Do not bind "delete logs" to "delete logsBackup".
        if(/[a-z0-9_]$/iu.test(key)&&/^[a-z0-9_]/iu.test(after)&&
          /[a-z0-9_]/iu.test(s[at+key.length]||''))continue;
        const mode=/(不允许|不得|不要|禁止|严禁|不可以|不可|不能|请勿|必须|务必|只允许|仅允许|允许|可以|启用|开启|打开|禁用|关闭|\bmust not|\bdo not|\bnever|\bmust|\ballow|\bmay|\bcan|\bcannot)$/iu.exec(before);
        if(mode) {
          const lead=before.slice(0,mode.index).replace(/["'“”‘’「」\s]+$/u,'');
          if(/(?:不|未|无须|无需|没有|不必|不再|取消|解除|撤销|废止|作废|撤回|并非|是否|\bnot|\bcancel|\brevoke)$/iu.test(lead)||
             /^(?:吗|么|[?？]|(?:的)?(?:规定|要求|约定|限制|指令|规则)?(?:已经|已|被|现已)?(?:撤销|作废|废止|取消|撤回|失效|解除|不再生效)|(?:is )?(?:revoked|cancelled|canceled)\b)/iu.test(after))
            return 'condition_ambiguous';
          const denied=negativeRule.test(mode[1])||/^(?:禁用|关闭|cannot)$/iu.test(mode[1]);
          if(negative!==denied)return 'condition_conflict';
        }
        const state=/^(?:已|现在已|已经|现已|设为|为|:|：|is )?(不允许|禁止|禁用|关闭|允许|开启|启用|打开|allowed\b|permitted\b|forbidden\b|enabled\b|disabled\b)/iu.exec(after);
        if(state&&negative!==/^(?:不允许|禁止|禁用|关闭|forbidden|disabled)$/iu.test(state[1]))return 'condition_conflict';
      }
    }
    return null;
  };
}

const goodFrame = f => f && f.type==='user' && !isMachineUser(f) && !f.truncated && !f.deleted && !f.redacted && f.accessDenied!==true && f.readable!==false && f.revoked!==true;
// v1 checkpoints can prove content, source role and session but omitted
// nested speaker fields. Reopen ONLY legacy, authorless room records that
// map losslessly to their canonical native session. The original digest must
// still match. Such frames may preserve text but can never grant or revoke.
// The new receipt binds room metadata and remains ineligible for authorship.
function legacyRoomReceipt(f,sid,text,digest) {
  const s=f.source;
  if(s?.kind!=='aurabot-rust'||s.isGroup!==true||canBind(f))return false;
  if(s.managedBy!=null&&s.managedBy!=='agentsoul'||s.origin!=null&&s.origin!=='aurabot')return false;
  if([s.userId,s.actorId,s.speakerKey,s.speakerPrefixChars,f.actorId,f.userId,f.participantId]
    .some(x=>x!=null))return false;
  const room=/^group:([0-9a-z_][0-9a-z_-]{0,41})$/u.exec(s.chatKey);
  if(!room||room[1]==='unknown'||room[1].endsWith('-')||sid!=='ab-rust-group-'+room[1])return false;
  const old=JSON.stringify([null,f.echoSourceId??f.sourceId??null]);
  return stamp(f.type,text,old)===digest;
}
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
    if(!text)return fail('origin_changed');
    const person=member(f,text);
    if(stamp(f.type,text,person.actor,person.authored)!==ref.digest &&
       !legacyRoomReceipt(f,sid,text,ref.digest))return fail('origin_changed');
    entries.push({seq:ref.seq,text,type:'user',...person});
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
  const activeFrames=new Map(), ambiguous=new Set();
  for(const frame of frames)if(frame?.type==='user' && Number.isSafeInteger(frame.seq)) {
    if(activeFrames.has(frame.seq)&&activeFrames.get(frame.seq)!==frame)ambiguous.add(frame.seq);
    activeFrames.set(frame.seq,frame);
  }
  for(const e of entries){
    if(e.type!=='user'|| !Number.isSafeInteger(e.seq) || e.seq<0)continue;
    const f=activeFrames.get(e.seq);
    const body=f?authoredText(f,e.text):e.text;
    if(!protect.test(e.text)&&!readList(body)&&!ruleOf(body.replace(/[。.]$/u,'')))continue;
    if(ambiguous.has(e.seq))return fail('ambiguous_origin');
    if(isMachineUser(f))continue;
    if(!goodFrame(f) || (permit && !permit(f))) return fail('origin_unavailable');
    const prior=all.get(e.seq);
    if(prior && (prior.text!==e.text||prior.actor!==actorOf(f)))return fail('ambiguous_origin');
    all.set(e.seq,{...e,...member(f,e.text)});
  }
  if(all.size>MAX_ORIGINS || [...all.values()].reduce((n,e)=>n+Buffer.byteLength(e.text),0)>MAX_BYTES)
    return fail('origin_budget');
  const records=[...all.values()].sort((a,b)=>a.seq-b.seq);
  const changes=[],values=new Map(),removed=new Set(),carry=[];
  for(const e of records){
    const text=e.authored, targets=[...text.matchAll(/#seq[=:：](\d+)(?![\d-])/gu)].map(m=>Number(m[1]));
    const command=directedEdit.exec(text);
    if(!e.canBind && targets.length && (change.test(text)||/(?:同意|批准|采用|确认)\s*#seq/u.test(text))) {
      return fail('change_actor_mismatch');
    }
    if(targets.length&&command&&change.test(text)&&!badChange.test(text)){
      if(targets.length!==1||targets[0]>=e.seq||!all.has(targets[0])||removed.has(targets[0]))
        return fail('change_unbound');
      const old=all.get(targets[0]);
      if(!sameSpeaker(old,e))return fail('change_actor_mismatch');
      const from=typedBindings(old.authored), to=typedBindings(text);
      const withdrawn=withdrawal.test(command[1]);
      if(withdrawn && text.slice(command[0].length).trim().replace(/[。.]$/u,''))return fail('change_ambiguous');
      const retireChoice=withdrawn&&choice.test(old.authored);
      if(!retireChoice){
        const rest=splitClaim(old.authored,changes.some(x=>x.id===String(old.seq)));
        const replacement=withdrawn?[]:splitClaim(text,true);
        if(from.length!==1||!rest||!replacement||replacement.length||
           (withdrawn?rest.length||to.length:to.length!==1||to[0][0]!==from[0][0]))
          return fail('change_ambiguous');
        for(const raw of rest)carry.push({seq:old.seq,raw});
      }
      removed.add(old.seq);
      changes.push({id:String(e.seq),target:String(old.seq),withdrawn});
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
  const refs=records.map(e=>({seq:e.seq,type:e.type,digest:stamp(e.type,e.text,e.actor,e.authored)}));
  const origins=refs.length?{version:1,sid,refs,generation:(previous?.generation||0)+1,retired:[...removed]}:null;
  const originals=records.filter(e=>!removed.has(e.seq));
  const remainder=entries.filter(e=>!(e.type==='user'&&isMachineUser(activeFrames.get(e.seq)))&&!(all.has(e.seq) && (e.type==='user'||e.type==='conserved')));
  const obligations=[], seenObligations=new Set(), forbidden=[];
  const pushObligation=(seq,raw)=>{
    const norm=trim(raw);
    if(!norm||seenObligations.has(norm))return;
    seenObligations.add(norm);
    obligations.push({seq,raw:norm});
  };
  for(const part of carry)pushObligation(part.seq,part.raw);
  for(const e of records){
    const reply=choice.exec(e.authored.trim());
    if(!reply)continue;
    if(removed.has(e.seq)) {forbidden.push(trim(e.authored).replace(/[。.]$/u,'')); continue;}
    const source=all.get(Number(reply[1]));
    if(!source || source.seq>=e.seq || !sameSpeaker(source,e) || removed.has(source.seq)) return fail('unverified_list');
    const list=readList(source.authored);
    if(!list)return fail('invalid_list');
    const proof=resolveReplyBundle({
      ptr:'v4log:'+sid+'#seq='+e.seq,scope:sid,sourceId:sid,revision:reply[2],
      ordinal:Number(reply[3]),replyTo:'v4log:'+sid+'#seq='+source.seq,authorized:true,active:true,text:e.authored
    },[{...list,ptr:'v4log:'+sid+'#seq='+source.seq,sourceId:sid,scope:sid,available:true}]);
    if(!proof.complete)return fail('list_binding_missing');
    pushObligation(e.seq,proof.parts[0]);
    pushObligation(source.seq,proof.parts[1]);
  }
  for(const e of originals){
    for(const clause of e.authored.split(/[。；;!?！？\n]/u)) {
      const raw=trim(clause);
      if(raw.length>0 && raw.length<=180 && (ruleOf(raw)||/(?:必须|禁止|仅允许|不得|未经.*不|不再|严禁|不要|仅限|记住|务必|试点.*元|\b(?:never|must not|do not|only after|without permission)\b)/iu.test(raw))){
        pushObligation(e.seq,raw);
      }
    }
  }
  const checkConditions=compileConditionAudit(obligations);
  const inspect=(text)=>{
    const visible=trim(text);
    const missing=obligations.filter(o=>!visible.includes(o.raw));
    const missingObligationSeqs=[...new Set(missing.map(o=>o.seq).filter(Number.isSafeInteger))];
    let failure=checkConditions(visible);
    if(forbidden.some(clause=>visible.includes(clause))) failure='retired_decision';
    else if(!failure && missing.length>0) failure='condition_missing';
    else if(!failure) {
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
