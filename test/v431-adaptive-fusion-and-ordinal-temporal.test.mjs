import test from 'node:test';
import assert from 'node:assert/strict';
import {
  EXTENDED_EN_STOP_WORDS,
  adaptChannelWeights,
  computeChannelSharpness,
  normalizeEnglishStemLite,
  scoreDualFieldBm25f,
  scoreMonotonicBm25Coord,
} from '../src/db/echo-adaptive-fusion.mjs';
import { extractTemporalQuerySpec, filterByOrdinalVisibility } from '../src/db/echo-temporal.mjs';
import { classifyQueryIntent, fuseHybridCandidates, evaluateTextOverlap, evaluateCragGate } from '../src/db/echo-hybrid-search.mjs';

test('channel sharpness distinguishes flat and peaked score distributions and stays finite', () => {
  const flat = computeChannelSharpness([0.600, 0.601, 0.599, 0.6005]);
  const peak = computeChannelSharpness([0.30, 0.31, 0.31, 0.46]);
  assert.ok(flat.rho >= 0 && flat.rho <= 1);
  assert.ok(peak.rho > flat.rho);
  assert.ok(peak.candidateZScores[3] > peak.candidateZScores[0]);
  const degenerate = computeChannelSharpness([3, 3, 3, Number.NaN, Number.POSITIVE_INFINITY]);
  assert.equal(degenerate.count, 3);
  assert.equal(degenerate.rho, 0);
  const extreme = computeChannelSharpness([-1e308, 1e308]);
  assert.ok(Number.isFinite(extreme.rho));
  assert.ok(extreme.candidateZScores.every(Number.isFinite));
});

test('adaptive weights reduce a flat channel and preserve a sharp semantic peak', () => {
  const noisyVector = computeChannelSharpness([0.61, 0.611, 0.609, 0.6105]);
  const sharpVector = computeChannelSharpness([0.31, 0.31, 0.30, 0.47]);
  const sharpFts = computeChannelSharpness([0.10, 0.10, 0.09, 0.32]);
  const degraded = adaptChannelWeights(
    { fts: 0.25, vector: 0.55, ledger: 0.20 },
    { fts: sharpFts, vector: noisyVector, ledger: computeChannelSharpness([0.1, 0.1]) },
  );
  const preserved = adaptChannelWeights(
    { fts: 0.25, vector: 0.55, ledger: 0.20 },
    { fts: sharpFts, vector: sharpVector, ledger: computeChannelSharpness([0.1, 0.1]) },
  );
  assert.ok(degraded.weights.vector < 0.55);
  assert.ok(preserved.weights.vector > preserved.weights.fts);
  assert.ok(degraded.radii.vector >= 10 && degraded.radii.vector <= 40);
  assert.ok(preserved.radii.vector > degraded.radii.vector);
  assert.ok(Object.values(preserved.weights).every(Number.isFinite));
});

test('extended stop words and light stems retain exact field precedence without damaging symbols', () => {
  assert.ok(EXTENDED_EN_STOP_WORDS.size >= 120);
  assert.equal(normalizeEnglishStemLite('university'), normalizeEnglishStemLite('universe'));
  assert.equal(normalizeEnglishStemLite('hobbies'), normalizeEnglishStemLite('hobby'));
  assert.equal(normalizeEnglishStemLite('ERR_CONN_RESET'), 'ERR_CONN_RESET');
  const university = scoreDualFieldBm25f('university', [
    { id: 'surface', text: 'university' },
    { id: 'stem-only', text: 'universe' },
  ]);
  const scores = new Map(university.map((item) => [item.doc.id, item.score]));
  assert.ok(scores.get('surface') > scores.get('stem-only'));
  const hobbies = scoreDualFieldBm25f('hobbies', ['hobby']);
  assert.ok(hobbies[0].score > 0);
  assert.deepEqual(hobbies[0].matchedStem, ['hobbies']);
});

test('BM25 coordination remains strictly monotonic without a fixed saturation ceiling', () => {
  const values = [-1, -10, -100, -1000].map((bm25) => scoreMonotonicBm25Coord(bm25, 0.4));
  assert.ok(values.every(Number.isFinite));
  assert.ok(values[0] < values[1] && values[1] < values[2] && values[2] < values[3]);
  assert.ok(values[3] > 1);
});

test('ordinal anchors parse English operators and Chinese numerals through 999', () => {
  assert.deepEqual(extractTemporalQuerySpec('at chapter 12').ordinalAnchor, {
    value: 12, operator: 'at', unit: 'chapter', raw: 'at chapter 12',
  });
  assert.deepEqual(extractTemporalQuerySpec('before session 10').ordinalAnchor, {
    value: 10, operator: 'before', unit: 'session', raw: 'before session 10',
  });
  assert.equal(extractTemporalQuerySpec('after version 7').ordinalAnchor.operator, 'after');
  assert.equal(extractTemporalQuerySpec('第十二章').ordinalAnchor.value, 12);
  assert.equal(extractTemporalQuerySpec('第九百九十九阶段').ordinalAnchor.value, 999);
  assert.equal(extractTemporalQuerySpec('第十二章之前').ordinalAnchor.operator, 'before');
  assert.deepEqual(extractTemporalQuerySpec('截至第一期').ordinalAnchor, {
    value: 1, operator: 'by', unit: '期', raw: '截至第一期',
  });
  assert.deepEqual(extractTemporalQuerySpec('第3次之前').ordinalAnchor, {
    value: 3, operator: 'before', unit: '次', raw: '第3次之前',
  });
  assert.equal(extractTemporalQuerySpec('我们第一次去日本是什么时候？').ordinalAnchor, null);
  assert.equal(extractTemporalQuerySpec('第二次面试问了什么？').ordinalAnchor, null);
  assert.equal(extractTemporalQuerySpec('第三步怎么配置？').ordinalAnchor, null);
  assert.equal(extractTemporalQuerySpec('第一期预算多少？').ordinalAnchor, null);
});

