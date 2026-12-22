const ASK = /(?:谁|什么|为何|为什么|怎么|如何|哪里|什么时候|是否|是不是|有没有|能否|几|多少|哪一个|哪一项)/gu;
const FRAME = /(?:请问|告诉我|帮我|记得吗|你还记得|我想知道|能不能|请帮忙)/gu;
const words = s => [...String(s ?? '').normalize('NFKC').matchAll(/[\p{Script=Han}]{2,}|[\p{L}\p{N}_-]+/gu)].map(x => x[0]);
const trigrams = s => { const a=[...String(s).replace(/\s/gu,'')]; const out=[]; for(let i=0;i+2<a.length;i++) out.push(a.slice(i,i+3).join('')); return [...new Set(out)]; };

export function extractChineseExpansionGrams(query) {
  const q = String(query ?? '').normalize('NFKC');
  const ask = new Set(q.match(ASK) ?? []);
  const frame = new Set(q.match(FRAME) ?? []);
  const entities = words(q).filter(w => [...w].length === 2 && !ask.has(w) && !frame.has(w));
  const grams = trigrams(q).filter(g => !ask.has(g) && !frame.has(g));
  const hasChinese = /\p{Script=Han}/u.test(q);
  return { query: q, entities, grams, hasChinese };
}

export function expandChineseLexical(query, documents, { enabled = false, exactTermCount = 0, minExactTerms = 5, minCoverage = .2, maxAdd = 10 } = {}) {
  if (!enabled || [...String(query)].length < 3 || exactTermCount >= minExactTerms) return { added: [], coverage: 0, enabled: Boolean(enabled) };
  const { entities, grams } = extractChineseExpansionGrams(query);
  const docs=Array.isArray(documents)?documents:[]; const scored=[];
  for (const d of docs) {
    const text=String(d?.text ?? d?.body ?? ''); const matched=grams.filter(g=>text.includes(g));
    const coverage=grams.length?matched.length/grams.length:0;
    const entityHit=entities.some(e=>text.includes(e));
    if (coverage < minCoverage || (entities.length && !entityHit)) continue;
    scored.push({ document:d, coverage, score:coverage + (entityHit ? 0.2 : 0), matched });
  }
  scored.sort((a,b)=>b.score-a.score);
  return { added: scored.slice(0,Math.max(0,Math.min(10,maxAdd))), coverage: scored[0]?.coverage ?? 0, enabled:true };
}

export function lexicalExpandEnabled(option, env = process.env) { return option === true || (option == null && env.AGENT_SOUL_ECHO_LEXICAL_EXPAND === '1'); }
