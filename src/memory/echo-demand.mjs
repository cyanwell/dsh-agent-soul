// Directional obligation checks for *automatic delivery*. No scores or
// corpus statistics enter this module. Unknown language, paraphrase and
// optional modifiers leave existing retrieval policy in charge.
const compact = x => String(x??'').slice(0,16384).normalize('NFKC')
  .replace(/[‘’]/gu,"'").replace(/[‐‑–—]/gu,'-').replace(/⁄/gu,'/').replace(/\s+/gu,' ').trim();
const fold = s => compact(s).normalize('NFKD').replace(/\p{M}/gu,'').toLowerCase();
const plain = s => fold(s).replace(/[^\p{L}\p{N}]+/gu,' ').trim();
const unique = xs => [...new Set(xs)];
const wh = /\b(?:who|what|which|whose|where|when|whom|why|how)\b|哪|何时|多少|谁|什么|几点|几月|为何|多久|如何/iu;
const inspectOnly = /(?:原文|原话|说过什么|提过什么|有没有|是否|是不是|对不对|证伪|求证|核实|反例|比较|对照|两者|分别|差多少|相隔|相差|演变|历次|不同版本|原先|曾经|\b(?:verbatim|quote the|compare|contrast|differences? between|verify|counterexamples?|before and after|earlier versions?|originally|how long between|how many (?:days|years|months|weeks) (?:apart|between))\b)/iu;
const qualifies = /(?:未确定|尚未定|没有记录|还没有|已撤回|另行通知|已取消|不清楚|未公布|\b(?:unknown|undecided|unconfirmed|not (?:yet )?(?:recorded|decided|set|known)|tbd|cancelled|canceled)\b)/iu;
const wantsTime = /^(?:(?:in|on|at|during|by)\s+)?(?:when|(?:what|which) (?:year|date|day|time|month|decade))\b|哪年|何时|什么时候|几月|几点|哪一?天|哪一?年|几号/iu;
const dateLike = /(?:\b\d{3,4}(?:s|s')?\b|(?:[01]?\d|2[0-3])[:：][0-5]\d|\b(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may(?=\s+(?:\d{1,4}\b|of\s+\d))|june?|july?|aug(?:ust)?|sep(?:tember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)\b|\d+[年月日号点]|上周|上月|去年|今天|明天)/iu;

// Each entry is a family of linguistic variants of an event, not a list of
// entities. Dates are properties of events, never free-floating answers.
const events = [
  ['creation', /\b(?:establish\w*|found(?:s|ed|ing|ation)|creat\w+|incept\w*|form(?:ed|ation|ing)|set (?:it )?up|start\w*|beg[ai]n\w*|incorporat\w*|open(?:ed|ing|s)?|buil[td]\w*|construct\w*|launch\w*|inaugurat\w*|origina\w*|institut(?:e|ed|ing)|introduc\w+)\b|成立|创立|建立|创建|始建|组建|创办|开业|设立|开通|\b(?:kick(?:ed)? off|dates? back to|goes? back to|trace\w+ .{0,18} roots to|came into being|first appeared|was born)\b/iu],
  ['publication', /\b(?:publish\w*|iss(?:ue|ued|uing|uance)|releas\w*|announc\w*|launch\w*|writ(?:e|ten|ing|es)|wrote|print\w*|draft\w*|author(?:ed|ing)|compos\w+|sign(?:ed|ing)|adopt\w*|produc\w*|complet\w*)\b|发表|出版|印刷|起草|撰写|写成|签署|发布|公示|上线|推出|问世/iu],
  ['agreement', /\b(?:approv\w*|authori[sz]\w*|ratif\w*|pass(?:ed|age|ing)|accept\w*|adopt\w*|enact\w*|permi(?:t|ssion)\w*|consent\w*|agre\w*|endorse\w*|voted? (?:for|to))\b|批准|同意|许可|授权|通过|签订|确认|表决/iu],
  ['termination', /\b(?:clos(?:e|ed|ure|ing)|cancel\w*|revok\w*|withdraw\w*|withdrew|expir\w*|terminat\w*|ceas\w*|shut\s*down|dissol\w*|destroy\w*|end(?:ed|ing)?|abolish\w*)\b|撤销|撤回|取消|关闭|终止|到期|停用|停止|结束|截止|下架/iu],
  ['birth', /\b(?:born|birth|gave birth|birthplace|birthday)\b|出生|诞生/iu],
  ['death', /\b(?:di(?:e|ed|es|ying)|death|deceased|died|killed|murder\w*|perish\w*|assassinat\w*|execut\w+|passed away|lost (?:his|her|their) life)\b|去世|逝世|死亡|离世|遇难|身故/iu],
  ['arrival', /\b(?:arriv\w*|reach\w*|land(?:ed|ing)|return\w*|came to|enter(?:ed|ing)|got to|settle\w*)\b|到达|抵达|到站|入场|登陆/iu],
  ['departure', /\b(?:depart\w*|left|leave|leaving|sailed|set (?:out|off|sail)|moved? (?:away|out))\b|离开|出发|启程|迁出|出港/iu],
  ['office', /\b(?:elect\w*|appoint\w*|inaugurat\w*|accession|crown\w*|succeed\w*|ascend\w*|became|assum\w*|took office|throne|presidency)\b|上任|当选|就任|接任|登基|即位|继位|任命/iu],
  ['acquisition', /\b(?:acquir\w*|bought|buy|purchas\w*|obtain\w*|receiv\w*|took over|secured|took possession|sold|sale)\b|收购|购买|买入|购入|取得|卖出/iu],
];
const eventKeys = s => events.filter(([,re])=>re.test(s)).map(([id])=>id);
const nounOfAction = /\b(?:approval|permission|authorization|consent|possibility|requirement|condition)\b|需要批准|如获同意|须经批准/iu;
const conditional = /\b(?:would|could|should|requires?|required|unless|plans? to|intends? to|if|subject to|either)\b|计划|拟于|如果|需要|须经|假如|预计|有望|打算/iu;
const plannedEvent=/\b(?:scheduled to|planned (?:for|to)|set to|intended to|expected to|due to (?:open|close)|would (?:have )?(?:be|open|close)|was to be|proposed (?:for|to))\b|预计|计划于|定于|拟于|有望|打算/iu;
const actualAgreement = /\b(?:approved|voted|passed|ratified|accepted|agreed|authorized|granted|adopted|enacted|endorsed)\b|已经?(?:批准|同意|通过)|正式(?:授权|通过|批准)/iu;
const clauses = s => s.split(/(?<=[!?;。！？])\s*|(?<!\b[A-Z])\.\s+(?=[^\d])/u,256).filter(Boolean);
const denied = /\b(?:not|no|never|neither|nor|nothing|cannot|nobody|none|without|unable|impossible|refus\w*|reject\w*|prevent\w*|avoid\w*|lack\w*|exclud\w*|fail\w*|unlike|except|prohibit\w*|forbid\w*|banned|deny|denied)\b|n't\b|不再|不曾|不可以|从不|没有|禁止|并非|未能|未曾|不得|不能|无法|不可|不允许|拒绝|不必|无需/iu;
const whNegative = /\b(?:never|not(?! (?:only|just|merely))|cannot|neither|no longer)\b|n't\b|没有|不再|不曾|从不|不(?=允许|接受|支持|同意|采用|提供|适用|开放|公布|批准|采纳|喜欢)|禁止|未能|未曾|不得|不能|无法|不可|不允许/iu;
const possibleNegative = /\b(?:not|never|cannot|no|none|without|unless|nobody|failed|refus\w*|denied|non-\w+|un(?:able|likely|available|known|usual|changed|clear|affected|successful|altered|finished|paid|wanted|related|resolved|used|released|published|acceptable)|impossible|avoid\w*|except|lacking|other than|rather than|instead of|against)\b|n't\b|不|没|未|拒绝|无|否认|缺少|禁止|反对/iu;
const universal = /\b(?:all|every|always|each|never|entire|everyone|everybody|universally)\b|所有|每一|每个|全部|总是|一律|从不|全体/iu;
const restricted = /\b(?:some|several|many|one of|mostly|typically|often|sometimes|usually|particularly|certain|part of|a few|occasionally|at least one|increasing numbers?)\b|之一|部分|某些|少数|有些|通常|往往/iu;
const universalCounter = /\b(?:all|every|each|universal(?:ly)?|entire|everyone|always|without exception|as a whole)\b|所有|每一|每个|全部|一律|全体/iu;
const pairs = [
 [/\b(?:inside|within|interior|internal|internally)\b|内部|境内|之内/iu, /\b(?:outside|exterior|external|externally|beyond)\b|外部|境外|之外/iu],
 [/\b(?:north|northern|northward)\b|北侧|北面|北部|北方|北坡/iu, /\b(?:south|southern|southward)\b|南侧|南面|南部|南方|南坡/iu],
 [/\b(?:east|eastern|eastward)\b|东侧|东面|东部|东方|东坡/iu, /\b(?:west|western|westward)\b|西侧|西面|西部|西方|西坡/iu],
 [/\b(?:ancient|antique|ancestral|prehistoric|ancestor|ancestors)\b|古代|古时|远古|祖先/iu, /\b(?:modern|contemporary|present-day|current-day)\b|现代|当代|现今/iu],
 [/\b(?:more|greater|higher|larger|increas\w*|ris(?:e|en|ing)|rose|above|longer|faster)\b|增多|增加|提高|上升|更高|多于|更大/iu, /\b(?:less|fewer|lower|smaller|shorter|slower|decreas\w*|declin\w*|below|reduc\w*|fallen|fell)\b|更少|少于|更小|更低|下降|减少|降低/iu],
 [/\b(?:open|opened|opening|began|beginning|start(?:ed|ing)?)\b|启用|开启|开放|开场|开幕/iu, /\b(?:closed|closure|ended|ending|shut down|end of)\b|关闭|闭幕|结束/iu],
 [/\b(?:accept\w*|agreed|approv\w*|granted|welcom\w*|adopt\w*|supported|supporting|endors\w*|took up|taken up|allow\w*|permitted)\b|采纳|支持|接受|批准|允许/iu, /\b(?:reject(?:ed)?|rejects|rejecting|rejection|refus\w*|denied|declin\w*|prohibit\w*|forbid\w*|opposed?|opposing|banned|disallow\w*)\b|驳回|拒绝|反对|否决|禁止/iu],
];
const distinctSide=(p,s)=>p[0].test(s)===p[1].test(s)?0:p[0].test(s)?1:-1;
const comparison = /\b(?:more|less|fewer|greater|higher|lower|larger|smaller|shorter|longer|faster|slower)\b|更高|更低|更多|更少|大于|小于/iu;
const notAnAssertion = /(?:是否|有无|可否|能否|对吗|正确吗|哪(?:一)?[个项]说法|true or false|whether|which .* (?:false|incorrect)|is it true)/iu;
const uniqueRank=/\bthe\s+(?:\w+\s+)?(\w+est|most\s+\w+)\b/iu;

const thousands = /\b(hundreds|thousands|millions|billions|trillions) of\b/iu;
const normNumbers = s=>fold(s).replace(/(\d),(?=\d{3}(?!\d))/g,'$1').replace(/(\d),(?=\d{3}(?!\d))/g,'$1');
const ordinal = ['first','second','third','fourth','fifth','sixth','seventh','eighth','ninth','tenth',
 'eleventh','twelfth','thirteenth','fourteenth','fifteenth','sixteenth','seventeenth','eighteenth','nineteenth','twentieth','twenty-first'];
const centuries = s => {
  const a=[];
  for(const m of s.matchAll(/(?:\b(\d{1,2})(?:st|nd|rd|th)\s+century\b|第?(\d{1,2})世纪|\b([a-z]+(?:-[a-z]+)?) century\b)/giu)){
    const n=Number(m[1]||m[2])||ordinal.indexOf(m[3]?.toLowerCase())+1;
    if(n)a.push(n);
  }
  return a;
};
const spelled = new Map('zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty'.split(' ').map((name,i)=>[name,i]));
// Exact rational units. Only compare quantities which share a dimension.
// Ranges, approximations and an unknown unit are not evidence of mismatch.
const measuredUnits=[
  ['time',86400,'days?|天'], ['time',3600,'hours?|hrs?|h|小时|钟头'],
  ['time',60,'minutes?|mins?|分钟'], ['time',1,'seconds?|secs?|秒钟|秒'],
  ['length',1000000,'kilomet(?:er|re)s?|km|公里|千米'],
  ['length',10,'centimet(?:er|re)s?|cm|厘米'], ['length',1,'millimet(?:er|re)s?|mm|毫米'],
  ['length',1000,'met(?:er|re)s?|米'],
  ['mass',1000000,'kilograms?|kg|公斤|千克'], ['mass',1,'milligrams?|mg|毫克'],
  ['mass',1000,'grams?|g|克'],
  ['volume',1000,'lit(?:er|re)s?|升'], ['volume',1,'millilit(?:er|re)s?|ml|毫升'],
];
const unitMatchers=measuredUnits.map(([dimension,mult,pattern])=>[dimension,BigInt(mult),new RegExp('^(?:'+pattern+')$','u')]);
const measuredNumber=new RegExp('(?<![a-z0-9./])([0-9]{1,16}(?:[./][0-9]{1,16})?|a|an|'+[...spelled.keys()].join('|')+')\\s*[- ]?\\s*('+measuredUnits.map(x=>x[2]).join('|')+')(?![a-z])','gu');
const fuzzyNumber=/(?:\b(?:between|at least|at most|roughly|nearly|almost|approximately|about|around|under|over|less than|more than|fewer than|up to|within|or more|or less)\b|[~≈<>≤≥]|约|大概|左右|将近|至少|最多|至多|不到|超过|不满|多于|少于|以内|\d\s*(?:to\b|[-~至到])\s*\d)/iu;
function rational(number,unit=1n) {
  if(!/^\d{1,16}(?:[./]\d{1,16})?$/u.test(number))return null;
  const [whole,rest='']=number.split('.');
  const [num,den='1']=(whole+rest).split('/');
  if(!BigInt(den))return null;
  return [BigInt(num)*unit,BigInt(den)*10n**BigInt(rest.length)];
}
const equalValue=(a,b)=>a&&b&&a[0]*b[1]===b[0]*a[1];
function measured(s) {
  const text=normNumbers(s),out=[];
  let prev;
  for(const m of text.matchAll(measuredNumber)){
    const [kind,unit]=unitMatchers.find(([,,pattern])=>pattern.test(m[2]));
    const number=String(spelled.get(m[1])??(/^(?:a|an)$/u.test(m[1])?1:m[1]));
    const value=rational(number,unit);
    if(!value)continue;
    const item={kind,value,number,unit,end:m.index+m[0].length};
    // Compound, descending units belong together only with no clause break.
    if(prev?.kind===kind && prev.unit>unit && /^\s*(?:and|又|零)?\s*$/u.test(text.slice(prev.end,m.index))){
      const [a,b]=prev.value,[c,d]=value;
      item.value=[a*d+b*c,b*d];
      out.pop();
    }
    out.push(item);
    prev=item;
  }
  return out;
}
const normalizedQuantities=s=>{
  const values=[];
  for(const m of normNumbers(s).matchAll(/(?<![\da-z_])(\d+(?:\.\d+)?(?:\/\d+)?)(?:st|nd|rd|th)?(?![\da-z_])/gu))values.push(m[1]);
  for(const token of fold(s).split(/[^\p{L}]+/u))if(spelled.has(token))values.push(String(spelled.get(token)));
  return new Set(values);
};
const acronym = s => s.replace(/(?:\b[A-Z]\.){2,}/g,s=>s.replace(/\./g,'')).match(/\b[A-Z][A-Z0-9]{1,11}\b/g)??[];
const spans = s=>Array.from(s.matchAll(/(?:[“"]([^”"]{2,140})[”"]|《([^》]{2,140})》)/gu),m=>plain(m[1]??m[2]));
const negativeAdjective=s=>s.match(/\bnon[- ]([a-z]{2,})(?:[- ]([a-z]{2,}))?/iu)?.[1]?.toLowerCase();

// The finite relation alphabet is shared by search and active retrieval.
// Non-answer requests (verification, quoting, aggregate calculation) may
// require contrary evidence. Do not use this extraction gate for those.
export function compileDemand(question) {
  const raw=compact(question).slice(0,1536);
  if(!raw || !wh.test(raw) || inspectOnly.test(raw) || notAnAssertion.test(raw))return null;
  const chinese=/\p{Script=Han}/u.test(raw);
  if(!chinese && !/^(?:(?:in|at|for|to|by|under|during|on|of|from|after|before|over|through|with)\s+)?(?:what|which|how|who|whose|whom|where|when|why)\b/i.test(raw) &&
    !raw.endsWith('?'))return null;
  const q=fold(raw);
  if(/^(?:do|does|did|is|are|was|were|should|can|could|has|have|had)\b/iu.test(q))return null;
  const quoted=spans(raw), names=namesIn(raw);
  const literalName=raw.match(/(?:\b([\p{Lu}][\p{L}'-]+)['’]s\s+(?:given|first|middle|family|last|sur) ?name\b|([\p{Lu}][\p{L}'-]+)的(?:姓氏|名字|全名))/u);
  const neg=whNegative.test(q);
  const universalDemand=universal.test(q)&&!/\b(?:list|name all|what are all|which of|all of the following)\b/iu.test(q);
  const date=wantsTime.test(q);
  const timeEvents=date?eventKeys(q):[];
  const opposition=pairs.map(pair=>distinctSide(pair,q));
  const exact=!fuzzyNumber.test(q)&&!/(?:\b(?:at least|between|before|after|within|more than|less than|earlier than|later than|versus|compared|during the last|from \d+ to)\b|至少|以内|超过|多于|少于|之前|之后|早于|晚于|对比|相差)/iu.test(q);
  const units=exact?measured(q):[];
  const nums=exact&&/[0-9]/u.test(q)?[...normalizedQuantities(q)].filter(x=>new RegExp('(?:^|[^a-z0-9])'+x.replace(/\./g,'\\.')+'(?![a-z0-9]|世纪)').test(normNumbers(q))):[];
  const ordinalYears=centuries(q);
  const ids=unique(acronym(raw).filter(key=>!/^(?:I|A|AN|IT|OR|IF|AND|AM|PM|BC|AD|CE|BCE)$/u.test(key)));
  const latest=uniqueRank.exec(q)?.[1];
  const negativePrefix=negativeAdjective(q), scale=thousands.exec(q)?.[1];
  const negativeAction=/(?:\b(?:fail(?:ed|s)?|failure|refus(?:e|ed)|reject(?:ed)?)\b|未能|未成功|失败|拒绝)/iu.test(q);
  const earlier=/\bbefore\b|之前|以前/iu.test(q);
  const edges=orderEdges(q), patient=passiveSubject(q);
  if(!(neg||names.length||units.length||edges.length||patient||universalDemand||quoted.length||ids.length||literalName||timeEvents.length||nums.length||ordinalYears.length||
    opposition.some(Boolean)||negativePrefix||scale||latest||negativeAction||earlier))return null;
  return {chinese,q,quoted,names,ids,neg,signVerb:neg?signScope(q):null,opposition,units,nums,ordinalYears,timeEvents,universalDemand,earlier,latest,edges,patient,
    negativeAction,negativePrefix,scale,person:literalName?.[1]??literalName?.[2]};
}

// A multi-token proper name is one node. Different names containing the
// head and modifier separately are not simultaneous witnesses of that node.
function namesIn(text) {
  const names=[];
  const words=/\b\p{Lu}[\p{L}\d'-]*(?:\s+\p{Lu}[\p{L}\d'-]*)+/gu;
  for(const m of text.matchAll(words)){
    const parts=meaningful(m[0]);
    if(parts.length>1)names.push(parts);
  }
  return names;
}
function crossedName(names,raw) {
  if(!names.length)return false;
  const other=namesIn(raw);
  if(other.length<2)return false;
  const full=plain(raw);
  return names.some(parts=>{
    const left=parts[0],right=parts.at(-1);
    if(left===right||full.includes(parts.join(' '))||acronym(raw).includes(initials(parts.join(' '))))return false;
    if(other.some(p=>p.includes(left)&&p.includes(right)))return false;
    return other.some(p=>p[0]===left)&&other.some(p=>p.at(-1)===right);
  });
}
function signScope(q) {
  const verb=q.match(/\b(?:not|never|cannot|n't)\s+(?:(?:have|has|had|be|been|get|getting|usually|typically|always|ever|yet|actually)\s+)*([a-z]+)\b/iu)?.[1]
    ??q.match(/(?:未能|未曾|不能|不再|从不)([\p{Script=Han}]{2})/u)?.[1];
  return verb && !stops.has(verb) ? verb : null;
}
const stemAction=w=>w.replace(/(?:ies|ied)$/u,'y').replace(/(?:ing|ed|es|s)$/u,'').replace(/e$/u,'');
function signMissing(d,s) {
  // Opposite lexical items can themselves express a negation. A negative
  // modifier on some other explicit predicate is not a witness.
  if(d.neg && !/禁止|不得|不允许/u.test(d.q) &&
    pairs.some((pair,i)=>d.opposition[i]&&pair[d.opposition[i]>0?1:0].test(s)))return false;
  if(d.neg&&!possibleNegative.test(s)&&!denied.test(s))return true;
  if(d.negativeAction&&!denied.test(s)&&!possibleNegative.test(s))return true;
  if(!d.neg||!d.signVerb)return false;
  const parts=clauses(s);
  if(parts.length<2)return false;
  const here=parts.filter(c=>d.chinese?c.includes(d.signVerb):meaningful(c).some(w=>stemAction(w)===stemAction(d.signVerb)));
  return here.length>0 && here.every(c=>!possibleNegative.test(c)&&!denied.test(c)) &&
    !parts.some(c=>/^\s*(?:but |except |however|it |this |they |neither |但|除|其中|相反)/iu.test(c));
}
function foreignDate(d,s) {
  if(!d.patient?.length)return false;
  const dates=clauses(s).filter(c=>dateLike.test(c));
  const mentions=c=>d.patient.some(w=>meaningful(c).includes(w));
  if(!dates.length||!clauses(s).some(c=>mentions(c)&&hasTimeSupport(c,d.timeEvents)))return false;
  // Resolve explicit competing entities only. Pronouns and standalone
  // dates may be linked by anaphora, which this checker does not infer.
  return dates.every(c=>!mentions(c)&&!/\b(?:it|its|they|their|this|that|these|those|he|his|she|her|there|then|same)\b/iu.test(c)&&
    eventKeys(c).length && (!hasTimeSupport(c,d.timeEvents)||
      /\b(?:other|separate|another|different|neighboring|neighbouring|replacement|second|new)\b/iu.test(c)));
}
function containsTitle(text,title) {
  // Article, punctuation and case are not identities.
  const removeArticle=s=>s.replace(/^(?:the|an|a) /,'');
  return removeArticle(text).includes(removeArticle(title));
}
function initials(s){
  return s.split(/[^a-z0-9]+/iu).filter(x=>x&&!/^(?:the|a|in|of|and|on|at|for|to)$/i.test(x))
    .map(x=>x[0]).join('').toUpperCase();
}
function hasNameEvidence(raw,person) {
  const tokens=raw.match(/[\p{L}'’-]+/gu)??[];
  for(const [i,t] of tokens.entries())if(t===person){
    const name=x=>x&&/^\p{Lu}[\p{L}-]+$/u.test(x)&&!/^(?:By|In|On|Dr|Professor|Mr|Ms|Also|The|From|To|And|For|At|This|Although|When|As|Since|Research|After|Before)$/u.test(x);
    if(name(tokens[i-1])||name(tokens[i+1]))return true;
  }
  return /(?:\b(?:named|known as|called|first name|full name|given name|surname|family name)\b|叫作|名为|姓名|姓氏|全名)/iu.test(raw);
}
function hasTimeSupport(s,desired) {
  return eventKeys(s).some(k=>desired.includes(k)) &&
    !(desired.length===1 && desired[0]==='agreement'&&nounOfAction.test(s)&&conditional.test(s)&&!actualAgreement.test(s));
}
function oppositeMissing(d,visible,source) {
  const t=fold(visible), s=fold(source);
  if(d.negativePrefix && !negativeAdjective(s) && s.split(/[^a-z]+/u).includes(d.negativePrefix))return 'exclusion';
  if(signMissing(d,s))return 'polarity';
  if(d.universalDemand && restricted.test(t) && !universalCounter.test(s))return 'quantifier';
  if(d.latest && s.includes('one of the '+d.latest) && !s.replaceAll('one of the '+d.latest,'').includes('the '+d.latest))return 'rank';
  for(let i=0;i<d.opposition.length;i++){
    const side=d.opposition[i];
    if(!side)continue;
    // An opposite must actually be asserted, in the same language. Explicit
    // comparisons can quote both sides. Preserve them for direct inspection.
    if(i===4&&(!comparison.test(d.q)||/\bhow much (?:more|less|greater|higher|lower)\b|多(?:少|了).*比/iu.test(d.q)))continue;
    if(i===5&&!d.timeEvents.length)continue;
    if(distinctSide(pairs[i],s)!==-side||distinctSide(pairs[i],t)!==-side)continue;
    if(d.neg||denied.test(t)&&i!==6)continue;
    return 'opposite';
  }
  return null;
}

function numberSupport(d,s) {
  if(d.scale) {
    const x=thousands.exec(s);
    if(x&&x[1]!==d.scale&&!s.includes(d.scale))return 'scale';
  }
  if(d.ordinalYears.length) {
    const full=unique([...centuries(s),...Array.from(s.matchAll(/(?<![\d.])(\d{3,4})(?!\d|\.\d)/g),m=>Math.ceil(+m[1]/100))]);
    if(!d.earlier&&full.length && d.ordinalYears.every(c=>!full.includes(c)))return 'period';
    if(d.earlier&&full.length&&d.ordinalYears.length===1&&Math.min(...full)>=d.ordinalYears[0] &&
       /(?:from the|starting|began|since the|始于|起于)/iu.test(s)&&!/\bbefore\b|此前|之前/u.test(s))return 'period';
  }
  if(d.units.length&&!fuzzyNumber.test(s)){
    const observed=measured(s);
    for(const wanted of d.units){
      const compare=observed.filter(item=>item.kind===wanted.kind);
      if(compare.length&&!compare.some(item=>equalValue(wanted.value,item.value)))return 'amount-binding';
    }
  }
  if(d.nums.length && !fuzzyNumber.test(s)) {
    const other=normalizedQuantities(s);
    for(const number of d.nums){
      if(other.has(number)||d.units.some(item=>item.number===number))continue;
      if(number.includes('/')&&[...other].some(v=>equalValue(rational(number),rational(v))))continue;
      const n=Number(number);
      if(/^\d{4}$/.test(number)&&Array.from(s.matchAll(/\b(\d{4})\s*[-–]\s*(\d{2}|\d{4})\b/g))
          .some(([,l,r])=>n>=+l&&n<=Number(r.length===2?l.slice(0,2)+r:r)))continue;
      if(number.includes('/')&&[...other].some(v=>v.includes('/')))return 'fraction';
      if(/^\d{4}$/.test(number)&&[...other].some(v=>/^\d{4}$/.test(v)))return 'time-binding';
      const q=normNumbers(d.q);
      const suffix=q.split(number).at(-1)?.match(/^\s*(%|[a-z]{2,}|[\p{Script=Han}]{1,3})/u)?.[1];
      if(suffix&&!/^(?:and|or|of|to|the|in|by|for|at|out|as|is|was|it|where|when)$/iu.test(suffix)){
        const stem=suffix.replace(/s$/u,'');
        if (normNumbers(s).split(stem).slice(0,-1).some(v=>/\d\s*$/u.test(v)))return 'amount-binding';
      }
    }
  }
  return null;
}

// This reports a *reason to reopen*, not a verdict that the user's premise is
// false. Neither original text nor entity values appear in diagnostic counters.
export function demandGap(d,visible,source=visible) {
  if(!d||!source||!visible)return null;
  const raw=compact(source), s=fold(raw), v=fold(visible);
  if(qualifies.test(visible)||d.chinese!==/\p{Script=Han}/u.test(visible))return null;
  if(crossedName(d.names,raw))return 'exact-label';
  if(d.quoted.length) {
    const all=plain(raw);
    for(const t of d.quoted)if(t.includes(' ')&&!containsTitle(all,t)&&spans(raw).length)return 'exact-label';
  }
  for(const key of d.ids){
    if(acronym(raw).includes(key)||s.split(/[^a-z0-9]/u).includes(key.toLowerCase())) continue;
    // An unrelated capitalized token is not a competing identifier.
    const alternative=acronym(raw).some(alt=>alt.length===key.length&&[...alt].some(c=>key.includes(c)));
    if(alternative&&!initials(raw).includes(key))return 'identifier';
  }
  if(d.person && raw.includes(d.person)&&!hasNameEvidence(raw,d.person))return 'attribute';
  if((d.edges.length&&swapped(d.edges,s))||reversedAgent(d.patient,v))return 'relation';
  const sign=oppositeMissing(d,visible,raw);if(sign)return sign;
  const number=numberSupport(d,s);if(number)return number;
  if(d.timeEvents.length && dateLike.test(v)) {
    if(foreignDate(d,v))return 'event-scope';
    if(plannedEvent.test(s)&&!plannedEvent.test(d.q)&&!conditional.test(d.q)&&
        !/\b(?:will|expected|scheduled|planned|proposed)\b|将于|将会|何时将/iu.test(d.q)) {
      const dated=clauses(s).filter(c=>dateLike.test(c)&&hasTimeSupport(c,d.timeEvents));
      if(dated.length&&dated.every(c=>plannedEvent.test(c)&&!/\b(?:but|finally|actually|ultimately)\b|实际|最终|最后|正式/iu.test(c)))return 'modality';
    }
    if(!hasTimeSupport(s,d.timeEvents)) {
      // A stand-alone date can be an elliptical answer. A date attached to
      // another event or a hypothetical condition is not sufficient.
      const competing=eventKeys(s).length || conditional.test(s);
      if(competing&&!/^(?:it was |on |in )?(?:\d{3,4}[年.]?|[a-z]+ \d{1,2},? \d{4})[.!。]?$/iu.test(s))return 'event';
    }
    if(eventKeys(v).length) {
      // If the requested event is only elsewhere, an unrelated date in the
      // visible excerpt cannot witness the time of that event.
      const dated=clauses(v).filter(x=>dateLike.test(x));
      if(dated.length && dated.every(x=>eventKeys(x).length&&!hasTimeSupport(x,d.timeEvents)))return 'event-scope';
    }
  }
  return null;
}

// A lexical bag loses the two ends of a directed relation. Test for a
// swapped pair only with explicit arguments, no pronominal inference.
const stops = new Set(('a an the and is was are were has have had will would can could should do does did to for in of an on by at as it this that they these those its his her our their which who where what when how from some other another').split(' '));
const meaningful = text=>plain(text).split(/\s+/u).filter(w=>!stops.has(w)&&w.length>1);
const edgeWords=/\b(instead of|rather than|prior to|before|after|replaced by|succeeded by|followed by|in exchange for)\b/giu;
function orderEdges(text) {
  const edges=[];
  for(const part of clauses(text)){
    function add(name,left,right) {
      const x=meaningful(left),y=meaningful(right);
      const a=unique(x.filter(w=>!y.includes(w))),b=unique(y.filter(w=>!x.includes(w)));
      if(a.length&&b.length)edges.push([name,a,b]);
    }
    for(const m of part.matchAll(edgeWords)){
      const x=part.slice(0,m.index),y=part.slice(m.index+m[0].length);
      const key=m[0]==='prior to'?'before':m[0]==='rather than'?'instead of':m[0];
      if(key==='after')add('before',y,x);
      else add(key,x,y);
    }
    for(const m of part.matchAll(/\bfrom\s+([^,;?!:]{1,100}?)\s+to\s+([^,;?!:]{1,100})/giu))add('flow',m[1],m[2]);
    for(const m of part.matchAll(/从([^，。？！]{1,32}?)(?:前往|到达|到|移至)([^，。？！]{1,32})/gu))add('flow',m[1],m[2]);
    for(const m of part.matchAll(/先([^，。？！]{1,32}?)[，,]?(?:然后|再)([^，。？！]{1,32})/gu))add('before',m[1],m[2]);
  }
  return edges;
}
function swapped(edges,visible){
  const others=orderEdges(visible);
  const overlap=(x,y)=>x.some(k=>y.includes(k));
  return edges.some(([k,x,y])=>others.some(([l,u,v])=>k===l&&overlap(x,v)&&overlap(y,u))
    && !others.some(([l,u,v])=>k===l&&overlap(x,u)&&overlap(y,v)));
}
function passiveSubject(query) {
  const match = query.match(/^(?:when|(?:in )?(?:which|what) year) (?:was|were|is|are) (.+?)\s+(?:first |formally |officially )?(?:founded|formed|established|opened|launched|created|built|published|written|signed|approved|introduced|closed|awarded|named)\b/iu);
  if(!match)return null;
  const words=meaningful(match[1]);
  return words.length?words:null;
}
function reversedAgent(subject,visible){
  if(!subject||!visible.includes(' by '))return false;
  const all=(s)=>subject.every(k=>meaningful(s).includes(k));
  let other=false;
  for(const clause of clauses(visible)){
    if(!dateLike.test(clause))continue;
    const [obj,agent]=clause.split(/\bby\b/u);
    if(all(obj))return false;
    if(agent&&all(agent)&&eventKeys(obj).length)other=true;
  }
  return other;
}
