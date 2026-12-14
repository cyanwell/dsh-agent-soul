import test from 'node:test';
import assert from 'node:assert/strict';
import { extractTemporalQuerySpec, computeBitemporalBoost, computeBitemporalConflictProvenance } from '../src/db/echo-temporal.mjs';
import { signedEdgeRerank, buildExactSupersedeEdges } from '../src/db/echo-signed-rerank.mjs';
import { arbitrateTurnBudget, MAX_PAGE_IN_CAP } from '../src/vctx/budget-arbiter.mjs';
import { MULTIHOP_REL_RE, applySessionDiversityQuota, evaluateCragGate, fuseHybridCandidates, INTENT_WEIGHTS } from '../src/db/echo-hybrid-search.mjs';

test('strict supersede dominance survives weak evidence, chains, and cycles', () => {
  const items = signedEdgeRerank([{ baseScore: 0.1 }, { baseScore: 1 }, { baseScore: 4 }], [
    { fromIdx: 0, toIdx: 1, polarity: -1, weight: 1 }, { fromIdx: 1, toIdx: 2, polarity: -1, weight: 1 },
  ]).items;
  const rank = Object.fromEntries(items.map((x) => [x.originalIdx, x.rankScore]));
  assert.ok(rank[0] > rank[1], 'weak replacement must outrank old evidence');
  assert.ok(rank[1] > rank[2], 'chain order must be transitive');
  const cycle = signedEdgeRerank([{ baseScore: 1 }, { baseScore: 2 }, { baseScore: 0.5 }], [
    { fromIdx: 0, toIdx: 1, polarity: -1, weight: 1 }, { fromIdx: 1, toIdx: 0, polarity: -1, weight: 1 }, { fromIdx: 2, toIdx: 1, polarity: -1, weight: 1 },
  ]);
  assert.ok(cycle.stats.cycleEdgesSkipped >= 2);
  assert.equal(cycle.items.length, 3);
});

test('source scoped supersede IDs do not cross hit different sources', () => {
  const candidates = [
    { id: 'old', echoSourceId: 'source-a' }, { id: 'old', echoSourceId: 'source-b' },
    { id: 'new', echoSourceId: 'source-a', supersedesId: 'old' },
  ];
  const edges = buildExactSupersedeEdges(candidates);
  assert.deepEqual(edges.map(({ fromIdx, toIdx }) => [fromIdx, toIdx]), [[2, 0]]);
});

test('single page input and custom cap never exceed MAX_PAGE_IN_CAP', () => {
  const result = arbitrateTurnBudget({ B_total: 100_000, pageCap: 90_000, C_S123: 0, C_S4: 0, C_nav: 0, C_S6_reserve: 0 });
  assert.ok(result.B_page_in <= MAX_PAGE_IN_CAP);
  assert.ok(result.total <= result.B_total);
});

test('bilingual dates, relative intervals, ordering intent, and bitemporal boost', () => {
  const now = Date.UTC(2025, 5, 20, 12);
  const cases = [
    ['2024-05-12', Date.UTC(2024, 4, 12)], ['2024年5月12日', Date.UTC(2024, 4, 12)],
    ['May 2024', Date.UTC(2024, 4, 1)], ['2024/05/12', Date.UTC(2024, 4, 12)],
    ['yesterday', Date.UTC(2025, 5, 19)], ['last week', Date.UTC(2025, 5, 9)],
    ['two weeks ago', now - 14 * 86_400_000], ['last May', Date.UTC(2025, 4, 1)],
    ['昨天', Date.UTC(2025, 5, 19)], ['上个月', Date.UTC(2025, 4, 1)],
  ];
  for (const [q, start] of cases) assert.equal(extractTemporalQuerySpec(q, now).window.startMs, start, q);
  const between = extractTemporalQuerySpec('between 2024-01-01 and 2024-03-01', now);
  assert.equal(between.window.endMs, Date.UTC(2024, 2, 1) + 86_400_000 - 1);
  assert.equal(extractTemporalQuerySpec('before 2024-05-12', now).window.endMs, Date.UTC(2024, 4, 12) - 1);
  assert.equal(extractTemporalQuerySpec('after 2024-05-12', now).window.startMs, Date.UTC(2024, 4, 13));
  assert.equal(extractTemporalQuerySpec('sort chronologically from earliest to latest', now).direction, 'chronological');
  assert.equal(extractTemporalQuerySpec('find the earliest event', now).direction, 'earliest');
  const spec = extractTemporalQuerySpec('on 2024-05-12', now);
  assert.ok(computeBitemporalBoost({ validAt: '2024-05-12T12:00:00Z' }, spec) > 0);
  assert.equal(computeBitemporalBoost({ text: 'unknown date' }, spec), 0);
});

