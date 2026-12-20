// Local, deterministic evidence repair for typed questions. No model call,
// new source access or upgrade of a retrieval verdict in this layer.
import { minimumProof, bindApprovedEntry } from './echo-proof.mjs';
import { compileAnswerInheritance } from './echo-information-inheritance.mjs';
import { compileDeliveryRequirement, missingDeliveryEvidence } from './echo-evidence-policy.mjs';

const phases = /试点|试用期|初期|中期|后期|正式期|首月|次月|(?:pilot|introductory|regular|trial)\b/giu;
const phaseId = v=>id(v).replace(/^(?:pilot)$/u,'试点').replace(/^trial$/u,'试用期');
function phaseLabels(text) {
  const labels=(text.match(phases)||[]).map(phaseId);
  return [...new Set(labels.filter(v=>!(v==='初期' && text.includes('初期试点'))))];
}
const money = /(?:[￥¥$]\s*\d+(?:\.\d+)?|\d+(?:\.\d+)?\s*(?:元|块钱|美元|人民币|USD|yuan|dollars?))/iu;
const transfer = /(?:由|^|[，,\s])([\p{L}\w·]{1,24})\s*(?:把|将)\s*([^。！？?，,\n]{1,40}?)\s*(?:递交给|交给|递给|转交给|发给)\s*([\p{L}\w·]{1,24})/u;
const question = /(?:[?？]|^(?:[请想]问|是否|要不要|能否|谁|who\b|where\b|when\b|could\b|which\b|how\b|what\b))/iu;
const guess = /(?:假如|假设|尚未|可能|推测|不确定|考虑过|未确定|也许|如果|或许|\b(?:maybe|might|hypothetical|possibly|perhaps)\b)/iu;
const inactive = /(?:作废|已撤回|已撤销|已取消|已废止|不再适用|已失效|\b(?:revoked|cancelled|canceled|superseded|obsolete)\b)/iu;
const historical = /(?:原先|当时|原来|最初|旧版|提议|过去|之前|\b(?:originally|previously|former)\b)/iu;
const compact = t=>String(t??'').replace(/\s+/gu,' ').trim();
const id = t=>String(t??'').normalize('NFKC').toLowerCase();
const words = t=>id(t).match(/[\p{Script=Han}]{2,}|[\p{L}\d_-]{3,}/gu)??[];

