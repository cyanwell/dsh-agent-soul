// test/v4-w3-dsb-packer.test.mjs — Unit & Invariant Tests for W3-C Blume-Capel dSB Context Packer
import test from 'node:test';
import assert from 'node:assert/strict';

import {
  packContextWithDsb,
  evaluatePackingObjective,
  hasConflictEvidence,
  INFEASIBLE_HARD_BUDGET,
} from '../src/memory/huanqi/dsb-packer.mjs';

function makeSeededRng(seed) {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = Math.imul(s ^ (s >>> 15), 1 | s);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function buildMixedSubgraph(n, seed) {
  const rng = makeSeededRng(seed);
  const candidates = [];
  const couplings = [];

  for (let i = 0; i < n; i++) {
    const isHard = i < 2;
    const isSup = !isHard && i % 13 === 0;
    const hasConflict = !isHard && !isSup && i % 17 === 0;
    candidates.push({
      id: `mem-${i}`,
      ptr: `v4log:sess-${seed}#seq=${100 + i}`,
      score: isHard ? 0.95 : (isSup ? 0.25 + rng() * 0.2 : 0.35 + rng() * 0.55),
      tokenCost: isHard ? 60 + Math.floor(rng() * 30) : 70 + Math.floor(rng() * 140),
      isHardConstraint: isHard,
      isSuperseded: isSup,
      supersededWarning: isSup ? `[OLD] mem-${i} superseded by mem-${i + 1}` : undefined,
      conflictWithIds: hasConflict ? [`mem-${Math.max(0, i - 1)}`] : undefined,
    });
  }

  // Positive multi-hop complementary pairs
  for (let i = 2; i + 1 < Math.floor(n * 0.5); i += 3) {
    couplings.push({ uIdx: i, vIdx: i + 1, weight: 0.45 + rng() * 0.45 });
  }
  // Negative redundancy pairs (non-conflict items that duplicate similar content)
  for (let i = Math.floor(n * 0.5); i + 1 < n; i += 2) {
    couplings.push({ uIdx: i, vIdx: i + 1, weight: -(0.45 + rng() * 0.40) });
  }
  // Conflict negative coupling between superseded items and their replacements
  for (let i = 2; i < n - 1; i++) {
    if (candidates[i].isSuperseded) {
      couplings.push({ uIdx: i, vIdx: i + 1, weight: -0.75 });
    }
  }

  return { candidates, couplings };
}

test('Hard budget compliance (100%) and hard-constraint locking on 64-node & 128-node mixed subgraphs', () => {
  const cases = [
    { n: 64, budget: 500, seed: 101 },
    { n: 64, budget: 511, seed: 104 },
    { n: 64, budget: 512, seed: 105 },
    { n: 64, budget: 1023, seed: 106 },
    { n: 64, budget: 1024, seed: 107 },
    { n: 64, budget: 1200, seed: 102 },
    { n: 64, budget: 2000, seed: 103 },
    { n: 128, budget: 600, seed: 201 },
    { n: 128, budget: 1500, seed: 202 },
    { n: 128, budget: 2000, seed: 203 },
  ];

  for (const tc of cases) {
    const { candidates, couplings } = buildMixedSubgraph(tc.n, tc.seed);
    for (const mode of ['dsb', 'greedy', 'knapsack-density']) {
      const res = packContextWithDsb(candidates, couplings, { mode, budget: tc.budget, envelopeTokens: 16 });
      assert.equal(res.ok, true, `feasible case must return ok=true`);
      assert.ok(
        res.usedTokens <= tc.budget,
        `mode=${mode} n=${tc.n} budget=${tc.budget}: usedTokens ${res.usedTokens} exceeded budget`
      );
      assert.equal(res.metrics.budgetCompliant, true);
      // Verify unified cost C(s) = envelope + full + warning + retained 0-state pointers
      assert.strictEqual(
        res.usedTokens,
        res.metrics.envelopeTokens + res.metrics.fullTokens + res.metrics.warningTokens + res.metrics.pointerTokens,
        'usedTokens must equal exact sum of envelope + full + warning + retained folded pointer tokens'
      );

      for (let i = 0; i < candidates.length; i++) {
        if (candidates[i].isHardConstraint) {
          assert.equal(res.states[i], 1, `mode=${mode}: hard constraint ${i} must remain +1`);
        }
      }
    }
  }
});

test('A4 unified cost & INFEASIBLE_HARD_BUDGET: never silently drops hard rules, counts 0-state pointers, handles oversized ptr/warning', () => {
  // 1. Hard constraints exceed budget -> explicit INFEASIBLE_HARD_BUDGET (never silently drop hard rules)
  const allHard = [
    { id: 'hard-1', ptr: 'v4log:h#seq=1', score: 1.0, tokenCost: 80, isHardConstraint: true },
    { id: 'hard-2', ptr: 'v4log:h#seq=2', score: 0.9, tokenCost: 80, isHardConstraint: true },
  ];
  const infeas = packContextWithDsb(allHard, [], { mode: 'dsb', budget: 120, envelopeTokens: 10 });
  assert.equal(infeas.ok, false);
  assert.equal(infeas.code, INFEASIBLE_HARD_BUDGET);
  assert.equal(infeas.infeasible, true);
  assert.equal(infeas.metrics.hardConstraintKept, 2, 'must NOT silently drop any hard constraint');
  assert.equal(infeas.minRequiredTokens, 170);

  // 2. Blueprint A4 exact example: budget=100, hard=90, two folded pointers of 9 tokens each (=108 if both retained)
  const ptrBudgetCands = [
    { id: 'hard-90', ptr: 'v4log:p#seq=1', score: 1.0, tokenCost: 90, isHardConstraint: true },
    { id: 'fold-a', ptr: 'v4log:p#seq=2', score: 0.6, tokenCost: 50, pointerTokenCost: 9 },
    { id: 'fold-b', ptr: 'v4log:p#seq=3', score: 0.4, tokenCost: 50, pointerTokenCost: 9 },
  ];
  const ptrRes = packContextWithDsb(ptrBudgetCands, [], { mode: 'dsb', budget: 100, envelopeTokens: 0 });
  assert.equal(ptrRes.ok, true);
  assert.ok(ptrRes.usedTokens <= 100, `must not hidden-overflow to 108; got ${ptrRes.usedTokens}`);
  assert.equal(ptrRes.usedTokens, 99, 'keeps hard-90 (90) + 1 folded pointer (9) = 99 <= 100');
  assert.equal(ptrRes.foldedPointers.length, 1);
  assert.equal(ptrRes.omittedPointers.length, 1);

  // 3. Adversarial: oversized pointer & warning longer than main body
  const advCands = [
    {
      id: 'oversized-ptr',
      ptr: 'v4log:' + 'very-long-session-name-'.repeat(12) + '#seq=999',
      score: 0.3,
      tokenCost: 40,
    },
    {
      id: 'long-warn',
      ptr: 'v4log:w#seq=1',
      score: 0.25,
      tokenCost: 30,
      isSuperseded: true,
      supersededWarning: 'WARNING: '.repeat(40), // warning much longer than body
    },
    {
      id: 'good-fact',
      ptr: 'v4log:w#seq=2',
      score: 0.9,
      tokenCost: 60,
    },
  ];
  const advRes = packContextWithDsb(advCands, [], { mode: 'dsb', budget: 100, envelopeTokens: 10 });
  assert.equal(advRes.ok, true);
  assert.ok(advRes.usedTokens <= 100, `oversized ptr/warning must still obey strict C(s) <= 100, got ${advRes.usedTokens}`);
  assert.equal(advRes.states[2], 1, 'high-value good fact should be selected');
  assert.notEqual(advRes.states[1], -1, 'warning longer than budget/body must not overflow or be chosen as -1');

  // 4. P0-5 regression: hard constraint with short body + huge 600-rep ptr must trigger INFEASIBLE_HARD_BUDGET
  const hugePtrHard = [
    {
      id: 'hard-huge-ptr',
      ptr: 'long '.repeat(600),
      text: 'HARD RULE',
      score: 1.0,
      tokenCost: 3, // underestimated body-only tokenCost
      isHardConstraint: true,
    },
  ];
  const hugeRes = packContextWithDsb(hugePtrHard, [], { mode: 'dsb', budget: 100, envelopeTokens: 16 });
  assert.equal(hugeRes.ok, false, 'P0-5: serialized [hugePtr] HARD RULE must NEVER report ok=true under budget=100');
  assert.equal(hugeRes.code, INFEASIBLE_HARD_BUDGET);
  assert.ok(hugeRes.minRequiredTokens > 100);
});

test('Zero false -1 assignments: non-conflict nodes NEVER get state -1 even under strong negative coupling', () => {
  const candidates = [];
  const couplings = [];

  // 20 normal redundant nodes with NO conflict/supersede evidence
  for (let i = 0; i < 20; i++) {
    candidates.push({
      id: `norm-${i}`,
      ptr: `v4log:s#seq=${i}`,
      score: 0.4 + (i % 5) * 0.1,
      tokenCost: 110,
      isHardConstraint: false,
      isSuperseded: false,
    });
  }
  for (let i = 0; i < 19; i++) {
    couplings.push({ uIdx: i, vIdx: i + 1, weight: -0.95 });
  }

  // 2 genuine superseded/conflict nodes
  candidates.push({
    id: 'old-fact-20',
    ptr: 'v4log:s#seq=20',
    score: 0.25,
    tokenCost: 180,
    isHardConstraint: false,
    isSuperseded: true,
    supersededWarning: 'Port 7300 deprecated; use 7310.',
  });
  candidates.push({
    id: 'conflict-21',
    ptr: 'v4log:s#seq=21',
    score: 0.30,
    tokenCost: 160,
    isHardConstraint: false,
    isSuperseded: false,
    conflictWithIds: ['norm-0'],
  });
  couplings.push({ uIdx: 20, vIdx: 0, weight: -0.85 });
  couplings.push({ uIdx: 21, vIdx: 0, weight: -0.85 });

  const res = packContextWithDsb(candidates, couplings, { mode: 'dsb', budget: 900 });
  assert.ok(res.usedTokens <= 900);

  for (let i = 0; i < candidates.length; i++) {
    if (!hasConflictEvidence(candidates[i])) {
      assert.notEqual(res.states[i], -1, `non-conflict node ${candidates[i].id} must NEVER receive state -1`);
    }
  }
  // At least one verified conflict/superseded node is compactly emitted as -1 counterfactual warning
  assert.ok(res.counterfactuals.length >= 1, 'verified conflict/superseded nodes should utilize compact -1 warning state');
  for (const cf of res.counterfactuals) {
    assert.ok(cf.tokenCost <= 36, 'counterfactual warning line must use compact token estimate');
    assert.ok(typeof cf.warningLine === 'string' && cf.warningLine.length > 0);
  }
});

test('Multi-hop complementary pairs & redundant negative blocks: dSB strictly outperforms Greedy', () => {
  // Scenario 1: Complementary multi-hop pairs beat higher single-node decoys
  const compCandidates = [
    // Decoys with higher standalone score & density
    { id: 'decoy-1', ptr: 'v4log:c#seq=1', score: 0.54, tokenCost: 110 },
    { id: 'decoy-2', ptr: 'v4log:c#seq=2', score: 0.52, tokenCost: 110 },
    { id: 'decoy-3', ptr: 'v4log:c#seq=3', score: 0.50, tokenCost: 110 },
    // Complementary pair A1 + A2 (each lower alone, strong +0.85 synergy together)
    { id: 'hop-a1', ptr: 'v4log:c#seq=4', score: 0.44, tokenCost: 120 },
    { id: 'hop-a2', ptr: 'v4log:c#seq=5', score: 0.44, tokenCost: 120 },
    // Complementary pair B1 + B2 (+0.80 synergy together)
    { id: 'hop-b1', ptr: 'v4log:c#seq=6', score: 0.43, tokenCost: 120 },
    { id: 'hop-b2', ptr: 'v4log:c#seq=7', score: 0.43, tokenCost: 120 },
  ];
  const compCouplings = [
    { uIdx: 3, vIdx: 4, weight: 0.85 },
    { uIdx: 5, vIdx: 6, weight: 0.80 },
  ];

  const budgetComp = 500;
  const dsbComp = packContextWithDsb(compCandidates, compCouplings, { mode: 'dsb', budget: budgetComp });
  const greedyComp = packContextWithDsb(compCandidates, compCouplings, { mode: 'greedy', budget: budgetComp });
  const knapComp = packContextWithDsb(compCandidates, compCouplings, { mode: 'knapsack-density', budget: budgetComp });

  assert.ok(
    dsbComp.objectiveValue > greedyComp.objectiveValue + 0.5,
    `dSB (${dsbComp.objectiveValue.toFixed(3)}) must significantly beat Greedy (${greedyComp.objectiveValue.toFixed(3)}) on complementary pairs`
  );
  assert.ok(
    dsbComp.objectiveValue > knapComp.objectiveValue + 0.5,
    `dSB (${dsbComp.objectiveValue.toFixed(3)}) must significantly beat Knapsack-Density (${knapComp.objectiveValue.toFixed(3)}) on complementary pairs`
  );
  assert.equal(dsbComp.metrics.positivePairsKept, 2, 'dSB should preserve both complementary pairs intact');

  // Scenario 2: Redundant duplicate blocks (strong negative coupling)
  const redCandidates = [
    { id: 'dup-a1', ptr: 'v4log:r#seq=1', score: 0.86, tokenCost: 150 },
    { id: 'dup-a2', ptr: 'v4log:r#seq=2', score: 0.85, tokenCost: 150 },
    { id: 'dup-b1', ptr: 'v4log:r#seq=3', score: 0.82, tokenCost: 150 },
    { id: 'dup-b2', ptr: 'v4log:r#seq=4', score: 0.81, tokenCost: 150 },
    { id: 'fresh-1', ptr: 'v4log:r#seq=5', score: 0.74, tokenCost: 150 },
    { id: 'fresh-2', ptr: 'v4log:r#seq=6', score: 0.72, tokenCost: 150 },
  ];
  const redCouplings = [
    { uIdx: 0, vIdx: 1, weight: -0.78 },
    { uIdx: 2, vIdx: 3, weight: -0.76 },
  ];
  const budgetRed = 620;
  const dsbRed = packContextWithDsb(redCandidates, redCouplings, { mode: 'dsb', budget: budgetRed });
  const greedyRed = packContextWithDsb(redCandidates, redCouplings, { mode: 'greedy', budget: budgetRed });

  assert.ok(
    dsbRed.objectiveValue > greedyRed.objectiveValue + 0.5,
    `dSB (${dsbRed.objectiveValue.toFixed(3)}) must beat Greedy (${greedyRed.objectiveValue.toFixed(3)}) on redundant blocks`
  );
  assert.equal(dsbRed.metrics.negativePairsTriggered, 0, 'dSB should eliminate redundant duplicate selection');
});

test('Complete determinism: 10 consecutive runs produce bit-for-bit identical output', () => {
  const { candidates, couplings } = buildMixedSubgraph(64, 777);
  const baseline = packContextWithDsb(candidates, couplings, { mode: 'dsb', budget: 1100, envelopeTokens: 16 });
  const omittedMask = new Uint8Array(candidates.length);
  for (const om of baseline.omittedPointers) omittedMask[om.originalIdx] = 1;
  const expectedEval = evaluatePackingObjective(candidates, couplings, baseline.states, {
    envelopeTokens: 16,
    _omittedFlags: omittedMask,
  });
  assert.strictEqual(baseline.objectiveValue, expectedEval.objectiveValue);
  assert.strictEqual(baseline.usedTokens, expectedEval.usedTokens);

  for (let run = 0; run < 10; run++) {
    const cur = packContextWithDsb(candidates, couplings, { mode: 'dsb', budget: 1100, envelopeTokens: 16 });
    assert.deepEqual(cur.states, baseline.states, `run ${run} states differed`);
    assert.strictEqual(cur.usedTokens, baseline.usedTokens, `run ${run} usedTokens differed`);
    assert.strictEqual(cur.objectiveValue, baseline.objectiveValue, `run ${run} objectiveValue differed`);
    assert.deepEqual(
      cur.selected.map((x) => x.id),
      baseline.selected.map((x) => x.id),
      `run ${run} selected ids differed`
    );
    assert.deepEqual(
      cur.counterfactuals.map((x) => x.id),
      baseline.counterfactuals.map((x) => x.id),
      `run ${run} counterfactual ids differed`
    );
  }
});

test('Latency gate: 64-node (< 5ms CI / target < 1.0ms) and 128-node (< 10ms CI / target < 2.5ms)', () => {
  const g64 = buildMixedSubgraph(64, 6401);
  const g128 = buildMixedSubgraph(128, 12801);

  // Warmup JIT so V8 TurboFan tier-up completes before timing
  for (let w = 0; w < 60; w++) {
    packContextWithDsb(g64.candidates, g64.couplings, { mode: 'dsb', budget: 1200 });
    packContextWithDsb(g128.candidates, g128.couplings, { mode: 'dsb', budget: 1600 });
  }

  const t64 = [];
  const t128 = [];
  for (let r = 0; r < 40; r++) {
    t64.push(packContextWithDsb(g64.candidates, g64.couplings, { mode: 'dsb', budget: 1200 }).metrics.elapsedMs);
    t128.push(packContextWithDsb(g128.candidates, g128.couplings, { mode: 'dsb', budget: 1600 }).metrics.elapsedMs);
  }
  t64.sort((a, b) => a - b);
  t128.sort((a, b) => a - b);
  const p50_64 = t64[Math.floor(t64.length * 0.50)];
  const p50_128 = t128[Math.floor(t128.length * 0.50)];

  // Assert on P50 in CI to avoid Windows 15ms OS timeslice preemption flakiness under parallel test runs
  assert.ok(p50_64 < 5.0, `64-node P50 expected < 5.0ms, got ${p50_64.toFixed(3)}ms`);
  assert.ok(p50_128 < 10.0, `128-node P50 expected < 10.0ms, got ${p50_128.toFixed(3)}ms`);
});
