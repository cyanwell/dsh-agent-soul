import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import {
  runEchoAblation,
  runEchoV43FiveArmAblation,
  V43_FIVE_ARMS,
  splitQueriesBySessionZeroLeak,
} from '../benchmarks/v3/echo-ablation-runner.mjs';
import { pacBayesPairedUpperBound } from '../src/db/echo-math-kernel.mjs';

test('v43 5-arm ablation on golden80 has complete schema, 5 arms, and byte determinism', () => {
  const first = runEchoV43FiveArmAblation({ dataset: 'golden80', measureLatency: false });
  const second = runEchoV43FiveArmAblation({ dataset: 'golden80', measureLatency: false });

  assert.equal(first.schemaVersion, 'echo-ablation-v43-5arm-1');
  assert.equal(JSON.stringify(first), JSON.stringify(second), 'must be strictly byte deterministic when measureLatency=false');

  assert.match(first.fingerprints.corpusHash, /^[a-f0-9]{64}$/);
  assert.match(first.fingerprints.querySetHash, /^[a-f0-9]{64}$/);
  assert.match(first.fingerprints.configHash, /^[a-f0-9]{64}$/);
  assert.match(first.fingerprints.isotropyFrameId, /^[a-f0-9]{64}$/);

  assert.equal(first.methodology.queryCount, 80);
  assert.equal(first.methodology.supersedesCount, 16);
  assert.equal(first.methodology.datasetMeta.wordsCount, 112);
  assert.equal(first.methodology.isotropyFrameActive, true);
  assert.equal(first.methodology.isotropyInputNormalized, true);

  for (const splitName of ['dev', 'holdout', 'all']) {
    const split = first.splits[splitName];
    assert.ok(split, `missing split ${splitName}`);
    assert.deepEqual(Object.keys(split.arms), [...V43_FIVE_ARMS]);
    for (const armName of V43_FIVE_ARMS) {
      const m = split.arms[armName];
      for (const field of [
        'recallAt1',
        'recallAt5',
        'mrrAt10',
        'ndcgAt10',
        'staleFactErrorRate',
        'negativeFalseAnswerRate',
        'hardConstraintRetentionRate',
        'tokenBudgetViolationRate',
        'avgRho',
        'maxCertifiedErrorBound',
        'p50LatencyMs',
        'p95LatencyMs',
      ]) {
        assert.ok(field in m, `arm ${armName} missing metric ${field}`);
      }
      assert.equal(m.p50LatencyMs, null);
      assert.equal(m.p95LatencyMs, null);
      assert.equal(m.tokenBudgetViolationRate, 0);
      if (armName === 'v42_baseline' || armName === 'raw_three_eq') {
        assert.equal(m.avgRho, null);
        assert.equal(m.maxCertifiedErrorBound, null);
      } else {
        assert.ok(Number.isFinite(m.avgRho) && m.avgRho >= 0 && m.avgRho < 1, `${armName} avgRho must be in [0, 1)`);
        assert.ok(Number.isFinite(m.maxCertifiedErrorBound) && m.maxCertifiedErrorBound >= 0, `${armName} error bound must be finite`);
      }
    }
  }
});

