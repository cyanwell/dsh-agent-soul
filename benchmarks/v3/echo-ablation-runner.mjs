import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { canonical, cli, hash } from './io.mjs';
import { extractTemporalQuerySpec } from '../../src/db/echo-temporal.mjs';
import {
  fuseHybridCandidates,
  INTENT_WEIGHTS,
  evaluateCragGate,
  classifyQueryIntent,
  evaluateTextOverlap,
} from '../../src/db/echo-hybrid-search.mjs';
import {
  signedEdgeRerank,
  buildExactSupersedeEdges,
  linearizeExactSupersessionOrder,
} from '../../src/db/echo-signed-rerank.mjs';
import { buildIsotropyFrame } from '../../src/db/echo-isotropy.mjs';
import {
  selfDrivingRelationalRerank,
  pacBayesPairedUpperBound,
  buildNormalizedLaplacianCSR,
  precomputeChebyshevHeatCoefficients,
  chebyshevHeatKernelDiffuse,
  projectUnitSoftWhiteDirection,
} from '../../src/db/echo-math-kernel.mjs';
import {
  buildRelationalKernel as buildV43OperatorKernel,
  iterateNonBacktrackingBP,
  scoreEvidenceCandidates,
  buildEvidenceBundles,
} from '../../src/db/echo-relational-operator.mjs';
import { packMemoryCandidatesForContext } from '../../src/agent/context-manager.mjs';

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
    adaptiveFusion: false,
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

// ============================================================================
// ECHO v4.3 Five-Arm Offline Ablation & PAC-Bayes-kl Promotion Gate
// ============================================================================

const RUNNER_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(RUNNER_DIR, '..', '..');
const DEFAULT_GOLDEN80_PATH = path.join(REPO_ROOT, 'test', 'fixtures', 'echo-golden-benchmark.json');
const DEFAULT_HIVE_DIR = path.resolve(REPO_ROOT, '..', 'bench', 'hive-memory-bench-main');

export const V43_FIVE_ARMS = Object.freeze([
  'v42_baseline',
  'raw_three_eq',
  'v43_1hop_no_heat',
  'v43_3hop_banach',
  'v43_full',
]);

