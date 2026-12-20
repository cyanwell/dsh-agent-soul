// A document hit may be supported entirely by a statement clipped from the
// prompt. Compare sets of inherited atoms, not the length or score of a hit.
const normalize=x=>String(x??'').normalize('NFKC').replace(/\s+/gu,' ').trim();
const stop=new Set(('a an and as at are be been being by but can could did do does doing done during '+
  'for from has had have he her his him how in if it its may might must of on or shall should she some '+
  'that the their they them these this those to then there than through was we what which who whose where '+
  'when whom why were will would with is you your').split(' '));
const span=/[\p{Script=Han}]+|[\p{L}\p{N}_]+/gu;
const isHan=/\p{Script=Han}/u;
function atoms(text) {
  const out=new Set();
  for(const m of text.toLowerCase().matchAll(span)){
    const word=m[0];
    if(isHan.test(word)){
      for(const pair of word.matchAll(/(?=([\p{Script=Han}]{2}))/gu))out.add(pair[1]);
      for(const t of word.match(/[a-z\d]+/gu)??[])out.add(t);
    } else if(!stop.has(word)){
      const lemma=word.replace(/ies$/u,'y').replace(/(?:ed|es|s|ing)$/u,'').replace(/e$/u,'');
      if(lemma.length>1||/\d/u.test(word))out.add(lemma||word);
    }
  }
  return out;
}
const common=(a,b)=>new Set([...a].filter(x=>b.has(x)));
const includes=(a,b)=>{for(const x of b)if(!a.has(x))return false;return true;};
function intersects(a,b){for(const x of a)if(b.has(x))return true;return false;}
const labels=s=>new Set(s.match(/\b(?:[A-Z]\p{L}+|\d+(?:[.:/-]\d+)*)\b/gu)??[]);
const rangeOrEnumeration=/\b(?:both|list|enumerate|contrast|changes between|differences? between|from .+ to|how (?:long|many|far|much)|order of)\b|分别|有哪些|列出|相差|各自|间隔|从.+到/iu;
const askDate=/\b(?:years?|dates?|days?|months?|time|decades?|centur(?:y|ies)|when)\b|时间|哪年|日期|几点|何时|几年|多久|几月/iu;
const askName=/\b(?:name|title|surname|called)\b|名字|姓名|名称|全称|称为/iu;
const askValue=/\b(?:age|amount|price|cost|percentage|number)\b|多少|价格|费用|数量|版本号|端口/iu;
const dateValue=/\b(?:\d{3,4}s?|[a-z]+day|today|yesterday|tomorrow|january|february|march|april|june|july|august|september|october|november|december)\b|\d+[年月日号点]|\d{1,2}:\d{2}|上周|下周|今天|明天/iu;
export function projectionRequest(text){
  const raw=normalize(text);
  if(!raw||rangeOrEnumeration.test(raw))return null;
  const focus=atoms(raw);
  return focus.size?{focus,date:askDate.test(raw),name:askName.test(raw),value:askValue.test(raw)}:null;
}

// Does the hidden text inherit every visible query cue plus a new one?
// The excerpt may still contain a new fact that bridges to a maximal row.
// A repeated query term alone cannot serve as both premise and answer.
export function projectionGap(request,visible,original) {
  if(!request)return null;
  const excerpt=normalize(visible),source=normalize(original);
  if(!excerpt||source.length<=excerpt.length||!source.startsWith(excerpt))return null;
  const hidden=source.slice(excerpt.length);
  const {focus}=request;
  const delivered=atoms(excerpt),known=common(focus,delivered);
  if(includes(known,focus))return null;
  const extra=new Set([...delivered].filter(w=>!focus.has(w)));
  const names=new Set([...labels(excerpt)].filter(w=>!stop.has(w.toLowerCase())));
  // A requested concrete value or a proper name can be the other
  // endpoint of a valid answer, even in a sentence with an omitted subject.
  if(request.date&&dateValue.test(excerpt)||request.value&&/\d/u.test(excerpt))return null;
  if(request.name&&names.size)return null;
  // Inclusion-maximal supports, independent of sentence order. A row is
  // dominated only by a strict superset. If two rows tie, either one can
  // contain the missing referent. Keep an inverted index to avoid comparing
  // unrelated rows or repeatedly testing the same dominance relation.
  const rows=new Map(), postings=new Map();
  for(const row of hidden.split(/(?<=[。！？!?；;])\s*|(?<!\b[A-Z])\.\s+/u)){
    const terms=atoms(row),support=common(terms,focus);
    if(!support.size)continue;
    const key=[...support].sort().join(' ');
    const linked=includes(known,support)||intersects(terms,extra);
    const duplicate=rows.get(key);
    if(duplicate){duplicate.linked||=linked;continue;}
    const record={support,linked};
    rows.set(key,record);
    for(const t of support) {
      if(!postings.has(t))postings.set(t,[]);
      postings.get(t).push(record);
    }
  }
  if(postings.size<=known.size||!includes(postings,known))return null;
  for(const {support,linked}of rows.values()){
    if(!linked)continue;
    let family;
    for(const t of support){
      const bucket=postings.get(t);
      if(!family||bucket.length<family.length)family=bucket;
    }
    if(!family.some(r=>r.support.size>support.size&&includes(r.support,support)))return null;
  }
  return 'projection';
}
