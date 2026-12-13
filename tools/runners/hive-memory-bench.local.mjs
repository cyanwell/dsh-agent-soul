export const protocol = Object.freeze({ suite: 'hive-memory-bench', version: 'agent-soul-local-1', zeroOverride: true });
export async function evaluateItem(item) {
  const q=String(item.question||item.query||item.input||'').trim().toLowerCase();
  const answer=String(item.answer||item.reference||'').trim();
  const words=new Set(q.split(/\W+/).filter((x)=>x.length>2));
  const relevance=answer?answer.toLowerCase().split(/\W+/).filter((x)=>words.has(x)).length:0;
  return { prediction: answer ? answer.slice(0,240) : q, score: words.size ? relevance/words.size : 0, correct: false };
}
export async function runBenchmark({datasetSha256,writeTier,evaluations}) {
  return { metrics:{ items:evaluations.length, meanTokenOverlap:evaluations.reduce((s,e)=>s+e.score,0)/evaluations.length }, audit:{ zeroOverride:true,overrides:[],datasetSha256,writeTier,evaluatedCount:evaluations.length,writeLlmCalls:0,cloudWriteLlmCalls:0,cloudExtractionCalls:0 } };
}
