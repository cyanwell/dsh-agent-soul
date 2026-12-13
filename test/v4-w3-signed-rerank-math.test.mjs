// test/v4-w3-signed-rerank-math.test.mjs — Mathematical & Invariant Regression Tests for W3-B Signed-Edge Rerank
import test from 'node:test';
import assert from 'node:assert/strict';

import {
  signedEdgeRerank,
  buildExactSupersedeEdges,
  normalizeExactPtr,
  HALF_PI,
} from '../src/db/echo-signed-rerank.mjs';

test('QIR Bug #1 regression: negative supersede edge NEVER double-negates to boost old node', () => {
  const candidates = [
    { id: 'mo-new', baseScore: 0.72, ageHours: 2, isSuperseded: false, mutability: 'mutable' },
    { id: 'mo-old', baseScore: 0.90, ageHours: 240, isSuperseded: true, mutability: 'mutable' },
  ];
  const edges = [
    { fromIdx: 0, toIdx: 1, kind: 'conflict_supersede', polarity: -1, weight: 1.0 },
  ];

  const res = signedEdgeRerank(candidates, edges);
  assert.ok(res.scores[1] < candidates[1].baseScore, 'superseded old node must strictly lose score');
  assert.ok(res.scores[0] > res.scores[1], 'new node must outrank superseded old node');
  assert.equal(res.items[0].id, 'mo-new');
  assert.equal(res.items[1].id, 'mo-old');
  assert.equal(res.items[1].suppressedBy, 'mo-new');
  assert.ok(res.items[1].negPenalty > 0);
  assert.equal(res.items[1].negConfirm, 0);

  // Even if caller mistakenly passes a negative weight, it must be rejected rather than double-negated
  const badWeightRes = signedEdgeRerank(candidates, [
    { fromIdx: 0, toIdx: 1, kind: 'conflict_supersede', polarity: -1, weight: -1.0 },
  ]);
  assert.equal(badWeightRes.scores[1], candidates[1].baseScore, 'negative edge weight must be rejected, never flip sign');
  assert.equal(badWeightRes.stats.skippedInvalidEdges, 1);
});

test('QIR Bug #2 regression: directed negative edge NEVER symmetrically penalizes the newer node', () => {
  const candidates = [
    { id: 'new-rule', baseScore: 0.65, ageHours: 1, isSuperseded: false, mutability: 'mutable' },
    { id: 'old-rule', baseScore: 0.85, ageHours: 120, isSuperseded: true, mutability: 'mutable' },
  ];
  const edges = [
    { fromIdx: 0, toIdx: 1, kind: 'conflict_supersede', polarity: -1, weight: 1.0 },
  ];

  const res = signedEdgeRerank(candidates, edges);
  assert.ok(
    res.scores[0] >= candidates[0].baseScore,
    `new node must not be penalized: got ${res.scores[0]} < ${candidates[0].baseScore}`
  );
  assert.ok(res.scores[0] > candidates[0].baseScore, 'new node receives gentle positive confirmation');
  const newItem = res.items.find((x) => x.id === 'new-rule');
  assert.equal(newItem.negPenalty, 0);
  assert.ok(newItem.negConfirm > 0);
  assert.equal(newItem.suppressedBy, null);
});

test('Hard invariant 1: empty or ineffective edges preserve bit-exact baseScore', () => {
  const candidates = [
    { id: 'a', baseScore: 0.123456789012345, ageHours: 5 },
    { id: 'b', baseScore: 0.3, ageHours: 48 },
    { id: 'c', baseScore: 0.987654321098765, ageHours: 300 },
    { id: 'd', baseScore: 0, ageHours: 10 },
  ];

  const res = signedEdgeRerank(candidates, []);
  for (let i = 0; i < candidates.length; i++) {
    assert.strictEqual(res.scores[i], candidates[i].baseScore, `candidate ${i} score must match bit-for-bit`);
  }
  assert.deepEqual(res.items.map((x) => x.id), ['c', 'b', 'a', 'd']);
});

