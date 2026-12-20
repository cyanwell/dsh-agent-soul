import { inspectExcerpt, compileLocalQuestion } from './echo-answer-chain.mjs';
import { missingDeliveryEvidence } from './echo-evidence-policy.mjs';
import { proofKey } from './echo-proof.mjs';

// This capability lives exactly as long as the originating turn. A second
// phrasing, new reason, or a transport retry does not reset the budget.
export function createTurnRecheck(pending) {
  function present(traceId,sessionId,row) {
    const p=pending.get(traceId);
    if(!p || p.sessionId!==sessionId || !row?.ptr) return false;
    const matches=p.items.filter(it=>proofKey(it)===proofKey(row));
    if(matches.length!==1)return false;
    const it=matches[0];
    if(it.superseded||it.pagedInFromCold||it.stagedColdPageIn)return false;
    p.visible??=new Set();
    p.visible.add(proofKey(row));
    return true;
  }
  async function recheck({traceId,sessionId,ptr,sourceId,issue}={},lookup) {
    const p=pending.get(traceId);
    const stop=(code)=>({ok:false,code,verdict:'unknown'});
    const key=proofKey({ptr,sourceId});
    if(!p || !sessionId || p.sessionId!==sessionId || !p.visible?.has(key))return stop('NOT_PRESENTED');
    if(p.reviewed)return stop('REVIEW_BUDGET');
    if(!['role','version','status','excerpt','relevance','conflict'].includes(issue))return stop('INVALID_ISSUE');
    p.reviewed=true;
    p.heldKey=key;
    const item=p.items.find(it=>proofKey(it)===key);
    if (!item || !sourceId || !/^(?:v4log|log):/.test(ptr))return stop('ORIGINAL_REQUIRED');
    // Exclude this use immediately, independent of whether any correction is
    // actually found. No calls to fitness, mutation, or graph reinforcement.
    if(issue==='relevance')return {ok:true,verdict:'unused',ptr,sourceId};
    if(issue==='status'||issue==='conflict'||p.conflict)return stop('NEEDS_INDEPENDENT_STATE');
    let source;
    try{source=await lookup(ptr,sourceId);}catch{return stop('ORIGINAL_UNAVAILABLE');}
    if(pending.get(traceId)!==p||!source?.ok||source.ptr!==ptr||!source.word||
       source.word.truncated||source.word.kind==='tool'||source.word.role==='system'||
       (source.source?.echoSourceId??source.word.echoSourceId)!==sourceId)return stop('ORIGINAL_UNAVAILABLE');
    if (item.role && source.word.role!==item.role ||
        item.contentHash && source.word.contentHash!==item.contentHash) return stop('ORIGINAL_CHANGED');
    const text=String(source.word.text??'');
    if(!text||text.length>16384||/<(?:system|tool|runtime_tail)\b|\[TOOL_REF/i.test(text))return stop('UNCERTAIN_SOURCE');
    const q=compileLocalQuestion(p.query);
    if(!q?.role&&(!q?.slot||q.slot.kind==='open'))return stop('MISSING_BINDING');
    if(issue==='version'&&q.slot?.kind!=='version')return stop('MISSING_BINDING');
    if(issue==='role'&&!q.role)return stop('MISSING_BINDING');
    const result=inspectExcerpt(q,text,360,{repairTyped:true});
    if(result.state==='missing'||result.state==='conflict'||
       missingDeliveryEvidence(q.slot,result.excerpt,{sourceLength:text.length}))return stop('MISSING_BINDING');
    return {ok:true,verdict:'rechecked-excerpt',ptr,sourceId,role:source.word.role,
      excerpt:result.excerpt,scope:'this-turn-only',reviewBudget:0};
  }
  function filterSection(traceId,sessionId,section,exposed=[]) {
    const p=pending.get(traceId);
    if(!p?.heldKey || p.sessionId!==sessionId || !section?.text)return section;
    const held=new Set(exposed.filter(e=>proofKey(e)===p.heldKey).map(e=>e.rendered));
    if(!held.size)return section;
    const keep=section.text.split('\n').filter(line=>!held.has(line.trim())&&!line.includes('soul_echo_pulse 的 recheck'));
    return exposed.some(e=>e.rendered&&keep.some(s=>s.trim()===e.rendered))?{...section,text:keep.join('\n')}:null;
  }
  return {present,recheck,filterSection};
}
