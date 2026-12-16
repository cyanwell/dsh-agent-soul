import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import {
  directionalSoftGate,
  buildRelationalKernel,
  iterateNonBacktrackingBP,
  scoreEvidenceCandidates,
  buildEvidenceBundles,
  runEchoRelationalOperator,
} from '../src/db/echo-relational-operator.mjs';
import {
  calibratedDirectionGate,
  directionalSoftGate as mathKernelDirectionalSoftGate,
  THREE_STEP_CONTRACTION_EXAMPLE_BOUND,
  buildRelationalKernel as buildMathRelationalKernel,
  selfDrivingRelationalRerank,
  pacBayesPairedUpperBound,
} from '../src/db/echo-math-kernel.mjs';
import {
  ensureGraphSchema,
  ensureHistoricalBridgeSchema,
  upsertHistoricalBridgeEdges,
  loadHistoricalBridgeEdges,
  HISTORICAL_BRIDGE_WEIGHTS,
} from '../src/db/echo-graph.mjs';
import {
  linkHistoricalBridgeIncremental,
  createIncrementalBridgeIndex,
  ensureConflictEdgeSchema,
} from '../src/db/echo-graph-builder.mjs';
import {
  echoHybridSearch,
  evaluateCragGate,
  resolveDerivedClueLayer,
  CRAG_STATES,
} from '../src/db/echo-hybrid-search.mjs';
import {
  packContextWithDsb,
  packWithDsb,
  INFEASIBLE_HARD_BUDGET,
} from '../src/memory/huanqi/dsb-packer.mjs';
import {
  runEchoAblation,
  runEchoSixArmAblation,
  computeEchoSixArmPreRegistration,
  formatPerMechanismAblationTable,
  V43_SIX_ARMS,
} from '../benchmarks/v3/echo-ablation-runner.mjs';
import { openDatabase } from '../src/db/engine.mjs';
import { openMetaStore, buildSearchText } from '../src/db/index.mjs';

const sha256 = (s) => createHash('sha256').update(String(s)).digest('hex');

test('1. directionalSoftGate & calibratedDirectionGate continuity at z = tau +- 1e-6 (zero 0 -> 0.5 jump)', () => {
  assert.equal(mathKernelDirectionalSoftGate, directionalSoftGate);
  assert.equal(THREE_STEP_CONTRACTION_EXAMPLE_BOUND, 0.0117);
  assert.ok(Math.abs((0.21 ** 3) / (1 - 0.21) - 0.0117) < 1e-4);

  const tau = 1.25;
  const beta = 2.0;
  const eps = 1e-6;
  const left = directionalSoftGate(tau - eps, tau, beta, { statsSource: 'query_pool_hard_negatives' });
  const center = directionalSoftGate(tau, tau, beta, { statsSource: 'query_pool_hard_negatives' });
  const right = directionalSoftGate(tau + eps, tau, beta, { statsSource: 'query_pool_hard_negatives' });

  // Strict continuity around z = tau (no 0 -> 0.5 jump)
  assert.ok(Math.abs(center.gate - 0.5) < 1e-12);
  assert.ok(Math.abs(right.gate - left.gate) < 1e-5, `discontinuity detected: ${right.gate} - ${left.gate}`);
  assert.ok(left.gate < center.gate && center.gate < right.gate);
  assert.equal(left.tau, tau);
  assert.equal(left.beta, beta);
  assert.equal(left.statsSource, 'query_pool_hard_negatives');
  assert.equal('probability' in left, false);
  assert.equal('errorRate' in left, false);
  assert.equal('confidence' in left, false);

  // Backward-compatible calibratedDirectionGate is ALSO strictly continuous at z = tau (0 on both sides limit)
  const stats = { mean: 0.1, std: 0.1, tau: 1.5, beta: 2.0 };
  const cosAtTau = stats.mean + stats.tau * stats.std; // 0.25
  const cLeft = calibratedDirectionGate(cosAtTau - 1e-7, stats);
  const cAt = calibratedDirectionGate(cosAtTau, stats);
  const cRight = calibratedDirectionGate(cosAtTau + 1e-7, stats);
  assert.equal(cLeft.value, 0);
  assert.equal(cAt.value, 0);
  assert.ok(cRight.value > 0 && cRight.value < 1e-5, `calibratedDirectionGate must not jump 0 -> 0.5, got ${cRight.value}`);
});

test('2. 100-Hub toy-graph proves local degree damping + row/col caps cause ZERO collateral damage to unrelated low-degree nodes', () => {
  // Construct 103 nodes:
  //   0: Hub connected to 100 leaves (1..100)
  //   101, 102: Unrelated low-degree pair (A, B) with 1 edge between them
  const nodes = [];
  const vecHub = [1, 0, 0, 0];
  const vecLeaf = [0.95, 0.31225, 0, 0];
  const vecLowA = [0, 0, 1, 0];
  const vecLowB = [0, 0, 0.96, 0.28];

  nodes.push({ id: 'hub', echoSourceId: 's1', vector: vecHub, freqPrior: 0.5, score: 0.9 });
  for (let i = 1; i <= 100; i += 1) {
    nodes.push({ id: `leaf-${i}`, echoSourceId: 's1', vector: vecLeaf, freqPrior: 0.5, score: 0.1 });
  }
  nodes.push({ id: 'low-A', echoSourceId: 's1', vector: vecLowA, freqPrior: 0.5, score: 0.6 });
  nodes.push({ id: 'low-B', echoSourceId: 's1', vector: vecLowB, freqPrior: 0.5, score: 0.3 });

  const edges = [];
  for (let i = 1; i <= 100; i += 1) {
    edges.push({ fromIdx: 0, toIdx: i, weight: 0.9, kind: 'explicit', echoSourceId: 's1' });
  }
  edges.push({ fromIdx: 101, toIdx: 102, weight: 0.5, kind: 'explicit', echoSourceId: 's1' });

  const queryStats = { mean: 0.0, std: 0.2, sampleCount: 32, tau: 0, beta: 2.0 };
  const kernel = buildRelationalKernel(nodes, edges, queryStats, {
    kappaOut: 0.85,
    kappaIn: 0.85,
    enableImplicitEdges: false,
  });

  // Global invariants: all row sums <= kappaOut, all col sums <= kappaIn, all P row sums <= 1
  assert.ok(kernel.diagnostics.maxRowSumK <= 0.85 + 1e-12);
  assert.ok(kernel.diagnostics.maxColSumK <= 0.85 + 1e-12);
  assert.ok(kernel.diagnostics.maxRowSumP <= 1 + 1e-12);

  // Hub is heavily attenuated locally (a_hub << 1, b_hub << 1)
  assert.ok(kernel.rowScaleFactors[0] < 0.05, `hub row scale should attenuate heavily, got ${kernel.rowScaleFactors[0]}`);
  assert.ok(kernel.colScaleFactors[0] < 1, `hub col scale should attenuate, got ${kernel.colScaleFactors[0]}`);

  // Unrelated low-degree pair (101, 102) suffers ZERO collateral attenuation
  assert.equal(kernel.rowScaleFactors[101], 1);
  assert.equal(kernel.colScaleFactors[101], 1);
  assert.equal(kernel.rowScaleFactors[102], 1);
  assert.equal(kernel.colScaleFactors[102], 1);
  assert.equal(kernel.diagnostics.lowDegreeCollateralFree, true);

  const edgeAB = kernel.k0Rows[101].find((e) => e.to === 102);
  assert.ok(edgeAB, 'low-degree edge A->B must exist');
  assert.ok(Math.abs(edgeAB.k - edgeAB.k0) < 1e-12, 'K_{AB} must equal K^0_{AB} with zero collateral scaling');
  // Legacy global scalar c would have crushed A->B by >20x!
  assert.ok(kernel.diagnostics.legacyGlobalScaleC < 0.05);
  assert.ok(kernel.diagnostics.globalVsLocalDiffRatio > 0);

  // Invalid / insufficient hard-negative stats automatically disable implicit semantic edges while keeping explicit edges
  const explicitPlusImplicit = [
    { fromIdx: 101, toIdx: 102, weight: 0.5, kind: 'explicit', echoSourceId: 's1' },
    { fromIdx: 0, toIdx: 101, weight: 0.4, kind: 'implicit', implicit: true, echoSourceId: 's1' },
  ];
  const lowSampleKernel = buildRelationalKernel(nodes, explicitPlusImplicit, { hardNegatives: [0.1, 0.2] }, {
    enableImplicitEdges: true,
    minHardNegativeSamples: 4,
  });
  assert.equal(lowSampleKernel.diagnostics.implicitEdgesDisabled, true);
  assert.equal(lowSampleKernel.diagnostics.implicitDisableReason, 'insufficient_hard_negatives');
  assert.equal(lowSampleKernel.diagnostics.implicitEdgeCount, 0);
  assert.ok(lowSampleKernel.diagnostics.explicitEdgeCount >= 1, 'explicit graph edges must still work');

  const zeroVarKernel = buildRelationalKernel(nodes, explicitPlusImplicit, { hardNegatives: [0.2, 0.2, 0.2, 0.2, 0.2] }, {
    enableImplicitEdges: true,
  });
  assert.equal(zeroVarKernel.diagnostics.implicitEdgesDisabled, true);
  assert.equal(zeroVarKernel.diagnostics.implicitDisableReason, 'invalid_hard_negative_variance');
  assert.equal(zeroVarKernel.diagnostics.implicitEdgeCount, 0);
});