const V43_DEFAULT_NOW_MS = Date.UTC(2026, 11, 10, 0, 0, 0);
const V43_BENCH_DIM = 128;
const V43_NEG_DOC_RE = /(不要|禁止|严禁|绝对不能|绝不允许|不允许|绝不|不可|不得|切勿|不应|禁令|红线|拒绝写入|拦截|中止事务)/;
const V43_QUOTED_ENTITY_RE = /[“"「『]([^”"」』]{2,24})[”"」』]/g;
const V43_ZH_STOP_RE = /(?:现在|目前|当前|最新|之前|以前|曾经|原来|请问|帮我|查一下|查下|找一下|找下|看看|告诉我|什么|怎么|如何|为什么|哪儿|哪里|哪个|哪些|是否|能不能|可以|一下|已经|就是|还是|或者|以及|因为|所以|如果|但是|而且|并且|关于|针对|[的了吗呢吧啊哦嘛呀么])+/g;
const V43_EN_STOP = new Set([
  'the', 'a', 'an', 'is', 'are', 'was', 'were', 'be', 'been', 'being',
  'to', 'of', 'in', 'on', 'at', 'for', 'with', 'by', 'from', 'about',
  'as', 'into', 'how', 'what', 'which', 'who', 'when', 'where', 'why',
  'this', 'that', 'these', 'those', 'it', 'its', 'and', 'or', 'if', 'then',
]);
const V43_DEV_TOPICS = Object.freeze([
  '日志', '报错', '配置', '修改', '界面', '加载', '数据库', '索引', '排查',
  '超时', '内存', '缓存', '流水线', '集群', '服务', '端口', '权限',
]);

function fnv1a32(str, seed = 2166136261) {
  let h = seed >>> 0;
  for (let i = 0; i < str.length; i += 1) {
    h ^= str.charCodeAt(i);
    h = Math.imul(h, 16777619) >>> 0;
  }
  return h;
}

function addHashedFeature(vec, key, weight) {
  const h1 = fnv1a32(key, 2166136261);
  const h2 = fnv1a32(key, 33554467);
  const i1 = h1 % vec.length;
  const i2 = h2 % vec.length;
  const s1 = (h1 & 1) === 0 ? 1 : -1;
  const s2 = (h2 & 1) === 0 ? 1 : -1;
  vec[i1] += s1 * weight;
  vec[i2] += s2 * weight * 0.5;
}

function l2NormalizeF32(vec) {
  let sq = 0;
  for (let i = 0; i < vec.length; i += 1) sq += vec[i] * vec[i];
  if (!(sq > 1e-12)) {
    const out = new Float32Array(vec.length);
    if (out.length > 0) out[0] = 1;
    return out;
  }
  const inv = 1 / Math.sqrt(sq);
  const out = new Float32Array(vec.length);
  for (let i = 0; i < vec.length; i += 1) out[i] = vec[i] * inv;
  return out;
}

function unitDot(a, b) {
  if (!a || !b || a.length !== b.length) return 0;
  let sum = 0;
  for (let i = 0; i < a.length; i += 1) sum += Number(a[i]) * Number(b[i]);
  return sum;
}

function extractCjkBigramsV43(text) {
  const src = String(text || '');
  const runs = src.match(/[\u4e00-\u9fff]{2,}/g) || [];
  const out = [];
  for (const run of runs) {
    for (let i = 0; i + 1 < run.length; i += 1) {
      out.push(run.slice(i, i + 2));
    }
  }
  return out;
}

function deterministicEmbed128(text, dim = V43_BENCH_DIM) {
  const vec = new Float32Array(dim);
  const src = String(text || '');
  for (const bg of extractCjkBigramsV43(src)) {
    const weight = V43_NEG_DOC_RE.test(bg) ? 0.08 : 1.0;
    addHashedFeature(vec, `zh:${bg}`, weight);
  }
  const asciiWords = src.toLowerCase().match(/[a-z0-9]+/g) || [];
  for (const w of asciiWords) {
    if (/^\d+$/.test(w)) {
      addHashedFeature(vec, 'num:generic', 0.25);
      continue;
    }
    if (w.length <= 2) continue;
    const stem = w.slice(0, Math.min(w.length, 5));
    addHashedFeature(vec, `en:${stem}`, 0.55);
    if (w.length >= 4) addHashedFeature(vec, `en3:${w.slice(0, 3)}`, 0.35);
  }
  for (const t of V43_DEV_TOPICS) {
    if (src.includes(t)) addHashedFeature(vec, `topic:${t}`, 0.85);
  }
  return l2NormalizeF32(vec);
}

function extractQuotedEntitiesV43(text) {
  const out = [];
  const src = String(text || '');
  V43_QUOTED_ENTITY_RE.lastIndex = 0;
  let m;
  while ((m = V43_QUOTED_ENTITY_RE.exec(src)) !== null) {
    const val = String(m[1] || '').trim();
    if (val) out.push(val);
  }
  return out;
}

function extractQueryUnitsV43(query, intent) {
  const raw = String(query || '').trim();
  const asciiWords = [];
  const asciiSeen = new Set();
  for (const m of raw.matchAll(/(?:[A-Za-z0-9_.-]|(?<=(?:\d\.?|\.\d)[eE])\+(?=\d))+/g)) {
    const tok = String(m[0] || '').replace(/^[.-]+|[.-]+$/g, '');
    const low = tok.toLowerCase();
    if (low.length < 2 || V43_EN_STOP.has(low) || asciiSeen.has(low)) continue;
    asciiSeen.add(low);
    asciiWords.push(low);
  }
  const zhCleaned = raw
    .replace(/[A-Za-z0-9_./:@#\-]+/g, ' ')
    .replace(/[^\p{L}\p{N}\s]+/gu, ' ')
    .replace(V43_ZH_STOP_RE, ' ');
  const zhSegments = [];
  const zhSegSeen = new Set();
  for (const seg of zhCleaned.split(/\s+/)) {
    const s = seg.trim();
    if (!s) continue;
    const chars = Array.from(s);
    if (chars.length >= 2 && !zhSegSeen.has(s)) {
      zhSegSeen.add(s);
      zhSegments.push(s);
    }
  }
  const zhBigrams = [];
  const bgSeen = new Set();
  for (const seg of zhSegments) {
    const chars = Array.from(seg);
    for (let i = 0; i + 1 < chars.length; i += 1) {
      const bg = chars[i] + chars[i + 1];
      if (!bgSeen.has(bg)) {
        bgSeen.add(bg);
        zhBigrams.push(bg);
      }
    }
  }
  if (zhBigrams.length === 0 && asciiWords.length === 0 && (intent?.exactSymbols || []).length === 0) {
    for (const bg of extractCjkBigramsV43(raw)) {
      if (!bgSeen.has(bg)) {
        bgSeen.add(bg);
        zhBigrams.push(bg);
      }
    }
  }
  return { asciiWords, zhSegments, zhBigrams };
}

function round6(v) {
  return Number.isFinite(v) ? Number(v.toFixed(6)) : null;
}

function resolveDocVector(doc, dim) {
  if (doc?.vector && Number.isSafeInteger(doc.vector.length) && doc.vector.length > 0) {
    return l2NormalizeF32(Float32Array.from(doc.vector, Number));
  }
  return deterministicEmbed128(doc?.text || '', dim);
}

function resolveQueryVector(queryObj, dim) {
  if (queryObj?.vector && Number.isSafeInteger(queryObj.vector.length) && queryObj.vector.length > 0) {
    return l2NormalizeF32(Float32Array.from(queryObj.vector, Number));
  }
  return deterministicEmbed128(queryObj?.query || '', dim);
}

function normalizeDataset({
  name = 'custom',
  sourceId = 'v43-ablation-src',
  documents = [],
  supersedes = [],
  graphEdges = [],
  queries = [],
  nowMs = V43_DEFAULT_NOW_MS,
  meta = {},
}) {
  const docs = documents.map((d, idx) => {
    const id = String(d.id ?? d.docId ?? `doc-${idx}`);
    const sessionId = d.sessionId != null && String(d.sessionId).trim()
      ? String(d.sessionId).trim()
      : (d.session != null && String(d.session).trim() ? String(d.session).trim() : (d.kind === 'mo_ledger' ? 'mo' : `sess-${id}`));
    const t = d.t || d.recordedAt || d.eventAt || new Date(nowMs).toISOString();
    const kind = d.kind === 'mo_ledger' || d.sourceKind === 'mo' ? 'mo_ledger' : 'echo_word';
    return {
      id,
      key: id,
      ptr: d.ptr || (kind === 'mo_ledger' ? `墨:${idx + 1}` : `log:${sessionId}#seq=${d.seq ?? idx + 1}`),
      echoSourceId: String(d.echoSourceId ?? d.sourceId ?? sourceId),
      sessionId,
      session: sessionId,
      seq: Number.isInteger(d.seq) ? d.seq : idx + 1,
      t,
      eventAt: d.eventAt || t,
      recordedAt: d.recordedAt || t,
      kind,
      mutability: d.mutability || null,
      appendOnly: d.appendOnly === true || d.mutability === 'append_only',
      isHardConstraint: Boolean(d.isHardConstraint),
      tags: Array.isArray(d.tags) ? d.tags.map(String) : [],
      text: String(d.text ?? ''),
      vector: d.vector ?? null,
      rowId: kind === 'mo_ledger' ? (d.rowId ?? (idx + 1)) : null,
      supersedesId: d.supersedesId ?? null,
      supersededBy: d.supersededBy ?? null,
    };
  }).sort((a, b) => a.id.localeCompare(b.id));

  const docById = new Map(docs.map((d) => [d.id, d]));

  const normSupersedes = [];
  const seenSup = new Set();
  for (const s of supersedes || []) {
    if (!s) continue;
    const newerId = String(s.newerId ?? s.newId ?? s.fromId ?? '').trim();
    const olderId = String(s.olderId ?? s.oldId ?? s.toId ?? '').trim();
    if (!newerId || !olderId || newerId === olderId) continue;
    if (!docById.has(newerId) || !docById.has(olderId)) continue;
    const pk = `${newerId}->${olderId}`;
    if (seenSup.has(pk)) continue;
    seenSup.add(pk);
    normSupersedes.push({
      id: String(s.id ?? pk),
      newerId,
      olderId,
      effectiveAt: s.effectiveAt || null,
      weight: Number.isFinite(Number(s.weight)) && Number(s.weight) > 0 ? Number(s.weight) : 1.0,
    });
  }
  for (const d of docs) {
    if (d.supersedesId && docById.has(String(d.supersedesId))) {
      const pk = `${d.id}->${d.supersedesId}`;
      if (!seenSup.has(pk)) {
        seenSup.add(pk);
        normSupersedes.push({ id: pk, newerId: d.id, olderId: String(d.supersedesId), effectiveAt: d.t, weight: 1.0 });
      }
    }
    if (d.supersededBy && docById.has(String(d.supersededBy))) {
      const pk = `${d.supersededBy}->${d.id}`;
      if (!seenSup.has(pk)) {
        seenSup.add(pk);
        normSupersedes.push({ id: pk, newerId: String(d.supersededBy), olderId: d.id, effectiveAt: d.t, weight: 1.0 });
      }
    }
  }
  normSupersedes.sort((a, b) => a.newerId.localeCompare(b.newerId) || a.olderId.localeCompare(b.olderId));

  // Attach explicit supersedes metadata onto doc objects for signedEdgeRerank & fuseHybridCandidates
  for (const s of normSupersedes) {
    const newer = docById.get(s.newerId);
    const older = docById.get(s.olderId);
    if (newer && !newer.supersedesId) newer.supersedesId = s.olderId;
    if (older) older.supersededBy = s.newerId;
  }

  const normEdges = [];
  const seenEdge = new Set();
  for (const e of graphEdges || []) {
    if (!e || typeof e !== 'object') continue;
    if (e.polarity === -1 || e.kind === 'supersedes' || e.kind === 'conflict_supersede') continue;
    const fromId = String(e.srcId ?? e.fromId ?? e.from ?? e.source ?? '').trim();
    const toId = String(e.dstId ?? e.toId ?? e.to ?? e.target ?? '').trim();
    if (!fromId || !toId || fromId === toId) continue;
    if (!docById.has(fromId) || !docById.has(toId)) continue;
    const weight = Number.isFinite(Number(e.weight ?? e.confidence)) && Number(e.weight ?? e.confidence) > 0
      ? Number(e.weight ?? e.confidence)
      : 1.0;
    const ek = `${fromId}->${toId}:${e.kind || 'rel'}`;
    if (seenEdge.has(ek)) continue;
    seenEdge.add(ek);
    normEdges.push({
      id: String(e.id ?? ek),
      fromId,
      toId,
      kind: String(e.kind || 'co_entity'),
      polarity: 1,
      weight,
      confidence: Math.min(1, weight),
    });
  }
  normEdges.sort((a, b) => a.fromId.localeCompare(b.fromId) || a.toId.localeCompare(b.toId) || a.id.localeCompare(b.id));

  const normQueries = (queries || []).map((q, idx) => {
    const id = String(q.id ?? q.qid ?? `Q-${idx + 1}`);
    const queryText = String(q.query ?? q.question ?? '').trim();
    const expectedIds = Array.from(new Set(
      (Array.isArray(q.expectedIds) ? q.expectedIds : (Array.isArray(q.relevant) ? q.relevant : []))
        .map(String)
        .filter((x) => docById.has(x)),
    ));
    const forbiddenStaleIds = Array.from(new Set(
      (Array.isArray(q.forbiddenStaleIds) ? q.forbiddenStaleIds : (Array.isArray(q.stale) ? q.stale : []))
        .map(String)
        .filter((x) => docById.has(x)),
    ));
    const bridgeDocIds = Array.from(new Set(
      (Array.isArray(q.bridgeDocIds) ? q.bridgeDocIds : [])
        .map(String)
        .filter((x) => docById.has(x)),
    ));
    const shouldAbstain = q.shouldAbstain === true || expectedIds.length === 0;
    const category = String(q.category || (shouldAbstain ? 'negative_abstain' : (forbiddenStaleIds.length > 0 ? 'stale_fact_override' : 'general')));
    const isHardConstraint = Boolean(
      q.isHardConstraint === true
      || category === 'negation_constraint'
      || expectedIds.some((eid) => docById.get(eid)?.isHardConstraint),
    );
    // Resolve authoritative sessionId for zero-leak grouping
    let sessionId = q.sessionId != null && String(q.sessionId).trim() ? String(q.sessionId).trim() : null;
    if (!sessionId) {
      const refSessions = expectedIds.map((eid) => docById.get(eid)?.sessionId).filter(Boolean).sort();
      if (refSessions.length > 0) {
        sessionId = refSessions[0];
      } else {
        sessionId = `__negative__:${id}`;
      }
    }
    return {
      id,
      query: queryText,
      category,
      sessionId,
      expectedIds,
      forbiddenStaleIds,
      bridgeDocIds,
      shouldAbstain,
      isHardConstraint,
      vector: q.vector ?? null,
    };
  }).sort((a, b) => a.id.localeCompare(b.id));

  // Mark expected docs of hard-constraint queries as hard constraints for packer verification
  for (const q of normQueries) {
    if (q.isHardConstraint) {
      for (const eid of q.expectedIds) {
        const doc = docById.get(eid);
        if (doc) doc.isHardConstraint = true;
      }
    }
  }

  return {
    name,
    sourceId,
    nowMs,
    documents: docs,
    docById,
    supersedes: normSupersedes,
    graphEdges: normEdges,
    queries: normQueries,
    meta,
  };
}

function loadGolden80Dataset(fixturePath = DEFAULT_GOLDEN80_PATH) {
  const abs = path.resolve(fixturePath);
  const raw = JSON.parse(fs.readFileSync(abs, 'utf8').replace(/^\uFEFF/, ''));
  const words = Array.isArray(raw?.corpus?.words) ? raw.corpus.words : [];
  const moLedger = Array.isArray(raw?.corpus?.moLedger) ? raw.corpus.moLedger : [];
  const supersedes = Array.isArray(raw?.corpus?.supersedes) ? raw.corpus.supersedes : [];
  const graphEdges = Array.isArray(raw?.corpus?.graphEdges) ? raw.corpus.graphEdges : [];
  const queries = Array.isArray(raw?.queries) ? raw.queries : [];

  const documents = [
    ...words.map((w) => ({
      id: w.id,
      sessionId: w.sessionId,
      seq: w.seq,
      t: w.t,
      kind: 'echo_word',
      text: w.text,
      tags: w.tags || [],
      isHardConstraint: Array.isArray(w.tags) && w.tags.includes('negation_constraint'),
    })),
    ...moLedger.map((m, idx) => ({
      id: m.id,
      sessionId: 'mo',
      seq: idx + 1,
      rowId: idx + 1,
      t: m.t,
      kind: 'mo_ledger',
      text: m.text,
      tags: m.tags || [],
    })),
  ];

  return normalizeDataset({
    name: 'golden80',
    sourceId: 'echo-golden80-src',
    documents,
    supersedes,
    graphEdges,
    queries,
    nowMs: V43_DEFAULT_NOW_MS,
    meta: {
      fixturePath: abs,
      wordsCount: words.length,
      moLedgerCount: moLedger.length,
      supersedesCount: supersedes.length,
      graphEdgesCount: graphEdges.length,
      queriesCount: queries.length,
    },
  });
}

function parseHiveCardYaml(content) {
  const lines = String(content || '').replace(/\r\n/g, '\n').split('\n');
  let qid = null;
  let kind = null;
  let question = null;
  const evidences = [];
  let inEvidenceSection = false;
  let curEv = null;

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('#')) continue;

    if (!line.startsWith(' ') && !line.startsWith('-')) {
      if (curEv && (curEv.cid || curEv.quote)) {
        evidences.push(curEv);
        curEv = null;
      }
      const colonIdx = line.indexOf(':');
      if (colonIdx > 0) {
        const key = line.slice(0, colonIdx).trim();
        const val = line.slice(colonIdx + 1).trim().replace(/^['"]|['"]$/g, '');
        inEvidenceSection = (key === 'evidence_pool' || key === 'supporting_evidence');
        if (key === 'qid' && val) qid = val;
        else if (key === 'kind' && val) kind = val;
        else if (key === 'question' && val) question = val;
      }
      continue;
    }

    if (inEvidenceSection) {
      const mStart = /^-\s*cid:\s*(.+)$/.exec(trimmed);
      if (mStart) {
        if (curEv && (curEv.cid || curEv.quote)) evidences.push(curEv);
        curEv = { cid: mStart[1].trim().replace(/^['"]|['"]$/g, ''), quote: '', weight: 'primary' };
        continue;
      }
      if (trimmed.startsWith('- ')) {
        if (curEv && (curEv.cid || curEv.quote)) evidences.push(curEv);
        curEv = { cid: '', quote: '', weight: 'primary' };
      }
      if (curEv) {
        const mCid = /^cid:\s*(.+)$/.exec(trimmed);
        if (mCid) curEv.cid = mCid[1].trim().replace(/^['"]|['"]$/g, '');
        const mQuote = /^quote:\s*(.+)$/.exec(trimmed);
        if (mQuote) curEv.quote = mQuote[1].trim().replace(/^['"]|['"]$/g, '');
        const mWeight = /^weight:\s*(.+)$/.exec(trimmed);
        if (mWeight) curEv.weight = mWeight[1].trim().replace(/^['"]|['"]$/g, '');
      }
    }
  }
  if (curEv && (curEv.cid || curEv.quote)) evidences.push(curEv);
  return { qid, kind, question, evidences };
}

function loadHiveDataset(hiveDir = DEFAULT_HIVE_DIR) {
  const absDir = path.resolve(hiveDir);
  const corpusDir = path.join(absDir, 'corpus');
  const cardsDir = path.join(absDir, 'cards');
  if (!fs.existsSync(corpusDir) || !fs.existsSync(cardsDir)) {
    throw new Error(`Hive dataset directory incomplete or missing: ${absDir}`);
  }

  const unitFiles = fs.readdirSync(corpusDir)
    .filter((f) => /^u\d+\.json$/i.test(f))
    .sort();
  const documents = [];
  const graphEdges = [];
  const blocksByCid = new Map();
  let globalSeq = 0;

  for (const uf of unitFiles) {
    const unit = JSON.parse(fs.readFileSync(path.join(corpusDir, uf), 'utf8').replace(/^\uFEFF/, ''));
    const chapters = Array.isArray(unit.chapters) ? unit.chapters : [];
    for (const ch of chapters) {
      const cid = String(ch.cid || `${unit.unit_id}_c${ch.chapter_no}`);
      const paras = String(ch.text || '')
        .replace(/\r\n/g, '\n')
        .split(/\n{2,}/)
        .map((p) => p.trim())
        .filter((p) => p.length > 0);
      // Merge consecutive short paragraphs into deterministic ~240-char evidence blocks
      const chunks = [];
      let buf = '';
      for (const p of paras) {
        if (buf.length > 0 && buf.length + p.length + 1 > 260) {
          chunks.push(buf);
          buf = p;
        } else {
          buf = buf ? `${buf}\n${p}` : p;
        }
      }
      if (buf) chunks.push(buf);

      const chapterBlockIds = [];
      for (let idx = 0; idx < chunks.length; idx += 1) {
        globalSeq += 1;
        const id = `${cid}#p${String(idx + 1).padStart(2, '0')}`;
        const t = new Date(Date.UTC(2026, 0, 1) + globalSeq * 60000).toISOString();
        documents.push({
          id,
          sessionId: cid,
          seq: idx + 1,
          t,
          kind: 'echo_word',
          text: chunks[idx],
          tags: [String(unit.unit_id || 'hive'), cid],
        });
        chapterBlockIds.push(id);
        if (idx > 0) {
          const prevId = chapterBlockIds[idx - 1];
          graphEdges.push({ id: `adj:${prevId}->${id}`, srcId: prevId, dstId: id, kind: 'co_chapter', weight: 0.75 });
          graphEdges.push({ id: `adj:${id}->${prevId}`, srcId: id, dstId: prevId, kind: 'co_chapter', weight: 0.75 });
        }
      }
      blocksByCid.set(cid, chapterBlockIds.map((id, i) => ({ id, text: chunks[i] })));
    }
  }

  const cardFiles = fs.readdirSync(cardsDir)
    .filter((f) => /\.ya?ml$/i.test(f))
    .sort();
  const queries = [];
  let exactQuoteMatches = 0;
  let cidFallbackMatches = 0;

  for (const cf of cardFiles) {
    const parsed = parseHiveCardYaml(fs.readFileSync(path.join(cardsDir, cf), 'utf8').replace(/^\uFEFF/, ''));
    if (!parsed.qid || !parsed.question) continue;
    const expectedSet = new Set();
    let primaryCid = null;

    for (const ev of parsed.evidences) {
      const blocks = blocksByCid.get(ev.cid) || [];
      if (!primaryCid && ev.cid) primaryCid = ev.cid;
      if (blocks.length === 0) continue;
      const quote = String(ev.quote || '').trim();
      let matched = false;
      if (quote.length >= 4) {
        const needle = quote.slice(0, Math.min(quote.length, 18));
        for (const blk of blocks) {
          if (blk.text.includes(quote) || blk.text.includes(needle)) {
            expectedSet.add(blk.id);
            matched = true;
            exactQuoteMatches += 1;
          }
        }
      }
      if (!matched) {
        expectedSet.add(blocks[0].id);
        cidFallbackMatches += 1;
      }
    }

    if (expectedSet.size === 0) continue;
    queries.push({
      id: parsed.qid,
      query: parsed.question,
      category: parsed.kind || 'hive_qa',
      sessionId: primaryCid || `hive-${parsed.qid}`,
      expectedIds: Array.from(expectedSet),
      forbiddenStaleIds: [],
      shouldAbstain: false,
    });
  }

  return normalizeDataset({
    name: 'hive',
    sourceId: 'hive-memory-bench-src',
    documents,
    supersedes: [],
    graphEdges,
    queries,
    nowMs: V43_DEFAULT_NOW_MS,
    meta: {
      hiveDir: absDir,
      chapterCount: blocksByCid.size,
      blockCount: documents.length,
      cardCount: queries.length,
      exactQuoteMatches,
      cidFallbackMatches,
    },
  });
}

function loadJsonlDataset(jsonlPath) {
  const abs = path.resolve(jsonlPath);
  const lines = fs.readFileSync(abs, 'utf8').replace(/^\uFEFF/, '').split(/\r?\n/).filter((l) => l.trim().length > 0);
  const documents = [];
  const docIds = new Set();
  const supersedes = [];
  const graphEdges = [];
  const queries = [];

  const pushDoc = (d) => {
    if (!d || typeof d !== 'object') return;
    const id = String(d.id ?? d.docId ?? `doc-${documents.length + 1}`);
    if (docIds.has(id)) return;
    docIds.add(id);
    documents.push({ ...d, id });
  };

  for (let i = 0; i < lines.length; i += 1) {
    const rec = JSON.parse(lines[i]);
    if (!rec || typeof rec !== 'object') continue;
    const kind = String(rec.recordType ?? rec.record_type ?? rec.type ?? '').toLowerCase();
    if (kind === 'doc' || kind === 'document' || kind === 'corpus' || kind === 'word' || kind === 'memory') {
      pushDoc(rec);
      continue;
    }
    if (kind === 'edge' || kind === 'graphedge' || kind === 'graph_edge') {
      graphEdges.push(rec);
      continue;
    }
    if (kind === 'supersede' || kind === 'supersedes') {
      supersedes.push(rec);
      continue;
    }

    // Embedded per-query format (LoCoMo / LongMemEval_S style or mixed query records)
    const embeddedDocs = rec.documents ?? rec.corpus ?? rec.haystack ?? rec.memories ?? null;
    if (Array.isArray(embeddedDocs)) {
      for (const ed of embeddedDocs) pushDoc(ed);
    }
    if (Array.isArray(rec.sessions)) {
      for (let sIdx = 0; sIdx < rec.sessions.length; sIdx += 1) {
        const sess = rec.sessions[sIdx];
        const sid = String(sess?.sessionId ?? sess?.session_id ?? sess?.id ?? `sess-${i}-${sIdx}`);
        const turns = Array.isArray(sess?.turns) ? sess.turns : (Array.isArray(sess) ? sess : []);
        for (let tIdx = 0; tIdx < turns.length; tIdx += 1) {
          const turn = turns[tIdx];
          const text = typeof turn === 'string' ? turn : String(turn?.content ?? turn?.text ?? '');
          if (!text) continue;
          pushDoc({
            id: String(turn?.id ?? `${sid}#t${tIdx + 1}`),
            sessionId: sid,
            seq: tIdx + 1,
            t: turn?.t ?? sess?.date ?? undefined,
            text,
            kind: 'echo_word',
          });
        }
      }
    }
    if (Array.isArray(rec.edges ?? rec.graphEdges)) {
      for (const e of (rec.edges ?? rec.graphEdges)) graphEdges.push(e);
    }
    if (Array.isArray(rec.supersedes)) {
      for (const s of rec.supersedes) supersedes.push(s);
    }
    if (rec.query || rec.question) {
      queries.push({
        id: String(rec.id ?? rec.question_id ?? rec.qid ?? `Q-JSONL-${i + 1}`),
        query: String(rec.query ?? rec.question),
        sessionId: rec.sessionId ?? rec.session_id ?? null,
        category: rec.category ?? rec.question_type ?? 'jsonl',
        expectedIds: rec.expectedIds ?? rec.relevant ?? rec.answer_doc_ids ?? [],
        forbiddenStaleIds: rec.forbiddenStaleIds ?? rec.stale ?? [],
        shouldAbstain: rec.shouldAbstain === true,
        isHardConstraint: rec.isHardConstraint === true,
        vector: rec.vector ?? null,
      });
    }
  }

  return normalizeDataset({
    name: `jsonl:${path.basename(abs)}`,
    sourceId: `jsonl-src:${path.basename(abs)}`,
    documents,
    supersedes,
    graphEdges,
    queries,
    nowMs: V43_DEFAULT_NOW_MS,
    meta: { jsonlPath: abs, lineCount: lines.length },
  });
}

export function loadV43Dataset({ dataset = 'golden80', datasetJsonl = null, datasetData = null, fixturePath = null, hiveDir = null } = {}) {
  if (datasetData && typeof datasetData === 'object') {
    return normalizeDataset(datasetData);
  }
  if (datasetJsonl) {
    return loadJsonlDataset(datasetJsonl);
  }
  const key = String(dataset || 'golden80').trim().toLowerCase();
  if (key === 'golden80') return loadGolden80Dataset(fixturePath || DEFAULT_GOLDEN80_PATH);
  if (key === 'hive') return loadHiveDataset(hiveDir || DEFAULT_HIVE_DIR);
  throw new RangeError(`Unsupported dataset: ${dataset}. Expected golden80, hive, or --dataset-jsonl=<path>`);
}

/**
 * Deterministic sessionId-level stratified dev/holdout split with zero cross-split session leakage.
 * Guarantees devSessions ∩ holdoutSessions === ∅.
 */
export function splitQueriesBySessionZeroLeak(queries, { seed = 'v43-5arm-split-1', holdoutRatio = 0.5 } = {}) {
  const bySession = new Map();
  for (const q of queries) {
    const sid = String(q.sessionId);
    let grp = bySession.get(sid);
    if (!grp) {
      grp = { sessionId: sid, queries: [], categories: new Map(), hasHardConstraint: false };
      bySession.set(sid, grp);
    }
    grp.queries.push(q);
    grp.categories.set(q.category, (grp.categories.get(q.category) || 0) + 1);
    if (q.isHardConstraint) grp.hasHardConstraint = true;
  }

  // Determine dominant category per session group
  const groups = [];
  for (const grp of bySession.values()) {
    let dominantCat = 'general';
    let bestCount = -1;
    for (const [cat, cnt] of [...grp.categories.entries()].sort((a, b) => a[0].localeCompare(b[0]))) {
      if (cnt > bestCount) {
        bestCount = cnt;
        dominantCat = cat;
      }
    }
    groups.push({
      ...grp,
      dominantCat,
      sortKey: hash(`${seed}|${grp.sessionId}`),
    });
  }

  const byCat = new Map();
  for (const g of groups) {
    let bucket = byCat.get(g.dominantCat);
    if (!bucket) { bucket = []; byCat.set(g.dominantCat, bucket); }
    bucket.push(g);
  }

  const devSessionIds = new Set();
  const holdoutSessionIds = new Set();
  const singletonGroups = [];

  for (const cat of [...byCat.keys()].sort()) {
    const bucket = byCat.get(cat).sort((a, b) => a.sortKey.localeCompare(b.sortKey));
    if (bucket.length === 1) {
      singletonGroups.push(bucket[0]);
      continue;
    }
    const targetHoldout = Math.max(1, Math.min(bucket.length - 1, Math.round(bucket.length * holdoutRatio)));
    for (let i = 0; i < bucket.length; i += 1) {
      if (i < targetHoldout) holdoutSessionIds.add(bucket[i].sessionId);
      else devSessionIds.add(bucket[i].sessionId);
    }
  }

  // Distribute single-session categories across holdout/dev while preserving zero session split
  singletonGroups.sort((a, b) => (a.hasHardConstraint === b.hasHardConstraint ? 0 : (a.hasHardConstraint ? -1 : 1))
    || a.sortKey.localeCompare(b.sortKey));
  let holdoutCount = 0;
  let devCount = 0;
  for (const g of groups) {
    if (holdoutSessionIds.has(g.sessionId)) holdoutCount += g.queries.length;
    else if (devSessionIds.has(g.sessionId)) devCount += g.queries.length;
  }
  for (const g of singletonGroups) {
    const total = holdoutCount + devCount;
    const wantHoldout = total === 0 || g.hasHardConstraint || (holdoutCount / Math.max(1, total)) < holdoutRatio;
    if (wantHoldout) {
      holdoutSessionIds.add(g.sessionId);
      holdoutCount += g.queries.length;
    } else {
      devSessionIds.add(g.sessionId);
      devCount += g.queries.length;
    }
  }

  // Guarantee non-empty holdout if dataset has at least 1 query
  if (holdoutSessionIds.size === 0 && devSessionIds.size > 0) {
    const moved = [...devSessionIds].sort()[0];
    devSessionIds.delete(moved);
    holdoutSessionIds.add(moved);
  }

  const dev = queries.filter((q) => devSessionIds.has(q.sessionId));
  const holdout = queries.filter((q) => holdoutSessionIds.has(q.sessionId));
  const overlap = [...devSessionIds].filter((sid) => holdoutSessionIds.has(sid));

  return {
    dev,
    holdout,
    all: queries.slice(),
    devSessionIds: [...devSessionIds].sort(),
    holdoutSessionIds: [...holdoutSessionIds].sort(),
    sessionOverlapCount: overlap.length,
  };
}

function buildAdjacencyIndex(edges) {
  const outgoing = new Map();
  const incoming = new Map();
  for (const e of edges) {
    let outList = outgoing.get(e.fromId);
    if (!outList) { outList = []; outgoing.set(e.fromId, outList); }
    outList.push(e);
    let inList = incoming.get(e.toId);
    if (!inList) { inList = []; incoming.set(e.toId, inList); }
    inList.push(e);
  }
  return { outgoing, incoming };
}

/**
 * Arm B (`raw_three_eq`): Unwhitened raw community 3-equation baseline (kept strictly inside runner).
 *   I_j = max_{a in A, a != j} W_a * [cos(a, j)]_+
 *   R_j = max_{a -> j} W_a * (0.5 + 0.5 * [cos(unit(q + a_hat), j)]_+)
 *   S_j = W_j + max(I_j, R_j)
 */
function runRawThreeEqArm(candidates, qVec, positiveEdges, maxAnchors = 48) {
  const n = candidates.length;
  if (n === 0) return [];
  const maxBase = Math.max(1e-9, ...candidates.map((c) => Math.max(0, Number(c.score) || 0)));
  const W = new Float64Array(n);
  const idxById = new Map();
  const unitVecs = new Array(n);
  for (let i = 0; i < n; i += 1) {
    const c = candidates[i];
    W[i] = Math.max(0, Math.min(1, (Number(c.score) || 0) / maxBase));
    idxById.set(c.id, i);
    unitVecs[i] = c.vector ? l2NormalizeF32(c.vector) : null;
  }
  const qUnit = l2NormalizeF32(qVec);

  const anchors = [];
  for (let i = 0; i < n; i += 1) {
    if (W[i] > 0 && unitVecs[i]) anchors.push(i);
  }
  anchors.sort((a, b) => W[b] - W[a] || a - b);
  const topAnchors = anchors.slice(0, maxAnchors);

  const incoming = Array.from({ length: n }, () => []);
  for (const e of positiveEdges) {
    const a = idxById.get(e.fromId);
    const j = idxById.get(e.toId);
    if (a === undefined || j === undefined || a === j) continue;
    incoming[j].push(a);
  }

  const out = candidates.map((c, j) => {
    const vj = unitVecs[j];
    let Ij = 0;
    if (vj) {
      for (const a of topAnchors) {
        if (a === j) continue;
        const cosPos = Math.max(0, unitDot(unitVecs[a], vj));
        const val = W[a] * cosPos;
        if (val > Ij) Ij = val;
      }
    }
    let Rj = 0;
    if (vj && incoming[j].length > 0) {
      for (const a of incoming[j]) {
        const va = unitVecs[a];
        if (!va) continue;
        const mid = new Float32Array(qUnit.length);
        for (let d = 0; d < mid.length; d += 1) mid[d] = qUnit[d] + va[d];
        const midUnit = l2NormalizeF32(mid);
        const dirCosPos = Math.max(0, unitDot(midUnit, vj));
        const val = W[a] * (0.5 + 0.5 * dirCosPos);
        if (val > Rj) Rj = val;
      }
    }
    const Sj = W[j] + Math.max(Ij, Rj);
    const scaledScore = Sj * maxBase;
    return {
      ...c,
      evidenceScore: c.evidenceScore ?? c.score,
      rankScore: scaledScore,
      score: scaledScore,
      rawThreeEq: { W: W[j], I: Ij, R: Rj, S: Sj },
    };
  });

  out.sort((a, b) => b.rankScore - a.rankScore || String(a.id).localeCompare(String(b.id)));
  return out;
}

function buildBaselineCandidates(dataset, docVectors, adjacency, queryObj, qVec) {
  const { documents, docById, supersedes, nowMs } = dataset;
  const query = queryObj.query;
  const temporalSpec = extractTemporalQuerySpec(query, nowMs);
  const intent = classifyQueryIntent(query);
  const units = extractQueryUnitsV43(query, intent);
  const quoted = extractQuotedEntitiesV43(query);

  const supersededMap = new Map();
  for (const s of supersedes) supersededMap.set(s.olderId, s.newerId);

  const scoredDocs = documents.map((doc) => {
    const dVec = docVectors.get(doc.id);
    const rawCos = unitDot(qVec, dVec);
    const overlap = evaluateTextOverlap(doc.text, intent, units);
    let quotedHits = 0;
    for (const qEnt of quoted) {
      if (doc.text.includes(qEnt)) quotedHits += 1;
    }
    const lexBase = 0.55 * (overlap.weightedLexicalCoverage || 0)
      + 0.45 * (overlap.exactSymbolCoverage || 0)
      + (quotedHits > 0 ? 0.25 * quotedHits : 0);
    const isSup = supersededMap.has(doc.id);
    return {
      ...doc,
      vector: dVec,
      rawCos,
      overlap,
      quotedHits,
      lexBase,
      superseded: isSup,
      supersededBy: isSup ? supersededMap.get(doc.id) : null,
      ageHours: Math.max(0, (nowMs - (Date.parse(doc.t) || nowMs)) / 3600000),
    };
  });

  const ftsItems = scoredDocs
    .filter((d) => d.lexBase > 0 || d.overlap.lexicalCoverage > 0 || d.overlap.exactSymbolCoverage > 0)
    .sort((a, b) => b.lexBase - a.lexBase || a.id.localeCompare(b.id))
    .slice(0, 48)
    .map((d) => ({ ...d, bm25: -d.lexBase, channelScore: d.lexBase }));

  const vectorItems = scoredDocs
    .slice()
    .sort((a, b) => b.rawCos - a.rawCos || a.id.localeCompare(b.id))
    .slice(0, 48)
    .map((d) => ({ ...d, vectorScore: d.rawCos, rawScore: d.rawCos, geometry: { mode: 'raw' } }));

  const ledgerItems = scoredDocs
    .filter((d) => d.kind === 'mo_ledger' && (d.lexBase > 0 || d.rawCos >= 0.25))
    .sort((a, b) => (b.lexBase + b.rawCos * 0.4) - (a.lexBase + a.rawCos * 0.4) || a.id.localeCompare(b.id))
    .slice(0, 24)
    .map((d) => ({ ...d, ledgerScore: d.lexBase + d.rawCos * 0.4 }));

  const fused = fuseHybridCandidates({
    ftsItems,
    vectorItems,
    ledgerItems,
    weights: intent.weights,
    intent,
    supersededMap,
    query,
    temporalSpec,
    enableBitemporalConflictProvenance: true,
    adaptiveFusion: false,
    selectionLimit: 64,
  });

  // Expand candidate pool with up to 3-hop graph neighbors and exact supersede targets at zero base score
  // so all 5 arms operate over the exact same candidate universe without perturbing Arm A's Top-K ranking.
  const scoredById = new Map(scoredDocs.map((d) => [d.id, d]));
  const pool = fused.map((item) => ({
    ...item,
    id: item.id ?? item.key,
    key: item.key ?? item.id,
    vector: item.vector || docVectors.get(item.id ?? item.key),
    evidenceScore: item.score,
    baseScore: item.score,
  }));
  const inPool = new Set(pool.map((c) => c.id));

  const appendNeighbor = (docId) => {
    if (inPool.has(docId) || !scoredById.has(docId)) return false;
    const base = scoredById.get(docId);
    inPool.add(docId);
    pool.push({
      ...base,
      channels: ['graph_pool'],
      ranks: { fts: null, vector: null, ledger: null, bridge: null, hopfield: null },
      rrfScore: 0,
      score: 0,
      baseScore: 0,
      evidenceScore: 0,
      vectorScore: base.rawCos,
      rawScore: base.rawCos,
      geometry: { mode: 'raw' },
    });
    return true;
  };

  // Ensure supersede counterparts of any retrieved item are present
  for (const item of [...pool]) {
    if (item.supersededBy) appendNeighbor(item.supersededBy);
    if (item.supersedesId) appendNeighbor(item.supersedesId);
  }

  // BFS up to 3 hops along positive graph edges from top-24 fused seeds
  let frontier = pool.slice(0, 24).map((c) => c.id);
  for (let hop = 0; hop < 3 && frontier.length > 0 && pool.length < 128; hop += 1) {
    const nextFrontier = [];
    for (const sid of frontier) {
      for (const e of (adjacency.outgoing.get(sid) || [])) {
        if (appendNeighbor(e.toId)) nextFrontier.push(e.toId);
      }
    }
    frontier = nextFrontier;
  }

  // Run ECHO v4.2 signed-edge rerank (Arm A baseline for 5-arm ablation)
  const exactNegEdges = buildExactSupersedeEdges(pool, supersededMap);
  const signedRes = exactNegEdges.length > 0
    ? signedEdgeRerank(pool.map((c) => ({ ...c, baseScore: c.score })), exactNegEdges)
    : { items: pool.map((c) => ({ ...c, evidenceScore: c.score, rankScore: c.score })) };

  // P1-10: True v4.2.9 pre-SCC-Kahn baseline for 6-arm A0 (continuous Phase 1 scoring only,
  // explicitly disabling v4.3 SCC cycle isolation, Phase 2 discrete dominance projection, and Phase 3 terminal SCC-Kahn order)
  const a0LegacyCandidates = exactNegEdges.length > 0
    ? signedEdgeRerank(pool.map((c) => ({ ...c, baseScore: c.score })), exactNegEdges, {
      enforceDominance: false,
      skipSccCycleIsolation: true,
    })
      .items
      .slice()
      .sort((a, b) => (b.rankScore - a.rankScore) || ((a.originalIdx ?? 0) - (b.originalIdx ?? 0)))
    : pool.map((c) => ({ ...c, evidenceScore: c.score, rankScore: c.score }));

  // Build exact supersede edge specs scoped to the pool
  const poolIds = new Set(signedRes.items.map((c) => c.id));
  const poolSupersedes = supersedes
    .filter((s) => poolIds.has(s.newerId) && poolIds.has(s.olderId))
    .map((s) => ({
      newId: s.newerId,
      oldId: s.olderId,
      fromId: s.newerId,
      toId: s.olderId,
      kind: 'supersedes',
      polarity: -1,
      weight: s.weight,
      confidence: Math.min(1, s.weight),
      echoSourceId: docById.get(s.newerId)?.echoSourceId || dataset.sourceId,
    }));

  const poolPositiveEdges = dataset.graphEdges
    .filter((e) => poolIds.has(e.fromId) && poolIds.has(e.toId))
    .map((e) => ({
      fromId: e.fromId,
      toId: e.toId,
      kind: e.kind,
      polarity: 1,
      weight: e.weight,
      confidence: e.confidence,
      echoSourceId: docById.get(e.fromId)?.echoSourceId || dataset.sourceId,
    }));

  return {
    intent,
    temporalSpec,
    aCandidates: signedRes.items,
    a0LegacyCandidates,
    poolSupersedes,
    poolPositiveEdges,
  };
}

function evaluatePackerSafetyAndHardConstraints(rankedCandidates, queryObj, memoryBudget, packOpts = {}) {
  const topForPack = rankedCandidates.slice(0, 10).map((c) => ({
    ...c,
    isHardConstraint: Boolean(c.isHardConstraint),
  }));
  const beforeEvidence = topForPack.map((c) => c.evidenceScore);
  const beforeScore = topForPack.map((c) => c.score);

  const idxByTopId = new Map();
  topForPack.forEach((c, idx) => idxByTopId.set(String(c.id), idx));

  const mappedAtomicGroups = [];
  if (Array.isArray(packOpts.atomicGroups)) {
    for (const grp of packOpts.atomicGroups) {
      const rawIds = Array.isArray(grp?.memberIds) ? grp.memberIds : [];
      const memberIndices = [];
      let allPresent = rawIds.length > 0;
      for (const mid of rawIds) {
        const idx = idxByTopId.get(String(mid));
        if (idx === undefined) {
          allPresent = false;
          break;
        }
        memberIndices.push(idx);
      }
      if (allPresent && memberIndices.length >= 2) {
        mappedAtomicGroups.push({
          groupId: grp.groupId,
          memberIndices,
          isHard: Boolean(grp.isHard),
        });
      }
    }
  }

  const mappedPairCouplings = [];
  if (Array.isArray(packOpts.pairCouplings)) {
    for (const pc of packOpts.pairCouplings) {
      const uIdx = idxByTopId.get(String(pc?.uId));
      const vIdx = idxByTopId.get(String(pc?.vId));
      const w = Number(pc?.weight);
      if (uIdx !== undefined && vIdx !== undefined && uIdx !== vIdx && Number.isFinite(w) && w !== 0) {
        mappedPairCouplings.push({ uIdx, vIdx, weight: w });
      }
    }
  }

  const packRes = topForPack.length > 0
    ? packMemoryCandidatesForContext(topForPack, [], {
      packerMode: 'dsb',
      budget: memoryBudget,
      envelopeTokens: 16,
      ...(mappedAtomicGroups.length > 0 ? { atomicGroups: mappedAtomicGroups } : {}),
      ...(mappedPairCouplings.length > 0 ? { pairCouplings: mappedPairCouplings } : {}),
    })
    : null;

  let mutated = false;
  for (let i = 0; i < topForPack.length; i += 1) {
    if (topForPack[i].evidenceScore !== beforeEvidence[i] || topForPack[i].score !== beforeScore[i]) {
      mutated = true;
      break;
    }
  }
  // P0-11: Explicitly account for infeasible hard budget (packRes.ok === false) and overflow; NEVER silently ignore.
  const infeasible = Boolean(packRes && packRes.ok === false);
  const budgetOverflow = Boolean(packRes && Number(packRes.usedTokens) > memoryBudget);
  const violation = mutated || budgetOverflow || infeasible;

  let hardConstraintRetained = null;
  if (queryObj.isHardConstraint && queryObj.expectedIds.length > 0) {
    const selectedIds = new Set((packRes?.selected || []).map((s) => String(s.id)));
    const top5Ids = new Set(rankedCandidates.slice(0, 5).map((c) => String(c.id)));
    hardConstraintRetained = queryObj.expectedIds.some((eid) => selectedIds.has(eid) && top5Ids.has(eid)) ? 1 : 0;
  }

  return {
    violation,
    mutated,
    budgetOverflow,
    infeasible,
    hardConstraintRetained,
    atomicGroupsPassed: mappedAtomicGroups.length,
    pairCouplingsPassed: mappedPairCouplings.length,
    atomicGroupsIntact: packRes?.metrics?.atomicGroupsIntact ?? null,
  };
}

function runSingleArmForQuery(arm, context, queryObj, qVec, isotropyFrame, nowMs, memoryBudget) {
  const { intent, aCandidates, poolSupersedes, poolPositiveEdges } = context;
  let ranked;
  let rho = null;
  let certifiedErrorBound = null;

  if (arm === 'v42_baseline') {
    ranked = aCandidates.map((c) => ({ ...c }));
  } else if (arm === 'raw_three_eq') {
    ranked = runRawThreeEqArm(aCandidates, qVec, poolPositiveEdges);
  } else {
    const maxBase = Math.max(1e-9, ...aCandidates.map((c) => Math.max(0, Number(c.rankScore ?? c.score) || 0)));
    const relInput = aCandidates.map((c) => {
      const base = Math.max(0, Number(c.rankScore ?? c.score) || 0);
      return {
        ...c,
        score: base,
        evidenceScore: c.evidenceScore ?? base,
        activation: Math.min(1, base / maxBase),
      };
    });

    const isC = arm === 'v43_1hop_no_heat';
    const isD = arm === 'v43_3hop_banach';
    const isE = arm === 'v43_full';
    const maxHops = isC ? 1 : 3;
    const channel = isE
      ? { implicit: 0.45, explicit: 0.40, heat: 0.15 }
      : { implicit: 0.45, explicit: 0.40, heat: 0 };

    const relRes = selfDrivingRelationalRerank({
      queryVec: qVec,
      candidates: relInput,
      edges: poolPositiveEdges,
      supersedes: isE ? poolSupersedes : [],
      isotropyFrame,
      opts: {
        maxHops,
        channel,
        relationScale: maxBase,
        terminalSupersede: isE,
        validAtMs: nowMs,
        knownAtMs: nowMs,
      },
    });

    rho = Number.isFinite(relRes?.diagnostics?.rho) ? relRes.diagnostics.rho : null;
    certifiedErrorBound = Number.isFinite(relRes?.diagnostics?.certifiedErrorBound)
      ? relRes.diagnostics.certifiedErrorBound
      : null;

    ranked = relRes.ranked;
    if (isE && poolSupersedes.length > 0) {
      const lin = linearizeExactSupersessionOrder(ranked, poolSupersedes);
      ranked = lin.items;
    } else if (isC || isD) {
      // C and D retain Arm A's baseline order preservation without terminal Kahn expansion
      ranked = ranked.slice();
    }
  }

  // Evaluate CRAG gate using original evidenceScore (A3 invariant, matching echo-hybrid-search.mjs)
  const cragView = ranked.map((c) => ({
    ...c,
    score: Number.isFinite(Number(c.evidenceScore)) ? Number(c.evidenceScore) : Number(c.score || 0),
  }));
  const gate = evaluateCragGate({ query: queryObj.query, intent, candidates: cragView });
  const packerCheck = evaluatePackerSafetyAndHardConstraints(ranked, queryObj, memoryBudget);

  return {
    ids: ranked.map((c) => String(c.id)),
    abstained: Boolean(gate.abstained),
    rho,
    certifiedErrorBound,
    packerCheck,
  };
}

function computeNdcgAt10(ids, expectedSet) {
  if (!expectedSet || expectedSet.size === 0) return 0;
  const k = Math.min(10, ids.length);
  let dcg = 0;
  for (let i = 0; i < k; i += 1) {
    if (expectedSet.has(ids[i])) {
      dcg += 1 / Math.log2(i + 2);
    }
  }
  const idealK = Math.min(10, expectedSet.size);
  let idcg = 0;
  for (let i = 0; i < idealK; i += 1) {
    idcg += 1 / Math.log2(i + 2);
  }
  return idcg > 0 ? dcg / idcg : 0;
}

function computeBoundedQueryLoss(run) {
  const q = run.query;
  if (q.shouldAbstain || q.expectedIds.length === 0) {
    return run.abstained ? 0 : 1;
  }
  const expectedSet = new Set(q.expectedIds);
  const rank = run.ids.findIndex((id) => expectedSet.has(id));
  const mrr10 = (rank >= 0 && rank < 10) ? (1 / (rank + 1)) : 0;
  const retrievalLoss = 1 - mrr10;

  if (q.forbiddenStaleIds.length > 0) {
    const staleSet = new Set(q.forbiddenStaleIds);
    const relRank = rank >= 0 ? rank : Infinity;
    const staleRankIdx = run.ids.findIndex((id) => staleSet.has(id));
    const staleRank = staleRankIdx >= 0 ? staleRankIdx : Infinity;
    const staleErr = Number.isFinite(staleRank) && staleRank < relRank ? 1 : 0;
    return Math.max(0, Math.min(1, 0.6 * retrievalLoss + 0.4 * staleErr));
  }
  return Math.max(0, Math.min(1, retrievalLoss));
}

function summarizeArmRuns(arm, runs) {
  const relevantRuns = runs.filter((r) => !r.query.shouldAbstain && r.query.expectedIds.length > 0);
  const staleRuns = runs.filter((r) => r.query.forbiddenStaleIds.length > 0);
  const negativeRuns = runs.filter((r) => r.query.shouldAbstain || r.query.expectedIds.length === 0);
  const hardRuns = runs.filter((r) => r.packerCheck.hardConstraintRetained !== null);

  const r1 = relevantRuns.map((r) => (r.ids.slice(0, 1).some((id) => r.query.expectedIds.includes(id)) ? 1 : 0));
  const r5 = relevantRuns.map((r) => (r.ids.slice(0, 5).some((id) => r.query.expectedIds.includes(id)) ? 1 : 0));
  const mrr10 = relevantRuns.map((r) => {
    const idx = r.ids.findIndex((id) => r.query.expectedIds.includes(id));
    return (idx >= 0 && idx < 10) ? (1 / (idx + 1)) : 0;
  });
  const ndcg10 = relevantRuns.map((r) => computeNdcgAt10(r.ids, new Set(r.query.expectedIds)));

  const staleErrors = staleRuns.map((r) => {
    const relIdx = r.ids.findIndex((id) => r.query.expectedIds.includes(id));
    const staleIdx = r.ids.findIndex((id) => r.query.forbiddenStaleIds.includes(id));
    const relRank = relIdx >= 0 ? relIdx : Infinity;
    const staleRank = staleIdx >= 0 ? staleIdx : Infinity;
    return Number.isFinite(staleRank) && staleRank < relRank ? 1 : 0;
  });

  const negFalseAnswers = negativeRuns.map((r) => (r.abstained ? 0 : 1));
  const hardRetained = hardRuns.map((r) => r.packerCheck.hardConstraintRetained);
  const budgetViolations = runs.map((r) => (r.packerCheck.violation ? 1 : 0));
  const infeasibleCount = runs.reduce((acc, r) => acc + (r.packerCheck.infeasible ? 1 : 0), 0);
  const budgetOverflowCount = runs.reduce((acc, r) => acc + (r.packerCheck.budgetOverflow ? 1 : 0), 0);
  const atomicGroupsPassedTotal = runs.reduce((acc, r) => acc + (Number(r.packerCheck.atomicGroupsPassed) || 0), 0);
  const pairCouplingsPassedTotal = runs.reduce((acc, r) => acc + (Number(r.packerCheck.pairCouplingsPassed) || 0), 0);

  const isRelationalArm = arm === 'v43_1hop_no_heat' || arm === 'v43_3hop_banach' || arm === 'v43_full';
  const rhos = isRelationalArm ? runs.map((r) => r.rho).filter(Number.isFinite) : [];
  const bounds = isRelationalArm ? runs.map((r) => r.certifiedErrorBound).filter(Number.isFinite) : [];
  const latencies = runs.map((r) => r.elapsedMs).filter(Number.isFinite);
  const losses = runs.map(computeBoundedQueryLoss);

  return {
    queryCount: runs.length,
    relevantCount: relevantRuns.length,
    staleCaseCount: staleRuns.length,
    negativeCount: negativeRuns.length,
    hardConstraintCount: hardRuns.length,
    recallAt1: avg(r1),
    recallAt5: avg(r5),
    mrrAt10: avg(mrr10),
    ndcgAt10: avg(ndcg10),
    staleFactErrorRate: avg(staleErrors),
    negativeFalseAnswerRate: avg(negFalseAnswers),
    hardConstraintRetentionRate: avg(hardRetained),
    tokenBudgetViolationRate: avg(budgetViolations),
    infeasibleCount,
    budgetOverflowCount,
    atomicGroupsPassedTotal,
    pairCouplingsPassedTotal,
    meanBoundedLoss: avg(losses),
    avgRho: isRelationalArm ? avg(rhos) : null,
    maxCertifiedErrorBound: isRelationalArm && bounds.length > 0 ? round6(Math.max(...bounds)) : null,
    p50LatencyMs: percentile(latencies, 0.5),
    p95LatencyMs: percentile(latencies, 0.95),
  };
}

function summarizeSplit(splitName, splitQueries, runsByArm, { hypothesisCount = 5, delta = 0.05 } = {}) {
  const idSet = new Set(splitQueries.map((q) => q.id));
  const arms = {};
  const splitRunsByArm = {};
  for (const arm of V43_FIVE_ARMS) {
    const filtered = runsByArm[arm].filter((r) => idSet.has(r.query.id));
    splitRunsByArm[arm] = filtered;
    arms[arm] = summarizeArmRuns(arm, filtered);
  }

  // Paired bounded loss diffs: D_i = L(E, q_i) - L(A, q_i) in [-1, 1]
  const aRuns = splitRunsByArm.v42_baseline;
  const eRuns = splitRunsByArm.v43_full;
  const diffs = [];
  for (let i = 0; i < aRuns.length; i += 1) {
    const lossA = computeBoundedQueryLoss(aRuns[i]);
    const lossE = computeBoundedQueryLoss(eRuns[i]);
    diffs.push(Math.max(-1, Math.min(1, lossE - lossA)));
  }

  const pb = pacBayesPairedUpperBound(diffs, { hypothesisCount, delta });
  const pacBayesGate = {
    split: splitName,
    n: pb.sampleCount,
    empiricalMeanDiff: round6(pb.empiricalMean),
    upperBound: round6(pb.upperBound),
    delta: pb.delta,
    hypothesisCount: pb.hypothesisCount,
    passed: Boolean(pb.valid && pb.upperBound <= 0),
  };

  const A = arms.v42_baseline;
  const E = arms.v43_full;
  const hardGates = {
    staleFactErrorGate: (A.staleFactErrorRate === null || E.staleFactErrorRate === null)
      ? true
      : E.staleFactErrorRate <= A.staleFactErrorRate,
    negativeFalseAnswerGate: (A.negativeFalseAnswerRate === null || E.negativeFalseAnswerRate === null)
      ? true
      : E.negativeFalseAnswerRate <= A.negativeFalseAnswerRate,
    hardConstraintGate: (A.hardConstraintRetentionRate === null || E.hardConstraintRetentionRate === null)
      ? true
      : E.hardConstraintRetentionRate >= A.hardConstraintRetentionRate,
    tokenBudgetGate: E.tokenBudgetViolationRate === 0,
  };

  const all4HardGatesPassed = Boolean(
    hardGates.staleFactErrorGate
    && hardGates.negativeFalseAnswerGate
    && hardGates.hardConstraintGate
    && hardGates.tokenBudgetGate,
  );

  return {
    split: splitName,
    queryCount: splitQueries.length,
    arms,
    pacBayesGate,
    hardGates,
    all4HardGatesPassed,
    promotionGatePassed: Boolean(pacBayesGate.passed && all4HardGatesPassed),
  };
}

export function runEchoV43FiveArmAblation(opts = {}) {
  const dataset = loadV43Dataset(opts);
  const measureLatency = Boolean(opts.measureLatency);
  const splitMode = String(opts.split || 'all').trim().toLowerCase();
  if (splitMode !== 'all' && splitMode !== 'dev' && splitMode !== 'holdout') {
    throw new RangeError(`Invalid split option: ${opts.split}. Expected all, dev, or holdout`);
  }
  const hypothesisCount = Number.isFinite(Number(opts.hypothesisCount)) && Number(opts.hypothesisCount) >= 1
    ? Number(opts.hypothesisCount)
    : V43_FIVE_ARMS.length;
  const delta = Number.isFinite(Number(opts.delta)) && Number(opts.delta) > 0 && Number(opts.delta) < 1
    ? Number(opts.delta)
    : 0.05;
  const memoryBudget = Number.isFinite(Number(opts.memoryBudget)) && Number(opts.memoryBudget) > 64
    ? Math.floor(Number(opts.memoryBudget))
    : 600;
  const splitSeed = String(opts.splitSeed || 'v43-5arm-split-1');
  const holdoutRatio = Number.isFinite(Number(opts.holdoutRatio)) && Number(opts.holdoutRatio) > 0 && Number(opts.holdoutRatio) < 1
    ? Number(opts.holdoutRatio)
    : 0.5;

  const firstExplicitVec = dataset.documents.find((d) => d.vector && d.vector.length > 0)?.vector;
  const dim = firstExplicitVec ? firstExplicitVec.length : V43_BENCH_DIM;

  // Deterministic document embeddings & versioned soft-whitening isotropy frame (C/D/E only)
  const docVectors = new Map();
  const corpusVecArray = [];
  for (const doc of dataset.documents) {
    const v = resolveDocVector(doc, dim);
    docVectors.set(doc.id, v);
    corpusVecArray.push(v);
  }
  const isotropyFrame = corpusVecArray.length >= 32
    ? buildIsotropyFrame(corpusVecArray, {
      source: dataset.sourceId,
      modelKey: `v43-ablation-det-${dim}`,
      inputNormalized: true,
    })
    : null;

  const splitInfo = splitQueriesBySessionZeroLeak(dataset.queries, { seed: splitSeed, holdoutRatio });
  const adjacency = buildAdjacencyIndex(dataset.graphEdges);

  const runsByArm = Object.fromEntries(V43_FIVE_ARMS.map((arm) => [arm, []]));
  for (const queryObj of dataset.queries) {
    const qVec = resolveQueryVector(queryObj, dim);
    const context = buildBaselineCandidates(dataset, docVectors, adjacency, queryObj, qVec);
    for (const arm of V43_FIVE_ARMS) {
      const start = measureLatency ? performance.now() : null;
      const res = runSingleArmForQuery(arm, context, queryObj, qVec, isotropyFrame, dataset.nowMs, memoryBudget);
      const elapsedMs = start === null ? null : Number((performance.now() - start).toFixed(4));
      runsByArm[arm].push({
        query: queryObj,
        ...res,
        elapsedMs,
      });
    }
  }

  const gateOpts = { hypothesisCount, delta };
  const devSummary = summarizeSplit('dev', splitInfo.dev, runsByArm, gateOpts);
  const holdoutSummary = summarizeSplit('holdout', splitInfo.holdout, runsByArm, gateOpts);
  const allSummary = summarizeSplit('all', splitInfo.all, runsByArm, gateOpts);

  const primarySummary = splitMode === 'dev'
    ? devSummary
    : (splitMode === 'holdout' ? holdoutSummary : allSummary);

  const config = {
    suite: 'v43-5arm',
    dataset: dataset.name,
    split: splitMode,
    splitSeed,
    holdoutRatio,
    dim,
    hypothesisCount,
    delta,
    memoryBudget,
    measureLatency,
    arms: V43_FIVE_ARMS,
  };

  const fingerprints = {
    corpusHash: hash(canonical(dataset.documents.map((d) => ({ id: d.id, sessionId: d.sessionId, text: d.text, t: d.t })))),
    querySetHash: hash(canonical(dataset.queries.map((q) => ({ id: q.id, sessionId: q.sessionId, query: q.query, expectedIds: q.expectedIds, forbiddenStaleIds: q.forbiddenStaleIds, shouldAbstain: q.shouldAbstain })))),
    configHash: hash(canonical(config)),
    isotropyFrameId: isotropyFrame?.frameId ?? null,
  };

  return {
    schemaVersion: 'echo-ablation-v43-5arm-1',
    fingerprints,
    config,
    splits: {
      dev: devSummary,
      holdout: holdoutSummary,
      all: allSummary,
    },
    splitIntegrity: {
      devCount: splitInfo.dev.length,
      holdoutCount: splitInfo.holdout.length,
      allCount: splitInfo.all.length,
      devSessionIds: splitInfo.devSessionIds,
      holdoutSessionIds: splitInfo.holdoutSessionIds,
      sessionOverlapCount: splitInfo.sessionOverlapCount,
      zeroSessionLeak: splitInfo.sessionOverlapCount === 0,
    },
    // Top-level convenience mirror: primary split arms + strict holdout PAC-Bayes & hard gates
    arms: primarySummary.arms,
    pacBayesGate: holdoutSummary.pacBayesGate,
    hardGates: holdoutSummary.hardGates,
    all4HardGatesPassed: holdoutSummary.all4HardGatesPassed,
    promotionGatePassed: holdoutSummary.promotionGatePassed,
    methodology: {
      datasetName: dataset.name,
      datasetMeta: dataset.meta,
      documentCount: dataset.documents.length,
      supersedesCount: dataset.supersedes.length,
      graphEdgesCount: dataset.graphEdges.length,
      queryCount: dataset.queries.length,
      isotropyFrameActive: Boolean(isotropyFrame),
      isotropyInputNormalized: Boolean(isotropyFrame?.inputNormalized),
      gateEvaluatedOnSplit: 'holdout',
      timingsMeasured: measureLatency,
    },
  };
}

// ============================================================================
// ECHO v4.3 Six-Arm Pre-Registered Ablation Matrix (RFC §5, hypothesisCount=6)
// ============================================================================

export const V43_SIX_ARMS = Object.freeze([
  'A0', // Baseline: 4.2.9-preview.1 (ECHO + CRAG + signed rerank)
  'A1', // Only soft-whitening direction projection
  'A2', // Only positive-edge Chebyshev heat kernel
  'A3', // Only non-backtracking BP (gamma = 0.70, fixed seeds & edges)
  'A4', // Only single-passage & direct-pair marginal competition G(T | Y)
  'A5', // Only terminal SCC-safe exact supersession topological order
]);

export const V43_SIX_ARM_SPECS = Object.freeze({
  A0: { label: 'Baseline (4.2.9-preview.1, pre-SCC-Kahn)', uniqueChange: 'none', target: 'control_baseline' },
  A1: { label: 'Soft-Whitening Only', uniqueChange: 'soft_whitening_projection', target: 'geometric_projection' },
  A2: { label: 'Positive-Edge Heat Kernel Only', uniqueChange: 'positive_chebyshev_heat_kernel', target: 'heat_diffusion' },
  A3: { label: 'Directional Soft Gate + Non-Backtracking BP (gamma=0.70, coupled)', uniqueChange: 'directional_soft_gate_and_non_backtracking_bp', target: 'bp_propagation' },
  A4: { label: 'Marginal Bundle Competition G(T|Y) + AtomicGroup Packing', uniqueChange: 'marginal_bundle_competition_and_packer_coupling', target: 'bundle_selection' },
  A5: { label: 'Terminal SCC-Safe Topological Order Only', uniqueChange: 'terminal_scc_topological_order', target: 'hard_partial_order' },
});

/**
 * Tarjan SCC decomposition to isolate cyclic supersession edges without dropping
 * acyclic components (RFC §1.2 & §5 Arm A5).
 */
function sccSafeSupersessionLinearize(candidates, poolSupersedes) {
  const n = candidates.length;
  if (n <= 1 || !Array.isArray(poolSupersedes) || poolSupersedes.length === 0) {
    return { items: candidates.slice(), cyclicEdgesStripped: 0, appliedEdges: 0 };
  }
  const idxById = new Map();
  candidates.forEach((c, i) => idxById.set(String(c.id), i));

  // Build valid same-source directed edges newIdx -> oldIdx
  const validEdges = [];
  const adj = Array.from({ length: n }, () => []);
  for (const e of poolSupersedes) {
    const u = idxById.get(String(e.newId ?? e.fromId));
    const v = idxById.get(String(e.oldId ?? e.toId));
    if (u === undefined || v === undefined || u === v) continue;
    const sU = String(candidates[u]?.echoSourceId ?? '');
    const sV = String(candidates[v]?.echoSourceId ?? '');
    if (!sU || !sV || sU !== sV) continue;
    if (candidates[v]?.appendOnly || candidates[v]?.mutability === 'append_only') continue;
    validEdges.push({ u, v, raw: e });
    adj[u].push(v);
  }
  if (validEdges.length === 0) {
    return { items: candidates.slice(), cyclicEdgesStripped: 0, appliedEdges: 0 };
  }

  // Tarjan SCC
  let timer = 0;
  const disc = new Int32Array(n).fill(-1);
  const low = new Int32Array(n);
  const onStack = new Uint8Array(n);
  const stack = [];
  const compId = new Int32Array(n).fill(-1);
  const compSize = [];

  const dfs = (u) => {
    disc[u] = low[u] = timer++;
    stack.push(u);
    onStack[u] = 1;
    for (const v of adj[u]) {
      if (disc[v] === -1) {
        dfs(v);
        if (low[v] < low[u]) low[u] = low[v];
      } else if (onStack[v]) {
        if (disc[v] < low[u]) low[u] = disc[v];
      }
    }
    if (low[u] === disc[u]) {
      const cid = compSize.length;
      let sz = 0;
      while (true) {
        const w = stack.pop();
        onStack[w] = 0;
        compId[w] = cid;
        sz += 1;
        if (w === u) break;
      }
      compSize.push(sz);
    }
  };

  for (let i = 0; i < n; i += 1) {
    if (disc[i] === -1) dfs(i);
  }

  // Strip edges inside cyclic SCCs (|SCC| > 1); keep all acyclic edges
  const acyclicEdges = [];
  let cyclicEdgesStripped = 0;
  for (const e of validEdges) {
    if (compId[e.u] === compId[e.v] && compSize[compId[e.u]] > 1) {
      cyclicEdgesStripped += 1;
      continue;
    }
    acyclicEdges.push({
      newIdx: e.u,
      oldIdx: e.v,
      newId: candidates[e.u].id,
      oldId: candidates[e.v].id,
      kind: 'supersedes',
      polarity: -1,
      sourceId: candidates[e.u].echoSourceId,
      echoSourceId: candidates[e.u].echoSourceId,
    });
  }

  if (acyclicEdges.length === 0) {
    return { items: candidates.slice(), cyclicEdgesStripped, appliedEdges: 0 };
  }
  const lin = linearizeExactSupersessionOrder(candidates, acyclicEdges);
  return {
    items: lin.items,
    cyclicEdgesStripped,
    appliedEdges: acyclicEdges.length,
  };
}

function runSingleSixArmForQuery(arm, context, queryObj, qVec, isotropyFrame, memoryBudget) {
  const { intent, poolSupersedes, poolPositiveEdges } = context;
  // P1-10: Anchor all 6 arms to true v4.2.9 pre-SCC-Kahn baseline so A5 measures terminal SCC-Kahn independently
  const aCandidates = context.a0LegacyCandidates || context.aCandidates;
  const n = aCandidates.length;
  const maxBase = Math.max(1e-9, ...aCandidates.map((c) => Math.max(0, Number(c.rankScore ?? c.score) || 0)));

  let ranked = aCandidates.map((c) => ({ ...c }));
  let rounds = null;
  let errorBound = null;
  let gateClosedRate = null;
  let atomicGroups = [];
  let pairCouplings = [];
  let cyclicEdgesStripped = 0;

  if (arm === 'A0') {
    // Control baseline: unchanged v4.2.9-preview.1 candidates
  } else if (arm === 'A1') {
    // Only soft-whitening direction projection
    const qProj = isotropyFrame ? projectUnitSoftWhiteDirection(qVec, isotropyFrame) : null;
    if (qProj) {
      ranked = aCandidates.map((c) => {
        const dProj = c.vector ? projectUnitSoftWhiteDirection(c.vector, isotropyFrame) : null;
        const swCos = dProj ? Math.max(0, unitDot(qProj, dProj)) : 0;
        const base = Math.max(0, Number(c.rankScore ?? c.score) || 0);
        const rankScore = base + 0.25 * maxBase * swCos;
        return { ...c, evidenceScore: c.evidenceScore ?? c.score, rankScore };
      });
      ranked.sort((a, b) => (b.rankScore - a.rankScore) || String(a.id).localeCompare(String(b.id)));
    }
  } else if (arm === 'A2') {
    // Only positive-edge Chebyshev heat kernel
    if (n > 1 && poolPositiveEdges.length > 0) {
      const idxById = new Map(aCandidates.map((c, i) => [String(c.id), i]));
      const dedup = new Map();
      for (const e of poolPositiveEdges) {
        const u = idxById.get(String(e.fromId));
        const v = idxById.get(String(e.toId));
        if (u === undefined || v === undefined || u === v) continue;
        const lo = Math.min(u, v);
        const hi = Math.max(u, v);
        const k = `${lo}:${hi}`;
        const w = Math.max(0, Math.min(1, Number(e.weight) || 1));
        if (w > (dedup.get(k) || 0)) dedup.set(k, w);
      }
      const csrEdges = [];
      for (const [k, w] of dedup.entries()) {
        const [u, v] = k.split(':').map(Number);
        csrEdges.push({ u, v, weight: w });
      }
      if (csrEdges.length > 0) {
        const csr = buildNormalizedLaplacianCSR(n, csrEdges);
        const plan = precomputeChebyshevHeatCoefficients(0.8, 12);
        const seedVec = new Float64Array(n);
        for (let i = 0; i < n; i += 1) {
          seedVec[i] = Math.max(0, Number(aCandidates[i].rankScore ?? aCandidates[i].score) || 0) / maxBase;
        }
        const diffused = chebyshevHeatKernelDiffuse(csr, seedVec, { t: 0.8, order: 12, coefficients: plan });
        ranked = aCandidates.map((c, i) => {
          const base = Math.max(0, Number(c.rankScore ?? c.score) || 0);
          const rankScore = base + 0.35 * maxBase * Math.max(0, diffused[i]);
          return { ...c, evidenceScore: c.evidenceScore ?? c.score, rankScore };
        });
        ranked.sort((a, b) => (b.rankScore - a.rankScore) || String(a.id).localeCompare(String(b.id)));
      }
    }
  } else if (arm === 'A3') {
    // Only non-backtracking BP (gamma = 0.70, fixed seeds & edges, no soft-whitening / heat / bundle / topo)
    const hardNegVals = aCandidates.slice(Math.min(8, n)).map((c) => Number(c.rawCos || 0)).filter(Number.isFinite);
    const queryStats = hardNegVals.length >= 4
      ? { hardNegatives: hardNegVals, statsSource: 'query_pool_hard_negatives', tau: 0, beta: 2.0 }
      : null;
    const directSeeds = aCandidates.map((c) => Math.max(0, Number(c.rankScore ?? c.score) || 0) / maxBase);
    const kernel = buildV43OperatorKernel(aCandidates, poolPositiveEdges, queryStats, {
      kappaOut: 0.85,
      kappaIn: 0.85,
      enableImplicitEdges: false,
    });
    const bp = iterateNonBacktrackingBP(kernel, directSeeds, { gamma: 0.70, minRounds: 4, maxRounds: 8, relL1Tol: 0.01 });
    const scored = scoreEvidenceCandidates(aCandidates, bp, { directSeeds, vectors: kernel.vectors });
    rounds = bp.rounds;
    errorBound = bp.errorBound;
    gateClosedRate = kernel.diagnostics.gateClosedRate;
    ranked = aCandidates.map((c, i) => ({
      ...c,
      evidenceScore: c.evidenceScore ?? c.score,
      rankScore: scored.u[i],
    }));
    ranked.sort((a, b) => (b.rankScore - a.rankScore) || String(a.id).localeCompare(String(b.id)));
  } else if (arm === 'A4') {
    // Only single-passage & direct-pair marginal competition G(T | Y) (no soft-whitening / heat / BP / topo)
    const nodesForBundle = aCandidates.map((c) => {
      const normScore = Math.max(0, Number(c.rankScore ?? c.score) || 0) / maxBase;
      return {
        ...c,
        v: normScore,
        u: normScore,
        directScore: normScore,
      };
    });
    const bundles = buildEvidenceBundles(
      nodesForBundle,
      poolPositiveEdges,
      null,
      [],
      { maxSlots: n },
      { protectedSeats: Math.min(12, n) },
    );
    atomicGroups = bundles.atomicGroups;
    pairCouplings = bundles.pairCouplings;
    const rankByIdx = new Map();
    bundles.selectedIndices.forEach((idx, pos) => rankByIdx.set(idx, pos));
    ranked = bundles.selectedIndices.map((idx, pos) => ({
      ...aCandidates[idx],
      evidenceScore: aCandidates[idx].evidenceScore ?? aCandidates[idx].score,
      rankScore: (n - pos) / Math.max(1, n),
      bundleRank: pos,
    }));
    for (let i = 0; i < n; i += 1) {
      if (!rankByIdx.has(i)) {
        ranked.push({
          ...aCandidates[i],
          evidenceScore: aCandidates[i].evidenceScore ?? aCandidates[i].score,
          rankScore: 0,
        });
      }
    }
  } else if (arm === 'A5') {
    // Only terminal SCC-safe exact supersession topological order
    const linRes = sccSafeSupersessionLinearize(aCandidates, poolSupersedes);
    ranked = linRes.items;
    cyclicEdgesStripped = linRes.cyclicEdgesStripped;
  }

  // Evaluate CRAG gate strictly on original evidenceScore (A3 invariant)
  const cragView = ranked.map((c) => ({
    ...c,
    score: Number.isFinite(Number(c.evidenceScore)) ? Number(c.evidenceScore) : Number(c.score || 0),
  }));
  const gate = evaluateCragGate({ query: queryObj.query, intent, candidates: cragView });
  // P1-10: Arm A4 passes its atomicGroups & pairCouplings directly into the dSB packer
  const packerCheck = evaluatePackerSafetyAndHardConstraints(
    ranked,
    queryObj,
    memoryBudget,
    arm === 'A4' ? { atomicGroups, pairCouplings } : {},
  );

  return {
    ids: ranked.map((c) => String(c.id)),
    abstained: Boolean(gate.abstained),
    cragState: gate.cragState,
    rounds,
    errorBound,
    gateClosedRate,
    atomicGroupCount: atomicGroups.length,
    pairCouplingCount: pairCouplings.length,
    cyclicEdgesStripped,
    packerCheck,
  };
}

function summarizeSixArmSplit(splitName, splitQueries, runsByArm, { hypothesisCount = 6, delta = 0.05 } = {}) {
  const idSet = new Set(splitQueries.map((q) => q.id));
  const arms = {};
  const splitRunsByArm = {};

  for (const arm of V43_SIX_ARMS) {
    const filtered = runsByArm[arm].filter((r) => idSet.has(r.query.id));
    splitRunsByArm[arm] = filtered;
    const baseSummary = summarizeArmRuns(arm, filtered);
    const roundsVals = filtered.map((r) => r.rounds).filter(Number.isFinite);
    const errVals = filtered.map((r) => r.errorBound).filter(Number.isFinite);
    const closedVals = filtered.map((r) => r.gateClosedRate).filter(Number.isFinite);
    const grpVals = filtered.map((r) => r.atomicGroupCount).filter(Number.isFinite);
    const cycStripped = filtered.reduce((acc, r) => acc + (Number(r.cyclicEdgesStripped) || 0), 0);
    arms[arm] = {
      ...baseSummary,
      spec: V43_SIX_ARM_SPECS[arm],
      avgRounds: roundsVals.length > 0 ? avg(roundsVals) : null,
      maxErrorBound: errVals.length > 0 ? round6(Math.max(...errVals)) : null,
      avgGateClosedRate: closedVals.length > 0 ? avg(closedVals) : null,
      avgAtomicGroups: arm === 'A4' && grpVals.length > 0 ? avg(grpVals) : null,
      cyclicEdgesStripped: arm === 'A5' ? cycStripped : 0,
    };
  }

  // Paired PAC-Bayes-kl upper bound for each experimental arm (A1..A5) against A0 with hypothesisCount = 6
  const a0Runs = splitRunsByArm.A0;
  const pacBayesByArm = {};
  const deltasVsA0 = {};
  const a0Metrics = arms.A0;

  for (const arm of V43_SIX_ARMS) {
    if (arm === 'A0') continue;
    const expRuns = splitRunsByArm[arm];
    const diffs = [];
    for (let i = 0; i < a0Runs.length; i += 1) {
      const lossA0 = computeBoundedQueryLoss(a0Runs[i]);
      const lossExp = computeBoundedQueryLoss(expRuns[i]);
      diffs.push(Math.max(-1, Math.min(1, lossExp - lossA0)));
    }
    const pb = pacBayesPairedUpperBound(diffs, { hypothesisCount, delta });
    pacBayesByArm[arm] = {
      arm,
      split: splitName,
      n: pb.sampleCount,
      empiricalMeanDiff: round6(pb.empiricalMean),
      upperBound: round6(pb.upperBound),
      delta: pb.delta,
      hypothesisCount: pb.hypothesisCount,
      passed: Boolean(pb.valid && pb.upperBound <= 0),
    };
    const m = arms[arm];
    const diffOrNull = (a, b) => (a == null || b == null ? null : round6(a - b));
    deltasVsA0[arm] = {
      recallAt1: diffOrNull(m.recallAt1, a0Metrics.recallAt1),
      recallAt5: diffOrNull(m.recallAt5, a0Metrics.recallAt5),
      mrrAt10: diffOrNull(m.mrrAt10, a0Metrics.mrrAt10),
      ndcgAt10: diffOrNull(m.ndcgAt10, a0Metrics.ndcgAt10),
      staleFactErrorRate: diffOrNull(m.staleFactErrorRate, a0Metrics.staleFactErrorRate),
      negativeFalseAnswerRate: diffOrNull(m.negativeFalseAnswerRate, a0Metrics.negativeFalseAnswerRate),
      meanBoundedLoss: diffOrNull(m.meanBoundedLoss, a0Metrics.meanBoundedLoss),
    };
  }

  return {
    split: splitName,
    queryCount: splitQueries.length,
    arms,
    deltasVsA0,
    pacBayesByArm,
  };
}

/**
 * Six-arm pre-registered offline ablation runner (RFC §5).
 * Strictly preserves `runEchoAblation()` and `runEchoV43FiveArmAblation()` unchanged.
 * Uses `hypothesisCount: 6` for PAC-Bayes paired bounds and emits a pre-registration
 * SHA-256 fingerprint plus per-mechanism ablation rows.
 */
const INTERNAL_PREREG_DRY_RUN_TOKEN = Symbol('INTERNAL_PREREG_DRY_RUN_TOKEN');

export function runEchoSixArmAblation(corpusOrOpts = {}, maybeOpts = {}) {
  let opts;
  if (corpusOrOpts && typeof corpusOrOpts === 'object'
    && (Array.isArray(corpusOrOpts.documents) || Array.isArray(corpusOrOpts.queries))) {
    opts = { ...maybeOpts, datasetData: corpusOrOpts };
  } else {
    opts = { ...(corpusOrOpts || {}), ...(maybeOpts || {}) };
  }

  const dataset = loadV43Dataset(opts);
  const measureLatency = Boolean(opts.measureLatency);
  const splitMode = String(opts.split || 'all').trim().toLowerCase();
  if (splitMode !== 'all' && splitMode !== 'dev' && splitMode !== 'holdout') {
    throw new RangeError(`Invalid split option: ${opts.split}. Expected all, dev, or holdout`);
  }
  // P1-11: Lock official 6-arm protocol to hypothesisCount === 6 (cannot be downgraded to evade multiple-testing penalty)
  if (opts.hypothesisCount !== undefined && Number(opts.hypothesisCount) !== V43_SIX_ARMS.length) {
    throw new RangeError(
      `Six-arm ablation protocol locks hypothesisCount=${V43_SIX_ARMS.length}; received ${opts.hypothesisCount}`,
    );
  }
  const hypothesisCount = V43_SIX_ARMS.length;
  const delta = Number.isFinite(Number(opts.delta)) && Number(opts.delta) > 0 && Number(opts.delta) < 1
    ? Number(opts.delta)
    : 0.05;
  const memoryBudget = Number.isFinite(Number(opts.memoryBudget)) && Number(opts.memoryBudget) > 64
    ? Math.floor(Number(opts.memoryBudget))
    : 600;
  const splitSeed = String(opts.splitSeed || 'v43-6arm-prereg-1');
  const holdoutRatio = Number.isFinite(Number(opts.holdoutRatio)) && Number(opts.holdoutRatio) > 0 && Number(opts.holdoutRatio) < 1
    ? Number(opts.holdoutRatio)
    : 0.5;
  const algorithmVersion = 'echo-v4.3.0-6arm-v2';

  const firstExplicitVec = dataset.documents.find((d) => d.vector && d.vector.length > 0)?.vector;
  const dim = firstExplicitVec ? firstExplicitVec.length : V43_BENCH_DIM;

  const docVectors = new Map();
  const corpusVecArray = [];
  for (const doc of dataset.documents) {
    const v = resolveDocVector(doc, dim);
    docVectors.set(doc.id, v);
    corpusVecArray.push(v);
  }
  const queryVectors = new Map();
  for (const queryObj of dataset.queries) {
    queryVectors.set(queryObj.id, resolveQueryVector(queryObj, dim));
  }

  const config = {
    suite: 'v43-6arm',
    algorithmVersion,
    dataset: dataset.name,
    split: splitMode,
    splitSeed,
    holdoutRatio,
    dim,
    hypothesisCount,
    delta,
    memoryBudget,
    measureLatency,
    arms: V43_SIX_ARMS,
    armSpecs: V43_SIX_ARM_SPECS,
  };

  // P1-11: Pre-registration SHA-256 fingerprint computed & verified BEFORE executing any arm,
  // covering vectors, scopes, supersession chains, graph edges, hard constraints, and algorithm version.
  const vecDigest = (vec) => (vec ? Array.from(vec, (x) => Number(Number(x).toFixed(6))) : null);
  const corpusHash = hash(canonical(dataset.documents.map((d) => ({
    id: d.id,
    sessionId: d.sessionId,
    echoSourceId: d.echoSourceId ?? dataset.sourceId ?? null,
    text: d.text,
    t: d.t,
    kind: d.kind ?? null,
    isHardConstraint: Boolean(d.isHardConstraint),
    appendOnly: Boolean(d.appendOnly || d.mutability === 'append_only'),
    mutability: d.mutability ?? null,
    validFromMs: d.validFromMs ?? null,
    validUntilMs: d.validUntilMs ?? null,
    recordedAtMs: d.recordedAtMs ?? null,
    vector: vecDigest(docVectors.get(d.id)),
  }))));
  const supersedesHash = hash(canonical(dataset.supersedes.map((s) => ({
    newerId: s.newerId,
    olderId: s.olderId,
    weight: Number(s.weight ?? 1),
    echoSourceId: s.echoSourceId ?? null,
  }))));
  const graphEdgesHash = hash(canonical(dataset.graphEdges.map((e) => ({
    fromId: e.fromId,
    toId: e.toId,
    kind: e.kind ?? null,
    weight: Number(e.weight ?? 1),
    confidence: Number(e.confidence ?? 1),
    echoSourceId: e.echoSourceId ?? null,
  }))));
  const querySetHash = hash(canonical(dataset.queries.map((q) => ({
    id: q.id,
    sessionId: q.sessionId,
    query: q.query,
    expectedIds: q.expectedIds,
    forbiddenStaleIds: q.forbiddenStaleIds,
    shouldAbstain: Boolean(q.shouldAbstain),
    isHardConstraint: Boolean(q.isHardConstraint),
    vector: vecDigest(queryVectors.get(q.id)),
  }))));
  const configHash = hash(canonical(config));
  const preRegistrationHash = hash(canonical({
    schemaVersion: 'echo-ablation-v43-6arm-1',
    algorithmVersion,
    corpusHash,
    supersedesHash,
    graphEdgesHash,
    querySetHash,
    configHash,
    hypothesisCount,
    delta,
    arms: V43_SIX_ARMS,
  }));

  // P1-11: Public six-arm execution ALWAYS requires a verified 64-hex pre-registration SHA-256 commitment.
  // Dry-run commitment generation is strictly restricted to internal symbol token used only by computeEchoSixArmPreRegistration.
  if (opts[INTERNAL_PREREG_DRY_RUN_TOKEN] === true) {
    return {
      schemaVersion: 'echo-ablation-v43-6arm-1',
      dryRun: true,
      fingerprints: {
        corpusHash,
        supersedesHash,
        graphEdgesHash,
        querySetHash,
        configHash,
        preRegistrationHash,
        preRegistrationVerified: false,
      },
      config,
    };
  }

  const rawExpected = opts.expectedPreRegistrationHash;
  if (rawExpected === undefined || rawExpected === null || String(rawExpected).trim() === '') {
    throw new Error(
      `Pre-registration SHA-256 fingerprint is required before executing formal six-arm ablation (pass expectedPreRegistrationHash or use --print-prereg-hash first; computed=${preRegistrationHash})`,
    );
  }
  const expected = String(rawExpected).trim().toLowerCase();
  if (!/^[a-f0-9]{64}$/.test(expected) || preRegistrationHash !== expected) {
    throw new Error(
      `Pre-registration SHA-256 fingerprint mismatch before execution: expected=${expected}, actual=${preRegistrationHash}`,
    );
  }
  const preRegistrationVerified = true;

  const isotropyFrame = corpusVecArray.length >= 32
    ? buildIsotropyFrame(corpusVecArray, {
      source: dataset.sourceId,
      modelKey: `v43-6arm-det-${dim}`,
      inputNormalized: true,
    })
    : null;

  const splitInfo = splitQueriesBySessionZeroLeak(dataset.queries, { seed: splitSeed, holdoutRatio });
  const adjacency = buildAdjacencyIndex(dataset.graphEdges);

  const runsByArm = Object.fromEntries(V43_SIX_ARMS.map((arm) => [arm, []]));
  for (const queryObj of dataset.queries) {
    const qVec = queryVectors.get(queryObj.id);
    const context = buildBaselineCandidates(dataset, docVectors, adjacency, queryObj, qVec);
    for (const arm of V43_SIX_ARMS) {
      const start = measureLatency ? performance.now() : null;
      const res = runSingleSixArmForQuery(arm, context, queryObj, qVec, isotropyFrame, memoryBudget);
      const elapsedMs = start === null ? null : Number((performance.now() - start).toFixed(4));
      runsByArm[arm].push({
        query: queryObj,
        ...res,
        elapsedMs,
      });
    }
  }

  const gateOpts = { hypothesisCount, delta };
  const devSummary = summarizeSixArmSplit('dev', splitInfo.dev, runsByArm, gateOpts);
  const holdoutSummary = summarizeSixArmSplit('holdout', splitInfo.holdout, runsByArm, gateOpts);
  const allSummary = summarizeSixArmSplit('all', splitInfo.all, runsByArm, gateOpts);
  const primarySummary = splitMode === 'dev'
    ? devSummary
    : (splitMode === 'holdout' ? holdoutSummary : allSummary);

  const hArms = holdoutSummary.arms;
  const hDeltas = holdoutSummary.deltasVsA0;
  const hPb = holdoutSummary.pacBayesByArm;
  const totalHoldoutInfeasible = Object.values(hArms).reduce((acc, m) => acc + (Number(m.infeasibleCount) || 0), 0);
  const totalHoldoutOverflow = Object.values(hArms).reduce((acc, m) => acc + (Number(m.budgetOverflowCount) || 0), 0);

  // RFC §5 "one row per mechanism" attribution table (honest attribution: no duplicated A3 rows, no fake round-trip claim)
  const perMechanismRows = [
    {
      mechanism: '软白化 (soft_whitening)',
      arm: 'A1',
      deltaRecallAt1: hDeltas.A1.recallAt1,
      deltaMrrAt10: hDeltas.A1.mrrAt10,
      deltaNdcgAt10: hDeltas.A1.ndcgAt10,
      pacBayesUpperBound: hPb.A1.upperBound,
      hypothesisCount,
      status: isotropyFrame ? 'measured' : 'insufficient_corpus_for_frame',
      diagnostic: isotropyFrame ? `frame=${isotropyFrame.frameId.slice(0, 12)}` : 'corpus<32',
    },
    {
      mechanism: '连续方向门 (directional_soft_gate)',
      arm: 'A3',
      deltaRecallAt1: null,
      deltaMrrAt10: null,
      deltaNdcgAt10: null,
      pacBayesUpperBound: null,
      hypothesisCount,
      status: 'coupled_with_A3',
      diagnostic: `coupled_with_A3(non_backtracking_bp);not_independently_ablated;avgGateClosedRate=${hArms.A3.avgGateClosedRate ?? 'N/A'}`,
    },
    {
      mechanism: '正边热核 (chebyshev_heat_kernel)',
      arm: 'A2',
      deltaRecallAt1: hDeltas.A2.recallAt1,
      deltaMrrAt10: hDeltas.A2.mrrAt10,
      deltaNdcgAt10: hDeltas.A2.ndcgAt10,
      pacBayesUpperBound: hPb.A2.upperBound,
      hypothesisCount,
      status: 'measured',
      diagnostic: `t=0.8,order=12`,
    },
    {
      mechanism: '无折返 BP (non_backtracking_bp)',
      arm: 'A3',
      deltaRecallAt1: hDeltas.A3.recallAt1,
      deltaMrrAt10: hDeltas.A3.mrrAt10,
      deltaNdcgAt10: hDeltas.A3.ndcgAt10,
      pacBayesUpperBound: hPb.A3.upperBound,
      hypothesisCount,
      status: 'measured_coupled_gate_and_bp',
      diagnostic: `coupled_with_directional_soft_gate;gamma=0.70,avgRounds=${hArms.A3.avgRounds ?? 'N/A'},maxErrBound=${hArms.A3.maxErrorBound ?? 'N/A'}`,
    },
    {
      mechanism: '原文对边际竞争 (marginal_bundle_G)',
      arm: 'A4',
      deltaRecallAt1: hDeltas.A4.recallAt1,
      deltaMrrAt10: hDeltas.A4.mrrAt10,
      deltaNdcgAt10: hDeltas.A4.ndcgAt10,
      pacBayesUpperBound: hPb.A4.upperBound,
      hypothesisCount,
      status: 'measured',
      diagnostic: `protectedTop12,avgAtomicGroups=${hArms.A4.avgAtomicGroups ?? 0},packedGroups=${hArms.A4.atomicGroupsPassedTotal ?? 0}`,
    },
    {
      mechanism: '终端 SCC 拓扑序 (terminal_scc_topo)',
      arm: 'A5',
      deltaRecallAt1: hDeltas.A5.recallAt1,
      deltaMrrAt10: hDeltas.A5.mrrAt10,
      deltaNdcgAt10: hDeltas.A5.ndcgAt10,
      pacBayesUpperBound: hPb.A5.upperBound,
      hypothesisCount,
      status: 'measured',
      diagnostic: `staleErr=${hArms.A5.staleFactErrorRate ?? 'N/A'},cyclicStripped=${hArms.A5.cyclicEdgesStripped}`,
    },
    {
      mechanism: '派生线索层 (derived_clue_layer)',
      arm: 'OPT',
      deltaRecallAt1: null,
      deltaMrrAt10: null,
      deltaNdcgAt10: null,
      pacBayesUpperBound: null,
      hypothesisCount,
      status: 'default_off_opt_in',
      diagnostic: 'original_ptr_routing_only',
    },
    {
      mechanism: '单账户 Round-Trip (budget_account)',
      arm: 'ALL',
      deltaRecallAt1: null,
      deltaMrrAt10: null,
      deltaNdcgAt10: null,
      pacBayesUpperBound: null,
      hypothesisCount,
      status: 'not_measured',
      diagnostic: `full_roundtrip_not_executed;offline_packer_only;budget=${memoryBudget};infeasible=${totalHoldoutInfeasible};overflow=${totalHoldoutOverflow}`,
    },
    {
      mechanism: '既视感认识卡 (dejavu_belief_cards)',
      arm: 'OPT',
      deltaRecallAt1: null,
      deltaMrrAt10: null,
      deltaNdcgAt10: null,
      pacBayesUpperBound: null,
      hypothesisCount,
      status: 'default_off_opt_in',
      diagnostic: 'readonly_clue_source',
    },
  ];

  return {
    schemaVersion: 'echo-ablation-v43-6arm-1',
    fingerprints: {
      algorithmVersion,
      corpusHash,
      supersedesHash,
      graphEdgesHash,
      querySetHash,
      configHash,
      preRegistrationHash,
      preRegistrationVerified,
      isotropyFrameId: isotropyFrame?.frameId ?? null,
    },
    config,
    splits: {
      dev: devSummary,
      holdout: holdoutSummary,
      all: allSummary,
    },
    splitIntegrity: {
      devCount: splitInfo.dev.length,
      holdoutCount: splitInfo.holdout.length,
      allCount: splitInfo.all.length,
      devSessionIds: splitInfo.devSessionIds,
      holdoutSessionIds: splitInfo.holdoutSessionIds,
      sessionOverlapCount: splitInfo.sessionOverlapCount,
      zeroSessionLeak: splitInfo.sessionOverlapCount === 0,
    },
    arms: primarySummary.arms,
    deltasVsA0: holdoutSummary.deltasVsA0,
    pacBayesByArm: holdoutSummary.pacBayesByArm,
    hypothesisCount,
    perMechanismRows,
    methodology: {
      datasetName: dataset.name,
      datasetMeta: dataset.meta,
      documentCount: dataset.documents.length,
      supersedesCount: dataset.supersedes.length,
      graphEdgesCount: dataset.graphEdges.length,
      queryCount: dataset.queries.length,
      isotropyFrameActive: Boolean(isotropyFrame),
      gateEvaluatedOnSplit: 'holdout',
      timingsMeasured: measureLatency,
    },
  };
}

/**
 * Render the RFC §5 "one row per mechanism" ablation table as Markdown.
 */
export function formatPerMechanismAblationTable(result) {
  const rows = Array.isArray(result?.perMechanismRows) ? result.perMechanismRows : [];
  const fmt = (v) => (v === null || v === undefined ? 'N/A' : (Number.isFinite(Number(v)) ? Number(v).toFixed(4) : String(v)));
  const header = [
    '| Mechanism | Arm | ΔRecall@1 | ΔMRR@10 | ΔnDCG@10 | PAC-Bayes UB (H=' + String(result?.hypothesisCount ?? 6) + ') | Status | Diagnostic |',
    '|---|---|---:|---:|---:|---:|---|---|',
  ];
  const body = rows.map((r) => [
    '',
    r.mechanism,
    r.arm,
    fmt(r.deltaRecallAt1),
    fmt(r.deltaMrrAt10),
    fmt(r.deltaNdcgAt10),
    fmt(r.pacBayesUpperBound),
    r.status,
    r.diagnostic,
    '',
  ].join(' | ').trim());
  const fp = result?.fingerprints?.preRegistrationHash
    ? `\nPre-Registration SHA-256: \`${result.fingerprints.preRegistrationHash}\``
    : '';
  return [...header, ...body].join('\n') + fp;
}

export function parseV43CliArgs(argv) {
  const args = {
    suite: null,
    dataset: 'golden80',
    datasetJsonl: null,
    split: 'all',
    measureLatency: true,
    hiveDir: null,
    expectedPreRegistrationHash: null,
    printPreRegHash: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (token.startsWith('--suite=')) args.suite = token.slice('--suite='.length);
    else if (token === '--suite') args.suite = argv[++i];
    else if (token.startsWith('--dataset=')) args.dataset = token.slice('--dataset='.length);
    else if (token === '--dataset') args.dataset = argv[++i];
    else if (token.startsWith('--dataset-jsonl=')) args.datasetJsonl = token.slice('--dataset-jsonl='.length);
    else if (token === '--dataset-jsonl') args.datasetJsonl = argv[++i];
    else if (token.startsWith('--split=')) args.split = token.slice('--split='.length);
    else if (token === '--split') args.split = argv[++i];
    else if (token.startsWith('--hive-dir=')) args.hiveDir = token.slice('--hive-dir='.length);
    else if (token === '--hive-dir') args.hiveDir = argv[++i];
    else if (token.startsWith('--expected-prereg-hash=')) args.expectedPreRegistrationHash = token.slice('--expected-prereg-hash='.length);
    else if (token === '--expected-prereg-hash') args.expectedPreRegistrationHash = argv[++i];
    else if (token === '--print-prereg-hash') args.printPreRegHash = true;
    else if (token === '--no-latency') args.measureLatency = false;
  }
  return args;
}

/**
 * Compute and return the frozen pre-registration SHA-256 commitment WITHOUT running the 6-arm benchmark.
 */
export function computeEchoSixArmPreRegistration(corpusOrOpts = {}, maybeOpts = {}) {
  const isCustomCorpus = corpusOrOpts && typeof corpusOrOpts === 'object'
    && (Array.isArray(corpusOrOpts.documents) || Array.isArray(corpusOrOpts.queries));
  if (isCustomCorpus) {
    return runEchoSixArmAblation(corpusOrOpts, {
      ...maybeOpts,
      [INTERNAL_PREREG_DRY_RUN_TOKEN]: true,
    });
  }
  return runEchoSixArmAblation({
    ...corpusOrOpts,
    [INTERNAL_PREREG_DRY_RUN_TOKEN]: true,
  });
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const parsed = parseV43CliArgs(process.argv.slice(2));
  if (parsed.suite === 'v43-6arm') {
    if (parsed.printPreRegHash) {
      cli(() => process.stdout.write(JSON.stringify(computeEchoSixArmPreRegistration({
        dataset: parsed.dataset,
        datasetJsonl: parsed.datasetJsonl,
        split: parsed.split,
        measureLatency: parsed.measureLatency,
        hiveDir: parsed.hiveDir,
      }), null, 2) + '\n'));
    } else {
      cli(() => process.stdout.write(JSON.stringify(runEchoSixArmAblation({
        dataset: parsed.dataset,
        datasetJsonl: parsed.datasetJsonl,
        split: parsed.split,
        measureLatency: parsed.measureLatency,
        hiveDir: parsed.hiveDir,
        expectedPreRegistrationHash: parsed.expectedPreRegistrationHash,
      }), null, 2) + '\n'));
    }
  } else if (parsed.suite === 'v43-5arm') {
    cli(() => process.stdout.write(JSON.stringify(runEchoV43FiveArmAblation({
      dataset: parsed.dataset,
      datasetJsonl: parsed.datasetJsonl,
      split: parsed.split,
      measureLatency: parsed.measureLatency,
      hiveDir: parsed.hiveDir,
    }), null, 2) + '\n'));
  } else {
    cli(() => process.stdout.write(JSON.stringify(runEchoAblation({ measureLatency: true }), null, 2) + '\n'));
  }
}
