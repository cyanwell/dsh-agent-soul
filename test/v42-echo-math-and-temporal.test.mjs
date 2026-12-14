import test from 'node:test';
import assert from 'node:assert/strict';
import { extractTemporalQuerySpec, computeBitemporalBoost } from '../src/db/echo-temporal.mjs';
import { signedEdgeRerank, buildExactSupersedeEdges } from '../src/db/echo-signed-rerank.mjs';
import { arbitrateTurnBudget, MAX_PAGE_IN_CAP } from '../src/vctx/budget-arbiter.mjs';
import { MULTIHOP_REL_RE, applySessionDiversityQuota, evaluateCragGate } from '../src/db/echo-hybrid-search.mjs';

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