test('3. Non-backtracking BP satisfies strict L1 contraction bound ||m^r - m*||_1 <= (gamma/(1-gamma)) * Delta_r and purity', () => {
  const nodes = [
    { id: 'n0', echoSourceId: 's', vector: [1, 0, 0], score: 0.9, evidenceScore: 0.9, freqPrior: 0.8 },
    { id: 'n1', echoSourceId: 's', vector: [0.85, 0.52, 0], score: 0.3, evidenceScore: 0.3, freqPrior: 0.6 },
    { id: 'n2', echoSourceId: 's', vector: [0.6, 0.8, 0], score: 0.0, evidenceScore: 0.0, freqPrior: 0.5 },
    { id: 'n3', echoSourceId: 's', vector: [0.3, 0.95, 0], score: 0.1, evidenceScore: 0.1, freqPrior: 0.4 },
  ];
  const edges = [
    { fromIdx: 0, toIdx: 1, weight: 0.9, echoSourceId: 's' },
    { fromIdx: 1, toIdx: 2, weight: 0.85, echoSourceId: 's' },
    { fromIdx: 2, toIdx: 3, weight: 0.8, echoSourceId: 's' },
    { fromIdx: 3, toIdx: 0, weight: 0.75, echoSourceId: 's' },
    { fromIdx: 1, toIdx: 3, weight: 0.7, echoSourceId: 's' },
  ];
  const nodesSnapshot = JSON.stringify(nodes);
  const edgesSnapshot = JSON.stringify(edges);
  const queryStats = { mean: 0.0, std: 0.2, sampleCount: 16, tau: 0, beta: 2.0 };
  const kernel = buildRelationalKernel(nodes, edges, queryStats, { enableImplicitEdges: false });
  const seeds = [0.9, 0.3, 0.0, 0.1];

  const bp = iterateNonBacktrackingBP(kernel, seeds, { gamma: 0.70, minRounds: 4, maxRounds: 8, relL1Tol: 0.01 });
  const bpRef = iterateNonBacktrackingBP(kernel, seeds, { gamma: 0.70, minRounds: 80, maxRounds: 80, relL1Tol: 0 });

  assert.ok(bp.rounds >= 4 && bp.rounds <= 8);
  assert.equal(bp.gamma, 0.70);
  assert.ok(Math.abs(bp.errorBound - (0.70 / 0.30) * bp.deltaL1) < 1e-12);

  let empiricalL1 = 0;
  for (let i = 0; i < bp.messageVector.length; i += 1) {
    empiricalL1 += Math.abs(bp.messageVector[i] - bpRef.messageVector[i]);
  }
  assert.ok(
    empiricalL1 <= bp.errorBound + 1e-10,
    `empirical L1 error ${empiricalL1} exceeded contraction bound ${bp.errorBound}`,
  );
  // Multi-hop target n2 received non-zero propagated activation
  assert.ok(bp.z[2] > 0);
  // Input purity: zero mutation
  assert.equal(JSON.stringify(nodes), nodesSnapshot);
  assert.equal(JSON.stringify(edges), edgesSnapshot);
});

test('4. Node scoring (v_i, u_i), top-12 protected seats, marginal competition G(T|Y), and runEchoRelationalOperator', () => {
  // 16 nodes: top 12 direct seats protected; remaining 4 include a complementary pair (12, 13) vs two singletons (14, 15)
  const nodes = [];
  for (let i = 0; i < 12; i += 1) {
    const v = new Array(16).fill(0);
    v[i] = 1;
    nodes.push({
      id: `direct-${i}`,
      echoSourceId: 's',
      vector: v,
      score: 1.0 - i * 0.04,
      evidenceScore: 1.0 - i * 0.04,
      freqPrior: 0.6,
    });
  }
  // Complementary pair (12, 13) with slightly lower individual score than singleton 14, but strong positive edge bonus
  const v12 = new Array(16).fill(0); v12[12] = 0.9; v12[13] = 0.4359;
  const v13 = new Array(16).fill(0); v13[12] = 0.4359; v13[13] = 0.9;
  const v14 = new Array(16).fill(0); v14[14] = 1;
  const v15 = new Array(16).fill(0); v15[15] = 1;
  nodes.push({ id: 'pair-a', echoSourceId: 's', vector: v12, score: 0.36, evidenceScore: 0.36, freqPrior: 0.5 });
  nodes.push({ id: 'pair-b', echoSourceId: 's', vector: v13, score: 0.36, evidenceScore: 0.36, freqPrior: 0.5 });
  nodes.push({ id: 'single-hi', echoSourceId: 's', vector: v14, score: 0.38, evidenceScore: 0.38, freqPrior: 0.5 });
  nodes.push({ id: 'single-lo', echoSourceId: 's', vector: v15, score: 0.10, evidenceScore: 0.10, freqPrior: 0.5 });

  const edges = [
    { fromIdx: 12, toIdx: 13, weight: 1.0, sim: 0.85, echoSourceId: 's' },
    { fromIdx: 0, toIdx: 12, weight: 0.8, sim: 0.5, echoSourceId: 's' },
  ];

  // Verify exact scoreEvidenceCandidates formula on controlled inputs
  const scored = scoreEvidenceCandidates(
    [
      { id: 'x', d: 0.8, f: 0.64, vector: [1, 0], score: 0.8 },
      { id: 'y', d: 0.4, f: 0.25, vector: [0.8, 0.6], score: 0.4 },
    ],
    { z: [0.2, 0.1], directSeeds: [0.8, 0.4] },
  );
  // o+z = [1.0, 0.5], N_C = [1.0, 0.5], S_xy = 0.8 -> excess = 0.25
  const expectedVx = 0.30 * 0.8 + 0.15 * 0.64 + 0.55 * Math.sqrt(1.0);
  const expectedUx = expectedVx * (1 - 0.2 * (0.25 / 0.45));
  assert.ok(Math.abs(scored.v[0] - expectedVx) < 1e-12);
  assert.ok(Math.abs(scored.u[0] - expectedUx) < 1e-12);

  // Verify protected top-12 seats + pair winning G(T|Y) competition
  const directScores = nodes.map((x) => x.score);
  const bundles = buildEvidenceBundles(
    nodes.map((x, idx) => ({ ...x, v: directScores[idx], u: directScores[idx], directScore: directScores[idx] })),
    [{ fromIdx: 12, toIdx: 13, weight: 1.0, sim: 0.9 }],
    null,
    [],
    { maxSlots: 14 },
    { protectedSeats: 12 },
  );

  assert.equal(bundles.protectedIndices.length, 12);
  for (let i = 0; i < 12; i += 1) {
    assert.ok(bundles.protectedIndices.includes(i), `direct seat ${i} must be protected`);
    assert.ok(bundles.selectedIndices.includes(i), `protected seat ${i} must be selected`);
  }
  // G({pair-a, pair-b} | Y) = (0.36 + 0.36 + 0.25 * 1.0 * 0.36) / 2^0.88 = 0.81 / 1.84037 = 0.4401 > 0.38 (single-hi)
  assert.ok(bundles.selectedIndices.includes(12) && bundles.selectedIndices.includes(13), 'complementary pair must win G(T|Y) competition');
  assert.equal(bundles.atomicGroups.length, 1);
  assert.deepEqual(bundles.atomicGroups[0].memberIndices, [12, 13]);
  assert.equal(bundles.pairCouplings.length, 1);

  // End-to-end pure orchestrator & selfDrivingRelationalRerank delegation
  const op = runEchoRelationalOperator({
    nodes,
    edges,
    queryStats: { mean: 0, std: 0.2, sampleCount: 16, tau: 0, beta: 2.0 },
  });
  assert.equal(op.status, 'ok');
  assert.equal(op.ranked.length, nodes.length);
  for (const item of op.ranked) {
    assert.equal(item.evidenceScore, nodes[item.originalIndex].evidenceScore, 'evidenceScore must never be modified');
    assert.equal(item.score, nodes[item.originalIndex].score, 'original score must never be modified');
  }

  const delegated = selfDrivingRelationalRerank({
    candidates: nodes,
    edges,
    queryStats: { mean: 0, std: 0.2, sampleCount: 16, tau: 0, beta: 2.0 },
    opts: { operatorMode: 'non_backtracking' },
  });
  assert.equal(delegated.status, 'ok');
  assert.equal(delegated.diagnostics.operatorMode, 'non_backtracking');
  assert.ok(delegated.diagnostics.rho < 1);
});