test('ordinal visibility enforces causal boundaries and packs visible relevance to topK', () => {
  const items = Array.from({ length: 20 }, (_, index) => ({ id: index + 1, seq: index + 1 }));
  const atTwelve = extractTemporalQuerySpec('by chapter 12');
  const visible = filterByOrdinalVisibility(items, atTwelve, { topK: 6 });
  assert.deepEqual(visible.map((item) => item.seq), [1, 2, 3, 4, 5, 6]);
  assert.equal(filterByOrdinalVisibility(items, extractTemporalQuerySpec('before round 4'), { topK: 10 }).at(-1).seq, 3);
  assert.equal(filterByOrdinalVisibility(items, extractTemporalQuerySpec('after step 18'), { topK: 10 })[0].seq, 19);
  const ptrOnly = [{ ptr: 'log:s#seq=4' }, { ptr: 'log:s#seq=5' }];
  assert.deepEqual(filterByOrdinalVisibility(ptrOnly, extractTemporalQuerySpec('at turn 4'), { topK: 6 }), [ptrOnly[0]]);

  // seq: null / '' must not coerce to 0; must fall through to #seq=N or respect keepUnknown
  const nullAndEmpty = [
    { id: 'null-with-ptr-late', seq: null, ptr: 'log:s#seq=10' },
    { id: 'empty-with-ptr-early', seq: '', ptr: 'log:s#seq=2' },
    { id: 'null-unknown', seq: null, ptr: 'mo:ledger-1' },
    { id: 'empty-unknown', seq: '', ptr: 'mo:ledger-2' },
  ];
  const strict = filterByOrdinalVisibility(nullAndEmpty, extractTemporalQuerySpec('at chapter 4'), { topK: 6, keepUnknown: false });
  assert.deepEqual(strict.map((item) => item.id), ['empty-with-ptr-early']);
  const withUnknown = filterByOrdinalVisibility(nullAndEmpty, extractTemporalQuerySpec('at chapter 4'), { topK: 6, keepUnknown: true });
  assert.deepEqual(withUnknown.map((item) => item.id), ['empty-with-ptr-early', 'null-unknown', 'empty-unknown']);
});

test('hybrid fusion repairs a missing overlap contract and keeps FTS weight intact', () => {
  const query = 'ordinary retrieval question';
  const intent = classifyQueryIntent(query);
  const fused = fuseHybridCandidates({
    ftsItems: [{ key: 'fts-only-contract-missing' }],
    vectorItems: [{ key: 'vector', vectorScore: 0 }],
    intent,
    weights: { fts: 0.75, vector: 0.25, ledger: 0 },
    query,
    selectionLimit: 2,
  });
  const fts = fused.find((item) => item.key === 'fts-only-contract-missing');
  const vector = fused.find((item) => item.key === 'vector');
  assert.ok(fts.rrfScore > vector.rrfScore);
  assert.ok(Math.abs(fts.rrfScore - 0.75 / 61) < 1e-6);

  const auto = fuseHybridCandidates({
    ftsItems: [{ key: 'text-bearing', text: 'university retrieval systems' }],
    intent: classifyQueryIntent('university retrieval'),
    query: 'university retrieval',
    weights: { fts: 1, vector: 0, ledger: 0 },
  });
  assert.ok(auto[0].overlap.weightedLexicalCoverage > 0);
  assert.ok(evaluateTextOverlap('universe', classifyQueryIntent('university')).weightedLexicalCoverage
    < evaluateTextOverlap('university', classifyQueryIntent('university')).weightedLexicalCoverage);
});

test('raw-vector CRAG decisions use within-query Z calibration when enough candidates exist', () => {
  const makeCandidates = (scores) => scores.map((vectorScore, index) => ({
    key: `v${index}`,
    score: 0.016 - index * 0.001,
    vectorScore,
    rawScore: vectorScore,
    channels: ['vector'],
    text: 'unrelated evidence',
    overlap: { lexicalCoverage: 0, weightedLexicalCoverage: 0, exactSymbolCoverage: 0, onlyGenericHits: false },
  }));
  const flat = evaluateCragGate({ query: 'configure', candidates: makeCandidates([0.621, 0.620, 0.619]) });
  const peak = evaluateCragGate({ query: 'configure', candidates: makeCandidates([0.94, 0.62, 0.61]) });
  assert.equal(flat.verdict, 'abstain');
  assert.ok(flat.signals.vectorZScore < 2.6);
  assert.equal(peak.verdict, 'high');
  assert.ok(peak.signals.vectorZScore >= 4.5);
});

test('OOV hard lock yields only to sharp, independent lexical and semantic support', () => {
  const candidates = [
    {
      key: 'supported', score: 0.016, vectorScore: 0.61, channels: ['fts', 'vector'],
      channelZScores: { fts: 2.2, vector: 0.4 }, text: 'AtlasShard execution rule',
      overlap: { lexicalCoverage: 0.3, weightedLexicalCoverage: 0.3, exactSymbolCoverage: 0, onlyGenericHits: false },
    },
    { key: 'noise-a', score: 0.015, vectorScore: 0.609, channels: ['vector'], text: 'unrelated material' },
    { key: 'noise-b', score: 0.014, vectorScore: 0.608, channels: ['vector'], text: 'unrelated material' },
  ];
  const gate = evaluateCragGate({ query: 'AtlasShard Magnetosphere Cryostat', candidates });
  assert.equal(gate.locks.oovLock, false);
});