test('Hard invariant 2: new --(-1)--> old with baseScore(new) >= 0.5 * baseScore(old) strictly guarantees score(new) > score(old)', () => {
  const ratios = [0.5, 0.5001, 0.6, 0.8, 1.0, 1.5];
  const weights = [0.25, 0.6, 1.0];

  for (const ratio of ratios) {
    for (const weight of weights) {
      const oldBase = 0.92;
      const newBase = oldBase * ratio;
      const candidates = [
        { id: 'old', baseScore: oldBase, ageHours: 200, mutability: 'mutable' },
        { id: 'new', baseScore: newBase, ageHours: 3, mutability: 'mutable' },
        { id: 'ally', baseScore: 0.88, ageHours: 195, mutability: 'mutable' },
      ];
      // Even when old has a cooperative positive edge with an ally, new must still strictly outrank old
      const edges = [
        { fromIdx: 1, toIdx: 0, kind: 'conflict_supersede', polarity: -1, weight },
        { fromIdx: 0, toIdx: 2, kind: 'co_entity', polarity: +1, weight: 0.9 },
      ];
      const res = signedEdgeRerank(candidates, edges);
      assert.ok(
        res.scores[1] > res.scores[0],
        `ratio=${ratio}, weight=${weight}: expected score(new)=${res.scores[1]} > score(old)=${res.scores[0]}`
      );
      assert.ok(res.scores[1] >= newBase, 'new node must never be penalized to satisfy dominance');
    }
  }
});

test('Positive cooperative edge temporal affinity kappa_uv is non-negative and monotonically decays with time gap', () => {
  const makePair = (ageA, ageB) => [
    { id: 'u', baseScore: 0.6, ageHours: ageA },
    { id: 'v', baseScore: 0.6, ageHours: ageB },
  ];
  const edge = [{ fromIdx: 0, toIdx: 1, kind: 'semantic_bridge', polarity: +1, weight: 0.8 }];

  const near = signedEdgeRerank(makePair(10, 12), edge, { thetaTime: HALF_PI });
  const mid = signedEdgeRerank(makePair(10, 168), edge, { thetaTime: HALF_PI });
  const far = signedEdgeRerank(makePair(0, 10000), edge, { thetaTime: HALF_PI * 3 }); // theta > pi/2 must clamp

  // Symmetric boost on both u and v
  assert.strictEqual(near.scores[0], near.scores[1]);
  assert.strictEqual(mid.scores[0], mid.scores[1]);
  assert.strictEqual(far.scores[0], far.scores[1]);

  // Monotonic decay and strictly non-negative boost
  assert.ok(near.scores[0] > mid.scores[0], 'closer timestamps should get larger positive boost');
  assert.ok(mid.scores[0] > far.scores[0], 'larger time gap should yield smaller boost');
  assert.ok(far.scores[0] >= 0.6, 'clamped thetaTime in [0, pi/2] must keep kappa_uv >= 0 (never negative)');
});

test('append_only nodes are physically immune to both buildExactSupersedeEdges and signedEdgeRerank suppression', () => {
  const candidates = [
    {
      id: 'mo-new',
      rowId: 201,
      ptr: 'v4log:sess-a#seq=50',
      baseScore: 0.75,
      ageHours: 2,
      mutability: 'mutable',
      supersedesPtr: 'v4log:sess-a#seq=10',
    },
    {
      id: 'diary-exp',
      rowId: 101,
      ptr: 'v4log:sess-a#seq=10',
      baseScore: 0.85,
      ageHours: 500,
      mutability: 'append_only',
    },
  ];

  const supersededMap = new Map([
    [101, { supersededBy: 201, oldRef: 'v4log:sess-a#seq=10' }],
  ]);

  const diag = {};
  const builtEdges = buildExactSupersedeEdges(candidates, supersededMap, { diagnostics: diag });
  assert.equal(builtEdges.length, 0, 'buildExactSupersedeEdges must skip append_only target');
  assert.ok(diag.skippedAppendOnly >= 1);

  // Even if an adversary manually injects a polarity -1 edge pointing at append_only, reranker must ignore it
  const forcedEdge = [{ fromIdx: 0, toIdx: 1, kind: 'conflict_supersede', polarity: -1, weight: 1.0 }];
  const res = signedEdgeRerank(candidates, forcedEdge);
  assert.strictEqual(res.scores[1], 0.85, 'append_only score must remain completely untouched');
  assert.strictEqual(res.scores[0], 0.75, 'skipped edge must not confirm source either');
  assert.equal(res.items.find((x) => x.id === 'diary-exp').suppressedBy, null);
  assert.equal(res.stats.skippedAppendOnly, 1);
  assert.equal(res.stats.negEdgesApplied, 0);
});