test('5. Online incremental O(nK) historical_bridge linking, table isolation from gn/ge/ge_conflict, and (v, tau, g) filtering', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v43-hbridge-'));
  const graphPath = path.join(dir, 'echo-graph.db');
  const graphDb = openDatabase(graphPath);
  t.after(() => {
    try { graphDb.close(); } catch {}
    fs.rmSync(dir, { recursive: true, force: true });
  });

  ensureGraphSchema(graphDb);
  ensureConflictEdgeSchema(graphDb);
  ensureHistoricalBridgeSchema(graphDb);

  // Verify historical_bridge schema never stores full-text body column
  const cols = graphDb.prepare('PRAGMA table_info(historical_bridge)').all().map((c) => c.name);
  assert.deepEqual(cols, [
    'echo_source_id', 'from_ptr', 'to_ptr', 'edge_kind', 'weight',
    'source_epoch', 'valid_from_ms', 'valid_until_ms', 'recorded_at_ms', 'governance_version',
  ]);
  assert.equal(cols.includes('text'), false);
  assert.equal(cols.includes('body'), false);

  // Build 40 historical groups with shared rare keyword "quasarlink" on 3 distinct older groups + filler groups
  const dim = 16;
  const makeVec = (idx, boostZero = false) => {
    const v = new Float32Array(dim);
    v[idx % dim] = 1.0;
    if (boostZero) v[0] = 2.0;
    return v;
  };
  const entries = [];
  for (let g = 0; g < 40; g += 1) {
    const isRareTarget = g === 2 || g === 11 || g === 23;
    const text = isRareTarget
      ? `group ${g} discusses quasarlink scheduler calibration protocol`
      : `group ${g} ordinary background telemetry log entry ${g}`;
    entries.push({
      echoSourceId: 'src-a',
      ptr: `log:sess-${g}#seq=1`,
      groupId: `sess-${g}`,
      speaker: g % 2 === 0 ? 'user' : 'assistant',
      text,
      vector: makeVec(g, isRareTarget),
      sourceEpoch: 1,
      validFromMs: 1000 + g * 100,
      validUntilMs: g === 2 ? 5000 : null,
      recordedAtMs: 1000 + g * 100,
      governanceVersion: 1,
    });
  }
  // Add a second turn in sess-39 (same group, different speaker -> 0.55) and third turn (same speaker -> 0.95)
  entries.push({
    echoSourceId: 'src-a',
    ptr: 'log:sess-39#seq=2',
    groupId: 'sess-39',
    speaker: 'user',
    text: 'reply in sess-39 with quasarlink calibration confirmation',
    vector: makeVec(0, true),
    sourceEpoch: 2,
    validFromMs: 8000,
    validUntilMs: null,
    recordedAtMs: 8000,
    governanceVersion: 2,
  });
  entries.push({
    echoSourceId: 'src-a',
    ptr: 'log:sess-39#seq=3',
    groupId: 'sess-39',
    speaker: 'user',
    text: 'followup in sess-39 by same speaker',
    vector: makeVec(1, false),
    sourceEpoch: 2,
    validFromMs: 8100,
    validUntilMs: null,
    recordedAtMs: 8100,
    governanceVersion: 2,
  });

  const idxState = createIncrementalBridgeIndex();
  const res = linkHistoricalBridgeIncremental({
    graphDb,
    entries,
    indexState: idxState,
    topK: 32,
    minSimilarity: 0.1,
    maxDfRatio: 0.20,
    maxCrossGroupLinks: 2,
  });

  assert.equal(res.ok, true);
  assert.ok(res.maxCandidatesPerItem <= 32, `bounded topK=32 violated: ${res.maxCandidatesPerItem}`);
  assert.ok(res.historicalBridgeCount >= 2);

  // Verify sess-39#seq=2 linked to AT MOST 2 distinct cross-group historical targets at weight 0.70
  const bridgeEdgesForNew = res.edges.filter((e) => e.fromPtr === 'log:sess-39#seq=2' && e.edgeKind === 'historical_bridge');
  assert.equal(bridgeEdgesForNew.length, 2, `expected at most 2 distinct cross-group bridges, got ${bridgeEdgesForNew.length}`);
  assert.ok(bridgeEdgesForNew.every((e) => e.weight === HISTORICAL_BRIDGE_WEIGHTS.historical_bridge));
  const targetGroups = new Set(bridgeEdgesForNew.map((e) => e.toPtr.split('#')[0]));
  assert.equal(targetGroups.size, 2);

  // Verify intra-group & same-speaker weights: 0.55 (diff speaker), 0.95 (same speaker), 0.60 (same speaker recent)
  const diffSpk = res.edges.find((e) => e.fromPtr === 'log:sess-39#seq=2' && e.toPtr === 'log:sess-39#seq=1');
  assert.ok(diffSpk && diffSpk.edgeKind === 'same_group_adjacent_diff_speaker' && diffSpk.weight === 0.55);
  const sameSpk = res.edges.find((e) => e.fromPtr === 'log:sess-39#seq=3' && e.toPtr === 'log:sess-39#seq=2');
  assert.ok(sameSpk && sameSpk.edgeKind === 'same_group_adjacent_same_speaker' && sameSpk.weight === 0.95);
  const recentSpk = res.edges.find((e) => e.edgeKind === 'same_speaker_recent');
  assert.ok(recentSpk && recentSpk.weight === 0.60);

  // Strict physical table isolation: gn, ge, ge_conflict MUST remain completely untouched (0 rows)
  assert.equal(graphDb.prepare('SELECT COUNT(*) AS n FROM gn').get().n, 0);
  assert.equal(graphDb.prepare('SELECT COUNT(*) AS n FROM ge').get().n, 0);
  assert.equal(graphDb.prepare('SELECT COUNT(*) AS n FROM ge_conflict').get().n, 0);
  assert.ok(graphDb.prepare('SELECT COUNT(*) AS n FROM historical_bridge').get().n > 0);

  // Verify (v, tau, g) filtering on loadHistoricalBridgeEdges
  const cutV1 = loadHistoricalBridgeEdges(graphDb, {
    echoSourceId: 'src-a',
    ptrs: ['log:sess-39#seq=2'],
    knownAtMs: 7000,
    governanceVersion: 1,
  });
  assert.equal(cutV1.length, 0, 'edges recorded at 8000 / governanceVersion 2 must be hidden at (tau=7000, g=1)');
  const cutV2 = loadHistoricalBridgeEdges(graphDb, {
    echoSourceId: 'src-a',
    ptrs: ['log:sess-39#seq=2'],
    knownAtMs: 9000,
    governanceVersion: 2,
  });
  assert.ok(cutV2.length >= 2);
});

test('6. CRAG 4-state separation (ANSWER, NEEDS_VERIFICATION, ABSTAIN_NO_EVIDENCE, CONFLICT_UNRESOLVED) with full legacy compatibility', () => {
  // 1) ANSWER (legacy high)
  const ans = evaluateCragGate({
    query: 'echo-hybrid-search.mjs configuration port',
    candidates: [{
      id: 'a1',
      ptr: 'log:s1#seq=1',
      text: 'echo-hybrid-search.mjs configuration port is 7310.',
      score: 0.016,
      overlap: { lexicalCoverage: 0.9, weightedLexicalCoverage: 0.9, exactSymbolCoverage: 1.0, onlyGenericHits: false },
      channels: ['fts', 'vector'],
      vectorScore: 0.85,
      rawScore: 0.85,
    }],
  });
  assert.equal(ans.cragState, CRAG_STATES.ANSWER);
  assert.equal(ans.verdict, 'high');
  assert.equal(ans.decision, 'high');
  assert.equal(ans.abstained, false);
  assert.deepEqual(ans.conflicts, []);

  // 2) NEEDS_VERIFICATION (legacy ambiguous)
  const amb = evaluateCragGate({
    query: '项目部署流程注意事项',
    candidates: [{
      id: 'm1',
      ptr: 'log:s2#seq=1',
      text: '项目部署流程需要检查环境变量。',
      score: 0.008,
      overlap: { lexicalCoverage: 0.45, weightedLexicalCoverage: 0.45, exactSymbolCoverage: 0, onlyGenericHits: false },
      channels: ['fts'],
    }],
  });
  assert.equal(amb.cragState, CRAG_STATES.NEEDS_VERIFICATION);
  assert.equal(amb.verdict, 'ambiguous');
  assert.equal(amb.decision, 'ambiguous');
  assert.equal(amb.abstained, false);
  assert.equal(amb.needsVerification, true);

  // 3) ABSTAIN_NO_EVIDENCE (legacy abstain)
  const abs = evaluateCragGate({ query: '火星量子望远镜校准常数', candidates: [] });
  assert.equal(abs.cragState, CRAG_STATES.ABSTAIN_NO_EVIDENCE);
  assert.equal(abs.verdict, 'abstain');
  assert.equal(abs.decision, 'abstain');
  assert.equal(abs.abstained, true);

  // 4) CONFLICT_UNRESOLVED (mutually exclusive active claims in same scope with four-time metadata)
  const conf = evaluateCragGate({
    query: '北极星服务当前端口是多少',
    candidates: [
      {
        id: 'c-left',
        ptr: 'log:s3#seq=10',
        echoSourceId: 'src-1',
        text: '北极星服务端口为 8080。',
        score: 0.015,
        validFrom: '2026-01-01T00:00:00Z',
        validUntil: '2027-01-01T00:00:00Z',
        utteredAt: '2026-01-02T00:00:00Z',
        knownAt: '2026-01-02T00:01:00Z',
        governanceVersion: 2,
        unresolvedConflict: true,
        conflictWithIds: ['c-right'],
        overlap: { lexicalCoverage: 0.85, weightedLexicalCoverage: 0.85, exactSymbolCoverage: 0, onlyGenericHits: false },
      },
      {
        id: 'c-right',
        ptr: 'log:s3#seq=11',
        echoSourceId: 'src-1',
        text: '北极星服务端口为 9090。',
        score: 0.014,
        validFrom: '2026-01-01T00:00:00Z',
        validUntil: '2027-01-01T00:00:00Z',
        utteredAt: '2026-01-03T00:00:00Z',
        knownAt: '2026-01-03T00:01:00Z',
        governanceVersion: 2,
        overlap: { lexicalCoverage: 0.85, weightedLexicalCoverage: 0.85, exactSymbolCoverage: 0, onlyGenericHits: false },
      },
    ],
  });
  assert.equal(conf.cragState, CRAG_STATES.CONFLICT_UNRESOLVED);
  assert.equal(conf.verdict, 'abstain');
  assert.equal(conf.decision, 'abstain');
  assert.equal(conf.abstained, true);
  assert.equal(conf.needsVerification, true);
  assert.equal(conf.locks.conflictLock, true);
  assert.equal(conf.conflicts.length, 1);
  assert.equal(conf.conflicts[0].ptrA, 'log:s3#seq=10');
  assert.equal(conf.conflicts[0].ptrB, 'log:s3#seq=11');
  assert.equal(conf.conflicts[0].fourTimeA.governanceVersion, 2);
  assert.equal(conf.conflicts[0].fourTimeB.utteredAt, '2026-01-03T00:00:00Z');
});

