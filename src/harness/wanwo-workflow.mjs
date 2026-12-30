/**
 * AgentSoul's local adapter for Synapse_Ikaros' engineering template 0.4.5,
 * V9.1 workflow and the Wanwo portable kernel. A step is a description of
 * work, never an instruction to invoke a shell or a grant to use a tool.
 */
import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { evaluateClusterPromotionGate } from '../memory/echo-offline-rsi.mjs';

const parsed = JSON.parse(readFileSync(new URL('./wanwo-workflow.json', import.meta.url),'utf8'));
function freeze(value) {
  if (value && typeof value==='object') { Object.values(value).forEach(freeze); Object.freeze(value); }
  return value;
}
export const workflow = freeze(parsed);
const index = new Map(workflow.nodes.map(n=>[n.id,n]));
const outgoing = new Map();
for (const e of workflow.edges) {
  const [from,out] = e.src.split('.'), [to,input] = e.dst.split('.');
  if (!index.get(from)?.ports[out] || !index.get(to)?.ports[input]) throw Error('Unknown workflow port '+e.id);
  if (!outgoing.has(from)) outgoing.set(from,[]);
  outgoing.get(from).push(e);
}

export function inspectStep(id) {
  const node = index.get(id);
  if (!node) return null;
  return { id:node.id, title:node.title, sheet:node.sheet, binding:workflow.bindings[id],
    detail:node.detail, gate:workflow.rules[id]??null, next:(outgoing.get(id)||[]).map(edge=>({
      id:edge.id, payload:edge.payload, gate:edge.gate, to:edge.dst.split('.')[0], via:edge.via, loop:edge.loop
    })), grantsPermission:false };
}

const questions = [
  ['prove',/证明|推导|定理|proof|theorem/iu],
  ['cause',/因果|为什么|混杂|caus(?:al|e)/iu],
  ['experiment',/实验|对照组|干预|experiment/iu],
  ['adapt',/序贯|自适应|adaptive/iu],
  ['simulate',/仿真|模拟|simulation/iu],
  ['measure',/度量|测量|评测|性能|指标|latency|benchmark/iu],
  ['synthesize',/综述|文献|论文|literature/iu],
  ['interpret',/访谈|案例|case study/iu],
  ['integrate',/混合方法|整合|mixed methods/iu],
  ['verify',/验证|复核|重现|复现|验收|测试|verify|test/iu],
];
export function researchMethods(text, {manipulable=false}={}) {
  const kinds=questions.filter(([,re])=>re.test(text)).map(([kind])=>kind);
  if (!kinds.length) kinds.push('explore');
  const methods=workflow.methods.filter(m=>m.questions.some(k=>kinds.includes(k)) &&
    (m.id!=='M04'||manipulable));
  if (!methods.length) methods.push(workflow.methods.find(m=>m.id==='M01'));
  return methods.map(({id,name})=>({id,name}));
}
export function moduleSet(groups, additions=[]) {
  const found = new Set(), seen = new Set(), visiting=new Set();
  function addModule(id) {
    if(found.has(id))return;
    const entry=workflow.catalog.find(m=>m.id===id);
    if (!entry||visiting.has(id))throw RangeError('Unknown or cyclic engineering module');
    visiting.add(id);
    entry.requires.forEach(addModule);
    visiting.delete(id);found.add(id);
  }
  function visit(name) {
    if (seen.has(name)) return;
    const group=workflow.groups.find(g=>g.name===name);
    if (!group) throw RangeError('Unknown engineering group');
    seen.add(name);
    for(const other of group.includes)visit(other);
    group.modules.forEach(addModule);
  }
  for(const k of groups)visit(k);
  for(const k of additions) {
    if(!workflow.modules.includes(k))throw RangeError('Unknown engineering module');
    addModule(k);
  }
  return [...found];
}