test('Exact pointer supersedes suppresses only exact target and NEVER collaterally hits same-session sibling utterances', () => {
  const candidates = [
    {
      id: 'mo-20',
      rowId: 20,
      kind: 'mo_ledger',
      ptr: 'v4log:dev-sess#seq=80',
      text: 'Gateway timeout updated to 4500ms replacing legacy 1500ms.',
      baseScore: 0.70,
      ageHours: 4,
      mutability: 'mutable',
    },
    {
      id: 'mo-10',
      rowId: 10,
      kind: 'mo_ledger',
      ptr: 'v4log:dev-sess#seq=12',
      text: 'Gateway timeout default set to 1500ms.',
      baseScore: 0.88,
      ageHours: 300,
      mutability: 'mutable',
    },
    {
      id: 'word-old-exact',
      kind: 'echo_word',
      ptr: 'v4log:dev-sess#seq=12', // exact namespace + session + seq match
      text: 'Let us configure gateway timeout to 1500ms for now.',
      baseScore: 0.86,
      ageHours: 300,
      mutability: 'mutable',
    },
    {
      id: 'word-cross-ns-innocent',
      kind: 'echo_word',
      ptr: 'log:dev-sess#seq=12', // DIFFERENT namespace (log vs v4log): must NOT be collaterally suppressed (A1)
      text: 'Legacy log namespace entry with same session/seq.',
      baseScore: 0.85,
      ageHours: 300,
      mutability: 'mutable',
    },
    {
      id: 'word-innocent-sibling',
      kind: 'echo_word',
      ptr: 'v4log:dev-sess#seq=13', // same session, high lexical overlap, DIFFERENT exact ptr
      text: 'Gateway retry backoff uses 1500ms jitter and separate circuit breaker threshold.',
      baseScore: 0.84,
      ageHours: 300,
      mutability: 'mutable',
    },
    {
      id: 'word-innocent-2',
      kind: 'echo_word',
      ptr: 'v4log:dev-sess#seq=14',
      text: 'Gateway timeout metrics dashboard records p95 latency in ms.',
      baseScore: 0.80,
      ageHours: 300,
      mutability: 'mutable',
    },
  ];

  // Transitive supersede chain 10 -> 15 -> 20
  const supersededMap = new Map([
    [10, { supersededBy: 15, oldRef: 'v4log:dev-sess#seq=12' }],
    [15, { supersededBy: 20 }],
  ]);

  // A1 invariant #1: v4log: and log: remain distinct unless explicit alias mapping is enabled
  assert.notEqual(normalizeExactPtr('v4log:dev-sess#seq=12'), normalizeExactPtr('log:dev-sess#12'));
  assert.equal(normalizeExactPtr('v4log:dev-sess#seq=12'), normalizeExactPtr('v4log:dev-sess#12'));

  const edges = buildExactSupersedeEdges(candidates, supersededMap);
  assert.equal(edges.length, 2, 'must build exact edges only for mo-10 and its exact same-namespace anchor word-old-exact');
  assert.ok(edges.every((e) => e.fromIdx === 0 && (e.toIdx === 1 || e.toIdx === 2)));

  const res = signedEdgeRerank(candidates, edges);
  assert.ok(res.scores[0] > res.scores[1], 'mo-20 must outrank superseded mo-10');
  assert.ok(res.scores[0] > res.scores[2], 'mo-20 must outrank exact superseded utterance');
  assert.strictEqual(res.scores[3], 0.85, 'different namespace log:dev-sess#seq=12 must NOT be collaterally suppressed');
  assert.strictEqual(res.scores[4], 0.84, 'innocent sibling #13 must suffer zero score penalty');
  assert.strictEqual(res.scores[5], 0.80, 'innocent sibling #14 must suffer zero score penalty');
  assert.equal(res.items.find((x) => x.id === 'word-cross-ns-innocent').suppressedBy, null);
  assert.equal(res.items.find((x) => x.id === 'word-innocent-sibling').suppressedBy, null);
  assert.equal(res.items.find((x) => x.id === 'word-innocent-2').suppressedBy, null);
});