test('7. Derived clue layer is off by default and strictly resolves ECHO originals (never substitutes clue text)', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v43-clue-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  const graphPath = path.join(dir, 'echo-graph.db');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  const graphDb = openDatabase(graphPath);
  t.after(() => {
    try { graphDb.close(); } catch {}
    try { store.close(); } catch {}
    fs.rmSync(dir, { recursive: true, force: true });
  });
  store.migrate();
  const db = store.db;
  ensureGraphSchema(graphDb);

  const now = '2026-12-16T08:00:00.000Z';
  db.prepare(
    'INSERT INTO echo_index_sources (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json, words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer) ' +
    "VALUES ('src-clue', '/tmp/clue.jsonl', 'v4', 'log', 1, 'committed', 3, '{}', 3, 0, 0, ?, 512, ?, ?, 'test')"
  ).run(sha256('src-clue'), now, now);

  const insWord = db.prepare(
    'INSERT INTO echo_words (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class) ' +
    "VALUES ('src-clue', ?, ?, ?, ?, 'ws', ?, ?, 'clue.jsonl', 'user', 'message', ?, 0, ?, ?, 'dialogue')"
  );
  const insFts = db.prepare(
    "INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, 'src-clue', ?, ?, ?)"
  );

  const origText1 = 'ORIGINAL-VERBATIM-TEXT: 麒麟引擎的真实冷启动阈值是 42ms。';
  const origText2 = 'ORIGINAL-BRIDGE-TARGET: 备用容灾通道端口固定在 7443。';
  const rows = [
    { ord: 0, sess: 'sess-alpha', seq: 1, text: origText1 },
    { ord: 1, sess: 'sess-beta', seq: 1, text: origText2 },
  ];
  for (const r of rows) {
    insWord.run(r.ord, r.ord + 1, now, r.sess, r.seq, r.ord + 1, r.text.length, r.text, sha256(r.text));
    insFts.run(buildSearchText(r.text).searchText, r.text, r.ord, r.sess, r.seq);
  }

  // Create a belief_cards table in graphDb with a deliberately different derived summary text
  graphDb.exec(`
    CREATE TABLE IF NOT EXISTS belief_cards (
      card_id TEXT PRIMARY KEY,
      topic TEXT NOT NULL,
      scope TEXT NOT NULL,
      status TEXT NOT NULL DEFAULT 'active',
      current_text TEXT NOT NULL,
      updated_at TEXT NOT NULL,
      evidence_ptrs TEXT NOT NULL DEFAULT '[]'
    );
  `);
  graphDb.prepare(
    "INSERT INTO belief_cards (card_id, topic, scope, status, current_text, updated_at, evidence_ptrs) VALUES ('bc-1', '麒麟引擎', 'global', 'active', 'DERIVED-SUMMARY-MUST-NOT-BE-DELIVERED', ?, ?)"
  ).run(now, JSON.stringify(['log:sess-alpha#seq=1', 'log:missing#seq=999']));

  // 7a. Default (derived clue layer OFF): no derivedClueLayer field
  const offRes = await echoHybridSearch(db, '麒麟引擎', { graphDb });
  assert.equal(offRes.derivedClueLayer, undefined);

  // 7b. Direct resolveDerivedClueLayer: resolves real ECHO original, drops missing ptr, never leaks derived text
  const clueDirect = resolveDerivedClueLayer(db, '麒麟引擎 冷启动', {
    clueDb: graphDb,
    baselineInjectedTokens: 16200,
  });
  assert.equal(clueDirect.deliveredOriginalsOnly, true);
  assert.equal(clueDirect.cluesMatched, 1);
  assert.equal(clueDirect.routedPtrCount, 2);
  assert.equal(clueDirect.resolvedOriginalCount, 1);
  assert.equal(clueDirect.unresolvedPtrCount, 1);
  assert.equal(clueDirect.clueOriginalResolutionRate, 0.5);
  assert.ok(clueDirect.clueTokensSaved > 15000);
  assert.equal(clueDirect.items[0].text, origText1);
  assert.equal(clueDirect.items[0].text.includes('DERIVED-SUMMARY-MUST-NOT-BE-DELIVERED'), false);

  // 7c. Hybrid search with enableDerivedClueLayer: true + historical_bridge expansion + new operator
  linkHistoricalBridgeIncremental({
    graphDb,
    entries: [
      { echoSourceId: 'src-clue', ptr: 'log:sess-alpha#seq=1', groupId: 'sess-alpha', speaker: 'user', text: '麒麟引擎 冷启动 42ms qilin_rare_tag', recordedAtMs: 1000 },
      { echoSourceId: 'src-clue', ptr: 'log:sess-beta#seq=1', groupId: 'sess-beta', speaker: 'user', text: '麒麟引擎 容灾端口 7443 qilin_rare_tag', recordedAtMs: 2000 },
    ],
    maxDfRatio: 1.0,
    minSimilarity: 0.1,
  });

  const onRes = await echoHybridSearch(db, '麒麟引擎 冷启动', {
    enableDerivedClueLayer: true,
    clueDb: graphDb,
    graphDb,
    relationalMode: 'on',
    useRelationalOperator: true,
  });
  assert.ok(onRes.derivedClueLayer && onRes.derivedClueLayer.enabled === true);
  assert.equal(onRes.derivedClueLayer.deliveredOriginalsOnly, true);
  assert.ok(onRes.results.every((r) => !String(r.snippet || '').includes('DERIVED-SUMMARY-MUST-NOT-BE-DELIVERED')));
  assert.ok(onRes.relationalRerank && onRes.relationalRerank.historicalBridgeEdgesLoaded >= 1);
  assert.ok(onRes.relationalRerank.expandedSubgraphNodes >= 1, 'historical_bridge should expand subgraph beyond direct seeds');
  assert.doesNotThrow(() => structuredClone(onRes));
});

test('8. dSB packer enforces homomorphic selection on atomicGroups and returns INFEASIBLE_HARD_BUDGET on oversized hard groups', () => {
  assert.equal(packWithDsb, packContextWithDsb);

  // 8a. Non-hard atomic pair [1, 2] with budget that can fit only ONE of them -> must NOT split; both downgrade together
  const cands = [
    { id: 'hard-0', ptr: 'log:s#seq=0', score: 1.0, tokenCost: 60, isHardConstraint: true },
    { id: 'grp-a', ptr: 'log:s#seq=1', score: 0.9, tokenCost: 40, pointerTokenCost: 6 },
    { id: 'grp-b', ptr: 'log:s#seq=2', score: 0.2, tokenCost: 40, pointerTokenCost: 6 },
    { id: 'solo', ptr: 'log:s#seq=3', score: 0.5, tokenCost: 25, pointerTokenCost: 6 },
  ];
  const atomicGroups = [{ groupId: 'ag-1', memberIndices: [1, 2], isHard: false }];
  const pairCouplings = [{ uIdx: 1, vIdx: 2, weight: 0.4 }];

  // Tight budget 110: hard-0 takes 60, remaining 50 cannot fit both grp-a(40)+grp-b(40)=80 -> group must stay intact (both state 0)
  const tight = packWithDsb(cands, [], {
    mode: 'dsb',
    budget: 110,
    envelopeTokens: 0,
    atomicGroups,
    pairCouplings,
  });
  assert.equal(tight.ok, true);
  assert.ok(tight.usedTokens <= 110);
  assert.equal(tight.states[1], tight.states[2], 'atomic group members must share identical state');
  assert.equal(tight.states[1], 0, 'cannot fit both members full -> both must downgrade homomorphically');
  assert.equal(tight.metrics.atomicGroupsIntact, true);
  assert.equal(tight.atomicGroupStates[0].intact, true);

  // Also check pointer-level homomorphism: both in foldedPointers or both in omittedPointers
  const inFolded1 = tight.foldedPointers.some((x) => x.originalIdx === 1);
  const inFolded2 = tight.foldedPointers.some((x) => x.originalIdx === 2);
  assert.equal(inFolded1, inFolded2, 'atomic group must not split across foldedPointers and omittedPointers');

  // Ample budget 160: both grp-a and grp-b fit -> both selected full (+1) together
  const ample = packWithDsb(cands, [], {
    mode: 'dsb',
    budget: 160,
    envelopeTokens: 0,
    atomicGroups,
    pairCouplings,
  });
  assert.equal(ample.ok, true);
  assert.equal(ample.states[1], 1);
  assert.equal(ample.states[2], 1);
  assert.equal(ample.metrics.atomicGroupsIntact, true);

  // 8b. Hard atomic group exceeding budget -> explicit INFEASIBLE_HARD_BUDGET (never splits hard group)
  const infeas = packWithDsb(cands, [], {
    mode: 'dsb',
    budget: 100,
    envelopeTokens: 10,
    atomicGroups: [{ groupId: 'hard-ag', memberIndices: [1, 2], isHard: true }],
  });
  assert.equal(infeas.ok, false);
  assert.equal(infeas.code, INFEASIBLE_HARD_BUDGET);
  assert.equal(infeas.infeasible, true);
});