test('bitemporal provenance separates event and record time and only trusts safe same-source supersedes', () => {
  const now = Date.UTC(2025, 0, 1);
  const spec = { hasTemporal: true, nowMs: now, window: { startMs: Date.UTC(2024, 2, 1), endMs: Date.UTC(2024, 2, 31, 23, 59, 59, 999) } };
  const input = [
    { id: 'old', key: 'old', echoSourceId: 's1', eventAt: '2024-03-05T00:00:00Z', recordedAt: '2024-03-05T01:00:00Z', supersededBy: 'new' },
    { id: 'new', key: 'new', echoSourceId: 's1', eventAt: '2024-03-05T00:00:00Z', recordedAt: '2024-04-02T00:00:00Z', supersedesId: 'old', evidenceScore: 0.7 },
    { id: 'foreign', key: 'foreign', echoSourceId: 's2', eventAt: '2024-03-05T00:00:00Z', supersedesId: 'old' },
    { id: 'append', key: 'append', echoSourceId: 's1', mutability: 'append_only', eventAt: '2024-03-05T00:00:00Z', supersededBy: 'new' },
    { id: 'future', key: 'future', echoSourceId: 's3', eventAt: '2026-03-01T00:00:00Z', recordedAt: '2024-03-02T00:00:00Z' },
    { id: 'unknown', key: 'unknown', echoSourceId: 's4' },
    { id: 'chron-old', key: 'chron-old', echoSourceId: 's5', eventAt: '2024-03-04T00:00:00Z', recordedAt: '2024-03-04T00:00:00Z', supersededBy: 'chron-new' },
    { id: 'chron-new', key: 'chron-new', echoSourceId: 's5', eventAt: '2024-03-04T00:00:00Z', recordedAt: '2024-03-03T00:00:00Z', supersedesId: 'chron-old' },
    { id: 'record-only', key: 'record-only', echoSourceId: 's6', recordedAt: '2024-03-06T00:00:00Z' },
  ];
  const before = structuredClone(input);
  const diagnostics = computeBitemporalConflictProvenance(input, spec, { maxBoost: 0.03, maxPenalty: 0.07 });
  assert.equal(diagnostics[0].eventTime, Date.parse('2024-03-05T00:00:00Z'));
  assert.equal(diagnostics[0].recordedTime, Date.parse('2024-03-05T01:00:00Z'));
  assert.equal(diagnostics[0].supersededBy, 'new');
  assert.deepEqual(diagnostics[0].conflictCandidateIds, ['new']);
  assert.deepEqual(diagnostics[1].conflictCandidateIds, ['old']);
  assert.equal(diagnostics[0].delta, -0.07);
  assert.equal(diagnostics[1].delta, 0.03);
  assert.equal(diagnostics[2].supersededBy, null, 'cross-source supersede references are ignored');
  assert.equal(diagnostics[3].supersededBy, null, 'append-only records never form conflict edges');
  assert.equal(diagnostics[4].matchedWindow, false, 'future event time does not match a historical window');
  assert.equal(diagnostics[5].delta, 0, 'missing timestamps remain neutral');
  assert.equal(diagnostics[6].supersededBy, null, 'a supersede link that contradicts record-time order is rejected');
  assert.equal(diagnostics[8].matchedWindow, true, 'record time supplies a window match when event time is absent');
  assert.equal(diagnostics[8].eventTime, null);
  assert.equal(diagnostics[8].recordedTime, Date.parse('2024-03-06T00:00:00Z'));
  assert.deepEqual(input, before, 'provenance calculation does not mutate retrieval evidence or candidates');
  assert.equal(input[1].evidenceScore, 0.7);
});