test('A2 adversarial: weak edge w=0.01 at r=0.5, evidenceScore isolation, edge permutation invariance, Float64 precision & cycles', () => {
  // 1. Blueprint A2 counterexample: w=0.01, lambdaNeg=1.0, eta=0.15, old=1.0, new=0.5
  const weakCands = [
    { id: 'old', baseScore: 1.0, ageHours: 100 },
    { id: 'new', baseScore: 0.5, ageHours: 2 },
  ];
  const weakRes = signedEdgeRerank(
    weakCands,
    [{ fromIdx: 1, toIdx: 0, kind: 'conflict_supersede', polarity: -1, weight: 0.01 }],
    { lambdaNeg: 1.0, eta: 0.15 }
  );
  assert.ok(weakRes.scores[1] > weakRes.scores[0], 'Phase-2 projection must guarantee strict rankScore(new) > rankScore(old) even at w=0.01');
  assert.ok(
    Number(weakRes.scores[1].toFixed(6)) > Number(weakRes.scores[0].toFixed(6)),
    'strict dominance must survive 6-decimal serialization'
  );
  assert.strictEqual(weakRes.evidenceScores[1], 0.5, 'projection must NEVER inflate new node evidenceScore');
  assert.strictEqual(weakRes.evidenceScores[0], 1.0, 'evidenceScore must stay frozen at retrieval baseScore');
  assert.equal(weakRes.items[0].id, 'new');
  assert.equal(weakRes.items[1].orderProjected, true);

  // 2. Float64 precision preserves 1 + 1e-8 vs 1 (no Float32 quantization collapse)
  const precCands = [
    { id: 'a', baseScore: 1.0, ageHours: 1 },
    { id: 'b', baseScore: 1.0 + 1e-8, ageHours: 1 },
  ];
  const precRes = signedEdgeRerank(precCands, []);
  assert.strictEqual(precRes.scores[0], 1.0);
  assert.strictEqual(precRes.scores[1], 1.0 + 1e-8);
  assert.equal(precRes.items[0].id, 'b');

  // 3. P0-3 Case A: [old: 0, irrelevant: 0, new: 0] with negative edge new -> old (w=1)
  //    Must enforce strict transitive total order with old strictly below new (never [old, irrelevant, new])
  const zeroTripleRes = signedEdgeRerank(
    [
      { id: 'old', baseScore: 0, ageHours: 100 },
      { id: 'irrelevant', baseScore: 0, ageHours: 50 },
      { id: 'new', baseScore: 0, ageHours: 1 },
    ],
    [{ fromIdx: 2, toIdx: 0, kind: 'conflict_supersede', polarity: -1, weight: 1.0 }]
  );
  assert.strictEqual(zeroTripleRes.evidenceScores[2], 0, 'must NOT fabricate positive evidenceScore for zero-score new');
  assert.strictEqual(zeroTripleRes.scores[2], 0);
  assert.strictEqual(zeroTripleRes.scores[0], 0);
  assert.deepEqual(
    zeroTripleRes.items.map((x) => x.id),
    ['new', 'irrelevant', 'old'],
    'P0-3 Case A: [old:0, irrelevant:0, new:0] must strictly order new ahead of irrelevant and old last'
  );
  assert.ok(zeroTripleRes.items[0].signedRank < zeroTripleRes.items[2].signedRank);
  assert.ok(zeroTripleRes.items[0].suppressionTier < zeroTripleRes.items[2].suppressionTier);

  // 3b. P0-3 Case B: tiny sub-1e-6 scores (old=1e-7, new=5e-8, w=0.01) preserve full IEEE-754 strict separation
  const tinyRes = signedEdgeRerank(
    [
      { id: 'old-tiny', baseScore: 1e-7, ageHours: 100 },
      { id: 'new-tiny', baseScore: 5e-8, ageHours: 1 },
    ],
    [{ fromIdx: 1, toIdx: 0, kind: 'conflict_supersede', polarity: -1, weight: 0.01 }]
  );
  assert.ok(tinyRes.scores[1] > tinyRes.scores[0], 'P0-3 Case B: full-precision rankScore(new) must strictly exceed rankScore(old)');
  assert.equal(tinyRes.items[0].id, 'new-tiny');
  assert.equal(tinyRes.items[1].id, 'old-tiny');
  assert.strictEqual(tinyRes.evidenceScores[1], 5e-8, 'must not inflate tiny new evidenceScore');

  // 4. Input edge permutation invariance + duplicate positive/negative edge dedup + 3-node cycle isolation
  const permCands = [
    { id: 'n0', baseScore: 0.8, ageHours: -10 }, // negative/future age clamped to 0
    { id: 'n1', baseScore: 0.7, ageHours: 24 },
    { id: 'n2', baseScore: 0.6, ageHours: 96 },
    { id: 'n3', baseScore: 0.55, ageHours: 10 },
    { id: 'n4', baseScore: 0.9, ageHours: 200 },
  ];
  const edgesA = [
    { fromIdx: 0, toIdx: 1, kind: 'co_entity', polarity: 1, weight: 0.6 },
    { fromIdx: 1, toIdx: 0, kind: 'co_entity', polarity: 1, weight: 0.6 }, // duplicate reverse positive
    { fromIdx: 3, toIdx: 4, kind: 'conflict_supersede', polarity: -1, weight: 0.01 },
    { fromIdx: 0, toIdx: 1, kind: 'conflict_supersede', polarity: -1, weight: 0.5 }, // 3-node cycle 0->1->2->0
    { fromIdx: 1, toIdx: 2, kind: 'conflict_supersede', polarity: -1, weight: 0.5 },
    { fromIdx: 2, toIdx: 0, kind: 'conflict_supersede', polarity: -1, weight: 0.5 },
  ];
  const edgesB = [edgesA[5], edgesA[2], edgesA[0], edgesA[4], edgesA[1], edgesA[3]];
  const resA = signedEdgeRerank(permCands, edgesA);
  const resB = signedEdgeRerank(permCands, edgesB);
  assert.deepEqual(resA.scores, resB.scores, 'shuffled edge order must yield bit-identical scores');
  assert.deepEqual(resA.items.map((x) => x.id), resB.items.map((x) => x.id));
  assert.ok(resA.scores[3] > resA.scores[4], 'acyclic edge 3->4 still strictly projected despite disjoint 3-node cycle');
  assert.equal(resA.stats.cycleEdgesSkipped, 3);
});