test('9. Six-arm pre-registered ablation (A0..A5) determinism, hypothesisCount=6, SHA-256 fingerprint, per-mechanism table, and legacy safety', () => {
  const pre = computeEchoSixArmPreRegistration({ dataset: 'golden80', measureLatency: false });
  const expectedPreRegistrationHash = pre.fingerprints.preRegistrationHash;
  const first = runEchoSixArmAblation({ dataset: 'golden80', measureLatency: false, expectedPreRegistrationHash });
  const second = runEchoSixArmAblation({ dataset: 'golden80', measureLatency: false, expectedPreRegistrationHash });

  assert.equal(first.schemaVersion, 'echo-ablation-v43-6arm-1');
  assert.equal(JSON.stringify(first), JSON.stringify(second), 'six-arm ablation must be byte deterministic');
  assert.deepEqual(Object.keys(first.arms), [...V43_SIX_ARMS]);
  assert.equal(first.hypothesisCount, 6);
  assert.match(first.fingerprints.preRegistrationHash, /^[a-f0-9]{64}$/);
  assert.equal(first.splitIntegrity.zeroSessionLeak, true);

  for (const arm of ['A1', 'A2', 'A3', 'A4', 'A5']) {
    const pb = first.pacBayesByArm[arm];
    assert.ok(pb, `missing PAC-Bayes result for ${arm}`);
    assert.equal(pb.hypothesisCount, 6, `${arm} must use hypothesisCount=6`);
    assert.equal(pb.delta, 0.05);
    assert.ok(Number.isFinite(pb.upperBound) && pb.upperBound >= -1 && pb.upperBound <= 1);
  }

  // Standalone pacBayesPairedUpperBound supports hypothesisCount=6 and legacy default 5
  const pb6 = pacBayesPairedUpperBound(new Array(40).fill(-0.5), { hypothesisCount: 6, delta: 0.05 });
  const pb5Default = pacBayesPairedUpperBound(new Array(40).fill(-0.5));
  assert.equal(pb6.hypothesisCount, 6);
  assert.equal(pb5Default.hypothesisCount, 5);
  assert.ok(pb6.upperBound >= pb5Default.upperBound, 'larger hypothesisCount must be monotonically more conservative');

  // Per-mechanism ablation table covers all 9 RFC §5 mechanisms
  assert.equal(first.perMechanismRows.length, 9);
  const mdTable = formatPerMechanismAblationTable(first);
  assert.match(mdTable, /PAC-Bayes UB \(H=6\)/);
  assert.match(mdTable, /软白化/);
  assert.match(mdTable, /连续方向门/);
  assert.match(mdTable, /正边热核/);
  assert.match(mdTable, /无折返 BP/);
  assert.match(mdTable, /原文对边际竞争/);
  assert.match(mdTable, /终端 SCC 拓扑序/);
  assert.match(mdTable, /派生线索层/);
  assert.match(mdTable, /单账户 Round-Trip/);
  assert.match(mdTable, /既视感认识卡/);
  assert.match(mdTable, new RegExp(first.fingerprints.preRegistrationHash));

  // Legacy runEchoAblation remains 100% untouched
  const legacy = runEchoAblation();
  assert.equal(legacy.schemaVersion, 'echo-ablation-v422-1');
  assert.deepEqual(Object.keys(legacy.arms), ['full_v422', 'no_bitemporal_conflict', 'no_signed_rerank', 'lexical_baseline']);
});

// ============================================================================
// W3 Red-Team Permanent Regression Suite (4 P0 + 6 P1 + 1 P2)
// ============================================================================

test('10. [P0-08] Scoped lookup NEVER falls back to global IDs or bypasses numeric endpoint scope checks', () => {
  // Two B-source nodes x, y; edges declare source A (both by string ID and by numeric index)
  const nodesB = [
    { id: 'x', ptr: 'log:b#seq=1', echoSourceId: 'src-B', vector: [1, 0, 0, 0], score: 0.9, evidenceScore: 0.9 },
    { id: 'y', ptr: 'log:b#seq=2', echoSourceId: 'src-B', vector: [0.95, 0.31225, 0, 0], score: 0.7, evidenceScore: 0.7 },
  ];
  const crossSourcePosEdges = [
    { fromId: 'x', toId: 'y', weight: 0.95, kind: 'explicit', echoSourceId: 'src-A' },
    { fromIdx: 0, toIdx: 1, weight: 0.95, kind: 'explicit', echoSourceId: 'src-A' },
  ];
  const crossSourceNegEdges = [
    { newId: 'x', oldId: 'y', kind: 'supersedes', polarity: -1, confidence: 1.0, echoSourceId: 'src-A' },
    { fromIdx: 0, toIdx: 1, kind: 'supersedes', polarity: -1, confidence: 1.0, echoSourceId: 'src-A' },
  ];
  const queryStats = { mean: 0, std: 0.2, sampleCount: 16, tau: 0, beta: 2.0 };

  // 1) Pure relational operator kernel: zero weight from A-scoped edges onto B-source nodes
  const opKernel = buildRelationalKernel(nodesB, crossSourcePosEdges, queryStats, { enableImplicitEdges: false });
  assert.equal(opKernel.diagnostics.directedEdgeCount, 0);
  assert.equal(opKernel.diagnostics.explicitEdgeCount, 0);
  assert.equal(opKernel.k0Rows[0].length, 0);
  assert.equal(opKernel.k0Rows[1].length, 0);
  assert.equal(opKernel.diagnostics.maxRowSumK, 0);

  // 2) buildEvidenceBundles: zero pairCouplings from A-scoped edges onto B-source nodes
  const bundles = buildEvidenceBundles(
    nodesB.map((n) => ({ ...n, v: n.score, u: n.score, directScore: n.score })),
    crossSourcePosEdges,
  );
  assert.equal(bundles.pairCouplings.length, 0);

  // 3) Math kernel buildRelationalKernel: zero explicit/heat weights from A-scoped edges onto B-source nodes
  const mathKernel = buildMathRelationalKernel(nodesB, [1, 0, 0, 0], crossSourcePosEdges, {
    channel: { implicit: 0, explicit: 0.5, heat: 0.5 },
    heatPairs: [{ fromId: 'x', toId: 'y', weight: 0.9, echoSourceId: 'src-A' }, { fromIdx: 0, toIdx: 1, weight: 0.9, echoSourceId: 'src-A' }],
  });
  assert.equal(mathKernel.localEdges, 0);
  assert.equal(mathKernel.incoming[0].size, 0);
  assert.equal(mathKernel.incoming[1].size, 0);

  // 4) selfDrivingRelationalRerank (both non_backtracking and banach): A-scoped negative edges MUST NOT suppress B-source candidates
  for (const operatorMode of ['non_backtracking', 'banach']) {
    const rerankRes = selfDrivingRelationalRerank({
      queryVec: [1, 0, 0, 0],
      candidates: nodesB,
      edges: [...crossSourcePosEdges, ...crossSourceNegEdges],
      supersedes: crossSourceNegEdges,
      queryStats: operatorMode === 'non_backtracking' ? queryStats : null,
      opts: { operatorMode, channel: { implicit: 0, explicit: 0.5, heat: 0.5 }, nowMs: 10_000 },
    });
    assert.equal(rerankRes.activeSupersedes.length, 0, `${operatorMode}: A-scoped supersede must not activate on B-source nodes`);
    for (const item of rerankRes.ranked) {
      assert.equal(item.terminalPenalty, 1, `${operatorMode}: B-source candidate ${item.id} must not be penalized by A-scoped edge`);
    }
  }
});

