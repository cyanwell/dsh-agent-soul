// Exact, bounded attribution checks for labeled transcripts. Raw names and
// text stay in the request. Only support ratios leave this module.
import {extractContentTerms} from './echo-information-inheritance.mjs';
import {normalizeEnglishStemLite} from '../db/echo-adaptive-fusion.mjs';

const HEADER = /^(?:\[[^\]\n]{1,64}\]\s*){0,3}([\p{L}][\p{L}\p{N}_-]{0,31})(?:\s*\(#[\d-]+\))?\s*[:：]\s*(\S.*)$/u;
const SELF = /(?:\b(?:i|my|mine)\b|我(?:的|在|曾|当|上|养|买|说|想|用|有|喜欢|不喜欢|去|去过|定|订|打算|哪|把|最|让|找|改|之前|什么时候))/iu;
const EXTERNAL = /(?:\b(?:you|recommend|suggest|example|should|would|could|might|both|together|we)\b|你|我们|咱们|他们|大家|建议|假设|双方|如果|应该|对比)/iu;
const OTHER_CLAIM = /(?:\b(?:i|my|mine|me)\b|我(?!们)|本人)/iu;
const SECOND = /(?:\byou(?:r|rs)?\b|你(?!们)|您)/iu;
const USER = /^(?:user|human|用户|提问者)$/iu;
const SYSTEM = /^(?:assistant|ai|system|tool|developer|助手|助理|系统|工具)$/iu;
const QUESTION = /\b(?:what|which|who|when|where|why|how|whose|whom)\b|哪|什么|谁|怎么|多少|几|吗|[？?]/iu;
const OMIT = new Set('what which who when where why how whose whom much many often long time year day week month last next one two three four five any type favorite first name recently yesterday photo picture shown use used show describe 哪个 什么 哪种 多少 之前 到底'.split(' '));
const word = t=>normalizeEnglishStemLite(t).toLowerCase().replace(/[’']s$/,'');
const normalize = s=>String(s||'').normalize('NFKC').trim().toLowerCase();
const textOf = doc=>typeof doc==='string'?doc:String(doc?.text || doc?.hitWindowText || doc?.snippet || '');

function transcript(doc) {
  const original = textOf(doc).slice(0,4096);
  const turns = [];
  if (/[:：]/.test(original)) {
    for (const line of original.split(/\r?\n/,64)) {
      const hit=HEADER.exec(line.trim());
      if (hit) turns.push({label:normalize(hit[1]),body:hit[2]});
    }
  }
  // A solitary "title: value" isn't a dialogue. Trusted per-record metadata
  // is useful for the first-person case even without embedded speaker labels.
  if (turns.length>=2 && new Set(turns.map(t=>t.label)).size>=2) return turns;
  if (doc?.role && (USER.test(doc.role) || SYSTEM.test(doc.role))) return [{label:normalize(doc.role),body:original}];
  return [];
}

function actorFor(text, participants) {
  const speakers = [...participants].filter(label=>!SYSTEM.test(label) && !USER.test(label));
  const names = speakers.filter(name=>{
    if (/[\p{Script=Han}]/u.test(name)) return name.length>=2 && text.includes(name);
    const start=text.indexOf(name);
    return name.length>=2 && start!==-1 && !/[a-z0-9]/.test(text[start-1]||'') && !/[a-z0-9]/.test(text[start+name.length]||'');
  });
  if (names.length===1 && !SELF.test(text)) {
    const name=names[0], at=text.indexOf(name);
    // Avoid transferring verbs from an object ("gift for Pat") to the subject.
    if (/\b(?:to|for|with|from|about|of|by|saw|meet|met|tell|told|give|gave|ask|asked)\s*$/iu.test(text.slice(0,at))
        && !/^['’]s\b/u.test(text.slice(at+name.length))) return null;
    return {name,self:false};
  }
  if (!names.length && SELF.test(text) && !EXTERNAL.test(text)) {
    const name=[...participants].find(x=>USER.test(x));
    if (name) return {name,self:true};
  }
  return null;
}

export function speakerEvidence(query, docs) {
  const text=normalize(query).slice(0,1024);
  if (!QUESTION.test(text) || EXTERNAL.test(text)) return [];
  const groups=docs.map(transcript);
  const participants=new Set(groups.flat().map(t=>t.label));
  if (participants.size<2) return [];
  const actor=actorFor(text,participants);
  if (!actor) return [];
  const topic=text.replaceAll(actor.name,' ').replace(/['’]s\b/g,' ')
    .replace(/(什么|哪个|哪些|哪里|多少|怎么|最喜欢的|喜欢的|我的|以前|的是|谁的|最近)/gu,' ');
  const tokens=[...new Set(extractContentTerms(topic).filter(t=>!OMIT.has(t)).map(word).filter(t=>!OMIT.has(t)&&t.length>=2))].slice(0,28);
  if (!tokens.length) return [];
  return groups.map(turns=>{
    if (!turns.length) return null;
    const own=new Set(), rival=new Set();
    // Separate questions to the listener from claims by the speaker, even
    // when they occur on the same line of a transcript.
    const clauses=turns.flatMap(t=>t.body.split(/(?<=[.?!。？！])\s*/u,18)
      .map(body=>({label:t.label,body})));
    for (const {label,body} of clauses) {
      const mine=actor.self ? USER.test(label) : actor.name===label;
      const first=OTHER_CLAIM.test(body), second=SECOND.test(body);
      const explicitOther=normalize(body).includes(actor.name);
      // A question to the other participant is not a self-assertion.
      const otherLine=!actor.self && !SYSTEM.test(label) && (mine ? second&&!first : first&&!second&&!explicitOther);
      const ownLine=mine ? (actor.self || first&&!second) : !actor.self && !first && (explicitOther || second);
      if (/[?？]\s*$/u.test(body) && !actor.self) continue;
      if (!ownLine && !otherLine) continue;
      const terms=new Set(extractContentTerms(normalize(body)).map(word));
      for (const t of tokens) {
        if (!terms.has(t) && !(/[\p{Script=Han}]/u.test(t) && body.includes(t))) continue;
        if (ownLine) own.add(t);
        if (otherLine) rival.add(t);
      }
    }
    const direct=own.size/tokens.length;
    const competing=rival.size/tokens.length;
    return {direct,competing,matched:own.size,opposed:rival.size,self:actor.self};
  });
}

// Only explicit, topic-specific statements by a different participant can
// veto delivery. A weak name match alone is never the basis for a veto.
export function conflictingSpeaker(signals) {
  const seen=signals.filter(Boolean);
  if (!seen.length || seen.some(s=>s.self)) return false;
  const best = Math.max(...seen.map(s=>s.direct));
  return best===0 && seen.some(s=> s.competing>=.4 && s.opposed>0);
}