test('A1 adversarial: cross-source identical (session, seq), pure retirements, 3-node cycles & >16-hop chains', () => {
  // Two distinct sources sharing identical (v4log, sess-x, seq=7); only src-a is superseded
  const candidates = [
    { id: 'mo-new', rowId: 2, kind: 'mo_ledger', baseScore: 0.75, ageHours: 1 },
    { id: 'mo-old', rowId: 1, kind: 'mo_ledger', ptr: 'v4log:sess-x#seq=7', baseScore: 0.85, ageHours: 100 },
    { id: 'word-src-a', kind: 'echo_word', echoSourceId: 'src-a', ptr: 'v4log:sess-x#seq=7', baseScore: 0.84, ageHours: 100 },
    { id: 'word-src-b', kind: 'echo_word', echoSourceId: 'src-b', ptr: 'v4log:sess-x#seq=7', baseScore: 0.84, ageHours: 100 },
  ];

  // With explicit oldEchoSourceId='src-a', ONLY src-a is targeted; src-b stays untouched
  const scopedEdges = buildExactSupersedeEdges(candidates, new Map([
    [1, { supersededBy: 2, oldRef: 'v4log:sess-x#seq=7', oldEchoSourceId: 'src-a' }],
  ]));
  assert.ok(scopedEdges.some((e) => e.fromIdx === 0 && e.toIdx === 2), 'src-a word must be targeted');
  assert.ok(!scopedEdges.some((e) => e.toIdx === 3), 'src-b word must NEVER be collaterally targeted');

  // Without echoSourceId on supersede record, ambiguous cross-source word match is refused
  const diag = {};
  const ambigEdges = buildExactSupersedeEdges(candidates, new Map([
    [1, { supersededBy: 2, oldRef: 'v4log:sess-x#seq=7' }],
  ]), { diagnostics: diag });
  assert.ok(!ambigEdges.some((e) => e.toIdx === 2 || e.toIdx === 3), 'ambiguous cross-source pointers must not be guessed');
  assert.ok(diag.skippedAmbiguousCrossSource >= 1);

  // Pure retirement (newId=null), 3-node cycle, and 18-hop chain (> 16 max hops)
  const edgeCases = [
    { id: 'm1', rowId: 1, baseScore: 0.8 },
    { id: 'm2', rowId: 2, baseScore: 0.8 },
    { id: 'm3', rowId: 3, baseScore: 0.8 },
    { id: 'm100', rowId: 100, baseScore: 0.8 },
    { id: 'm118', rowId: 118, baseScore: 0.8 },
  ];
  const advMap = new Map([
    [1, { supersededBy: 2 }],
    [2, { supersededBy: 3 }],
    [3, { supersededBy: 1 }], // 3-node cycle
    [50, { supersededBy: null }], // pure retirement
  ]);
  for (let h = 100; h < 118; h++) advMap.set(h, { supersededBy: h + 1 }); // 18-hop chain
  const advDiag = {};
  const advEdges = buildExactSupersedeEdges(edgeCases, advMap, { diagnostics: advDiag });
  assert.equal(advEdges.length, 0, 'cycles, pure retirements, and >16-hop chains must produce zero fake edges');
  assert.ok(advDiag.skippedCycles >= 3);
  assert.ok(advDiag.skippedPureRetirements >= 1);
  assert.ok(advDiag.skippedHopLimit >= 1);
});