test('11. [P0-09] CRAG and echoHybridSearch consume bitemporal-filtered unique evidence pool and fail-safe on bitemporal error', async (t) => {
  // 11a. Exact red-team counterexample on evaluateCragGate:
  //      Top1 knownAt=3 (score=0.016) + Top2 knownAt=1 (score=0.001), cut tau=2 -> top1Score MUST be 0.001 (never 0.016)
  const top1Future = {
    id: 'future-top1',
    ptr: 'log:bt#seq=1',
    echoSourceId: 'src-bt',
    text: '星辰网关主控端口配置为 8443。',
    score: 0.016,
    validFrom: 1,
    knownAt: 3,
    governanceVersion: 1,
    overlap: { lexicalCoverage: 0.95, weightedLexicalCoverage: 0.95, exactSymbolCoverage: 1.0, onlyGenericHits: false },
    channels: ['fts', 'vector'],
    vectorScore: 0.92,
    rawScore: 0.92,
  };
  const top2Past = {
    id: 'past-top2',
    ptr: 'log:bt#seq=2',
    echoSourceId: 'src-bt',
    text: '星辰网关历史草案备注。',
    score: 0.001,
    validFrom: 1,
    knownAt: 1,
    governanceVersion: 1,
    overlap: { lexicalCoverage: 0.35, weightedLexicalCoverage: 0.35, exactSymbolCoverage: 0, onlyGenericHits: false },
    channels: ['fts'],
  };

  const gated = evaluateCragGate({
    query: '星辰网关主控端口配置',
    candidates: [top1Future, top2Past],
    bitemporalCut: { validAt: 2, knownAt: 2, governanceVersion: 1 },
  });
  assert.equal(gated.signals.top1Score, 0.001, 'CRAG signals.top1Score must come strictly from filtered Top2, never hidden future Top1 (0.016)');
  assert.notEqual(gated.cragState, CRAG_STATES.ANSWER);

  // 11b. Exception in bitemporal resolver MUST NOT silently allow ANSWER — must downgrade to NEEDS_VERIFICATION with diagnostics
  const errored = evaluateCragGate({
    query: '星辰网关主控端口配置',
    candidates: [top1Future, top2Past],
    bitemporalCut: { validAt: 2, knownAt: 2, governanceVersion: 1 },
    bitemporalResolver: () => { throw new Error('bitemporal_slice_corrupted'); },
  });
  assert.equal(errored.cragState, CRAG_STATES.NEEDS_VERIFICATION);
  assert.equal(errored.verdict, 'ambiguous');
  assert.equal(errored.needsVerification, true);
  assert.equal(errored.locks.bitemporalErrorLock, true);
  assert.match(String(errored.locks.bitemporalError), /bitemporal_slice_corrupted/);
  assert.equal(errored.bitemporalDiagnostics.failed, true);

  // 11c. End-to-end echoHybridSearch with SQLite DB & bitemporalCut: future high-score doc excluded from both results and CRAG top1Score
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v43-p009-'));
  const store = openMetaStore({ path: path.join(dir, 'meta.sqlite'), mode: 'readwrite' });
  t.after(() => {
    try { store.close(); } catch {}
    fs.rmSync(dir, { recursive: true, force: true });
  });
  store.migrate();
  const db = store.db;

  const tPast = '2026-12-01T00:00:00.000Z';
  const tCut = '2026-12-10T00:00:00.000Z';
  const tFuture = '2026-12-20T00:00:00.000Z';
  db.prepare(
    'INSERT INTO echo_index_sources (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json, words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer) ' +
    "VALUES ('src-bt', '/tmp/bt.jsonl', 'v4', 'log', 1, 'committed', 2, '{}', 2, 0, 0, ?, 512, ?, ?, 'test')"
  ).run(sha256('src-bt'), tFuture, tFuture);

  const insWord = db.prepare(
    'INSERT INTO echo_words (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class) ' +
    "VALUES ('src-bt', ?, ?, ?, ?, 'ws', ?, ?, 'bt.jsonl', 'user', 'message', ?, 0, ?, ?, 'dialogue')"
  );
  const insFts = db.prepare(
    "INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, 'src-bt', ?, ?, ?)"
  );
  const futureText = '星辰网关主控端口配置 ALPHA-9999 终版规格：端口 8443。';
  const pastText = '星辰网关主控端口配置 ALPHA-9999 旧版记录：端口 7001。';
  insWord.run(0, 1, tFuture, 'sess-bt', 1, 1, futureText.length, futureText, sha256(futureText));
  insFts.run(buildSearchText(futureText).searchText, futureText, 0, 'sess-bt', 1);
  insWord.run(1, 2, tPast, 'sess-bt', 2, 2, pastText.length, pastText, sha256(pastText));
  insFts.run(buildSearchText(pastText).searchText, pastText, 1, 'sess-bt', 2);

  const searchRes = await echoHybridSearch(db, '星辰网关主控端口配置 ALPHA-9999', {
    bitemporalCut: { validAt: tCut, knownAt: tCut, governanceVersion: 1 },
  });
  assert.equal(searchRes.results.some((r) => r.ptr === 'log:sess-bt#seq=1'), false, 'future doc recorded after cut must never appear in final results');
  assert.equal(searchRes.results.length, 1);
  assert.equal(searchRes.results[0].ptr, 'log:sess-bt#seq=2');
  assert.equal(searchRes.crag.signals.top1Score, searchRes.results[0].score);

  // End-to-end resolver error fails closed (NEEDS_VERIFICATION, zero leaked results)
  const errSearch = await echoHybridSearch(db, '星辰网关主控端口配置 ALPHA-9999', {
    bitemporalCut: { validAt: tCut, knownAt: tCut, governanceVersion: 1 },
    bitemporalResolver: () => { throw new Error('boom_temporal'); },
  });
  assert.equal(errSearch.cragState, CRAG_STATES.NEEDS_VERIFICATION);
  assert.equal(errSearch.results.length, 0);
  assert.equal(errSearch.bitemporalDiagnostics.failed, true);
});

test('12. [P0-10 & P2-02] Out-of-bounds numeric endpoints never throw TypeError (skippedInvalid >= 1) and nowMs is injectable / single-sampled', () => {
  const twoCands = [
    { id: 'c0', echoSourceId: 's1', vector: [1, 0, 0], score: 0.8, evidenceScore: 0.8 },
    { id: 'c1', echoSourceId: 's1', vector: [0, 1, 0], score: 0.6, evidenceScore: 0.6 },
  ];
  const oobEdges = [
    { fromIdx: 3, toIdx: 0, kind: 'supersedes', polarity: -1, confidence: 1.0, echoSourceId: 's1' },
    { fromIdx: -1, toIdx: 1, kind: 'supersedes', polarity: -1, confidence: 1.0, echoSourceId: 's1' },
  ];
  const queryStats = { mean: 0, std: 0.2, sampleCount: 16, tau: 0, beta: 2.0 };

  for (const operatorMode of ['non_backtracking', 'banach']) {
    const res = selfDrivingRelationalRerank({
      queryVec: [1, 0, 0],
      candidates: twoCands,
      supersedes: oobEdges,
      queryStats: operatorMode === 'non_backtracking' ? queryStats : null,
      opts: { operatorMode, nowMs: 123456 },
    });
    assert.equal(res.status, 'ok');
    assert.equal(res.ranked.length, 2);
    assert.equal(res.activeSupersedes.length, 0);
    assert.ok(res.diagnostics.skippedInvalid >= 2, `${operatorMode}: expected skippedInvalid >= 2, got ${res.diagnostics.skippedInvalid}`);
  }

  // P2-02: Verify nowMs injection makes 0 Date.now() calls, and default path samples Date.now() at most once
  const origDateNow = Date.now;
  let nowCalls = 0;
  Date.now = () => {
    nowCalls += 1;
    return 1_700_000_000_000;
  };
  try {
    selfDrivingRelationalRerank({
      queryVec: [1, 0, 0],
      candidates: twoCands,
      opts: { operatorMode: 'banach', nowMs: 1_700_000_000_000 },
    });
    assert.equal(nowCalls, 0, 'injecting opts.nowMs must avoid Date.now() calls completely');

    selfDrivingRelationalRerank({
      queryVec: [1, 0, 0],
      candidates: twoCands,
      opts: { operatorMode: 'banach' },
    });
    assert.equal(nowCalls, 1, 'default selfDrivingRelationalRerank must sample Date.now() exactly once');
  } finally {
    Date.now = origDateNow;
  }
});

test('13. [P1-06] Math kernel Tarjan SCC cycle isolation strips only cyclic SCC edges while preserving unrelated acyclic supersessions', () => {
  const cands = [
    { id: 'A', echoSourceId: 's1', vector: [1, 0, 0, 0], score: 0.70, evidenceScore: 0.70 },
    { id: 'B', echoSourceId: 's1', vector: [0, 1, 0, 0], score: 0.65, evidenceScore: 0.65 },
    { id: 'C', echoSourceId: 's1', vector: [0, 0, 1, 0], score: 0.50, evidenceScore: 0.50 },
    { id: 'D', echoSourceId: 's1', vector: [0, 0, 0, 1], score: 0.90, evidenceScore: 0.90 },
  ];
  // Cycle A <-> B PLUS unrelated valid acyclic edge C -> D
  const supersedes = [
    { newId: 'A', oldId: 'B', kind: 'supersedes', polarity: -1, confidence: 0.9, echoSourceId: 's1' },
    { newId: 'B', oldId: 'A', kind: 'supersedes', polarity: -1, confidence: 0.9, echoSourceId: 's1' },
    { newId: 'C', oldId: 'D', kind: 'supersedes', polarity: -1, confidence: 0.9, echoSourceId: 's1' },
  ];
  const queryStats = { mean: 0, std: 0.2, sampleCount: 16, tau: 0, beta: 2.0 };

  for (const operatorMode of ['non_backtracking', 'banach']) {
    const res = selfDrivingRelationalRerank({
      queryVec: [0.5, 0.5, 0.5, 0.5],
      candidates: cands,
      supersedes,
      queryStats: operatorMode === 'non_backtracking' ? queryStats : null,
      opts: { operatorMode, nowMs: 50_000 },
    });
    assert.equal(res.diagnostics.cycleBroken, true, `${operatorMode}: must report cycleBroken=true`);
    assert.equal(res.diagnostics.cycleEdgesStripped, 2, `${operatorMode}: must strip the 2 cycle edges A<->B`);
    assert.equal(res.activeSupersedes.length, 1, `${operatorMode}: must preserve unrelated acyclic edge C->D`);
    assert.equal(res.activeSupersedes[0].newIndex, 2);
    assert.equal(res.activeSupersedes[0].oldIndex, 3);

    const byId = new Map(res.ranked.map((r, pos) => [r.id, { ...r, pos }]));
    assert.equal(byId.get('A').terminalPenalty, 1);
    assert.equal(byId.get('B').terminalPenalty, 1);
    assert.ok(byId.get('D').terminalPenalty < 0.2, `${operatorMode}: D must receive terminal penalty from C->D`);
    assert.ok(byId.get('C').pos < byId.get('D').pos, `${operatorMode}: C must outrank D despite lower raw score`);
  }
});

