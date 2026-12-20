// A compact, local lexical graph. All paths stop at one semantic hop.
// A synonym or an unknown analysis can protect a reading; neither proves it.
import { direct, synonyms, forms, derivations, verbs, eventNouns } from './echo-lexicon-data.mjs';

let lex;
function vocabulary() {
  if(lex)return lex;
  const terms=s=>s.replace(/\r?\n/g,'').split('|');
  const graph=(s,mutual)=>{
    const map=new Map();
    for(const row of terms(s)){
      const group=row.split(' ');
      for(const word of mutual?group:[group[0]]) {
        if(!map.has(word))map.set(word,new Set());
        const edges=map.get(word);
        for(const dest of group)if(dest!==word)edges.add(dest);
      }
    }
    return map;
  };
  lex={opposite:graph(direct,true),related:graph(synonyms,true),
    lemma:graph(forms,false),nominal:graph(derivations,true),
    verbs:new Set(terms(verbs)),events:new Set(terms(eventNouns))};
  return lex;
}
const functionWord=new Set(('a an and as at are be been being by but can could did do does doing done during '+
  'for from has had have he her his him how in if it its may might must of on or shall should she some '+
  'that the their they them these this those to then there than through was we what which who whose where '+
  'when whom why were will would with is you your').split(' '));
const ambiguity=/\b(?:not|neither|never|no|less|except|rather|instead|may|perhaps|probably|seem|cannot|without|unlike|both|nor|than|formerly|versus|between)\b|n't\b/u;
const limits=/[.,!?;:()，。？！；]/u;
const tokens=s=>s.toLowerCase().match(/[a-z]+/gu)??[];
function roots(word) {
  const v=vocabulary();
  const group=new Set([word,...(v.lemma.get(word)??[])]);
  const suffixes=word.match(/^([a-z]{2,}?)(ing|ied|ies|ed|es|s)$/u);
  if(suffixes){
    const [,base,end]=suffixes;
    if(end==='ied'||end==='ies')group.add(base+'y');
    if(end==='ed'||end==='ing'||end==='es')group.add(base+'e');
    if(end==='ing'||end==='ed'){
      if(/([a-z])\1$/u.test(base))group.add(base.slice(0,-1));
    }
    if(end==='es')group.add(word.slice(0,-1));
    group.add(base);
  }
  return group;
}
const intersects=(a,b)=>{for(const t of a)if(b.has(t))return true;return false;};
const expand=(set,graph)=>{
  const keys=new Set();
  for(const item of set)for(const w of graph.get(item)??[])keys.add(w);
  return keys;
};
function family(set){
  const v=vocabulary();
  return new Set([...set,...expand(set,v.related),...expand(set,v.nominal)]);
}
const rooted=s=>tokens(s).filter(w=>!functionWord.has(w)).map(roots);
const flatten=xs=>new Set(xs.flatMap(x=>[...x]));
function neighborhoods(s) {
  return s.split(limits).map(row=>rooted(row)).filter(row=>row.length>1);
}

// For a direct antonym we demand a second, *bound* neighbor in the same
// relative position. No global co-occurrence, no transitive antonyms.
export function contrastPairs(question) {
  if(ambiguity.test(question)||!/[a-z]/u.test(question))return [];
  const graph=vocabulary().opposite,requirements=[];
  for(const row of neighborhoods(question)){
    for(const [i,t]of row.entries()){
      const other=expand(t,graph);
      if(!other.size)continue;
      const equivalent=family(t);
      if(intersects(equivalent,other)||row.some(x=>intersects(x,other)))continue;
      for(const offset of [-1,1]){
        const context=row[i+offset];
        if(context&&!intersects(context,t))requirements.push({offset,context,equivalent,other});
      }
    }
  }
  return requirements;
}
export function contraryPair(requirements,excerpt,source) {
  if(!requirements.length||ambiguity.test(excerpt))return false;
  const rows=neighborhoods(excerpt);
  let universe;
  for(const {offset,context,equivalent,other} of requirements) {
    const opposite=rows.some(row=>row.some((slot,i)=>intersects(slot,other)&&row[i+offset]&&intersects(row[i+offset],context)));
    if(!opposite)continue;
    universe??=flatten(rooted(source));
    if(!intersects(equivalent,universe))return true;
  }
  return false;
}

// Distinguish inflected verbs from event names. Bare nouns and an unknown
// idiom never suffice to block a dated excerpt.
export function timeFrame(text) {
  const v=vocabulary();
  const m=/^(?:(?:in|on|at|by|during)\s+)?(?:when|(?:which|what)\s+(?:year|time|date|month|day))\s+(was|were|is|are|does|do|did|has|have|had)\s+(.+)/iu.exec(text);
  if(!m)return null;
  const passive=/^(?:was|were|is|are|had|has|have)$/iu.test(m[1]);
  const candidates=m[2].match(/[A-Za-z]+/gu)?.filter(w=>!functionWord.has(w.toLowerCase()))??[];
  if(candidates.length<2)return null;
  const options=[];
  for(const [i,t] of candidates.entries()){
    if(!i||t!==t.toLowerCase()||/^(?:used|known|called|named|regarded|given|set|made|took|take|make|said|became|began|become|go|went|started|come|came|happen|appear)$/u.test(t))continue;
    const verbs=[...roots(t)].filter(r=>v.verbs.has(r));
    if(!verbs.length||passive&&!/(?:ed|en|lt|nt|ld|rn|wn|ht|un)$/u.test(t))continue;
    options.push({i,verbs});
  }
  if(options.length!==1)return null;
  const {i,verbs}=options[0];
  return {head:family(new Set(verbs)),anchors:flatten(candidates.filter((_,j)=>i!==j).map(t=>roots(t.toLowerCase())))};
}

const eventToken=/\b(?:[12]\d{3}|[1-9]\d{2})(?:s)?\b/gu;
const adjunct=/\b(?:in|on|since|by|during|until|from|around|throughout|as of|at the end of|at the beginning of)\s+(?:(?:the|early|late|mid|january|february|march|april|may|june|july|august|september|october|november|december)\s+)*$/u;
export function displacedTime(frame,source,visible,otherEvent) {
  if(!frame||!source.match(eventToken)||!visible.match(eventToken))return false;
  if(intersects(frame.head,flatten(rooted(source))))return false;
  const v=vocabulary();
  let n=0;
  for(const row of source.split(/[.?!;]\s+/u)){
    for(const match of row.matchAll(eventToken)){
      if(ambiguity.test(row)||!otherEvent(row))return false;
      const prefix=row.slice(0,match.index);
      const ad=adjunct.exec(prefix);
      if(!ad)return false;
      const binding=prefix.slice(0,ad.index).trim().split(/[,;]|\band\b/u).at(-1);
      if(!binding||!intersects(frame.anchors,flatten(rooted(binding))))return false;
      const terms=tokens(binding);
      const finite=terms.filter(w=>!functionWord.has(w)&&/(?:ed|en|lt|ld|rn|wn|ht|ent)$/u.test(w)&&intersects(roots(w),v.verbs));
      if(finite.length!==1||intersects(frame.head,family(roots(finite[0]))))return false;
      if(terms.some(w=>w!==finite[0]&&intersects(roots(w),v.events)&&intersects(frame.head,roots(w))))return false;
      n++;
    }
  }
  return n>0;
}