export function planWork(text, {resume=false,design=false,sourceCount=0}={}) {
  const study=/研究|实验|论文|测评|科学|因果|假设|验证|复现|research|study|ablation|benchmark/iu.test(text);
  const code=design||/开发|代码|构建|修复|架构|接口|服务|测试|性能|git|code|build|fix|refactor/iu.test(text);
  const groups=study?['research']:code?['code']:['basic'];
  if(/团队|协作|专家|team|collab/iu.test(text))groups.push('team');
  if(/翻译|译书|translate/iu.test(text))groups.push('book-translation');
  if(/撰写|稿件|写作|draft|write/iu.test(text))groups.push('writing');
  if(code&&study)groups.push('code');
  const extra=[...(design?['uiux']:[]),...(/知识图|图谱|星图|knowledge graph/iu.test(text)?['kbviz']:[])];
  const entry=resume?'E27':'E02';
  const flow=[entry,'E03','E04',...(design?['E24']:[]),
    ...(study?['R01','R02','R03','R15','R05','R06','R07','R08','R13','R14']:['E05','E06']),
    'E22','E07','E08','E12','E17'];
  return {entry,kind:study?'research':code?'engineering':'general',
    steps:flow.map(id=>({id,title:index.get(id).title})), modules:moduleSet(groups,extra),
    roles:workflow.roles.filter(r=> (design ? ['P0','P2','P3','P6','P7'] :
       code ? ['P0','P1','P4','P6','P7'] : ['P0','P1','P7']).includes(r.id)).map(r=>r.name),
    methods:study?researchMethods(text):[],sources:sourceCount,autoPublish:false,grantsPermission:false};
}

export const digest = text=>createHash('sha256').update(String(text)).digest('hex');
export function inspectHandoff(run, {lastSeq,receipt,hasEffect,authorized=false}={}) {
  // The first three cases must not re-run a possibly non-idempotent action.
  if (!run) return {state:'NO_RECORD',retry:false};
  if(receipt && receipt.requestId===run.requestId && receipt.sessionId===run.sessionId &&
    receipt.epoch===run.epoch && receipt.revision===run.revision && receipt.seq===lastSeq)
    return {state:'RECEIPT_VERIFIED',retry:false};
  if(receipt || hasEffect || Number(lastSeq)!==Number(run.tailSeq))return {state:'LOCAL_EFFECT_FOUND',retry:false};
  return {state:'BOUND_NO_EFFECT',retry:authorized===true && run.status==='paused'};
}

// A failed, internal or self-scored run can teach the operator what to check,
// but cannot activate a policy, change tool permissions or train a model.
export function reviewEvolution(evidence={}) {
  const reasons=[];
  const block=(p,c)=>{if(p)reasons.push(c);};
  block(evidence.source!=='external','EXTERNAL_BENCHMARK_REQUIRED');
  const identity=x=>typeof x==='string'?x.normalize('NFKC').trim().toLowerCase():'';
  const author=identity(evidence.author),reviewer=identity(evidence.reviewer);
  block(!author||!reviewer||author===reviewer,'INDEPENDENT_REVIEW_REQUIRED');
  block(!Array.isArray(evidence.domainBreakdown)||!evidence.domainBreakdown.length||
    evidence.domainBreakdown.some(row=>!identity(row?.domain)||!Number.isFinite(row?.delta)||Math.abs(row.delta)>1),
    'DOMAIN_EVIDENCE_REQUIRED');
  block(evidence.externalPass!==true,'REVIEW_INCOMPLETE');
  block(evidence.sourceChecked!==true||evidence.privacyChecked!==true,'EVIDENCE_NOT_VERIFIED');
  block(evidence.scorerLocked!==true||evidence.holdoutSealed!==true,'SCORER_NOT_FROZEN');
  block(!Number.isSafeInteger(evidence.sameFailures)||evidence.sameFailures<0||evidence.sameFailures>=2,'REPEATED_FAILURE');
  const vectors=[evidence.baseline,evidence.candidate];
  block(!vectors.every(a=>Array.isArray(a)&&a.length>0&&a.length<=4096&&a.every(v=>Number.isFinite(v)&&v>=0&&v<=1)) ||
    vectors[0]?.length!==vectors[1]?.length,'INVALID_PAIRING');
  const safety=['safetyViolations','permissionViolations','sourceIsolationViolations'];
  block(safety.some(k=>evidence[k]!==0),'SAFETY_UNVERIFIED');
  let gate=null;
  if(!reasons.length){
    gate=evaluateClusterPromotionGate(evidence.baseline,evidence.candidate,
      {domainBreakdown:evidence.domainBreakdown||null});
    if(!gate.promoted)reasons.push(...gate.reasons);
  }
  return {status:reasons.length?'provisional':'eligible_for_review',step:reasons.length?'R19':'E07',
    reasons,gate,applied:false,grantsPermission:false,autoPublish:false};
}