test('14. [P1-07] CRAG conflict adapter handles items[] cycles, left/right/a/b, preserves sccId & four-time fields, and deduplicates with echoSourceId', () => {
  const gate = evaluateCragGate({
    query: '服务端口',
    candidates: [
      { id: 'c1', ptr: 'log:s#seq=1', echoSourceId: 'src-alpha', text: '端口 8080', score: 0.015 },
      { id: 'c2', ptr: 'log:s#seq=2', echoSourceId: 'src-alpha', text: '端口 9090', score: 0.014 },
      { id: 'c3', ptr: 'log:s#seq=3', echoSourceId: 'src-alpha', text: '端口 7070', score: 0.013 },
    ],
    unresolvedConflicts: [
      {
        reason: 'supersession_cycle_conflict',
        sccId: 'scc-cycle-1',
        echoSourceId: 'src-alpha',
        items: [
          { id: 'c1', ptr: 'log:s#seq=1', scope: 'src-alpha', validFrom: 100, validUntil: 500, utteredAt: 110, knownAt: 120, governanceVersion: 2 },
          { id: 'c2', ptr: 'log:s#seq=2', scope: 'src-alpha', validFrom: 100, validUntil: 500, utteredAt: 130, knownAt: 140, governanceVersion: 2 },
          { id: 'c3', ptr: 'log:s#seq=3', scope: 'src-alpha', validFrom: 100, validUntil: 500, utteredAt: 150, knownAt: 160, governanceVersion: 3 },
        ],
      },
      // Two same-ptr conflicts across DIFFERENT echoSourceIds must NOT collide during deduplication
      {
        reason: 'mutually_exclusive_claim',
        echoSourceId: 'src-alpha',
        left: { id: 'p1', ptr: 'log:shared#seq=1', echoSourceId: 'src-alpha', knownAt: 200, governanceVersion: 1 },
        right: { id: 'p2', ptr: 'log:shared#seq=2', echoSourceId: 'src-alpha', knownAt: 210, governanceVersion: 1 },
      },
      {
        reason: 'mutually_exclusive_claim',
        echoSourceId: 'src-beta',
        left: { id: 'p1', ptr: 'log:shared#seq=1', echoSourceId: 'src-beta', knownAt: 300, governanceVersion: 2 },
        right: { id: 'p2', ptr: 'log:shared#seq=2', echoSourceId: 'src-beta', knownAt: 310, governanceVersion: 2 },
      },
    ],
  });

  assert.equal(gate.cragState, CRAG_STATES.CONFLICT_UNRESOLVED);
  assert.equal(gate.conflicts.length, 3, 'all 3 distinct conflicts (including cross-source same-ptr pair) must be preserved');

  const cyc = gate.conflicts[0];
  assert.equal(cyc.sccId, 'scc-cycle-1');
  assert.equal(cyc.items.length, 3, 'all 3 SCC cycle members must be preserved');
  assert.deepEqual(cyc.items.map((m) => m.ptr), ['log:s#seq=1', 'log:s#seq=2', 'log:s#seq=3']);
  assert.equal(cyc.items[2].echoSourceId, 'src-alpha');
  assert.equal(cyc.items[2].fourTime.knownAt, 160);
  assert.equal(cyc.items[2].fourTime.governanceVersion, 3);

  const scopes = gate.conflicts.slice(1).map((c) => c.echoSourceId).sort();
  assert.deepEqual(scopes, ['src-alpha', 'src-beta']);
});

test('15. [P1-08] historical_bridge isolates incremental index cache and SQL rows strictly by (echoSourceId, sourceEpoch, ptr)', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v43-p108-'));
  const graphDb = openDatabase(path.join(dir, 'echo-graph.db'));
  const legacyDb = openDatabase(path.join(dir, 'legacy-graph.db'));
  t.after(() => {
    try { graphDb.close(); } catch {}
    try { legacyDb.close(); } catch {}
    fs.rmSync(dir, { recursive: true, force: true });
  });

  ensureHistoricalBridgeSchema(graphDb);
  const pkCols = graphDb.prepare('PRAGMA table_info(historical_bridge)').all().filter((c) => c.pk > 0).map((c) => c.name);
  assert.ok(pkCols.includes('source_epoch'), `PRIMARY KEY must include source_epoch, got: ${pkCols.join(',')}`);

  // 15a. Incremental indexState: rotating sourceEpoch for the SAME ptr must not collide with stale epoch-1 cache
  const idxState = createIncrementalBridgeIndex();
  linkHistoricalBridgeIncremental({
    graphDb,
    indexState: idxState,
    entries: [
      { echoSourceId: 'src-ep', sourceEpoch: 1, ptr: 'log:g1#seq=1', groupId: 'g1', speaker: 'user', text: 'nebula_token epoch1 alpha', recordedAtMs: 1000, validFromMs: 1000, validUntilMs: 2000 },
      { echoSourceId: 'src-ep', sourceEpoch: 2, ptr: 'log:g1#seq=1', groupId: 'g1', speaker: 'user', text: 'nebula_token epoch2 rotated', recordedAtMs: 5000, validFromMs: 5000, validUntilMs: 9000 },
    ],
    maxDfRatio: 1.0,
    minSimilarity: 0.1,
  });
  const srcSt = idxState.bySource.get('src-ep');
  assert.equal(srcSt.entriesByPtr.has('src-ep\u00001\u0000log:g1#seq=1'), true);
  assert.equal(srcSt.entriesByPtr.has('src-ep\u00002\u0000log:g1#seq=1'), true);
  assert.equal(srcSt.entriesByPtr.size, 2);

  // 15b. SQL isolation across source_epoch: distinct weights & validity intervals never merge across epochs
  upsertHistoricalBridgeEdges(graphDb, [
    { echoSourceId: 'src-ep', sourceEpoch: 1, fromPtr: 'log:a#seq=1', toPtr: 'log:b#seq=1', edgeKind: 'historical_bridge', weight: 0.40, validFromMs: 1000, validUntilMs: 2000, recordedAtMs: 1500, governanceVersion: 1 },
    { echoSourceId: 'src-ep', sourceEpoch: 2, fromPtr: 'log:a#seq=1', toPtr: 'log:b#seq=1', edgeKind: 'historical_bridge', weight: 0.85, validFromMs: 5000, validUntilMs: 9000, recordedAtMs: 6000, governanceVersion: 2 },
  ]);
  const ep1 = loadHistoricalBridgeEdges(graphDb, { echoSourceId: 'src-ep', sourceEpoch: 1, ptrs: ['log:a#seq=1'] });
  const ep2 = loadHistoricalBridgeEdges(graphDb, { echoSourceId: 'src-ep', sourceEpoch: 2, ptrs: ['log:a#seq=1'] });
  assert.equal(ep1.length, 1);
  assert.equal(ep2.length, 1);
  assert.equal(ep1[0].weight, 0.40);
  assert.equal(ep1[0].validFromMs, 1000);
  assert.equal(ep1[0].validUntilMs, 2000);
  assert.equal(ep2[0].weight, 0.85);
  assert.equal(ep2[0].validFromMs, 5000);
  assert.equal(ep2[0].validUntilMs, 9000);

  // 15c. Seamless migration of legacy table lacking source_epoch in PRIMARY KEY
  legacyDb.exec(
    'CREATE TABLE historical_bridge (echo_source_id TEXT NOT NULL, from_ptr TEXT NOT NULL, to_ptr TEXT NOT NULL, edge_kind TEXT NOT NULL, weight REAL NOT NULL, source_epoch INTEGER NOT NULL DEFAULT 0, valid_from_ms INTEGER, valid_until_ms INTEGER, recorded_at_ms INTEGER NOT NULL DEFAULT 0, governance_version INTEGER NOT NULL DEFAULT 1, PRIMARY KEY (echo_source_id, from_ptr, to_ptr, edge_kind)) WITHOUT ROWID'
  );
  legacyDb.prepare(
    "INSERT INTO historical_bridge VALUES ('src-mig', 'log:x#1', 'log:y#1', 'historical_bridge', 0.7, 1, 100, 200, 150, 1)"
  ).run();
  ensureHistoricalBridgeSchema(legacyDb);
  const migPk = legacyDb.prepare('PRAGMA table_info(historical_bridge)').all().filter((c) => c.pk > 0).map((c) => c.name);
  assert.ok(migPk.includes('source_epoch'), 'legacy table must be migrated to include source_epoch in PRIMARY KEY');
  const migRows = loadHistoricalBridgeEdges(legacyDb, { echoSourceId: 'src-mig', sourceEpoch: 1 });
  assert.equal(migRows.length, 1);
});

test('16. [P1-09] dSB packer post-serialization overflow evicts entire atomicGroup synchronously and reconciles selected / materialItems / atomicGroupReport', () => {
  // Per-item tokenCosts fit under budget=120 (hard=40 + grpA=35 + grpB=35 = 110 <= 120),
  // but real serialized output (with extra formatting overhead from custom tokenEstimator) exceeds 120!
  const cands = [
    { id: 'hard-0', ptr: 'log:p#seq=0', text: 'HARD CONSTRAINT ANCHOR', score: 1.0, tokenCost: 40, isHardConstraint: true },
    { id: 'grp-a', ptr: 'log:p#seq=1', text: 'ATOMIC GROUP MEMBER ALPHA PAYLOAD', score: 0.85, tokenCost: 35, pointerTokenCost: 6 },
    { id: 'grp-b', ptr: 'log:p#seq=2', text: 'ATOMIC GROUP MEMBER BETA PAYLOAD', score: 0.80, tokenCost: 35, pointerTokenCost: 6 },
  ];
  const atomicGroups = [{ groupId: 'ag-post', memberIndices: [1, 2], isHard: false }];

  // Custom serialized estimator: hard alone = 50, hard + 1 member = 95, hard + 2 members = 135 (> 120!)
  const inflatingEstimator = (joinedText) => {
    const blocks = String(joinedText || '').split('\n\n').filter(Boolean);
    return blocks.reduce((acc, b) => acc + (b.includes('HARD') ? 50 : 42), 0) + (blocks.length > 1 ? 5 : 0);
  };

  const res = packWithDsb(cands, [], {
    mode: 'dsb',
    budget: 120,
    envelopeTokens: 0,
    atomicGroups,
    tokenEstimator: inflatingEstimator,
    verifySerializedBudget: true,
  });

  assert.equal(res.ok, true);
  assert.ok(res.usedTokens <= 120, `serialized usedTokens must fit budget, got ${res.usedTokens}`);
  assert.ok(res.serializedTokens <= 120);
  // BOTH members of atomicGroup MUST be evicted together (never split into half-delivered group!)
  assert.equal(res.states[1], 0);
  assert.equal(res.states[2], 0);
  assert.equal(res.selected.some((s) => s.originalIdx === 1 || s.originalIdx === 2), false);
  assert.equal(res.materialItems.some((m) => m.originalIdx === 1 || m.originalIdx === 2), false);
  assert.equal(res.atomicGroupReport.intact, true);
  assert.equal(res.atomicGroupStates[0].intact, true);
  assert.equal(res.metrics.atomicGroupsIntact, true);

  // Hard atomic group overflowing after serialization -> explicit INFEASIBLE_HARD_BUDGET (never splits)
  const hardOverflow = packWithDsb(cands, [], {
    mode: 'dsb',
    budget: 120,
    envelopeTokens: 0,
    atomicGroups: [{ groupId: 'ag-hard-post', memberIndices: [1, 2], isHard: true }],
    tokenEstimator: inflatingEstimator,
    verifySerializedBudget: true,
  });
  assert.equal(hardOverflow.ok, false);
  assert.equal(hardOverflow.code, INFEASIBLE_HARD_BUDGET);
});