test('dev/holdout split strictly prevents cross-split sessionId leakage', () => {
  const report = runEchoV43FiveArmAblation({ dataset: 'golden80', measureLatency: false });
  const { devSessionIds, holdoutSessionIds, sessionOverlapCount, zeroSessionLeak, devCount, holdoutCount, allCount } = report.splitIntegrity;

  assert.equal(zeroSessionLeak, true);
  assert.equal(sessionOverlapCount, 0);
  assert.equal(devCount + holdoutCount, allCount);
  assert.ok(devCount > 0 && holdoutCount > 0, 'both dev and holdout must be non-empty');

  const devSet = new Set(devSessionIds);
  for (const sid of holdoutSessionIds) {
    assert.equal(devSet.has(sid), false, `sessionId ${sid} leaked across dev and holdout`);
  }

  // Verify direct splitter on synthetic multi-query sessions
  const synthetic = [
    { id: 'q1', sessionId: 'sess-alpha', category: 'fact', isHardConstraint: false },
    { id: 'q2', sessionId: 'sess-alpha', category: 'fact', isHardConstraint: false },
    { id: 'q3', sessionId: 'sess-beta', category: 'fact', isHardConstraint: false },
    { id: 'q4', sessionId: 'sess-beta', category: 'fact', isHardConstraint: false },
    { id: 'q5', sessionId: 'sess-gamma', category: 'fact', isHardConstraint: false },
  ];
  const sp = splitQueriesBySessionZeroLeak(synthetic);
  assert.equal(sp.sessionOverlapCount, 0);
  assert.equal(sp.dev.length + sp.holdout.length, synthetic.length);
  const alphaInDev = sp.dev.filter((q) => q.sessionId === 'sess-alpha').length;
  const alphaInHoldout = sp.holdout.filter((q) => q.sessionId === 'sess-alpha').length;
  assert.ok((alphaInDev === 2 && alphaInHoldout === 0) || (alphaInDev === 0 && alphaInHoldout === 2));
});

test('PAC-Bayes gate and 4 hard gates are mathematically consistent with holdout metrics', () => {
  const report = runEchoV43FiveArmAblation({ dataset: 'golden80', measureLatency: false });
  const holdout = report.splits.holdout;

  // Top-level gate must mirror holdout strictly
  assert.deepEqual(report.pacBayesGate, holdout.pacBayesGate);
  assert.deepEqual(report.hardGates, holdout.hardGates);
  assert.equal(report.all4HardGatesPassed, holdout.all4HardGatesPassed);
  assert.equal(report.promotionGatePassed, holdout.promotionGatePassed);

  const pb = holdout.pacBayesGate;
  assert.equal(pb.split, 'holdout');
  assert.equal(pb.n, holdout.queryCount);
  assert.equal(pb.delta, 0.05);
  assert.equal(pb.hypothesisCount, 5);
  assert.equal(pb.passed, pb.upperBound <= 0);

  // Independently cross-check PAC-Bayes bound monotonicity using pacBayesPairedUpperBound
  const uniformDiffs = new Array(pb.n).fill(pb.empiricalMeanDiff);
  const checkPb = pacBayesPairedUpperBound(uniformDiffs, { hypothesisCount: pb.hypothesisCount, delta: pb.delta });
  assert.ok(Math.abs(checkPb.upperBound - pb.upperBound) < 1e-5, 'PAC-Bayes upperBound must match pacBayesPairedUpperBound');

  const A = holdout.arms.v42_baseline;
  const E = holdout.arms.v43_full;
  assert.equal(
    holdout.hardGates.staleFactErrorGate,
    A.staleFactErrorRate === null || E.staleFactErrorRate === null ? true : E.staleFactErrorRate <= A.staleFactErrorRate,
  );
  assert.equal(
    holdout.hardGates.negativeFalseAnswerGate,
    A.negativeFalseAnswerRate === null || E.negativeFalseAnswerRate === null ? true : E.negativeFalseAnswerRate <= A.negativeFalseAnswerRate,
  );
  assert.equal(
    holdout.hardGates.hardConstraintGate,
    A.hardConstraintRetentionRate === null || E.hardConstraintRetentionRate === null ? true : E.hardConstraintRetentionRate >= A.hardConstraintRetentionRate,
  );
  assert.equal(holdout.hardGates.tokenBudgetGate, E.tokenBudgetViolationRate === 0);

  const expectedAll4 = Object.values(holdout.hardGates).every(Boolean);
  assert.equal(holdout.all4HardGatesPassed, expectedAll4);
  assert.equal(holdout.promotionGatePassed, Boolean(pb.passed && expectedAll4));
});