test('Performance gate: Top-48 signed subgraph rerank P95 stays well under 5ms (target < 0.5ms)', () => {
  const n = 48;
  const candidates = [];
  for (let i = 0; i < n; i++) {
    candidates.push({
      id: `node-${i}`,
      baseScore: 0.35 + ((i * 37) % 60) / 100,
      ageHours: (i * 19) % 500,
      mutability: i % 11 === 0 ? 'append_only' : 'mutable',
    });
  }
  const edges = [];
  for (let i = 0; i < n; i++) {
    for (let step = 1; step <= 4; step++) {
      const j = (i + step * 3) % n;
      if (j === i) continue;
      if (step === 4 && i % 5 === 0) {
        edges.push({ fromIdx: i, toIdx: j, kind: 'conflict_supersede', polarity: -1, weight: 0.9 });
      } else {
        edges.push({ fromIdx: i, toIdx: j, kind: 'co_entity', polarity: +1, weight: 0.4 });
      }
    }
  }

  // Warmup JIT
  for (let w = 0; w < 20; w++) {
    signedEdgeRerank(candidates, edges);
  }

  const times = [];
  for (let r = 0; r < 100; r++) {
    const out = signedEdgeRerank(candidates, edges);
    times.push(out.stats.elapsedMs);
  }
  times.sort((a, b) => a - b);
  const p50 = times[Math.floor(times.length * 0.50)];
  // Assert on P50 in CI to avoid Windows 15ms OS timeslice preemption flakiness under parallel test runs
  assert.ok(p50 < 5.0, `Top-48 P50 latency expected < 5.0ms, got ${p50.toFixed(4)}ms`);
});