test('17. [P0-11, P1-10, P1-11] Six-arm ablation enforces honest round-trip reporting, infeasibility accounting, true A0 vs A5 delta, A4 packer coupling, H=6 lock & pre-registration SHA-256 verification', () => {
  // 17a. [P1-11] Attempting to downgrade hypothesisCount below 6 is rejected
  assert.throws(
    () => runEchoSixArmAblation({ dataset: 'golden80', hypothesisCount: 1 }),
    RangeError,
    'six-arm protocol must lock hypothesisCount=6',
  );

  // 17a-bis. [P1-11] Formal six-arm execution MUST require expectedPreRegistrationHash (missing hash throws)
  assert.throws(
    () => runEchoSixArmAblation({ dataset: 'golden80', measureLatency: false }),
    /Pre-registration SHA-256 fingerprint is required/,
    'missing expectedPreRegistrationHash must block formal six-arm execution',
  );

  // 17b. [P0-11 & P1-10] Check honest per-mechanism rows on golden80
  const preGolden = computeEchoSixArmPreRegistration({ dataset: 'golden80', measureLatency: false });
  const baseRun = runEchoSixArmAblation({
    dataset: 'golden80',
    measureLatency: false,
    expectedPreRegistrationHash: preGolden.fingerprints.preRegistrationHash,
  });
  const rtRow = baseRun.perMechanismRows.find((r) => r.mechanism.includes('单账户 Round-Trip'));
  assert.ok(rtRow);
  assert.equal(rtRow.status, 'not_measured', 'unexecuted full ECHO x huanqi round-trip must NOT claim verified_zero_violation');
  assert.equal(rtRow.deltaRecallAt1, null);
  assert.equal(rtRow.deltaMrrAt10, null);
  assert.equal(rtRow.deltaNdcgAt10, null);

  const gateRow = baseRun.perMechanismRows.find((r) => r.mechanism.includes('连续方向门'));
  assert.ok(gateRow);
  assert.equal(gateRow.status, 'coupled_with_A3', 'directional gate without dedicated arm must disclose coupling instead of duplicating A3 deltas');
  assert.equal(gateRow.deltaRecallAt1, null);

  // 17c. [P1-11] Pre-registration verification passes on exact hash and fails BEFORE execution on mismatch
  const verified = runEchoSixArmAblation({
    dataset: 'golden80',
    measureLatency: false,
    expectedPreRegistrationHash: baseRun.fingerprints.preRegistrationHash,
  });
  assert.equal(verified.fingerprints.preRegistrationVerified, true);
  assert.throws(
    () => runEchoSixArmAblation({
      dataset: 'golden80',
      expectedPreRegistrationHash: '0'.repeat(64),
    }),
    /Pre-registration SHA-256 fingerprint mismatch/,
  );

  // 17d. Controlled synthetic corpus testing:
  //   - A0 (true v4.2.9 pre-SCC-Kahn) vs A5 (terminal SCC-Kahn) measurable stale-fact improvement
  //   - A4 passing pairCouplings/atomicGroups into packer
  //   - P0-11 infeasible hard budget explicitly counted (not silently 0)
  //   - P1-11 preRegistrationHash changes when vector / edge / supersede / hard constraint changes
  const makeSynthCorpus = ({ tweakVec = false, hugeHard = false } = {}) => ({
    name: 'w3-synth-redteam',
    sourceId: 'src-synth',
    documents: [
      {
        id: 'doc-old',
        sessionId: 'sess-1',
        echoSourceId: 'src-synth',
        text: 'orion_gateway port configuration protocol primary spec port 7000 orion_gateway',
        t: '2026-01-01T00:00:00Z',
        vector: tweakVec ? [0.99, 0.14, 0, 0] : [1, 0, 0, 0],
      },
      {
        id: 'doc-new',
        sessionId: 'sess-1',
        echoSourceId: 'src-synth',
        text: 'amended value: 9443',
        t: '2026-06-01T00:00:00Z',
        vector: [0, 1, 0, 0],
      },
      {
        id: 'doc-pair-a',
        sessionId: 'sess-2',
        echoSourceId: 'src-synth',
        text: 'quasar_mesh node alpha companion',
        t: '2026-06-02T00:00:00Z',
        vector: [0, 0, 1, 0],
      },
      {
        id: 'doc-pair-b',
        sessionId: 'sess-2',
        echoSourceId: 'src-synth',
        text: 'quasar_mesh node beta companion',
        t: '2026-06-03T00:00:00Z',
        vector: [0, 0, 0.96, 0.28],
      },
      {
        id: 'doc-hard',
        sessionId: 'sess-3',
        echoSourceId: 'src-synth',
        text: hugeHard ? ('HARD_INVARIANT_TOKEN '.repeat(120)) : 'HARD_INVARIANT short rule',
        t: '2026-06-04T00:00:00Z',
        isHardConstraint: true,
        vector: [0, 0, 0, 1],
      },
    ],
    supersedes: [
      { newerId: 'doc-new', olderId: 'doc-old', weight: 0.05 },
    ],
    graphEdges: [
      { fromId: 'doc-pair-a', toId: 'doc-pair-b', kind: 'explicit', weight: 0.95, confidence: 0.95 },
    ],
    queries: [
      {
        id: 'q-stale-1',
        sessionId: 'sess-1',
        query: 'orion_gateway port configuration protocol',
        expectedIds: ['doc-new'],
        forbiddenStaleIds: ['doc-old'],
        vector: [1, 0, 0, 0],
      },
      {
        id: 'q-stale-2',
        sessionId: 'sess-2',
        query: 'quasar_mesh node companion',
        expectedIds: ['doc-pair-a', 'doc-pair-b'],
        forbiddenStaleIds: [],
        vector: [0, 0, 1, 0],
      },
      {
        id: 'q-hard-3',
        sessionId: 'sess-3',
        query: 'HARD_INVARIANT_TOKEN rule',
        expectedIds: ['doc-hard'],
        forbiddenStaleIds: [],
        isHardConstraint: true,
        vector: [0, 0, 0, 1],
      },
    ],
  });

  const preSynthA = computeEchoSixArmPreRegistration(makeSynthCorpus(), { memoryBudget: 600 });
  const preSynthVec = computeEchoSixArmPreRegistration(makeSynthCorpus({ tweakVec: true }), { memoryBudget: 600 });
  const synthA = runEchoSixArmAblation(makeSynthCorpus(), {
    memoryBudget: 600,
    expectedPreRegistrationHash: preSynthA.fingerprints.preRegistrationHash,
  });
  const synthVecChanged = runEchoSixArmAblation(makeSynthCorpus({ tweakVec: true }), {
    memoryBudget: 600,
    expectedPreRegistrationHash: preSynthVec.fingerprints.preRegistrationHash,
  });
  assert.notEqual(
    synthA.fingerprints.preRegistrationHash,
    synthVecChanged.fingerprints.preRegistrationHash,
    'preRegistrationHash must cover actual document vectors',
  );

  // Verify A5 independently reduces stale fact errors relative to true v4.2.9 pre-SCC-Kahn A0
  const allA0 = synthA.splits.all.arms.A0;
  const allA5 = synthA.splits.all.arms.A5;
  assert.equal(allA0.staleFactErrorRate, 1, 'true pre-SCC-Kahn A0 should rank high-lexical stale doc-old above low-lexical doc-new');
  assert.equal(allA5.staleFactErrorRate, 0, 'A5 terminal SCC-Kahn must place doc-new ahead of doc-old');

  // Verify A4 passes pairCouplings into packer
  assert.ok(synthA.splits.all.arms.A4.pairCouplingsPassedTotal >= 1, 'A4 must pass pairCouplings into dSB packer');

  // Verify P0-11: infeasible hard budget is explicitly counted in infeasibleCount & tokenBudgetViolationRate
  const preInfeas = computeEchoSixArmPreRegistration(makeSynthCorpus({ hugeHard: true }), { memoryBudget: 80 });
  const synthInfeas = runEchoSixArmAblation(makeSynthCorpus({ hugeHard: true }), {
    memoryBudget: 80,
    expectedPreRegistrationHash: preInfeas.fingerprints.preRegistrationHash,
  });
  assert.ok(synthInfeas.splits.all.arms.A0.infeasibleCount >= 1, 'infeasible hard budget must be explicitly recorded');
  assert.ok(synthInfeas.splits.all.arms.A0.tokenBudgetViolationRate > 0, 'infeasible hard budget must never be silently reported as 0 violation');
});
