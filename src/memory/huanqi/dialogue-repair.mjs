import {createHash} from 'node:crypto';
import {isMachineUser} from './history-archive.mjs';
import {isInjectedText} from '../../db/echo-injection-guard.mjs';

// The user/assistant distinction, author and scope survive checkpointing.
// A quotation is display material, never an independent witness.
function quoteKey(sid,f,raw) {
  const value=[sid,f.seq,f.type,f.text??f.content??'',f.actorId??f.userId??f.participantId??null,
    f.sourceId??f.echoSourceId??null,f.source?.kind??null,f.source?.userId??null,
    f.source?.chatKey??null,f.source?.isOwner??null,raw];
  // Preserve legacy quote digests where the host supplied no scoped key.
  if(f.source?.speakerKey!=null)value.push(f.source.speakerKey,f.source.speakerPrefixChars??0);
  return createHash('sha256').update(JSON.stringify(value)).digest('hex');
}

export function quoteRefs(checkpoint){
  const source=checkpoint?.compactionFidelity?.restoredItems;
  return Array.isArray(source)?source.slice(0,96).filter(x=>x?.kind==='dialogue_quote'):[];
}
export function verifyQuotes(checkpoint,available,sid,permit) {
  const rows=quoteRefs(checkpoint);
  if(!rows.length)return null;
  const ids=new Set(rows.map(x=>x.seq)),index=new Map();
  for(const f of available||[])if(ids.has(f?.seq)){
    if(index.has(f.seq))return 'ambiguous_origin';
    index.set(f.seq,f);
  }
  for(const r of rows) {
    const f=index.get(r.seq);
    if(!f||f.revoked||f.deleted||f.redacted||f.accessDenied||f.readable===false||f.truncated||
      isMachineUser(f)||f.synthetic||f.automated||(permit&&permit(f)!==true))return 'origin_unavailable';
    if(!Number.isSafeInteger(r.seq)||r.ptr!=='v4log:'+sid+'#seq='+r.seq||
       f.type!==r.type||!['user','assistant'].includes(f.type)||!r.raw||!r.digest||
       quoteKey(sid,f,r.raw)!==r.digest)return 'origin_changed';
  }
  return null;
}

// Rebuild a dialogue-heavy checkpoint from attributable speech, leaving the
// current timeline (including pending tasks) in place. Strict all-or-nothing
// bounds prevent partial rows or tool output from masquerading as speech.
export function quoteDialogueBlock({entries,available,permit,sessionId,maxRows,tokenBudget,countTokens}) {
  if(!Array.isArray(entries)||!entries.length||entries.length>maxRows||!(tokenBudget>0)) return null;
  const bySeq=new Map();
  for(const f of available){
    if(!Number.isSafeInteger(f?.seq))continue;
    bySeq.set(f.seq,bySeq.has(f.seq)?null:f);
  }
  const items=[];
  let chars=0;
  for(const item of entries){
    const f=bySeq.get(item.seq);
    // A leftover program fragment stays on the source side of the full
    // audit. Never repeat it as testimony or silently exempt its facts.
    if(item.type==='conserved'&&f?.type==='tool_result')continue;
    if(!f||!['user','assistant'].includes(f.type)||!['conserved',f.type].includes(item.type)||
       f.deleted||f.redacted||f.revoked||f.readable===false||f.accessDenied||isMachineUser(f)||
       f.synthetic||f.automated||f.truncated||(permit&&permit(f)!==true))return null;
    // Preserve line breaks. Joining clauses can invert the scope of a
    // negative assertion even though every individual word survives.
    const raw=String(item.text||'').trim().replace(/\r\n?/gu,'\n');
    chars+=raw.length;
    if(!raw||raw.length>1200||chars>24000||isInjectedText(raw)||
       !String(f.text||f.content||'').replace(/\s+/gu,' ').includes(raw.replace(/\s+/gu,' ')))return null;
    items.push({kind:'dialogue_quote',digest:quoteKey(sessionId,f,raw),type:f.type,excerpt:item.type==='conserved',raw,seq:item.seq,ptr:'v4log:'+sessionId+'#seq='+item.seq});
  }
  if(!items.length)return null;
  items.sort((a,b)=>a.seq-b.seq);
  const appendix='\n【历史对话摘录，仅供核对】\n'+items.map(q=>
    '〔'+(q.excerpt?'历史摘录':q.type==='user'?'用户':'助手')+'·'+q.seq+'〕\n'+q.raw).join('\n');
  const tokens=countTokens(appendix);
  return tokens<=tokenBudget?{appendix,items,tokens}:null;
}

