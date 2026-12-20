// Directional obligation checks for *automatic delivery*. No scores or
// corpus statistics enter this module. Unknown language, paraphrase and
// optional modifiers leave existing retrieval policy in charge.
import { projectionRequest, projectionGap } from './echo-excerpt-projection.mjs';
import { relationQuestion, reversedRelation } from './echo-relation-frames.mjs';
import { contrastPairs, contraryPair, timeFrame, displacedTime } from './echo-lexical-roles.mjs';

const compact = x => String(x??'').slice(0,16384).normalize('NFKC')
  .replace(/[‘’]/gu,"'").replace(/[‐‑–—]/gu,'-').replace(/⁄/gu,'/').replace(/\s+/gu,' ').trim();
const fold = s => compact(s).normalize('NFKD').replace(/\p{M}/gu,'').toLowerCase();
const plain = s => fold(s).replace(/[^\p{L}\p{N}]+/gu,' ').trim();
const unique = xs => [...new Set(xs)];
const wh = /\b(?:who|what|which|whose|where|when|whom|why|how)\b|哪|何时|多少|谁|什么|几点|几月|为何|多久|如何/iu;
const inspectOnly = /(?:原文|原话|说过什么|提过什么|有没有|是否|是不是|对不对|证伪|求证|核实|反例|比较|对照|两者|分别|差多少|相隔|相差|演变|历次|不同版本|原先|曾经|\b(?:verbatim|quote the|compare|contrast|differences? between|verify|counterexamples?|before and after|earlier versions?|originally|how long between|how many (?:days|years|months|weeks) (?:apart|between))\b)/iu;
const qualifies = /(?:未确定|尚未定|没有记录|还没有|已撤回|另行通知|已取消|不清楚|未公布|\b(?:unknown|undecided|unconfirmed|not (?:yet )?(?:recorded|decided|set|known)|tbd|cancelled|canceled)\b)/iu;
const wantsTime = /^(?:(?:in|on|at|during|by)\s+)?(?:when|(?:what|which) (?:year|date|day|time|month|decade))\b|哪年|何时|什么时候|几月|几点|哪一?天|哪一?年|几号/iu;
const dateLike = /(?:\d+[年月日号点]|\b\d{3,4}(?:s|s')?\b|(?:[01]?\d|2[0-3])[:：][0-5]\d|\b(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may(?=\s+(?:\d{1,4}\b|of\s+\d))|june?|july?|aug(?:ust)?|sep(?:tember)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)\b|上周|上月|去年|今天|明天)/iu;

// Each entry is a family of linguistic variants of an event, not a list of
// entities. Dates are properties of events, never free-floating answers.
const events = [
  ['creation', /\b(?:establish\w*|found(?:s|ed|ing|ation)|creat\w+|incept\w*|form(?:ed|ation|ing)|set (?:it )?up|start\w*|beg[ai]n\w*|incorporat\w*|open(?:ed|ing|s)?|buil[td]\w*|construct\w*|launch\w*|inaugurat\w*|origina\w*|institut(?:e|ed|ing)|introduc\w+)\b|成立|创立|建立|创建|始建|组建|创办|开业|设立|开通|建成|开放|启用|\b(?:kick(?:ed)? off|dates? back to|goes? back to|trace\w+ .{0,18} roots to|came into being|first appeared|was born)\b/iu],
  ['publication', /\b(?:publish\w*|iss(?:ue|ued|uing|uance)|releas\w*|announc\w*|launch\w*|writ(?:e|ten|ing|es)|wrote|print\w*|draft\w*|author(?:ed|ing)|compos\w+|sign(?:ed|ing)|adopt\w*|produc\w*|complet\w*)\b|发表|出版|印刷|起草|撰写|写成|签署|发布|公示|上线|推出|问世/iu],
  ['agreement', /\b(?:approv\w*|authori[sz]\w*|ratif\w*|pass(?:ed|age|ing|es)?|accept\w*|adopt\w*|enact\w*|permi(?:t|ssion)\w*|consent\w*|agre\w*|endorse\w*|voted? (?:for|to))\b|批准|同意|许可|授权|通过|签订|确认|表决/iu],
  ['termination', /\b(?:clos(?:e|ed|ure|ing)|cancel\w*|revok\w*|withdraw\w*|withdrew|expir\w*|terminat\w*|ceas\w*|shut\s*down|dissol\w*|destroy\w*|end(?:ed|ing)?|abolish\w*)\b|撤销|撤回|取消|关闭|终止|到期|停用|停止|结束|截止|下架|解散|废止/iu],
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
const plannedEvent=/\b(?:scheduled to|planned (?:for|to)|set to|intended to|expected to|due to (?:open|close)|would (?:have )?(?:be|open|close)|was to be|proposed (?:for|to|[a-z]+ing)|had to be|needed to be|requires? that|planned to|intends? to|would need to be|plans? for|await(?:ed|ing|s)? (?:the )?(?:approval|authorization|permission|consent)|under consideration|(?:consider(?:ed|ing)|propos(?:ed|ing)) (?:the )?[a-z]+ing|(?:approval|authorization|permission|consent) (?:was )?(?:sought|pending|requested))\b|有待批准|等待批准|申请批准|预计|计划|定于|拟于|有望|打算/iu;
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
export function compileDemand(question,{project=true}={}) {
  // Remove a quotation around the *question*, not a title inside it.
  const raw=compact(question).slice(0,1536).replace(/^[“"「](.*\?)["”」]$/u,'$1');
  if(!raw || !wh.test(raw) || inspectOnly.test(raw) || notAnAssertion.test(raw))return null;
  const chinese=/\p{Script=Han}/u.test(raw);
  if(!chinese && !/^(?:(?:in|at|for|to|by|under|during|on|of|from|after|before|over|through|with)\s+)?(?:what|which|how|who|whose|whom|where|when|why)\b/i.test(raw) &&
    !raw.endsWith('?'))return null;
  const q=fold(raw), projection=project?projectionRequest(raw):null;
  if(/^(?:do|does|did|is|are|was|were|should|can|could|has|have|had)\b/iu.test(q))return null;
  const quoted=spans(raw), names=namesIn(raw), bindings=chinese?[]:labelBindings(raw);
  const literalName=raw.match(/(?:\b([\p{Lu}][\p{L}'-]+)['’]s\s+(?:given|first|middle|family|last|sur) ?name\b|([\p{Lu}][\p{L}'-]+)的(?:姓氏|名字|全名)|\b(?:given|first|middle|family|last|sur) ?name of ([\p{Lu}][\p{L}-]+))/u);
  const neg=whNegative.test(q), predicate=predicateOfQuery(q,chinese);
  const universalDemand=universal.test(q)&&!/\b(?:list|name all|what are all|which of|all of the following)\b/iu.test(q);
  const date=wantsTime.test(q);
  const timeEvents=date?eventKeys(q):[];
  const temporal=date&&!chinese?timeFrame(raw):null;
  const contrasts=!chinese&&!neg&&!date?contrastPairs(q):[];
  const opposition=pairs.map(pair=>distinctSide(pair,q));
  const exact=!fuzzyNumber.test(q)&&!/(?:\b(?:at least|between|before|after|within|more than|less than|earlier than|later than|versus|compared|during the last|from \d+ to)\b|至少|以内|超过|多于|少于|之前|之后|早于|晚于|对比|相差)/iu.test(q);
  const units=exact?measured(q):[], counts=exact&&!adding.test(q)?cardinalities(q):[];
  const obligation=!neg&&required.test(q)&&!choice.test(q);
  const nums=exact&&/[0-9]/u.test(q)?[...normalizedQuantities(q)].filter(x=>new RegExp('(?:^|[^a-z0-9])'+x.replace(/\./g,'\\.')+'(?![a-z0-9]|世纪)').test(normNumbers(q))):[];
  const ordinalYears=centuries(q), window=boundsOfQuestion(q), ratios=exact?shareRatios(q):[];
  const ids=unique(acronym(raw).filter(key=>!/^(?:I|A|AN|IT|OR|IF|AND|AM|PM|BC|AD|CE|BCE)$/u.test(key)));
  const latest=uniqueRank.exec(q)?.[1];
  const negativePrefix=negativeAdjective(q), scale=thousands.exec(q)?.[1];
  const negativeAction=/(?:\b(?:fail(?:ed|s)?|failure|refus(?:e|ed)|reject(?:ed)?)\b|未能|未成功|失败|拒绝)/iu.test(q);
  const earlier=/\bbefore\b|之前|以前/iu.test(q);
  const edges=orderEdges(q), patient=passiveSubject(q), relation=neg?null:relationQuestion(raw,chinese);
  if(!(projection||/\bthe (?:only|sole)\b/u.test(q)||neg||bindings.length||temporal||contrasts.length||obligation||counts.length||predicate||relation||ratios.length||window||names.length||units.length||edges.length||patient||universalDemand||quoted.length||ids.length||literalName||timeEvents.length||nums.length||ordinalYears.length||
    opposition.some(Boolean)||negativePrefix||scale||latest||negativeAction||earlier))return null;
  return {chinese,q,projection,quoted,names,bindings,ids,neg,window,ratios,predicate,relation,signVerb:neg?signScope(q):null,opposition,contrasts,temporal,units,counts,obligation,nums,ordinalYears,timeEvents,universalDemand,earlier,latest,edges,patient,
    negativeAction,negativePrefix,scale,person:literalName?.[1]??literalName?.[2]??literalName?.[3]};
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
    if(other.some(p=>p.includes(left)&&p.includes(right)&&parts.every(w=>p.includes(w))))return false;
    return other.some(p=>p[0]===left)&&other.some(p=>p.at(-1)===right);
  });
}
// A finite affirmative predicate in the question may be explicitly denied
// in the source. Match the head, not a bag of negative words in the record.
const zhActions=/同意|采纳|拒绝|通过|撤回|批准|签署|发布|出版|开通|启用|开放|关闭|支持|获批|缴纳|入选|到场|出席|参加|加入|签订|支付|购买|交付|完成|允许|延期|取消|提交|启程|出发|抵达|采用|建立|创办|创立|成立|开业|上市|承认|公开|接受/gu;
function predicateOfQuery(q,chinese) {
  if(whNegative.test(q)||possibleNegative.test(q)||/\b(?:if|why|suggest|say|claim|report that|according to|about|opinion|evidence|difference between)\b|解释|为何|为什么|如何|评价|提及|提到|对比|怎么|计划|声称/u.test(q))return null;
  if(chinese) {
    const verbs=unique(q.match(zhActions)??[]);
    return verbs.length===1?verbs[0]:null;
  }
  const subject=q.match(/^(?:who|what)\s+(?:first |last |personally |eventually |finally )?([a-z]{3,}(?:ed|es))\b/u)?.[1];
  const subjectAction=q.match(/^(?:what|which)\s+(?:[a-z'-]+\s+){1,3}?([a-z]{3,}ed)\b/u)?.[1];
  const auxiliary=q.match(/\b(?:did|does|do|can|could|were|was|are|is|will|has|have|had)\b(.+)/u)?.[1];
  if(subject)return subject;
  if(!auxiliary)return subjectAction??null;
  const bare=auxiliary.match(/^\s+(?:actually |officially |formally |first |last )?([a-z]{3,}(?:ed|en))\b/u)?.[1];
  if(bare)return bare;
  const predicate=auxiliary.match(/(?:^|\s)([a-z]{3,})(?:\s+(?:in|on|at|for|as|during|by|after|from|under|to)\b[^?]*)?\s*[?.!]?$/u)?.[1];
  if(!predicate||stops.has(predicate)||/^(?:that|about|say|there|now|then|most|best|first|last|like|ago|long|called|known|name|case|time|number|years?)$/u.test(predicate))return null;
  return predicate;
}
function conjugations(v){
  const forms=new Set([v]);
  if(v.endsWith('ied'))forms.add(v.slice(0,-3)+'y');
  if(v.endsWith('ed')||v.endsWith('es')){forms.add(v.slice(0,-2));forms.add(v.slice(0,-1));}
  if(v.endsWith('s'))forms.add(v.slice(0,-1));
  if(v.endsWith('ing')){forms.add(v.slice(0,-3));forms.add(v.slice(0,-3)+'e');}
  return forms;
}
function allMentionsDenied(d,s) {
  if(!d.predicate)return false;
  const chinese=d.chinese,verb=d.predicate;
  if(!/n't\b|\b(?:not|never|no|cannot)\b|未|不|没/u.test(s))return false;
  if(/(?:\b(?:not|never)\b|n't\b)[^.;!?]*\b(?:until|unless|but|only|just|merely)\b|并非没有|不是没|直到|才|并不只|不仅/u.test(s))return false;
  const forms=chinese?null:conjugations(verb);
  let negative=false;
  for(const c of clauses(s)){
    const matches=chinese?c.matchAll(zhActions):c.matchAll(/[a-z]{3,}/gu);
    for(const m of matches) {
      if(chinese?m[0]!==verb:![...conjugations(m[0])].some(x=>forms.has(x)))continue;
      const before=c.slice(0,m.index);
      if(chinese ?
         /(?:未|没|没有|不|未能|未曾|未被|不再|不能|并未|从未|不会)(?:正式|直接|按期|及时|如期)?$/u.test(before):
         /(?:\b(?:not|never|cannot)|n't|\bno [a-z]+)\s+(?:(?:been|be|ever|yet|actually|formally|officially|fully)\s+)*$/u.test(before))negative=true;
      else return false;
    }
  }
  return negative;
}
// Permission, prediction and a prerequisite do not imply completion.
// Require every mention of this particular verb to be under that operator.
function onlyProposed(d,s) {
  if(!d.predicate||d.neg||d.obligation||!/(?:\b(?:did|was|were|had|has|have|[a-z]+ed)\b|了|已经|最终|实际)/u.test(d.q)||
    /\b(?:will|would|could|may|might|should|must|planned|expected|intended|required|scheduled|if|proposed)\b|预计|计划|可能|需要|将会|是否|应该|预定/u.test(d.q))return false;
  if(!/\b(?:had|were|would|could|may|might|should|must|proposed|approved|expected|planned|planning|scheduled|required|need|intended|if)\b|计划|原定|预计|拟|须|需要|必须|将由|如果|应由/u.test(s))return false;
  let proposed=false;
  for(const clause of clauses(s)){
    for(const m of clause.matchAll(d.chinese?zhActions:/[a-z]{3,}/gu)){
      if(d.chinese?m[0]!==d.predicate:!sameVerb(m[0],d.predicate))continue;
      const left=clause.slice(0,m.index);
      const modal=d.chinese?
        /(?:拟(?:于|由)?|原定|计划|预计|应由|将由|需要|须由|如果|必须)[^，,。；]{0,14}$/u.test(left):
        /\b(?:(?:would|could|might|may|must|should)(?: still| also| then| only)?(?: have)?(?: to)?(?: be| been)?|had to|needs? to|(?:required|expected|scheduled|planned|planning|intended|proposed) to)\s+$/u.test(left);
      if(!modal||/\b(?:already|finally|actually|subsequently|later)\b|已经|确定于|实际上|已于|最后|最终|正式于/u.test(clause))return false;
      proposed=true;
    }
  }
  return proposed;
}
function signScope(q) {
  const match=q.match(/\b(?:not|never|cannot)\s+(?:(?:have|has|had|be|been|get|getting|usually|typically|always|ever|yet|actually)\s+)*([a-z]+)\b/iu)
    ??q.match(/n't\s+(?:(?:have|be|been|ever|yet|actually)\s+)*([a-z]+)\b/iu)
    ??q.match(/(?:未能|未曾|不能|没有|不再|从不|不允许|不可|无法|不)([\p{Script=Han}]{2})/u);
  if(!match||stops.has(match[1]))return null;
  const verb=match[1], tail=q.slice(match.index+match[0].length);
  const object=tail.match(/^\s+(?:(?:a|an|the|any|their|its)\s+)?([a-z]{3,})\b/u)?.[1];
  return {verb,object:object&&!stops.has(object)&&!/^(?:until|before|during|after|because|through|around|anyone|anything|either|along|under)$/u.test(object)?object:null};
}
const sameVerb=(a,b)=>{
  const variants=conjugations(a);
  return [...conjugations(b)].some(t=>variants.has(t));
};
function signMissing(d,s) {
  if(!d.neg)return false;
  if(/禁止|不得|不允许/u.test(d.q))return /允许|准许|可以/u.test(s)&&!possibleNegative.test(s);
  if(pairs.some((pair,i)=>d.opposition[i]&&pair[d.opposition[i]>0?1:0].test(s)))return false;
  // An absent "not" is not a contradiction. Only a stated counterpart
  // of this predication, with the same complement when specified, can veto.
  if(!d.signVerb||/\b(?:why|how come|only|alone|exempt|merely|nearly|almost|absent|alone|still|else|just|except)\b|为什么|为何|仅|只|尚且/iu.test(s+' '+d.q))return false;
  const {verb,object}=d.signVerb;
  if(d.chinese&&!zhActions.source.split('|').includes(verb))return false;
  const parts=clauses(s),here=parts.filter(c=>{
    if(d.chinese)return c.includes(verb);
    const words=meaningful(c);
    return words.some(w=>sameVerb(w,verb)) && (!object||words.some(w=>sameVerb(w,object)));
  });
  return here.length>0 && here.every(c=>!possibleNegative.test(c)&&!denied.test(c)) &&
    !parts.some(c=>/^\s*(?:but |except |however|it |this |they |neither |但|除|其中|相反)/iu.test(c)&&possibleNegative.test(c));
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
// The qualifying ordinal or possessor and the head must form one relation.
// A name elsewhere in the document is not a witness to ownership.
function labelBindings(s) {
  const rows=[];
  for(const m of s.matchAll(/\b(\d{1,2}(?:st|nd|rd|th)|[a-z]+(?:-[a-z]+)?)(?= ([a-z]+)\b)/giu)){
    const label=m[1].toLowerCase();
    const order=/^\d/u.test(label)?parseInt(label,10):ordinal.indexOf(label)+1;
    const head=m[2].toLowerCase();
    if(!order||/^(?:time|year|century|day|week|month|hour|of|most|among|to|ever|in|place|and|or|was|is|from|by)$/u.test(head)||stops.has(head))continue;
    rows.push({kind:'ordinal',label:order,head});
  }
  for(const m of s.matchAll(/\b(\p{Lu}[\p{L}-]+)'s\s+(\p{L}{2,})/gu)){
    if(!/^(?:It|That|Who|What|Here|There|He|She|Where|When|How)$/u.test(m[1]))rows.push({kind:'owner',label:m[1].toLowerCase(),head:m[2].toLowerCase()});
  }
  return rows;
}
function displacedLabel(d,source) {
  if(!d.bindings.length||/\b(?:instead|between|before|after|latter|former|previous|next|earlier|later|another|since|other)\b/iu.test(d.q))return null;
  const actual=labelBindings(source);
  for(const requested of d.bindings){
    const others=actual.filter(other=>other.kind===requested.kind&&other.head===requested.head);
    if(!others.length||others.some(row=>row.label===requested.label))continue;
    if(requested.kind==='owner'){
      if(/\b(?:his|her|their|its|hers|theirs)\b/iu.test(source))continue;
      const relevant=clauses(fold(source)).filter(c=>meaningful(c).includes(requested.head));
      if(relevant.length&&relevant.every(c=>!meaningful(c).includes(requested.label))&&meaningful(source).includes(requested.label))return 'owner';
    }else if(!/\b(?:also|other|respectively|previously|formerly|next|last|first and|second and|both|each)\b/iu.test(source)){
      const post=new RegExp('\\b'+requested.head+'\\s+(?:number\\s+|#)?'+requested.label+'\\b','iu');
      if(!post.test(source))return 'ordinal';
    }
  }
  return null;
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
  if(signMissing(d,s)||allMentionsDenied(d,s))return 'polarity';
  if(/\bthe (?:only|sole) (?!time|year)/u.test(d.q)&&/\bone of (?:several|many|the|a (?:few|number))\b/u.test(t)&&!/\b(?:only|sole|single)\b/u.test(s))return 'quantifier';
  if(d.universalDemand){
    if(restricted.test(t)&&!universalCounter.test(s))return 'quantifier';
    if(/\bnot (?:every|all|each)\b|并非所有|不是每/u.test(t)&&!universalCounter.test(s.replace(/\bnot (?:every|all|each)\b|并非所有|不是每/gu,''))&&!d.neg)return 'quantifier';
  }
  if(d.latest && s.includes('one of the '+d.latest) && !s.replaceAll('one of the '+d.latest,'').includes('the '+d.latest))return 'rank';
  for(let i=0;i<d.opposition.length;i++){
    const side=d.opposition[i];
    if(!side)continue;
    // An opposite must actually be asserted, in the same language. Explicit
    // comparisons can quote both sides. Preserve them for direct inspection.
    if(i===4&&(d.relation?.comparable||!comparison.test(d.q)||/\bhow much (?:more|less|greater|higher|lower)\b|多(?:少|了).*比/iu.test(d.q)))continue;
    if(i===5&&!d.timeEvents.length)continue;
    if(distinctSide(pairs[i],s)!==-side||distinctSide(pairs[i],t)!==-side)continue;
    if(d.neg||denied.test(t)&&i!==6)continue;
    return 'opposite';
  }
  return null;
}

// Count labels bind a cardinal to a noun, not a number elsewhere in the
// paragraph. Stay out of aggregation, ranges and changing totals.
const adding=/\b(?:combined|added|additional|more|another|further|extra|new|in total|each|per|remaining|respectively|every|left|later|others?|then|altogether)\b|另有|原来|曾经|后来|新增|增加|减少|剩余|分别|之和|总计|合计|共计/iu;
const zhDigits='一二三四五六七八九十';
const cardinal=new RegExp('\\b(\\d{1,8}|'+[...spelled.keys()].join('|')+')\\s+([a-z]{3,}s)\\b','gu');
function cardinalities(raw) {
  const s=normNumbers(raw);
  const result=[];
  for(const m of s.matchAll(cardinal)){
    if(m.index&&/[\d./-]$/u.test(s.slice(0,m.index)))continue;
    if(/^(?:was|has|does|this|his|its|those|ones|thus|versus|times|as|plus|minus|less|across|series|various|previous|days|weeks|months|years|centuries|decades|hours|minutes|seconds)$/u.test(m[2]))continue;
    if(unitMatchers.some(([, ,word])=>word.test(m[2])))continue;
    result.push([m[2],spelled.get(m[1])??Number(m[1])]);
  }
  for(const m of s.matchAll(/(?<![\d.一二三四五六七八九十百千万])(\d{1,8}|[两一二三四五六七八九十])\s*([个位名辆台份张支只座套条艘本])([\p{Script=Han}]{2})/gu)){
    if(/[的了和与及或]/u.test(m[3]))continue;
    result.push([m[3],m[1]==='两'?2:Number(m[1])||zhDigits.indexOf(m[1])+1]);
  }
  return result;
}
const required=/\b(?:must|mandatory|obliged|compulsory|required|has to|have to|needs? to|necessary|obligatory)\b|必须|需要|必要|务必|强制|应当|不得不/iu;
const choice=/\b(?:may (?:choose|opt) to|can (?:choose|opt) to|optional|voluntary|if (?:they|you|one|we) wish|at (?:their|your) discretion|not required|need not|do not have to)\b|自愿|可选|自行选择|非强制|不必|无需/iu;
function missingObligation(d,s) {
  if(!d.obligation||!choice.test(s))return false;
  const asserted=s.replace(/\b(?:not required|do not have to)\b|非强制|不必|无需/gu,'');
  if(required.test(asserted))return false;
  const verb=d.q.match(/\b(?:must|have to|has to|required to|obliged to|need to)\s+([a-z]{3,})\b/u)?.[1] ??
    d.q.match(/(?:必须|务必|应当|强制)([\p{Script=Han}]{2})/u)?.[1];
  return !!verb&&!stops.has(verb)&&clauses(s).some(c=>choice.test(c)&&c.includes(verb));
}

// Closed year intervals make the direction of "before", "after", "in"
// and "from ... to" explicit. Unresolvable boundaries stay unknown.
function yearRanges(raw) {
  const s=fold(raw);
  const ranges=centuries(s).map(n=>[(n-1)*100+1,n*100]);
  for(const m of s.matchAll(/(?<![\w.])(\d{3,4})(?:(s\b|年代)|\s*(?:-|to\b|through\b|至|到)\s*(\d{4}|\d{2}))?(?!\w|\.\d)/gu)){
    const year=Number(m[1]);
    const suffix=s.slice(m.index+m[0].length);
    if(/^\s*(?:%|元|人|米|公斤|克|台|毫|秒|分钟|hours?|minutes?|kilometers?|meters?|kg|grams?|people|dollars?|km)(?![a-z])/iu.test(suffix))continue;
    const end=m[3]?Number(m[3].length===2?m[1].slice(0,2)+m[3]:m[3]):(year+(m[2]?9:0));
    if(end>=year)ranges.push([year,end]);
  }
  return ranges;
}
function boundsOfQuestion(q) {
  if(!/\b(?:before|after|prior to|predat\w+|earlier than|later than|between|during|throughout)\b|之前|以前|之后|以后|早于|晚于|年代|\d{3}0s\b/iu.test(q))return null;
  if(/\b(?:how long|how many years|since|until|not before|no later|no earlier)\b|多久|相距|自从/u.test(q))return null;
  const span=yearRanges(q);
  if(span.length===2&&/\bbetween\b/u.test(q)&&span[0][0]<=span[1][1])return [span[0][0],span[1][1]];
  if(span.length!==1)return null;
  const [a,b]=span[0];
  if(/\b(?:before|prior to|predat\w+|earlier than)\b|之前|以前|早于/u.test(q))return [-Infinity,a-1];
  if(/\b(?:after|later than)\b|之后|以后|晚于/u.test(q))return [b+1,Infinity];
  return [a,b];
}
function shareRatios(s) {
  const out=[];
  for(const m of s.matchAll(/(?<![\d./])(\d{1,16}\/\d{1,16})(?![./]\d|\d)|(?<![\d.])(\d{1,16}(?:\.\d{1,16})?)\s*(?:%|per\s*cent\b)|百分之(\d{1,16}(?:\.\d{1,16})?)/giu)){
    const r=rational(m[1]||m[2]||m[3]);
    if(r)out.push(m[1]?r:[r[0],r[1]*100n]);
  }
  return out;
}
function numberSupport(d,s) {
  if(d.window&&!/\b(?:earlier|later|then|before|after|since|prior|previously|formerly|between|until|sometime|about|circa|centuries|ago)\b|此前|之后|早于|近年|约|至今|以前|以后/u.test(s)){
    const times=yearRanges(s);
    if(times.length&&times.every(([a,b])=>a>d.window[1]||b<d.window[0]))return 'period';
  }
  if(d.ratios.length&&!fuzzyNumber.test(s)){
    const observed=shareRatios(s);
    if(observed.length&&d.ratios.some(w=>!observed.some(x=>equalValue(w,x))))return 'fraction';
  }
  if(d.scale) {
    const x=thousands.exec(s);
    if(x&&x[1]!==d.scale&&!s.includes(d.scale))return 'scale';
  }
  if(!d.window&&d.ordinalYears.length) {
    const full=unique([...centuries(s),...Array.from(s.matchAll(/(?<![\d.])(\d{3,4})(?!\d|\.\d)/g),m=>Math.ceil(+m[1]/100))]);
    if(!d.earlier&&full.length && d.ordinalYears.every(c=>!full.includes(c)))return 'period';
    if(d.earlier&&full.length&&d.ordinalYears.length===1&&Math.min(...full)>=d.ordinalYears[0] &&
       /(?:from the|starting|began|since the|始于|起于)/iu.test(s)&&!/\bbefore\b|此前|之前/u.test(s))return 'period';
  }
  if(d.counts.length&&!fuzzyNumber.test(s)&&!adding.test(s)){
    const values=cardinalities(s);
    for(const [noun,n]of d.counts){
      const attached=values.filter(([key])=>key===noun);
      if(attached.length&&!attached.some(([,value])=>value===n))return 'amount-binding';
    }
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
      if(other.has(number)||d.counts.some(([,value])=>value===+number)||d.units.some(item=>item.number===number))continue;
      if(d.ratios.length&&(number.includes('/')||/[%]|percent|百分之/u.test(d.q)))continue;
      if(/^\d{4}$/.test(number)&&(d.window||yearRanges(s).some(([a,b])=>a<=+number&&b>=+number)))continue;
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
  const label=displacedLabel(d,raw);if(label)return label;
  if(crossedName(d.names,raw))return 'exact-label';
  if(d.quoted.length) {
    const all=plain(raw);
    const terms=new Set(meaningful(all));
    for(const t of d.quoted){
      if(!t.includes(' ')||containsTitle(all,t))continue;
      const parts=meaningful(t);
      const competing=spans(raw).length&&!/\p{Script=Han}/u.test(t);
      if(competing||parts.length>1&&parts.every(w=>terms.has(w))&&!acronym(raw).includes(initials(t)))return 'exact-label';
    }
  }
  for(const key of d.ids){
    if(acronym(raw).includes(key)||s.split(/[^a-z0-9]/u).includes(key.toLowerCase())) continue;
    // An unrelated capitalized token is not a competing identifier.
    const alternative=acronym(raw).some(alt=>alt.length===key.length&&[...alt].some(c=>key.includes(c)));
    if(alternative&&!initials(raw).includes(key))return 'identifier';
  }
  if(d.person && raw.includes(d.person)&&!hasNameEvidence(raw,d.person))return 'attribute';
  if(reversedRelation(d.relation,raw)||(d.edges.length&&swapped(d.edges,s))||reversedAgent(d.patient,v))return 'relation';
  if(missingObligation(d,s))return 'obligation';
  const sign=oppositeMissing(d,visible,raw);
  if(sign && sign!=='polarity')return sign;
  const number=numberSupport(d,s);if(number)return number;
  if(!sign&&contraryPair(d.contrasts,v,s))return 'opposite';
  const event=eventGap(d,s,v);
  if(event&&event!=='modality')return event;
  // A possible correction or a lost lexical link is useful for inspection.
  // These flags must not displace an explicit role, value or time conflict.
  if(sign||event)return sign||event;
  if(onlyProposed(d,s))return 'proposed';
  return projectionGap(d.projection,compact(visible),raw);
}

// A date must attach to a predicate in its own clause. Nouns such as
// “election”, “release”, “construction” and “birthplace” do not fill this
// role on their own. An unparsed date is an open alternative.
const datedAction=/\b(?:opened|established|formed|incorporated|launched|inaugurated|built|constructed|founded|began|started|created|published|issued|released|announced|signed|wrote|written|printed|completed|died|was born|were born|closed|ended|shut down|dissolved|destroyed|ceased|abolished|withdrew|departed|arrived|elected|appointed|crowned|purchased|bought|acquired|approved|ratified|adopted|authorized|enacted|granted)\b|成立|创立|建立|创建|始建|建成|创办|开业|开放|启用|开通|发布|发表|出版|批准|签署|抵达|到达|出发|启程|离开|出生|去世|当选|继位|结束|停止|终止|关闭|停用|解散|撤销|废止/giu;
const timeHead=/\b(?:in|during|on|since|by|from|until|around|about|after|before|at)\s+(?:the\s+)?(?:(?:early|late|mid|first|last)\s*[- ]?)?$/iu;
function dateBindsOther(row,desired) {
  if(!dateLike.test(row)||hasTimeSupport(row,desired))return false;
  if(desired.includes('agreement')&&nounOfAction.test(row)&&conditional.test(row)&&!actualAgreement.test(row))return true;
  const actions=Array.from(row.matchAll(datedAction));
  if(!actions.length||conditional.test(row))return false;
  const dates=Array.from(row.matchAll(new RegExp(dateLike.source,'giu')));
  return dates.length>0&&dates.every(m=>{
    const front=row.slice(0,m.index);
    const rear=row.slice(m.index+m[0].length);
    // A direct date adjunct is a stronger binding than a nearby event.
    const head=timeHead.exec(front);
    if(head){
      const p=front.slice(0,head.index).trimEnd();
      const verb=actions.find(a=>p.endsWith(a[0]));
      if(verb&&eventKeys(verb[0]).length)return true;
      if(!p && /^\s*,?\s*(?:it|he|she|they|we|the\s+\w+)\s+(?:was |were )?/iu.test(rear) &&
         actions.length===1&&eventKeys(actions[0][0]).length)return true;
    }
    if(/[\p{Script=Han}]/u.test(m[0])) {
      const rest=rear.replace(/^(?:\d+[月日号时分])+/u,'').replace(/^(?:正式|开始|已经?|首次|最终|最后)/u,'');
      return actions.some(a=>(rest.startsWith(a[0])||front.endsWith(a[0]+'于'))&&eventKeys(a[0]).length);
    }
    return false;
  });
}
function eventGap(d,s,v) {
  if(!dateLike.test(v))return null;
  if(d.temporal && !hasTimeSupport(s,d.timeEvents)&&displacedTime(d.temporal,s,v,
       row=>(eventKeys(row).length||/\b(?:proposed|planned|postponed|anticipated|deferred|delayed|scheduled|intended|expected)\b/u.test(row))&&!hasTimeSupport(row,d.timeEvents)))return 'event';
  if(!d.timeEvents.length)return null;
  const dated=clauses(v).filter(x=>dateLike.test(x));
  if(foreignDate(d,v))return 'event-scope';
  if(plannedEvent.test(s)&&!plannedEvent.test(d.q)&&!conditional.test(d.q)&&!d.q.match(/\b(?:request\w*|await\w*|propos\w*|consider\w*|plan\w*)\b|申请|计划|提案/iu)&&
      !/\b(?:will|expected|scheduled|planned|proposed)\b|将于|将会|何时将/iu.test(d.q)) {
    const candidates=clauses(s).filter(c=>dateLike.test(c)&&hasTimeSupport(c,d.timeEvents));
    if(candidates.length&&candidates.every(c=>plannedEvent.test(c)&&!/\b(?:but|finally|actually|ultimately)\b|实际|最终|最后|正式/iu.test(c)))return 'modality';
  }
  if(!dated.length||!dated.every(x=>dateBindsOther(x,d.timeEvents)))return null;
  if(hasTimeSupport(s,d.timeEvents))return 'event-scope';
  const full=clauses(s).filter(x=>dateLike.test(x));
  return full.length&&full.every(x=>dateBindsOther(x,d.timeEvents))?'event':null;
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
