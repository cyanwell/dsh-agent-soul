import { pathToFileURL } from 'node:url';
import { canonical, cli, hash } from './io.mjs';
import { extractTemporalQuerySpec } from '../../src/db/echo-temporal.mjs';
import { fuseHybridCandidates, INTENT_WEIGHTS, evaluateCragGate } from '../../src/db/echo-hybrid-search.mjs';
import { signedEdgeRerank } from '../../src/db/echo-signed-rerank.mjs';

const NOW = Date.UTC(2025, 0, 15, 12);
const CORPUS = Object.freeze([
  { id: 'renewal-a-old', source: 'fixture-a', text: 'Project renewal budget was 40 units.', eventAt: '2024-03-01T12:00:00Z', recordedAt: '2024-03-01T12:01:00Z', supersededBy: 'renewal-z-new', tags: ['fact', 'temporal'] },
  { id: 'renewal-z-new', source: 'fixture-a', text: 'Project renewal budget is 55 units.', eventAt: '2024-03-01T12:00:00Z', recordedAt: '2024-04-01T09:00:00Z', supersedesId: 'renewal-a-old', tags: ['fact', 'temporal'] },
  { id: 'launch', source: 'fixture-b', text: 'The launch moved to 2024-04-12 after review.', eventAt: '2024-04-12T10:00:00Z', recordedAt: '2024-04-12T10:01:00Z', tags: ['fact', 'temporal'] },
  { id: 'english', source: 'fixture-c', text: 'The cache uses a deterministic two stage lookup.', eventAt: '2024-06-05T08:00:00Z', recordedAt: '2024-06-05T08:01:00Z', tags: ['english', 'multihop'] },
  { id: 'bilingual', source: 'fixture-d', text: '索引映射到 cache，cache 由 loader 初始化。', eventAt: '2024-06-06T08:00:00Z', recordedAt: '2024-06-06T08:01:00Z', tags: ['bilingual', 'multihop'] },
  { id: 'noise', source: 'fixture-e', text: 'A generic note about ordinary daily work.', eventAt: '2023-01-01T00:00:00Z', recordedAt: '2023-01-01T00:01:00Z', tags: ['noise'] },
]);
const QUERIES = Object.freeze([
  { id: 'fact-recall', query: 'Current project renewal budget value?', relevant: ['renewal-z-new'], stale: ['renewal-a-old'] },
  { id: 'historical', query: 'What was the project renewal budget on 2024-03-01?', relevant: ['renewal-a-old', 'renewal-z-new'], stale: [] },
  { id: 'launch-date', query: 'When was the launch moved on 2024-04-12?', relevant: ['launch'], stale: [] },
  { id: 'english-hop', query: 'Which lookup is deterministic and what initializes it?', relevant: ['english'], stale: [] },
  { id: 'bilingual-hop', query: '索引映射到什么，谁负责初始化？', relevant: ['bilingual'], stale: [] },
  { id: 'negative', query: 'What is the confirmed quantum telescope calibration?', relevant: [], stale: [] },
]);
const ARMS = Object.freeze(['full_v422', 'no_bitemporal_conflict', 'no_signed_rerank', 'lexical_baseline']);

function tokens(text) { return String(text).toLowerCase().match(/[\p{L}\p{N}]+/gu) || []; }
function lexicalScore(query, text) {
  const q = new Set(tokens(query));
  if (!q.size) return 0;
  const d = new Set(tokens(text));
  let overlap = 0;
  for (const token of q) if (d.has(token)) overlap++;
  return overlap / q.size;
}
function percentile(values, p) {
  if (!values.length) return null;
  const sorted = [...values].sort((a, b) => a - b);
  return Number(sorted[Math.min(sorted.length - 1, Math.ceil(p * sorted.length) - 1)].toFixed(4));
}
function avg(values) { return values.length ? Number((values.reduce((a, b) => a + b, 0) / values.length).toFixed(6)) : null; }
function candidateSet(corpus, query) {
  return corpus.map((doc) => ({
    key: doc.id, id: doc.id, echoSourceId: doc.source, text: doc.text,
    eventAt: doc.eventAt, recordedAt: doc.recordedAt, supersedesId: doc.supersedesId,
    supersededBy: doc.supersededBy, score: lexicalScore(query, doc.text),
    overlap: { lexicalCoverage: lexicalScore(query, doc.text), weightedLexicalCoverage: lexicalScore(query, doc.text), exactSymbolCoverage: 0, onlyGenericHits: false },
  })).sort((a, b) => b.score - a.score || a.id.localeCompare(b.id));
}
function signedEdges(candidates) {
  const bySourceId = new Map(candidates.map((c, idx) => [`${c.echoSourceId}\u0000${c.id}`, idx]));
  const edges = [];
  candidates.forEach((newer, fromIdx) => {
    if (!newer.supersedesId || newer.mutability === 'append_only') return;
    const toIdx = bySourceId.get(`${newer.echoSourceId}\u0000${newer.supersedesId}`);
    if (toIdx !== undefined && candidates[toIdx].mutability !== 'append_only') edges.push({ fromIdx, toIdx, polarity: -1, weight: 1 });
  });
  return edges;
}
function retrieve(corpus, query, arm) {
  const candidates = candidateSet(corpus, query.query);
  if (arm === 'lexical_baseline') return { candidates: candidates.filter(c => c.score > 0), abstained: !candidates.some(c => c.score > 0) };
  const querySpec = extractTemporalQuerySpec(query.query, NOW);
  const intent = { query: query.query, hasExactSymbols: false, exactSymbols: [], weakSymbols: [], hasNegation: false, temporalBias: querySpec.direction === 'latest' ? 'latest' : null, hasTemporal: querySpec.hasTemporal, weights: INTENT_WEIGHTS.balanced };
  const ftsItems = candidates.filter(c => c.score > 0).map((c) => ({ ...c, bm25: -c.score, channelScore: c.score }));
  const fused = fuseHybridCandidates({
    ftsItems, weights: INTENT_WEIGHTS.balanced, intent, query: query.query,
    temporalSpec: querySpec,
    enableBitemporalConflictProvenance: arm !== 'no_bitemporal_conflict',
    selectionLimit: corpus.length,
  });
  const signedOn = arm !== 'no_signed_rerank';
  const edges = signedOn ? signedEdges(fused) : [];
  let ranked = fused;
  if (edges.length) ranked = signedEdgeRerank(fused.map(c => ({ ...c, baseScore: c.score })), edges).items;
  const gate = evaluateCragGate({ query: query.query, candidates: ranked });
  return { candidates: ranked, abstained: gate.abstained };
}

