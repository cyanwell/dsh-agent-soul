// AgentSoul ECHO 4.3.3. A vector neighbour is a proposal, not a fact.
// No corpus names, benchmark labels or user-specific constants participate.
import { boundClockRoles, clockEventRoles, extractInformationUnits, scoreQueryCoverage } from './echo-information-inheritance.mjs';

export const ECHO_ROUTES = Object.freeze(['hybrid', 'lexical', 'proposal', 'adaptive']);

export function evidenceRoute(opts = {}) {
  if (opts.enableVector === false) return 'lexical';
  if (opts.disableDirectedInheritance === true || opts.enableDirectedInheritance === false) return 'hybrid';
  const explicit = String(opts.evidenceRoute ?? process.env.AGENT_SOUL_ECHO_ROUTE ?? '').trim().toLowerCase();
  if (ECHO_ROUTES.includes(explicit)) return explicit;
  return 'adaptive';
}

const TYPED_UNITS = new Set(['file_path','identifier','port_binding','clock_binding','preference','permission','version','metric','identity_name','negation_rule','boolean_state','date']);
const HISTORICAL = /(?:原来|以前|旧版|当年|更正前|之前的|旧设置|originally|formerly|previous(?:ly)?|before the change)/iu;
const exactClock = /(?:[01]?\d|2[0-3])[:：][0-5]\d/u;
const syntax = /(?:[a-z][a-z0-9_.-]*\.(?:ts|rs|mjs|js|py|go|json|md)\b|\b[A-Z]+_[A-Z_]+\b|\bv\d+\.\d+|#seq=\d|端口|禁止|不许|不得|允许|不再|不喜欢|喜欢|取消|严禁|\b(?:never|not|forbid|port|disabled|enabled|must)\b)/iu;

export function compileEvidenceQuery(query, intent = {}, opts = {}) {
  const text = String(query ?? '').trim().slice(0, 4000);
  // A-not-A questions ask about a possibility. The negative character in
  // 能不能 or 是否 does not assert that an identifier has negative polarity.
  const proposition = text.replace(/能不能|会不会|要不要|有没有|可不可以|是不是|行不行|对不对|可否|是否/gu, ' ');
  const units = extractInformationUnits(proposition, {maxTextChars:4000});
  const historical = intent.temporalBias === 'past' || HISTORICAL.test(text);
  const constrained = units.units.some(x=>TYPED_UNITS.has(x.type)) || exactClock.test(text)
    || Boolean(intent.hasExactSymbols || intent.hasNegation || intent.hasTemporal) || syntax.test(text);
  const methodQualifier = Array.isArray(intent.negationTerms) && intent.negationTerms.length > 0
    && intent.negationTerms.every(term => String(term).trim().toLowerCase() === 'without')
    && /\bhow\b/iu.test(text) && !syntax.test(text)
    && !/\b(?:permission|approval|consent|confirmation|authori[sz]ation|asking|allowed|forbidden)\b/iu.test(text);
  return {text, proposition, units, constrained, historical, methodQualifier, route:evidenceRoute(opts)};
}


// Literal selectors are different from a user's tentative belief. A question
// about a named revision should not be answered with a different revision.
const SELECTOR = /(?:^|(?=#seq=)|[^a-z0-9_.])(?:(v\d+\.\d+(?:\.\d+){0,2}(?:-[a-z0-9]+)?)|#seq=(\d{1,15})(?!\d)|(\d{1,9}(?:\.\d+)?)\s*[-‐‑]?\s*(gallons?|liters?|litres?|gib|mib|tib|gb|mb|tb|mhz|ghz|kg|公斤|毫升|升|加仑))(?![a-z0-9_]|\.\d)/giu;
function literalSelectors(raw) {
  const found=[];
  for (const m of String(raw??'').matchAll(SELECTOR)) {
    const kind=m[1]?'version':m[2]?'seq':m[4].toLowerCase().replace(/s$/,'').replace('litre','liter');
    const value=m[1]?.toLowerCase() ?? m[2] ?? Number(m[3]);
    found.push({kind,value});
    if (found.length===12) break;
  }
  return found;
}

export function compileSelectors(query) {
  const text=String(query||'').slice(0,4000);
  if (!/\d/.test(text) || HISTORICAL.test(text)
      || /(?:对比|变化|迁移|演进|更新|改为|更正|纠正|替换|有没|是否|是不是|还是|大于|小于|超过|少于|至少|不超过|[<>≤≥]|(?:\b(?:versus|vs|compare|difference|instead|between|changed (?:from|to)|over|under|before|after|less|more)\b))/iu.test(text)) return [];
  const values=literalSelectors(text);
  return values.filter(k=>!values.some(v=>v.kind===k.kind && v.value!==k.value));
}

export function checkSelectors(selectors, doc) {
  if (!selectors?.length) return null;
  const raw=typeof doc==='string'?doc:String(doc?.text||doc?.hitWindowText||doc?.snippet||'');
  const refs=literalSelectors(raw.slice(0,12000)+' '+(doc?.ptr||''));
  let missing=0, conflict=0;
  for(const x of selectors){
    const same=refs.filter(r=>r.kind===x.kind);
    if(!same.length) missing++;
    else if(!same.some(r=>r.value===x.value)) conflict++;
  }
  return {conflict,missing,matched:selectors.length-missing-conflict};
}

const unit = n=>Math.min(1, Math.max(0, Number(n)||0));
export function assessEvidence(compiled, doc, known = null) {
  const value = typeof doc === 'string' ? doc : String(doc?.text || doc?.snippet || doc?.hitWindowText || '');
  const result = known || scoreQueryCoverage(compiled.units,value.slice(0,4096),{
    skipReverse:true, neutralQueryPropositions: !/(?:不|禁|未|无|never|not|mustn't|forbid)/i.test(compiled.proposition ?? compiled.text),
  });
  const details = result.unitBreakdown || [];
  const hard = details.filter(u=>TYPED_UNITS.has(u.type));
  const mass = hard.reduce((n,u)=>n+u.weight,0);
  const exact = mass ? hard.reduce((n,u)=>n+(u.support===1?u.weight:0),0)/mass : null;
  const conflict = unit(result.C?.contradicted);
  const correction = unit(result.C?.corrected)+unit(result.C?.superseded);
  const contradiction = hard.some(u=>u.status==='contradicted' && u.support===0);
  const positive = unit(result.coverage);
  // Strong assertions need typed support. A correction does not license the
  // deprecated value. Retain old terms for explicit history queries.
  const support = unit((exact==null ? positive : (positive+exact)/2)*(1-conflict));
  return {support,exact,conflict,correction,contradiction,typed:hard.length};
}

// Optional cost policy. It is deliberately independent of the evidence
// score. Spelling out a route, requesting deep search, or lacking a lexical
// anchor still takes precedence over this budget.
export function focusedVectorBudget(opts = {}) {
  return String(opts.vectorBudget ?? process.env.AGENT_SOUL_ECHO_VECTOR_BUDGET ?? '')
    .trim().toLowerCase() === 'focused';
}

const EVOLUTION_CAUSAL_RE = /(?:变更|演变|演进|历次|历程|起因|缘由|改名|更名|原名|改回|回退|撤销|废止|退役|并存|(?<!端口|地址|合并|文件|依赖|锁|键|命名|符号)冲突|先后|\b(?:evolution|timeline|renamed|revoked|superseded|history of|how did .+ change)\b)/iu;

export function planVectorUse(compiled, fts = [], ledger = [], opts = {}) {
  const route=compiled.route;
  const result=(role,reason)=>({route,role,reason,constrained:compiled.constrained,historical:compiled.historical});
  if (route==='lexical') return result('off','explicit-no-vector');
  if (route==='hybrid') return result('hybrid','compatibility');
  if (route==='proposal') return result('proposal','candidate-only');
  if (compiled.historical || EVOLUTION_CAUSAL_RE.test(compiled.text || '') || opts.forceDeep || opts.enableHopfield || opts.enableResidualSecondHop || opts.enableRelational || opts.queryVector || opts.relationalMode === 'on' || opts.relationalMode === 'shadow' || opts.preserveSemanticSearch) {
    return result('hybrid','historical-or-explicit-deep');
  }
  const head = [...ledger.slice(0,4),...fts.slice(0,6)].filter(c=>!c.superseded && !c.temporalSuperseded && !c.isStale);
  // Repeated topics inside several long passages are poor locators. Retain
  // semantic tie-breaking for that ambiguity unless a typed anchor binds.
  const passages=head.filter(c=>String(c.text||c.snippet||'').length>=LONG_EVIDENCE_CHARS);
  // Negated facts and permissions are constraints. A method qualifier
  // ("how ... without ...") alone is not a locator in several long passages.
  // The signed evidence checks still run even when semantics helps sort.
  const concreteLocator = compiled.units.units.some(u =>
    TYPED_UNITS.has(u.type) && !(u.type === 'negation_rule' && compiled.methodQualifier));
  const dispersed=passages.length>=3 && passages.length*2>=head.length
    && !concreteLocator && !compileSelectors(compiled.text).length;
  if (dispersed) return result('hybrid','long-context-ambiguity');
  // A named subject or a quoted entity is a locator. When a lexical seed
  // already carries it, semantic neighbours can supplement, not outvote, it.
  const labels = [...compiled.text.matchAll(/(?:^|\s)([A-Z][a-z]{2,})(?=\b)|[“「"]([^“”「」"]{2,48})[”」"]/gu)]
    .filter(m=>m[2] || m.index>0).map(m=>(m[2] || m[1]).toLowerCase());
  if (!compiled.constrained && labels.length && head.some(item =>
    Number(item.overlap?.weightedLexicalCoverage || 0)>=.22 &&
    labels.some(s=>String(item.text||item.snippet||'').toLowerCase().includes(s)))) {
    return focusedVectorBudget(opts)
      ? result('off','named-subject-budget')
      : result('proposal','named-subject-located');
  }
  if (compiled.constrained && head.length) {
    for(const item of head) {
      const overlap=item.overlap || {};
      const lexical=unit(overlap.weightedLexicalCoverage ?? overlap.lexicalCoverage);
      if(lexical<.15 && !item.promotedFromSupersede)continue;
      const e=assessEvidence(compiled,item);
      if(e.contradiction || e.conflict || e.correction || e.typed===0)continue;
      if(e.exact===1 && (e.support>=.80 || (lexical>=.50 && overlap.exactSymbolCoverage>=.99))) {
        return result('off','typed-evidence-complete');
      }
    }
    return result('proposal','incomplete-typed-evidence');
  }
  // Broad overlap with multiple query terms is sufficient for text-led
  // ordering. Keep semantic ranking for genuine paraphrase or sparse language.
  if (!compiled.constrained && head.some(c=>!c.overlap?.onlyGenericHits
    && Number(c.overlap?.weightedLexicalCoverage||0)>=.45)) return result('proposal','lexical-topic-located');
  return result('hybrid','fuzzy-recall');
}

// Model-agnostic anisotropy guard: when long-context ambiguity invites vectors
// to vote, check whether the returned shortlist has real geometric contrast.
// If top-1 through top-10 collapse into a narrow cone (tiny relative and
// absolute cosine drop), demote vectors to proposal-only so lexical anchors
// are not outvoted by flat cosine noise; high-contrast spaces stay hybrid.
export const LOW_CONTRAST_MIN_ITEMS = 6;
export const LOW_CONTRAST_MAX_REL_GAP = 0.09;
export const LOW_CONTRAST_MAX_ABS_GAP = 0.055;

export function guardVectorContrast(plan, vectorItems = []) {
  if (!plan || plan.route !== 'adaptive' || plan.role !== 'hybrid' || plan.reason !== 'long-context-ambiguity') {
    return plan;
  }
  if (!Array.isArray(vectorItems) || vectorItems.length < LOW_CONTRAST_MIN_ITEMS) return plan;
  const scores = [];
  for (const item of vectorItems) {
    const s = Number(item?.vectorScore ?? item?.cosine ?? item?.score);
    if (Number.isFinite(s)) scores.push(s);
  }
  if (scores.length < LOW_CONTRAST_MIN_ITEMS) return plan;
  scores.sort((a, b) => b - a);
  const top1 = scores[0];
  const ref = scores[Math.min(9, scores.length - 1)];
  const gap = top1 - ref;
  const relGap = top1 > 1e-6 ? gap / top1 : 0;
  if (relGap < LOW_CONTRAST_MAX_REL_GAP && gap < LOW_CONTRAST_MAX_ABS_GAP) {
    return { ...plan, role: 'proposal', reason: 'low-vector-contrast' };
  }
  return plan;
}


// An exact topic match alone cannot answer a request for a specific value.
// This is a one-way guard: a matching kind never makes weak evidence strong.
// Use bounded text and separate event clauses so "door opens at 9" cannot
// answer "when does registration close?" just because both concern a show.
const ASKED_VALUES = [
  ['clock', /(?:几点(?![意见建议补说看注])(?:钟)?|什么时刻|哪个时刻|(?:开始|开场|签到|出发|到达|集合|结束|截止)(?:的)?时间(?:是|为)?(?:多少|什么|几)|\b(?:at )?what time\b)/iu],
  ['year', /(?:哪一?年(?!龄)|\b(?:what|which) year\b)/iu],
  ['calendar', /(?:哪一?天|哪一?日|几月|几号(?!楼|线|房|车)|星期几|周几|什么日期|\b(?:what|which) (?:day|month|date)\b)/iu],
  ['when', /(?:什么时候|何时|\bwhen (?:did|does|do|is|are|was|were|will|can|has|have)\b)/iu],
  ['duration', /(?:多久|多长时间|(?:多少|几)(?:个)?(?:小时|分钟|天|周|个月|年|秒)|\bhow (?:long|many (?:hours?|days?|weeks?|months?|years?|minutes?|seconds?))\b)/iu],
  ['price', /(?:多少钱|(?:价格|票价|费用|预算|售价|花费)(?:为|是|有)?(?:多少|几)|\bhow much\b[^?!。]{0,100}\b(?:cost|spend|spent|pay|paid|price|worth)\b)/iu],
  ['version', /(?:(?:版本号?|版号)(?:为|是|有)?(?:多少|几|什么)|(?:哪一?个?|什么|第几)版本|\b(?:what|which) version\b)/iu],
  ['port', /(?:(?:哪个|什么|多少|几号)端口|端口号?(?:为|是|有)?(?:多少|几|什么)|\b(?:what|which) (?:tcp |udp )?port\b)/iu],
  ['count', /(?:多少(?:个|份|人|张|条|台|次|支|位|套)|几(?:个|份|张|条|台|次|支|位|套)|\bhow many\b)/iu],
];
const CLOCK_SIGNAL = /(?:(?<!\d)(?:[01]?\d|2[0-3])[:：][0-5]\d(?!\d)|(?:[零〇一二两三四五六七八九十]{1,3}|\d{1,2})点(?!钟?菜|击|赞|位)|\b(?:1[0-2]|[1-9])\s*(?:[ap]\.?m\.?|o'clock)\b|\b(?:noon|midnight)\b|正午|午夜)/iu;
const YEAR_SIGNAL = /(?:\b(?:1\d{3}|2\d{3})\b|(?:[一二][零〇一二三四五六七八九]{3}|\d{2,4})年|去年|今年|前年|明年|后年|\b(?:last|this|next) year\b)/iu;
const DAY_SIGNAL = /(?:\d{1,2}\s*[-/.月]\s*\d{1,2}\s*(?:[号日])?|(?:周|星期|礼拜)[一二三四五六日天末]|[前昨今明后]天|昨日|今日|明日|\d{1,2}[号日月]|[一二三四五六七八九十]{1,3}月|\b(?:today|tomorrow|yesterday|(?:mon|tues|wednes|thurs|fri|satur|sun)day|jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|jun(?:e)?|jul(?:y)?|aug(?:ust)?|sept?(?:ember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)\b)/iu;
const NUMERIC_SIGNAL = /(?:\d|[零〇两三四五六七八九十百千万]|[一二](?=(?:个|份|人|张|条|台|次|支|位|套))|\b(?:zero|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|thirteen|fourteen|fifteen|sixteen|seventeen|eighteen|nineteen|twenty|thirty|forty|fifty|sixty|seventy|eighty|ninety|hundred|thousand|million|dozen|couple|none)\b)/iu;
const DURATION_UNIT = /(?:小时|分钟|天|日|周|个月|年|秒|半个|整晚|整夜|\b(?:hours?|minutes?|years?|seconds?|days?|weeks?|months?|decades?|overnight)\b)/iu;
const MONEY_UNIT = /(?:[¥￥$€£]|元|块钱|美金|人民币|\b(?:usd|cny|eur|dollars?|pounds?|yuan|euros?|cents?)\b)/iu;
const VERSION_SIGNAL = /(?:\bv?\d+(?:\.\d+){1,3}\b|\bv\d+\b|(?:\bversion\b|版本号?)\s*(?:为|是|:|=)?\s*\d+)/iu;
const PORT_SIGNAL = /(?:(?:端口|监听|port|listen(?:s|ing)?|localhost|127\.0\.0\.1|https?:\/\/[a-z0-9.-]+)\s*(?:号|为|是|在|on|is|was|number|[:=]){0,3}\s*([1-9]\d{0,4})(?!\d)|^\s*([1-9]\d{1,4})\s*[.。]?$)/iu;
const QUALIFIED_UNKNOWN = /(?:待定|未知|还?不(?:知道|确定|清楚)|尚?未(?:定|确定|公布|敲定)|没(?:有)?(?:定|公布)|已取消|取消了|推迟到另行通知|\b(?:not (?:yet )?(?:set|decided|confirmed|known|scheduled)|unknown|tbd|cancelled|canceled|undecided|never happened|did not take place)\b)/iu;
const TIME_QUESTION = new Set(['clock','when','calendar','year']);

export function compileAnswerRequirement(query) {
  const question = String(query ?? '').slice(0, 1536).normalize('NFKC').trim();
  if (!question || /(?:原话|原文|当时怎么问|曾经问|问题清单|\b(?:what did .{1,32} ask|verbatim|exact wording)\b)/iu.test(question)) return null;
  const explicit = question.replace(/[「“"][^」”"\n]{1,160}[」”"]/gu, ' ');
  if (!/[?？]|什么|多少|几点|几号|几月|多久|哪|何时|周几|星期几|版本号|端口号|多长|第几|\b(?:what|when|how|which)\b/iu.test(explicit)) return null;
  for (const [kind, pattern] of ASKED_VALUES) {
    if (!pattern.test(explicit)) continue;
    if (kind==='count' && !/[?？]|多少|怎么|哪|\bhow many\b/iu.test(explicit)) continue;
    // Interval arithmetic needs its endpoints; a count over a set may need
    // one record per member. Do not require the derived answer in each row.
    if (kind === 'duration' && /(?:\b(?:between|before|after|since|until)\b|\bfrom\b.{1,110}\bto\b|相隔|间隔|相差|自从|从.{1,80}到)/iu.test(explicit)) return null;
    if (kind === 'count' && /(?:\bhow many of\b|其中有几|这几次中|分几次)/iu.test(explicit)) return null;
    const roles = TIME_QUESTION.has(kind) ? clockEventRoles(explicit) : [];
    // Mixed events and comparisons may need several records. Do not
    // assume they are a single typed-value question.
    if (roles.length > 1) return null;
    const result = {kind, role:roles[0] ?? null};
    if (kind === 'count') {
      result.unit = /(?:多少|几)([个份人张条台次支位套])/u.exec(explicit)?.[1]
        || /\bhow many (?:[a-z'-]{1,28} ){0,3}?([a-z'-]{2,32})(?=\s+(?:did|do|does|were|are|is|will|have|has|had|can|should|the|that|there)\b|[?？])/iu.exec(explicit)?.[1]?.toLowerCase();
    }
    return result;
  }
  return null;
}

function hasCount(line, unit) {
  if (!NUMERIC_SIGNAL.test(line)) return false;
  if (!unit || /^\s*(?:[0-9零一两二三四五六七八九十百千万]+|[a-z-]{1,22})[.。\s]*$/iu.test(line)) return true;
  if (unit.length === 1) {
    const matches = line.matchAll(/(?:\d{1,12}|[零一两二三四五六七八九十百千万]{1,12})\s*([个份人张条台次支位套])/gu);
    return [...matches].some(m => m[1] === unit);
  }
  const noun = unit.replace(/s$/, '');
  const words = line.toLowerCase().match(/\d+|[a-z'-]+/g) || [];
  for (let i=0; i<words.length; i++) {
    if (!(words[i].replace(/s$/,'') === noun || words[i]==='them')) continue;
    const nearby = words.slice(Math.max(0,i-3),i).join(' ');
    if (NUMERIC_SIGNAL.test(nearby)) return true;
  }
  return false;
}

function hasWitness({kind,unit}, line) {
  switch (kind) {
    case 'clock': return CLOCK_SIGNAL.test(line);
    case 'year': return YEAR_SIGNAL.test(line);
    case 'calendar': return DAY_SIGNAL.test(line);
    case 'when': return CLOCK_SIGNAL.test(line) || DAY_SIGNAL.test(line) || YEAR_SIGNAL.test(line)
      || /\b(?:last|this|next|past) (?:week|spring|summer|autumn|fall|winter|month)\b|\b(?:week|month) (?:ago|before|after)\b|[春夏秋冬]季|[上下]周/iu.test(line);
    case 'duration': return (NUMERIC_SIGNAL.test(line) || /一|二|半|\bhalf\b/iu.test(line)) && DURATION_UNIT.test(line);
    case 'price': return /免费|免票|不收费|\bfree\b/iu.test(line)
      || MONEY_UNIT.test(line) && (NUMERIC_SIGNAL.test(line) || /[一二]元/u.test(line));
    case 'count': return hasCount(line,unit);
    case 'version': return VERSION_SIGNAL.test(line);
    case 'port': {
      const m = PORT_SIGNAL.exec(line);
      return !!m && Number(m[1] || m[2]) <= 65535;
    }
    default: return true;
  }
}

export function answerRequirement(input, source) {
  const request = typeof input === 'string' ? compileAnswerRequirement(input) : input;
  if (!request) return null;
  const value = typeof source === 'string' ? source
    : source?.text || source?.hitWindowText || source?.snippet || '';
  const sample = String(value).slice(0, 4096).normalize('NFKC')
    .replace(/^(?:\s*\[(?:\d{1,4}[-/:T. \d+Z]{3,35})\]\s*){1,2}/gmu,'')
    .replace(/\b(?:v4log|log|idx):[^\s。]{1,150}#seq=\d+/giu,'');
  const rows = sample.trim().split(/[\n;。！!,，]|(?<=\?)\s*|\.(?=\s|$)/u, 128);
  const roleMentioned = request.role && clockEventRoles(sample).length > 0;
  for (const row of rows) {
    if (!row.trim() || row.trimEnd().endsWith('?')) continue;
    if (roleMentioned) {
      const roles = clockEventRoles(row);
      if (!roles.includes(request.role)) continue;
      if (roles.length > 1 && !boundClockRoles(row).includes(request.role)) continue;
    }
    if (QUALIFIED_UNKNOWN.test(row)) return {kind:request.kind, state:'qualified'};
    if (hasWitness(request,row)) return {kind:request.kind, state:'witness'};
  }
  return {kind:request.kind, state:'missing'};
}

// Retrieval ranks full documents. Automatic delivery exposes a much shorter
// excerpt. Do not infer support inside it from a score on the whole page.
// A positive witness never upgrades a retrieval verdict. This floor is a
// tolerated information loss (1/4), not a calibrated answer probability.
export const AUTO_EXCERPT_MIN_INHERITANCE = .75;
export const LONG_EVIDENCE_CHARS = 800;
export const REFLEX_EXCERPT_CHARS = 220;
export const HMM_DELTA_CHARS = 180;
export const HMM_BLOCK_CHARS = 280;

export function compileDeliveryRequirement(query) {
  const typed = compileAnswerRequirement(query);
  if (typed) return typed;
  const raw = String(query ?? '').normalize('NFKC').trim().slice(0,1536);
  if (!raw || /原文|原话|问题清单|当时怎么问|\b(?:verbatim|exact wording|what did .{1,32} ask)\b/iu.test(raw)) return null;
  const q = raw.replace(/[「“"][^」”"\n]{1,160}[」”"]/gu,' ');
  if (!/哪|什么|如何|为何|为什么|怎么|是谁|谁在|谁的|\b(?:what|whose|which|where|who|why|how)\b/iu.test(q)) return null;
  // A compound calculation can legitimately require separate endpoints.
  if (/(?:间隔|相差|相隔|自从|从.{1,80}到|\bhow (?:many|long)\b)/iu.test(q)) return null;
  const focus = /(?:哪种|哪类|何种)([\p{Script=Han}]{2,6}?)(?=在|是|的|被|用于|适合|参加|[?，。,\s]|$)/u.exec(q)?.[1];
  // Lazy and confined to this query. Short non-dispersed excerpts need
  // neither extraction nor an additional score.
  let compiled;
  return {kind:'open',focus,get evidence(){ return compiled ??= compileEvidenceQuery(raw); }};
}

export function missingDeliveryEvidence(request, visible, {sourceLength=0,dispersed=false} = {}) {
  if (!request) return false;
  if (request.kind !== 'open') return answerRequirement(request,visible)?.state === 'missing';
  if (!dispersed && sourceLength < LONG_EVIDENCE_CHARS && !request.focus) return false;
  // Repeated questions are not affirmative evidence. Keep only visible,
  // declarative clauses. If the answer might be further down, return a pointer.
  const assertion = String(visible ?? '').slice(0,1200).normalize('NFKC')
    .split(/(?<=[?!。！])|\n|(?<=\.)\s+/u)
    .filter(s=>!s.trimEnd().endsWith('?')).join(' ').trim();
  if (!assertion || (request.focus && !assertion.includes(request.focus))) return true;
  if (!dispersed && sourceLength < LONG_EVIDENCE_CHARS) return false;
  const signal = assessEvidence(request.evidence,assertion);
  return signal.contradiction || signal.conflict > 0 || signal.support < AUTO_EXCERPT_MIN_INHERITANCE;
}

// A normalized support ratio, not a probability. Use for comparison only
// within the same shortlist. Never overwrite historical evidence with a prior.
export function directionalAdjustment(signal) {
  if (signal.typed===0) return 1;
  // Missing information and contradictory information have different costs.
  if (signal.exact===0 && !signal.contradiction) return 1;
  if (signal.contradiction && !signal.correction) return Math.max(.35, 1 - signal.conflict);
  return Math.max(.5, Math.min(1.65,1 + .65 * (2*signal.support-1)));
}