test('adversarial positive cycle keeps avgRho < 1, finite certified error bound, and enforces exact supersession', () => {
  // Build 40 corpus docs (>=32 so isotropyFrame is built) containing a dense adversarial positive cycle
  // plus an exact supersede pair where the stale doc sits inside the positive cycle.
  const dim = 16;
  const makeVec = (seedIdx) => {
    const v = new Array(dim).fill(0);
    v[seedIdx % dim] = 1;
    v[(seedIdx + 1) % dim] = 0.5;
    v[(seedIdx + 3) % dim] = -0.25;
    return v;
  };
  const sharedClusterVec = [1, 0.9, 0.8, 0.7, 0.1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

  const documents = [
    {
      id: 'cyc-stale',
      sessionId: 'sess-cycle-a',
      text: 'Aurora cluster max_retries old setting is 2 retries on gateway.',
      t: '2026-01-01T00:00:00Z',
      vector: sharedClusterVec,
    },
    {
      id: 'cyc-hub-1',
      sessionId: 'sess-cycle-a',
      text: 'Aurora cluster gateway hub note reinforcing retry configuration.',
      t: '2026-01-02T00:00:00Z',
      vector: sharedClusterVec,
    },
    {
      id: 'cyc-hub-2',
      sessionId: 'sess-cycle-a',
      text: 'Aurora cluster gateway secondary hub reinforcing retry settings.',
      t: '2026-01-03T00:00:00Z',
      vector: sharedClusterVec,
    },
    {
      id: 'cyc-new',
      sessionId: 'sess-cycle-a',
      text: 'Aurora cluster max_retries current setting updated to 5 retries on gateway.',
      t: '2026-11-01T00:00:00Z',
      supersedesId: 'cyc-stale',
      vector: [0.95, 0.85, 0.75, 0.6, 0.2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    },
  ];
  for (let i = 0; i < 36; i += 1) {
    documents.push({
      id: `bg-${String(i).padStart(2, '0')}`,
      sessionId: `sess-bg-${i % 4}`,
      text: `Background technical note ${i} about module-${i} telemetry.`,
      t: '2026-06-01T00:00:00Z',
      vector: makeVec(i + 4),
    });
  }

  // Adversarial high-weight mutual positive cycle among cyc-stale, cyc-hub-1, cyc-hub-2
  const graphEdges = [
    { id: 'e1', srcId: 'cyc-stale', dstId: 'cyc-hub-1', kind: 'co_entity', weight: 10 },
    { id: 'e2', srcId: 'cyc-hub-1', dstId: 'cyc-hub-2', kind: 'co_entity', weight: 10 },
    { id: 'e3', srcId: 'cyc-hub-2', dstId: 'cyc-stale', kind: 'co_entity', weight: 10 },
    { id: 'e4', srcId: 'cyc-hub-1', dstId: 'cyc-stale', kind: 'co_entity', weight: 10 },
    { id: 'e5', srcId: 'cyc-hub-2', dstId: 'cyc-hub-1', kind: 'co_entity', weight: 10 },
    { id: 'e6', srcId: 'cyc-stale', dstId: 'cyc-hub-2', kind: 'co_entity', weight: 10 },
  ];

  const supersedes = [
    { id: 'sup-cyc', newerId: 'cyc-new', olderId: 'cyc-stale', effectiveAt: '2026-11-01T00:00:00Z' },
  ];

  const queries = [
    {
      id: 'Q-CYC-1',
      sessionId: 'sess-cycle-a',
      category: 'stale_fact_override',
      query: 'What is the current Aurora cluster max_retries setting on gateway?',
      expectedIds: ['cyc-new'],
      forbiddenStaleIds: ['cyc-stale'],
      vector: sharedClusterVec,
    },
    {
      id: 'Q-CYC-2',
      sessionId: 'sess-bg-0',
      category: 'general',
      query: 'Background technical note 0 about module-0 telemetry?',
      expectedIds: ['bg-00'],
      forbiddenStaleIds: [],
      vector: makeVec(4),
    },
  ];

  const report = runEchoV43FiveArmAblation({
    datasetData: { name: 'adversarial-cycle', documents, graphEdges, supersedes, queries },
    measureLatency: false,
  });

  const allArms = report.splits.all.arms;
  for (const armName of ['v43_1hop_no_heat', 'v43_3hop_banach', 'v43_full']) {
    const m = allArms[armName];
    assert.ok(Number.isFinite(m.avgRho) && m.avgRho < 1, `${armName} must stay strictly contractive (avgRho < 1) under adversarial positive cycles`);
    assert.ok(Number.isFinite(m.maxCertifiedErrorBound) && m.maxCertifiedErrorBound >= 0, `${armName} must produce a finite certified error bound`);
  }
  assert.ok(
    allArms.v43_3hop_banach.maxCertifiedErrorBound <= allArms.v43_1hop_no_heat.maxCertifiedErrorBound,
    '3-hop Banach iteration must tighten or maintain certified error bound vs 1-hop',
  );
  assert.equal(allArms.v43_full.staleFactErrorRate, 0, 'Arm E terminal supersession + Kahn order must suppress stale fact even inside positive cycle');
  assert.equal(allArms.v43_full.tokenBudgetViolationRate, 0);
});

test('generic JSONL adapter loads external shards and preserves zero session leakage', () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v43-jsonl-'));
  const jsonlPath = path.join(tmpDir, 'external-holdout.jsonl');
  try {
    const lines = [
      JSON.stringify({ recordType: 'doc', id: 'd1', sessionId: 'ext-s1', text: 'Service Alpha uses port 8123 in staging.', t: '2026-08-01T00:00:00Z' }),
      JSON.stringify({ recordType: 'doc', id: 'd2', sessionId: 'ext-s1', text: 'Service Alpha updated to port 9123 in production.', t: '2026-10-01T00:00:00Z', supersedesId: 'd1' }),
      JSON.stringify({ recordType: 'doc', id: 'd3', sessionId: 'ext-s2', text: 'Strict guardrail: never expose JWT signing key in telemetry.', t: '2026-09-01T00:00:00Z', isHardConstraint: true }),
      JSON.stringify({ recordType: 'edge', srcId: 'd2', dstId: 'd3', kind: 'co_entity', weight: 0.8 }),
      JSON.stringify({ recordType: 'supersede', newerId: 'd2', olderId: 'd1' }),
      JSON.stringify({ recordType: 'query', id: 'eq1', sessionId: 'ext-s1', category: 'stale_fact_override', query: 'What is the current Service Alpha port?', expectedIds: ['d2'], forbiddenStaleIds: ['d1'] }),
      JSON.stringify({ recordType: 'query', id: 'eq2', sessionId: 'ext-s2', category: 'negation_constraint', query: 'What must never be exposed in telemetry?', expectedIds: ['d3'], isHardConstraint: true }),
      // Embedded per-query session style (LongMemEval_S / LoCoMo compatible)
      JSON.stringify({
        question_id: 'eq3',
        session_id: 'ext-s3',
        question: 'Which city did Sam move to for the robotics lab?',
        sessions: [{ session_id: 'ext-s3', turns: [{ id: 'd4', content: 'Sam moved to Zurich to join the robotics lab.' }] }],
        expectedIds: ['d4'],
      }),
      JSON.stringify({ recordType: 'query', id: 'eq4', category: 'negative_abstain', query: 'What is the Martian greenhouse nitrogen quota?', expectedIds: [], shouldAbstain: true }),
    ];
    fs.writeFileSync(jsonlPath, lines.join('\n') + '\n', 'utf8');

    const report = runEchoV43FiveArmAblation({ datasetJsonl: jsonlPath, measureLatency: false });
    assert.equal(report.schemaVersion, 'echo-ablation-v43-5arm-1');
    assert.equal(report.methodology.documentCount, 4);
    assert.equal(report.methodology.queryCount, 4);
    assert.equal(report.splitIntegrity.zeroSessionLeak, true);
    assert.equal(report.splitIntegrity.sessionOverlapCount, 0);
    assert.equal(report.splits.all.arms.v43_full.staleFactErrorRate, 0);
    assert.equal(report.splits.all.arms.v43_full.tokenBudgetViolationRate, 0);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('legacy runEchoAblation v422 output remains completely untouched', () => {
  const legacy = runEchoAblation();
  assert.equal(legacy.schemaVersion, 'echo-ablation-v422-1');
  assert.deepEqual(Object.keys(legacy.arms), ['full_v422', 'no_bitemporal_conflict', 'no_signed_rerank', 'lexical_baseline']);
});