export function runEchoAblation({ corpus = CORPUS, queries = QUERIES, measureLatency = false } = {}) {
  const frozenCorpus = [...corpus].map(x => ({ ...x })).sort((a, b) => String(a.id).localeCompare(String(b.id)));
  const frozenQueries = [...queries].map(x => ({ ...x })).sort((a, b) => String(a.id).localeCompare(String(b.id)));
  const arms = {};
  const validQueryIds = frozenQueries.map(q => q.id);
  const allRuns = Object.fromEntries(ARMS.map(arm => [arm, []]));
  for (const arm of ARMS) {
    for (const query of frozenQueries) {
      const start = measureLatency ? performance.now() : null;
      const result = retrieve(frozenCorpus, query, arm);
      const elapsed = start === null ? null : Number((performance.now() - start).toFixed(4));
      const ids = result.candidates.map(c => c.id ?? c.key);
      allRuns[arm].push({ query, result, ids, elapsed });
    }
    const runs = allRuns[arm];
    const recall = (k) => avg(runs.filter(r => r.query.relevant.length).map(r => r.ids.slice(0, k).some(id => r.query.relevant.includes(id)) ? 1 : 0));
    const reciprocal = runs.filter(r => r.query.relevant.length).map(r => { const rank = r.ids.findIndex(id => r.query.relevant.includes(id)); return rank < 0 || rank >= 10 ? 0 : 1 / (rank + 1); });
    const staleCases = runs.filter(r => r.query.stale.length);
    const staleSuppression = staleCases.map(r => {
      const relevantRank = Math.min(...r.ids.map((id, i) => r.query.relevant.includes(id) ? i : Infinity));
      const staleRank = Math.min(...r.ids.map((id, i) => r.query.stale.includes(id) ? i : Infinity));
      return Number.isFinite(relevantRank) && (!Number.isFinite(staleRank) || relevantRank < staleRank) ? 1 : 0;
    });
    const negative = runs.filter(r => !r.query.relevant.length);
    const provenanceCases = runs.flatMap(r => extractTemporalQuerySpec(r.query.query, NOW).hasTemporal ? r.result.candidates : []);
    const elapsed = runs.map(r => r.elapsed).filter(Number.isFinite);
    arms[arm] = {
      validQueryIds,
      recallAt1: recall(1), recallAt5: recall(5), mrrAt10: avg(reciprocal),
      staleFactSuppression: avg(staleSuppression),
      abstainAccuracy: negative.length ? avg(negative.map(r => r.result.abstained ? 1 : 0)) : null,
      provenanceCompleteness: provenanceCases.length ? Number((provenanceCases.filter(c => c.temporalProvenance && Number.isFinite(c.temporalProvenance.delta) && Array.isArray(c.temporalProvenance.conflictCandidateIds)).length / provenanceCases.length).toFixed(6)) : null,
      p50LatencyMs: percentile(elapsed, 0.5), p95LatencyMs: percentile(elapsed, 0.95),
    };
  }
  const baseline = arms.full_v422;
  const comparisonMetrics = ['recallAt1', 'recallAt5', 'mrrAt10', 'staleFactSuppression', 'abstainAccuracy', 'provenanceCompleteness', 'p50LatencyMs', 'p95LatencyMs'];
  const deltas = Object.fromEntries(ARMS.filter(a => a !== 'full_v422').map(arm => [arm, Object.fromEntries(comparisonMetrics.map(metric => [metric, arms[arm][metric] == null || baseline[metric] == null ? null : Number((arms[arm][metric] - baseline[metric]).toFixed(6))]))]));
  const config = { seed: 422, nowMs: NOW, armNames: ARMS, temporalBoostMax: 0.04, temporalPenaltyMax: 0.08, measureLatency };
  const canonicalCorpus = canonical(frozenCorpus);
  const canonicalQueries = canonical(frozenQueries);
  const report = {
    schemaVersion: 'echo-ablation-v422-1',
    fingerprints: { corpusHash: hash(canonicalCorpus), querySetHash: hash(canonicalQueries), configHash: hash(canonical(config)) },
    config,
    validQueryIds,
    arms,
    deltas,
    methodology: { corpusItems: frozenCorpus.length, queryCount: frozenQueries.length, retrievalEngine: 'fuseHybridCandidates + signedEdgeRerank + evaluateCragGate', fixedQueryOrder: true, timingsMeasured: measureLatency },
  };
  return report;
}

export { CORPUS as ECHO_ABLATION_CORPUS, QUERIES as ECHO_ABLATION_QUERIES };

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  cli(() => process.stdout.write(JSON.stringify(runEchoAblation({ measureLatency: true }), null, 2) + '\n'));
}