// An already valid checkpoint may still paraphrase short user statements.
// Use only spare capacity, never displace an existing repair. Check each
// attribution independently, including duplicate sequence numbers. A single
// ineligible row cannot authorize any other one or enter the new prompt.
export function quoteOmittedUsers({entries,available,permit,sessionId,maxRows,countTokens,tokenBudget,already}) {
  if(!Array.isArray(available)||!Array.isArray(entries)||maxRows<1||!(tokenBudget>0))return null;
  const text=String(already||'').replace(/\s+/gu,' ');
  const pending=entries.filter(e=>e.type==='user'&&Number.isSafeInteger(e.seq)&&e.text&&
    !text.includes(String(e.text).replace(/\s+/gu,' ').trim())).slice(-96);
  if(!pending.length)return null;
  const bySeq=new Map(pending.map(r=>[r.seq,[]]));
  for(const f of available){
    const rows=bySeq.get(f?.seq);
    if(rows && rows.length<2)rows.push(f);
  }
  const chosen=[],seen=new Set();
  let left=tokenBudget;
  for(let i=pending.length-1;i>=0 && chosen.length<maxRows;i--){
    const entry=pending[i],rows=bySeq.get(entry.seq);
    if(rows.length!==1 || seen.has(entry.seq))continue;
    const one=quoteDialogueBlock({entries:[entry],available:rows,permit,sessionId,maxRows:1,countTokens,tokenBudget});
    if(!one||one.tokens>left)continue;
    left-=one.tokens;
    chosen.unshift(entry);seen.add(entry.seq);
  }
  if(!chosen.length)return null;
  return quoteDialogueBlock({entries:chosen,available:chosen.map(e=>bySeq.get(e.seq)[0]),permit,sessionId,maxRows,countTokens,tokenBudget});
}

// A sparse repair may restore every token tagged "critical" yet lose the
// actual conversation. Select *whole* utterances by uncovered weight per token.
// Only the original auditor can admit a candidate. This helper has no authority.
export function quoteMissingDialogue({ entries, breakdown, available, permit, maxRows, maxTokens,
  countTokens, sessionId, deadline, already, clock = () => performance.now() }) {
  if (!maxRows || !maxTokens || !Array.isArray(breakdown) || !Array.isArray(available)) return [];
  const unseen=breakdown.filter(x=>x?.support<1 && x.weight>0 && x.raw && x.raw.length<=384)
    .sort((a,b)=>b.weight*(1-b.support)-a.weight*(1-a.support)).slice(0,256);
  if(!unseen.length)return [];
  const bySeq=new Map();
  for(const f of available){
    if(!Number.isSafeInteger(f?.seq))continue;
    bySeq.set(f.seq,bySeq.has(f.seq)?null:f);
  }
  const fits=[];
  for(const item of entries.slice(0,384)){
    if(clock()>deadline)return [];
    if(!['user','assistant','conserved'].includes(item.type)||!Number.isSafeInteger(item.seq))continue;
    const f=bySeq.get(item.seq);
    if(!f||isMachineUser(f)||!['user','assistant'].includes(f.type)||f.deleted||f.redacted||f.accessDenied||f.revoked||
      f.readable===false||f.synthetic||f.automated||(permit&&permit(f)!==true))continue;
    const raw=String(item.text||'').trim().replace(/\s+/gu,' ');
    if(raw.length<3||raw.length>480||isInjectedText(raw)||already.includes(raw)||
       !String(f.text||f.content||'').replace(/\s+/gu,' ').includes(raw))continue;
    const parts=unseen.map((u,i)=>raw.includes(u.raw)?i:-1).filter(i=>i>=0);
    if(!parts.length)continue;
    const who=f.type==='user'?'用户':'助手';
    // A role label and an explicit source keep the assistant's earlier words
    // from silently becoming an apparent user instruction.
    const text='〔'+who+'·历史 '+item.seq+'〕'+raw;
    const cost=countTokens(text+'\n');
    if(cost<=maxTokens)fits.push({cost,parts,text,entry:{raw,seq:item.seq,type:f.type,kind:'dialogue_quote',digest:quoteKey(sessionId,f,raw),
      ptr:'v4log:'+sessionId+'#seq='+item.seq}});
  }
  const covered=new Set(),chosen=[];
  let left=maxTokens;
  while(chosen.length<maxRows && left>0){
    if(clock()>deadline)return [];
    let best=0,pick=null;
    for(const item of fits){
      if(item.cost>left)continue;
      const gain=item.parts.reduce((v,i)=>v+(covered.has(i)?0:unseen[i].weight*(1-unseen[i].support)),0);
      const value=gain/(item.cost+1);
      if(value>best){pick=item;best=value}
    }
    if(!pick)break;
    for(const i of pick.parts)covered.add(i);
    left-=pick.cost;chosen.push(pick);
  }
  return chosen.sort((a,b)=>a.entry.seq-b.entry.seq);
}