test('bitemporal interval boundaries include validFrom and validTo endpoints', () => {
  const start = Date.UTC(2024, 0, 1);
  const end = Date.UTC(2024, 0, 2);
  const spec = { hasTemporal: true, window: { startMs: start, endMs: end } };
  const result = computeBitemporalConflictProvenance([
    { id: 'at-start', echoSourceId: 's', validFrom: start },
    { id: 'at-end', echoSourceId: 's', validFrom: end, validTo: end },
    { id: 'after', echoSourceId: 's', eventAt: end + 1 },
  ], spec);
  assert.equal(result[0].matchedWindow, true);
  assert.equal(result[1].matchedWindow, true);
  assert.equal(result[2].matchedWindow, false);
});

test('conflict provenance adjusts order only and leaves retrieval evidence and CRAG decision intact', () => {
  const query = 'current policy value';
  const temporalSpec = { hasTemporal: true, direction: 'latest', window: null };
  const intent = { query, hasTemporal: true, temporalBias: 'latest', hasExactSymbols: false, exactSymbols: [], weakSymbols: [], hasNegation: false, weights: INTENT_WEIGHTS.balanced };
  const shared = [
    { key: 'old', id: 'old', echoSourceId: 'same', text: 'current policy value', eventAt: '2024-01-01T00:00:00Z', recordedAt: '2024-01-01T00:00:00Z', supersededBy: 'new', overlap: { lexicalCoverage: 1, weightedLexicalCoverage: 1, exactSymbolCoverage: 0, onlyGenericHits: false } },
    { key: 'new', id: 'new', echoSourceId: 'same', text: 'current policy value', eventAt: '2024-01-01T00:00:00Z', recordedAt: '2024-02-01T00:00:00Z', supersedesId: 'old', overlap: { lexicalCoverage: 1, weightedLexicalCoverage: 1, exactSymbolCoverage: 0, onlyGenericHits: false } },
  ];
  const base = { ftsItems: shared, weights: INTENT_WEIGHTS.balanced, intent, query, temporalSpec, selectionLimit: 5 };
  const withProvenance = fuseHybridCandidates(base);
  const withoutProvenance = fuseHybridCandidates({ ...base, enableBitemporalConflictProvenance: false });
  const evidenceById = Object.fromEntries(withoutProvenance.map(c => [c.id, c.score]));
  for (const c of withProvenance) assert.equal(c.evidenceScore, evidenceById[c.id]);
  assert.equal(withProvenance.find(c => c.id === 'old').temporalProvenance.reason, 'superseded_current');
  const gate = (candidates) => evaluateCragGate({ query, candidates }).verdict;
  assert.equal(gate(withProvenance), gate(withoutProvenance));
  assert.deepEqual(shared[0].score, undefined, 'fusion does not write scores to source candidates');
});

test('English aggregation intent triggers diversity and keeps multiple sessions in top-k', () => {
  assert.match('List all mentions across sessions', MULTIHOP_REL_RE);
  const candidates = [
    ...Array.from({ length: 8 }, (_, i) => ({ key: 'a' + i, session: 'A', score: 1 - i / 100 })),
    { key: 'b1', session: 'B', score: 0.7 }, { key: 'c1', session: 'C', score: 0.6 },
  ];
  const top = applySessionDiversityQuota(candidates, { query: 'List all mentions across sessions', limit: 6 }).slice(0, 6);
  assert.ok(new Set(top.map((x) => x.session)).size >= 3);
});

test('CRAG flags supported multi-channel evidence and strictly abstains on no evidence', () => {
  const supported = evaluateCragGate({ query: 'Which sessions mentioned the policy?', candidates: [{
    score: 0.004, channels: ['fts', 'ledger'], text: 'policy mentioned in session notes',
    overlap: { lexicalCoverage: 0.25, weightedLexicalCoverage: 0.25, exactSymbolCoverage: 0, onlyGenericHits: false },
  }] });
  assert.equal(supported.abstained, false);
  assert.equal(supported.verdict, 'ambiguous');
  const empty = evaluateCragGate({ query: 'What happened?', candidates: [] });
  assert.equal(empty.abstained, true);
  assert.equal(empty.verdict, 'abstain');
});