export function compileLocalQuestion(query, {verifyPremise=true,answerGuard}={}) {
  const text=String(query||'').normalize('NFKC').trim().slice(0,1536);
  if(!text||/原话|原文|verbatim|exact wording/iu.test(text))return null;
  const slot=compileDeliveryRequirement(text);
  if(!/谁|多少|[?？]|什么|几点|哪个|哪位|哪里|\b(?:which|what|where|who|how|when)\b/iu.test(text))return null;
  const names=phaseLabels(text);
  let role=null, object='', subject='';
  if(names.length===1 && (slot?.kind==='price'||/价格|售价|收费|月价|多少钱|几元|price|cost/iu.test(text)))role='phase-price';
  if(/(?:谁|哪位).{0,25}(?:交给|递出|交付|递给|发给|转交)|(?:递出人|交付人|递出者|交接人).{0,5}(?:谁|哪位)/u.test(text))role='giver';
  if(/(?:交给|递给|发给|转交给|交到|接收者|收件人).{0,6}(?:谁|哪位)/u.test(text))role='recipient';
  if(role==='giver'||role==='recipient'){
    object=text.match(/(?:把|将)([^，。?？]{1,30}?)(?:交给|递给|转交给|发给)/u)?.[1] ??
      text.match(/([\p{Script=Han}a-zA-Z0-9]{1,12}?)(?:是?由谁|应该由谁|谁来|交给谁|的递出者|的接收者)/u)?.[1]??'';
    object=object.replace(/^(?:现在|当时|最终|请问|那份|这个|这份)/u,'');
  }
  const storage=text.match(/\bwhere (?:did|does|has) ([A-Z][a-z'-]{1,28}) (?:put|place|store|keep|leave|hide|buy|park)\b/i);
  if(storage) {role='owner';subject=id(storage[1]);}
  // Structured stage and handoff questions already have a role binder.
  // An inferred premise must never take precedence over that binding.
  const compiled=compileAnswerInheritance(text,{enabled:verifyPremise&&!role,guard:answerGuard});
  const demand=compiled.constrained ? compiled : null;
  if(!role && !slot&&!demand)return null;
  return {text,slot,role,demand,object,subject,phase:names[0],historical:historical.test(text),keys:words(text).slice(0,32)};
}

function candidates(text,role) {
  const sentences=String(text).slice(0,16384).split(/(?<=[。！？?!;\n；])|(?<=\.)\s+/u);
  const parts=[];
  for(const line of sentences) {
    const cleaned=compact(line);
    if(!cleaned || question.test(cleaned)||guess.test(cleaned))continue;
    if(role==='phase-price') {
      for(const s of cleaned.split(/[，,、]/u)) if(s.trim())parts.push(s.trim());
    } else parts.push(cleaned);
    if(parts.length>128)break;
  }
  return parts.slice(0,128);
}
function bind(q,piece) {
  const normalized=id(piece);
  if(!q.historical&&(inactive.test(piece)||/(?:原价|曾经|提议|拟定|计划是|proposed|previously)/iu.test(piece)))return null;
  if(q.role==='phase-price') {
    const amounts=piece.match(new RegExp(money.source,'giu'))??[];
    if(amounts.length!==1 || /(?:并非|不是|未定|未经确认|非正式|还未|已改|不收|已停用|不再|neither|not )/iu.test(piece))return null;
    const amount=amounts[0];
    const stages=phaseLabels(piece);
    if(!amount || !stages.includes(q.phase) || stages.some(v=>v!==q.phase))return null;
    return id(amount).replace(/\s/g,'');
  }
  if(q.role==='giver'||q.role==='recipient'){
    const match=piece.match(transfer); if(!match||q.object&&!match[2].includes(q.object)) return null;
    if(/(?:并非|不是|不得|不能|不要|禁止|没有|未曾|拒绝)/u.test(piece))return null;
    const value=q.role==='giver'?match[1]:match[3];
    return value.includes('谁')?null:value;
  }
  if(q.role==='owner'){
    if(!normalized.startsWith(q.subject+' ') || !/\b(?:put|placed?|stored?|keep|keeps|kept|left|hid|bought|parked)\b/i.test(piece))return null;
    const loc=normalized.match(/\b(?:in|at|near|behind|inside|under|on|by|from)\s+(.+)/i)?.[1];
    if(!loc|| !q.keys.some(t=>t!==q.subject&&!/^(?:where|did|does|their|the|her|his|put|place|store|keep|leave|hide|buy|park|has)$/i.test(t)&&normalized.includes(t)))return null;
    return loc;
  }
  return null;
}

export function inspectExcerpt(q,source,limit,{allowRepair=true,rendered,repairTyped=process.env.AGENT_SOUL_EXCERPT_REPAIR==='experimental'}={}) {
  if(typeof q==='string') q=compileLocalQuestion(q);
  const original=compact(rendered??source).slice(0,limit);
  if(!q) return {state:'ordinary',excerpt:original};
  const missing=(reason,state='missing')=>({state,reason,excerpt:''});
  const satisfies=s=>!q.slot||q.role||!missingDeliveryEvidence(q.slot,s,{sourceLength:source?.length??0});
  const base=String(source??'').slice(0,16384);
  if(q.demand && base.length===String(source??'').length){
    const check=q.demand.inspect(original,base);
    // A correction, denial or hypothetical can be the useful reply to a
    // mistaken premise. Keep it as attributed counterevidence on requested
    // recall. It may not become a fact by itself in an active graph push.
    if(!q.role&&check.action==='qualify')
      return {state:'advisory',reason:check.reason,excerpt:original};
    if(check.deliveryCeiling===0)return missing(check.reason);
  }
  // Generic type-only relocation trades off negative-case specificity.
  // Keep the original visible-window veto unless explicitly evaluated.
  if (q.role && base.length < String(source??'').length)return missing('truncated-source');
  if(!q.role && (!repairTyped||q.slot?.kind==='open'||!allowRepair||satisfies(original)))
    return {state:'ordinary',excerpt:original};
  const rows=[];
  for(const piece of candidates(base,q.role)){
    if(piece.length>limit)continue;
    const binding=bind(q,piece);
    if(q.role&&!binding||!satisfies(piece)) continue;
    const hits=q.keys.filter(k=>id(piece).includes(k)).length;
    if(!q.role&&(!hits||inactive.test(piece)&&!q.historical)) continue;
    rows.push({piece,binding,hits});
  }
  if(!q.role&&!rows.length)return {state:'ordinary',excerpt:original};
  if(!rows.length)return missing(q.role);
  if(!q.historical&&q.role&&inactive.test(base))return missing('current-status','conflict');
  if(q.role&&new Set(rows.map(r=>r.binding)).size>1)return missing('different-values','conflict');
  rows.sort((a,b)=>b.hits-a.hits||a.piece.length-b.piece.length);
  const chosen=rows[0];
  if(!allowRepair&&!original.includes(chosen.piece))return missing('outside-window');
  return {state:'supported',excerpt:chosen.piece,role:q.role??q.slot?.kind,binding:chosen.binding,
    repaired:!original.includes(chosen.piece)};
}

export function reviewDelivery(query,items,{limit=220,lookup,allowRepair=true,repairTyped,verifyPremise=true,answerGuard}={}) {
  const q=compileLocalQuestion(query,{verifyPremise,answerGuard});
  const report={role:q?.role??q?.slot?.kind??(q?.demand?'premise':null),checked:0,repaired:0,held:0,conflict:false,reasons:{},advisories:{}};
  if(!q || q.slot?.kind==='open'&&!q.role&&!q.demand) return {items,report};
  const results=items.map(it=>{
    if(it.hintOnly)return {it};
    const upstream=lookup?.(it);
    const matches=upstream?.ptr && it.ptr===upstream.ptr &&
      (upstream.echoSourceId??upstream.sourceId??'')===(it.echoSourceId??it.sourceId??'');
    const body=matches&&allowRepair&&!it.pagedInFromCold
      ?(upstream.text || upstream.hitWindowText || it.text || it.snippet)
      :(it.pagedInFromCold ? it.snippet||it.text : it.text||it.snippet);
    report.checked++;
    const result=inspectExcerpt(q,body,limit,{allowRepair:allowRepair&&!it.pagedInFromCold,repairTyped,
      rendered:it.snippet||it.text||body});
    return {it,result};
  });
  const values=new Set(results.map(x=>x.result?.binding).filter(Boolean));
  report.conflict=Boolean(q.role&&(values.size>1 || results.some(x=>x.result?.state==='conflict')));
  const reviewed=results.map(({it,result})=>{
    if(!result || result.state==='ordinary')return it;
    if(result.state==='advisory'){
      report.advisories[result.reason]=(report.advisories[result.reason]||0)+1;
      return {...it,answerCaution:result.reason,verificationHint:labels[result.reason]};
    }
    if(report.conflict || result.state!=='supported'){
      report.held++;
      const code=report.conflict?'conflict':result.reason??'unresolved';
      report.reasons[code]=(report.reasons[code]||0)+1;
      const hint={...it,hintOnly:true,verificationHint:report.conflict?'同一问题存在未消解的关系或状态冲突，请核对原件。':'缺少对应的角色、阶段或原文，请按来源核验。'};
      hint.evidenceGap=code;
      delete hint.snippet;delete hint.text;delete hint.hitWindowText;
      return hint;
    }
    if(result.repaired)report.repaired++;
    return {...it,snippet:result.excerpt,excerptRole:result.role,excerptRepaired:result.repaired};
  });
  return {items:reviewed,report};
}

// A relationship must be present in the delivered material. Pointer equality
// alone does not establish speaker, revision, list order or adoption.
export function resolveReplyBundle(approval,lists,{budget=660}={}) {
  const entry=bindApprovedEntry(approval,lists);
  if(entry.state!=='supported') return entry;
  const original=compact(entry.text), decision=compact(approval.text);
  if(!decision||!approval.ptr||approval.ptr===entry.ptr||question.test(decision)||guess.test(decision)||inactive.test(decision))
    return {state:'unknown',missing:['decision']};
  const proof=minimumProof(['approval','entry'],[
    {id:approval.ptr,cost:decision.length,covers:['approval'],requires:[entry.ptr],available:true},
    {id:entry.ptr,cost:original.length,covers:['entry'],available:true},
  ],{budget});
  return {...proof,...(proof.complete?{parts:[decision,original],sourceId:entry.sourceId}:{} )};
}

const labels=Object.freeze({
  projection:'原文后段有更多相关线索，当前片段与它的关系仍需核实',
  'unbound-value':'记录有新数值，但与所问关系尚未对齐',
  'exact-label':'名称可能由不同原文拼接',identifier:'标识尚未对齐',attribute:'暂未找到所问属性的依据',
  obligation:'原文仅表示可选，不能据此推断强制要求',
  proposed:'条件或意向不足以说明事情已经发生',
  modality:'摘录是计划，实际发生时间尚待核实',polarity:'肯定与否定未对齐',exclusion:'排除条件未对齐',quantifier:'原文不足以支持整个范围',
  ordinal:'序位和对象没有对齐',rank:'比较范围没有对齐',opposite:'方向或比较条件不符',scale:'数量级不一致',
  period:'时间范围不一致',fraction:'比例不一致','time-binding':'年份没有对齐',
  'amount-binding':'数值与单位没有对齐',event:'未找到同一事件的时间依据',
  'event-scope':'摘录中的日期属于另一件事',conflict:'原文有未消解的分歧',
  'phase-price':'缺少同一阶段的价格',giver:'缺少交付方向',recipient:'缺少接收方依据',
  owner:'没有相符的归属',relation:'关系的两端或方向不一致',
});
export function describeAnswerCaution(code) {
  return Object.hasOwn(labels,code)?labels[code]:'需要补充证据';
}
export function explainDeliveryGap(report){
  const code=Object.keys(report?.reasons??{}).find(k=>Object.hasOwn(labels,k));
  return code?labels[code]+'。已保留原件入口，请核对上下文。':null;
}
