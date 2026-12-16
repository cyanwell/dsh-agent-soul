import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import {
  computeOrthogonalResidualQuery,
  scoreResidualSecondHop,
  calibrateEvidenceFeatures,
  computeSubmodularCoverageGain,
  evaluateSubmodularCoverageSet,
} from '../src/db/echo-residual-hop.mjs';
import {
  buildRelationalKernel,
  iterateNonBacktrackingBP,
  runEchoRelationalOperator,
} from '../src/db/echo-relational-operator.mjs';
import {
  echoHybridSearch,
  isResidualSecondHopEnabled,
} from '../src/db/echo-hybrid-search.mjs';
import { openMetaStore, registerEchoVectorModel, buildSearchText } from '../src/db/index.mjs';
import { putWindowVectors } from '../src/db/echo-windows.mjs';

const sha256 = (s) => createHash('sha256').update(String(s)).digest('hex');

function dot(a, b) {
  let s = 0;
  for (let i = 0; i < a.length; i += 1) s += a[i] * b[i];
  return s;
}

function norm(a) {
  return Math.sqrt(dot(a, a));
}

function makeUnitF32(dim, pairs) {
  const v = new Float32Array(dim);
  for (const [idx, val] of pairs) {
    v[idx] = val;
  }
  const n = norm(v);
  if (n > 0) {
    for (let i = 0; i < dim; i += 1) v[i] /= n;
  }
  return v;
}

test('1. computeOrthogonalResidualQuery: MGS orthogonality, rank detection, energy conservation & zero mutation', () => {
  const queryVec = [0.6, 0.5, 0.5, 0.3605551275];
  const anchor1 = [1, 0, 0, 0];
  const anchor2 = [0.8, 0.6, 0, 0];
  // Redundant linear combination of anchor1 & anchor2 -> must NOT increase rank
  const anchor3Redundant = [0.2, 0.9797958971, 0, 0];
  const anchors = [anchor1, anchor2, anchor3Redundant];

  const qSnap = JSON.stringify(queryVec);
  const aSnap = JSON.stringify(anchors);

  const res = computeOrthogonalResidualQuery(queryVec, anchors);
  assert.equal(res.degenerate, false);
  assert.equal(res.basisRank, 2, 'collinear 3rd anchor must be rejected by MGS basisNormFloor');
  assert.ok(res.residualVec instanceof Float64Array);
  assert.equal(res.residualVec.length, 4);
  assert.ok(Math.abs(norm(res.residualVec) - 1) < 1e-12, 'residualVec must be unit-normalized');

  // Strict orthogonality against every anchor in span(A_1)
  for (const a of anchors) {
    const ortho = Math.abs(dot(res.residualVec, a));
    assert.ok(ortho < 1e-11, `residual vector not orthogonal to anchor: |<q_perp, a>| = ${ortho}`);
  }
  // Basis orthonormality
  for (let i = 0; i < res.basis.length; i += 1) {
    assert.ok(Math.abs(norm(res.basis[i]) - 1) < 1e-12);
    for (let j = i + 1; j < res.basis.length; j += 1) {
      assert.ok(Math.abs(dot(res.basis[i], res.basis[j])) < 1e-12);
    }
  }
  // Energy conservation: coveredEnergyRatio + residualNorm^2 = 1
  assert.ok(Math.abs((res.coveredEnergyRatio + res.residualNorm * res.residualNorm) - 1) < 1e-12);

  // Zero mutation of caller inputs
  assert.equal(JSON.stringify(queryVec), qSnap);
  assert.equal(JSON.stringify(anchors), aSnap);
});

test('2. computeOrthogonalResidualQuery: full-rank / zero-residual degenerate handling produces zero NaN and falls back cleanly', () => {
  const q = [0.6, 0.8, 0];
  const fullSpanAnchors = [
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
  ];
  const deg = computeOrthogonalResidualQuery(q, fullSpanAnchors);
  assert.equal(deg.degenerate, true);
  assert.equal(deg.residualVec, null);
  assert.equal(deg.basisRank, 3);
  assert.ok(Number.isFinite(deg.residualNorm) && deg.residualNorm <= 1e-4);
  assert.ok(Math.abs(deg.coveredEnergyRatio - 1) < 1e-8);
  assert.equal(deg.fallbackMode, 'uncovered_terms_and_exact_symbols');

  // Degenerate invalid inputs (zero vector, NaN) never throw or emit NaN
  const zeroRes = computeOrthogonalResidualQuery([0, 0, 0], [[1, 0, 0]]);
  assert.equal(zeroRes.degenerate, true);
  assert.equal(zeroRes.residualVec, null);
  assert.equal(zeroRes.residualNorm, 0);

  const nanRes = computeOrthogonalResidualQuery([1, Number.NaN, 0], [[1, 0, 0]]);
  assert.equal(nanRes.degenerate, true);
  assert.equal(nanRes.residualVec, null);
  assert.equal(Number.isFinite(nanRes.residualNorm), true);

  // Degenerate state passed to scoreResidualSecondHop uses uncovered terms + same-scope exact symbols without NaN
  const anchors = [
    { id: 'a1', echoSourceId: 'doc-1', text: 'Module aurora_gate routes telemetry via cfg_mode_v3.' },
  ];
  const cands = [
    { id: 'c-bridge', echoSourceId: 'doc-1', text: 'Parameter cfg_mode_v3 sets failover_timeout to 450ms.' },
    { id: 'c-irrel', echoSourceId: 'doc-1', text: 'Weekly cafeteria menu updated for Friday.' },
  ];
  const scored = scoreResidualSecondHop(cands, deg, anchors, {
    queryText: 'aurora_gate failover_timeout',
  });
  assert.equal(scored.degenerate, true);
  assert.equal(scored.usedFallback, true);
  assert.equal(scored.items[0].id, 'c-bridge');
  assert.ok(Number.isFinite(scored.items[0].score) && scored.items[0].score > scored.items[1].score);
  assert.ok(scored.items[0].sExact > 0);
  assert.ok(scored.items[0].uncoveredFallback > 0);
});

test('3. scoreResidualSecondHop: same-source bridge recall vs zero cross-source / empty-source bleed', () => {
  const q = [Math.SQRT1_2, Math.SQRT1_2, 0, 0];
  const anchorVecs = [[1, 0, 0, 0]];
  const residualState = computeOrthogonalResidualQuery(q, anchorVecs);
  assert.equal(residualState.degenerate, false);

  const anchors = [
    {
      id: 'anchor-1',
      echoSourceId: 'doc-alpha',
      text: 'The helios_reactor uses controller sym_valve_900 for thermal damping.',
    },
  ];

  const candidates = [
    {
      id: 'same-source-bridge',
      echoSourceId: 'doc-alpha',
      vector: [0, 1, 0, 0],
      text: 'Controller sym_valve_900 inside helios_reactor calibrates pressure at 14.2 bar.',
    },
    {
      id: 'cross-source-spoof',
      echoSourceId: 'doc-beta',
      vector: [0, 1, 0, 0],
      text: 'Controller sym_valve_900 inside helios_reactor calibrates pressure at 99.9 bar.',
    },
    {
      id: 'empty-source-spoof',
      echoSourceId: '',
      vector: [0, 1, 0, 0],
      text: 'Controller sym_valve_900 inside helios_reactor calibrates pressure at 77.7 bar.',
    },
    {
      id: 'same-source-unrelated',
      echoSourceId: 'doc-alpha',
      vector: [0, 0, 1, 0],
      text: 'Unrelated appendix table about shipping schedules.',
    },
  ];

  const out = scoreResidualSecondHop(candidates, residualState, anchors);
  assert.equal(out.items[0].id, 'same-source-bridge');

  const sameBridge = out.byId.get('same-source-bridge');
  const crossSpoof = out.byId.get('cross-source-spoof');
  const emptySpoof = out.byId.get('empty-source-spoof');

  assert.equal(sameBridge.sameScope, true);
  assert.ok(sameBridge.sPerp > 0.99);
  assert.ok(sameBridge.eRare > 0, 'same-source bridge must gain rare entity overlap');
  assert.ok(sameBridge.sExact > 0, 'same-source bridge must gain exact symbol overlap');

  // Strict cross-source & empty-source isolation: ZERO E_rare and ZERO S_exact bleed!
  assert.equal(crossSpoof.sameScope, false);
  assert.equal(crossSpoof.eRare, 0);
  assert.equal(crossSpoof.sExact, 0);

  assert.equal(emptySpoof.sameScope, false);
  assert.equal(emptySpoof.eRare, 0);
  assert.equal(emptySpoof.sExact, 0);

  assert.ok(sameBridge.score > crossSpoof.score + 0.25);
  assert.equal(out.blockedCrossScopeCount, 2);
});

test('4. buildRelationalKernel: sub-stochastic row norm preserves row-mass differences & blocks empty-scope doc edges', () => {
  // 4a. Sub-stochastic row normalization vs legacy row normalization (fixes GPT-6.3 row-cap cancellation)
  const nodes = [
    { id: 'strong-src', echoSourceId: 's1', vector: [1, 0, 0, 0], freqPrior: 1.0, score: 0.9 },
    { id: 'strong-dst', echoSourceId: 's1', vector: [1, 0, 0, 0], freqPrior: 1.0, score: 0.2 },
    { id: 'weak-src', echoSourceId: 's1', vector: [0, 1, 0, 0], freqPrior: 0.2, score: 0.9 },
    { id: 'weak-dst', echoSourceId: 's1', vector: [0, 1, 0, 0], freqPrior: 0.2, score: 0.2 },
  ];
  const edges = [
    { fromIdx: 0, toIdx: 1, weight: 0.80, directed: true, echoSourceId: 's1' },
    { fromIdx: 2, toIdx: 3, weight: 0.20, directed: true, echoSourceId: 's1' },
  ];
  const qStats = { mean: 0.0, std: 0.2, sampleCount: 16, tau: 0, beta: 2.0 };

  const subKernel = buildRelationalKernel(nodes, edges, qStats, { kappaOut: 0.85, kappaIn: 0.85 });
  const legacyKernel = buildRelationalKernel(nodes, edges, qStats, {
    kappaOut: 0.85,
    kappaIn: 0.85,
    subStochasticRowNorm: false,
  });

  // Legacy normalization cancels row quality: both rows become 1.0!
  assert.ok(Math.abs(legacyKernel.rowSumsP[0] - 1.0) < 1e-12);
  assert.ok(Math.abs(legacyKernel.rowSumsP[2] - 1.0) < 1e-12);

  // Default sub-stochastic normalization retains true row mass differences while keeping sum_j P_ij <= 1
  assert.equal(subKernel.diagnostics.subStochasticRowNorm, true);
  assert.ok(subKernel.rowSumsP[0] <= 1 + 1e-12);
  assert.ok(subKernel.rowSumsP[2] <= 1 + 1e-12);
  assert.ok(
    subKernel.rowSumsP[0] > subKernel.rowSumsP[2] * 3.0,
    `expected strong row P (${subKernel.rowSumsP[0]}) >> weak row P (${subKernel.rowSumsP[2]})`,
  );

  // 4b. Empty-scope document edges are strictly blocked by default
  const emptyScopeNodes = [
    { id: 'd0', vector: [1, 0], score: 0.8 },
    { id: 'd1', vector: [1, 0], score: 0.5 },
  ];
  const docEdges = [
    { fromIdx: 0, toIdx: 1, weight: 0.9, kind: 'doc_edge' },
    { fromIdx: 0, toIdx: 1, weight: 0.9, kind: 'explicit', documentScope: true },
    { fromIdx: 0, toIdx: 1, weight: 0.9, kind: 'explicit', requireExplicitScope: true },
  ];
  const blockedKernel = buildRelationalKernel(emptyScopeNodes, docEdges, qStats);
  assert.equal(blockedKernel.diagnostics.directedEdgeCount, 0);
  assert.equal(blockedKernel.diagnostics.skippedEmptyScopeDocEdges, 3);

  // Explicit requireNonEmptyScopeForDocEdges: true blocks even plain edges with dual-empty scopes
  const strictKernel = buildRelationalKernel(
    emptyScopeNodes,
    [{ fromIdx: 0, toIdx: 1, weight: 0.9, kind: 'explicit' }],
    qStats,
    { requireNonEmptyScopeForDocEdges: true },
  );
  assert.equal(strictKernel.diagnostics.directedEdgeCount, 0);
  assert.equal(strictKernel.diagnostics.skippedEmptyScopeDocEdges, 1);

  // Non-empty matching scope document edges pass cleanly
  const validScopedNodes = [
    { id: 'd0', echoSourceId: 'paper-42', vector: [1, 0], score: 0.8 },
    { id: 'd1', echoSourceId: 'paper-42', vector: [1, 0], score: 0.5 },
  ];
  const validDocKernel = buildRelationalKernel(
    validScopedNodes,
    [{ fromIdx: 0, toIdx: 1, weight: 0.9, kind: 'doc_edge', documentScope: 'paper-42' }],
    qStats,
  );
  assert.equal(validDocKernel.diagnostics.directedEdgeCount, 2);
  assert.equal(validDocKernel.diagnostics.skippedEmptyScopeDocEdges, 0);
});

test('5. Query-Conditioned Non-Backtracking BP: strict L1 contraction bound & query-directed branch amplification', () => {
  // Cyclic graph with two symmetric branches from seed 0:
  //   0 -> 1 -> 2 (high residual + high entityClosure target branch)
  //   0 -> 3 -> 4 (low residual + zero entityClosure distractor branch)
  const nodes = [
    { id: 'seed', echoSourceId: 'doc-1', vector: [1, 0, 0, 0], score: 1.0, evidenceScore: 1.0, freqPrior: 0.8 },
    { id: 'rel-hop1', echoSourceId: 'doc-1', vector: [0.8, 0.6, 0, 0], score: 0.1, evidenceScore: 0.1, freqPrior: 0.6 },
    { id: 'rel-hop2', echoSourceId: 'doc-1', vector: [0.5, 0.866, 0, 0], score: 0.0, evidenceScore: 0.0, freqPrior: 0.6 },
    { id: 'dist-hop1', echoSourceId: 'doc-1', vector: [0.8, 0, 0.6, 0], score: 0.1, evidenceScore: 0.1, freqPrior: 0.6 },
    { id: 'dist-hop2', echoSourceId: 'doc-1', vector: [0.5, 0, 0.866, 0], score: 0.0, evidenceScore: 0.0, freqPrior: 0.6 },
  ];
  const edges = [
    { fromIdx: 0, toIdx: 1, weight: 0.85, echoSourceId: 'doc-1' },
    { fromIdx: 1, toIdx: 2, weight: 0.85, echoSourceId: 'doc-1' },
    { fromIdx: 2, toIdx: 0, weight: 0.50, echoSourceId: 'doc-1' },
    { fromIdx: 0, toIdx: 3, weight: 0.85, echoSourceId: 'doc-1' },
    { fromIdx: 3, toIdx: 4, weight: 0.85, echoSourceId: 'doc-1' },
    { fromIdx: 4, toIdx: 0, weight: 0.50, echoSourceId: 'doc-1' },
  ];
  const qStats = { mean: 0.0, std: 0.2, sampleCount: 20, tau: 0, beta: 2.0 };
  const queryConditioning = {
    residualScores: [0.0, 0.95, 1.0, -0.5, -0.6],
    entityClosure: new Map([
      ['0:1', 0.9],
      ['1:2', 0.95],
      ['0:3', 0.0],
      ['3:4', 0.0],
    ]),
    relationMatch: new Map([
      ['0:1', 0.8],
      ['1:2', 0.9],
    ]),
    weights: { a: 1.0, b: 1.8, c: 1.2, d: 1.0, bias: 0.0 },
  };

  const qcKernel = buildRelationalKernel(nodes, edges, qStats, { queryConditioning });
  assert.equal(qcKernel.diagnostics.queryConditioned, true);
  assert.ok(qcKernel.diagnostics.queryConditionedEdgeCount > 0);
  assert.ok(qcKernel.diagnostics.maxRowSumP <= 1 + 1e-12, 'P(q) must remain sub-stochastic');

  const seeds = [1.0, 0.1, 0.0, 0.1, 0.0];
  const gamma = 0.70;
  const bp = iterateNonBacktrackingBP(qcKernel, seeds, { gamma, minRounds: 4, maxRounds: 8, relL1Tol: 0.01 });
  const bpStar = iterateNonBacktrackingBP(qcKernel, seeds, { gamma, minRounds: 80, maxRounds: 80, relL1Tol: 0 });

  // 5a. Strict posterior contraction bound ||m^r - m*||_1 <= (gamma/(1-gamma)) * Delta_r
  let errL1 = 0;
  for (let i = 0; i < bp.messageVector.length; i += 1) {
    errL1 += Math.abs(bp.messageVector[i] - bpStar.messageVector[i]);
  }
  assert.ok(
    errL1 <= bp.errorBound + 1e-10,
    `QC-BP empirical L1 error ${errL1} exceeded certified contraction bound ${bp.errorBound}`,
  );

  // 5b. Direct verification of single-step operator contraction ||T_q(m) - T_q(n)||_1 <= gamma * ||m - n||_1
  //     Compare round-to-round consecutive deltas: Delta_{r+1} <= gamma * Delta_r
  for (let i = 1; i < bp.history.length; i += 1) {
    const prevDelta = bp.history[i - 1].deltaL1;
    const curDelta = bp.history[i].deltaL1;
    assert.ok(
      curDelta <= gamma * prevDelta + 1e-12,
      `step ${i + 1} violated L1 contraction: ${curDelta} > ${gamma} * ${prevDelta}`,
    );
  }

  // 5c. Query-conditioned target branch strictly dominates distractor branch
  assert.ok(
    bp.z[2] > bp.z[4] * 2.0,
    `expected QC-BP target 2-hop z (${bp.z[2]}) >> distractor 2-hop z (${bp.z[4]})`,
  );

  // 5d. Full orchestrator forwards queryConditioning cleanly
  const op = runEchoRelationalOperator({ nodes, edges, queryStats: qStats, queryConditioning });
  assert.equal(op.status, 'ok');
  assert.equal(op.diagnostics.queryConditioned, true);
  assert.equal(op.diagnostics.subStochasticRowNorm, true);
  const rankTarget = op.ranked.findIndex((x) => x.id === 'rel-hop2');
  const rankDistractor = op.ranked.findIndex((x) => x.id === 'dist-hop2');
  assert.ok(rankTarget < rankDistractor, 'query-conditioned 2-hop target must outrank distractor');
});

test('6. calibrateEvidenceFeatures honesty contract & computeSubmodularCoverageGain diminishing returns', () => {
  // 6a. Evidence calibration honesty: heuristic without frozen profile, calibrated_nats ONLY with frozen profile
  const features = [0.85, 0.72, 0.40, 0.65, 0.20, 0.90];
  const heur = calibrateEvidenceFeatures(features);
  assert.equal(heur.scale, 'heuristic');
  assert.equal(heur.calibrated, false);
  assert.equal(heur.features.length, 6);
  assert.ok(Number.isFinite(heur.logOddsNats) && Math.abs(heur.logOddsNats) <= 8);
  assert.ok(heur.prob > 0 && heur.prob < 1);

  // Unfrozen profile MUST NOT claim calibrated_nats
  const unfrozen = calibrateEvidenceFeatures(features, {
    weights: [1, 1, 1, 1, 1, 1],
    bias: -1.5,
  });
  assert.equal(unfrozen.scale, 'heuristic');
  assert.equal(unfrozen.calibrated, false);

  // Valid frozen calibration profile emits calibrated_nats
  const frozenProfile = {
    version: 'cal-v43-test',
    frozen: true,
    calibratorHash: 'sha256:abc123',
    weights: [1.5, 1.8, 0.9, 1.1, 0.7, 0.6],
    bias: -2.0,
    temperature: 1.2,
  };
  const cal = calibrateEvidenceFeatures({
    lexical: 0.85,
    semantic: 0.72,
    graph: 0.40,
    residual: 0.65,
    temporal: 0.20,
    provenance: 0.90,
  }, frozenProfile);
  assert.equal(cal.scale, 'calibrated_nats');
  assert.equal(cal.calibrated, true);
  assert.equal(cal.profileVersion, 'cal-v43-test');
  assert.equal(cal.calibratorHash, 'sha256:abc123');
  const expectedProb = 1 / (1 + Math.exp(-cal.logOddsNats));
  assert.ok(Math.abs(cal.prob - expectedProb) < 1e-12);

  // 6b. Monotone submodular coverage F_cov(S | q) & diminishing marginal gain Delta_x(S) >= Delta_x(T) for S subset T
  const weights = { entityA: 2.0, entityB: 1.5, formula: 3.0 };
  const doc1 = { entityA: 0.7, entityB: 0.2, formula: 0.1 };
  const doc2 = { entityA: 0.5, entityB: 0.6, formula: 0.4 };
  const candX = { entityA: 0.6, entityB: 0.8, formula: 0.9 };

  const stepS = computeSubmodularCoverageGain(doc1, {}, weights);
  const covS = stepS.nextCoverage;
  const stepT = computeSubmodularCoverageGain(doc2, covS, weights);
  const covT = stepT.nextCoverage;

  const gainGivenS = computeSubmodularCoverageGain(candX, covS, weights);
  const gainGivenT = computeSubmodularCoverageGain(candX, covT, weights);

  // Monotonicity & strict diminishing returns
  assert.ok(gainGivenS.gain > 0);
  assert.ok(gainGivenT.gain >= 0);
  assert.ok(
    gainGivenS.gain > gainGivenT.gain,
    `submodularity violated: Delta_x(S)=${gainGivenS.gain} <= Delta_x(T)=${gainGivenT.gain}`,
  );

  // Exact equivalence with direct set evaluation F_cov(S U {x}) - F_cov(S)
  const directS = evaluateSubmodularCoverageSet([doc1], weights);
  const directSX = evaluateSubmodularCoverageSet([doc1, candX], weights);
  assert.ok(Math.abs((directSX.coverageValue - directS.coverageValue) - gainGivenS.gain) < 1e-12);
});

test('7. echoHybridSearch end-to-end: enableResidualSecondHop recalls missing 2-hop same-source bridge with zero default regression', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v43-reshop-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  t.after(() => {
    try { store.close(); } catch {}
    fs.rmSync(dir, { recursive: true, force: true });
  });
  store.migrate();
  const db = store.db;

  const now = '2026-12-16T10:00:00.000Z';
  const dim = 16;

  const seedSource = (echoSourceId, words) => {
    db.prepare(
      'INSERT INTO echo_index_sources '
      + '(echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json, words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer) '
      + "VALUES (?, ?, 'v4', 'log', 1, 'committed', ?, '{}', ?, 0, 0, ?, 1024, ?, ?, 'test-v430')",
    ).run(echoSourceId, `/tmp/${echoSourceId}.jsonl`, words.length, words.length, sha256(echoSourceId), now, now);

    const insWord = db.prepare(
      'INSERT INTO echo_words (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class) '
      + "VALUES (?, ?, ?, ?, ?, 'ws-test', ?, ?, 'main', 'user', 'message', ?, 0, ?, ?, 'dialogue')",
    );
    const insFts = db.prepare(
      'INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?)',
    );

    const hashes = new Map();
    for (const w of words) {
      const h = sha256(`${echoSourceId}:${w.wordOrd}:${w.text}`);
      insWord.run(echoSourceId, w.wordOrd, w.wordOrd + 1, now, w.session, w.seq, w.wordOrd + 1, w.text.length, w.text, h);
      insFts.run(buildSearchText(w.text).searchText, w.text, echoSourceId, w.wordOrd, w.session, w.seq);
      hashes.set(w.wordOrd, h);
    }
    return hashes;
  };

  // Query vector q = (e_0 + e_1) / sqrt(2)
  //   - Dimension 0 represents hop-1 topic ("zephyr_bus")
  //   - Dimension 1 represents hop-2 missing answer dimension ("calibration latency 9847ms")
  const qVec = makeUnitF32(dim, [[0, 1], [1, 1]]);

  const doc1Words = [
    {
      wordOrd: 0,
      seq: 1,
      session: 'sess-alpha',
      text: 'The zephyr_bus gateway delegates pulse scheduling to kronos_valve_x9.',
      vec: makeUnitF32(dim, [[0, 0.99], [2, 0.14]]),
    },
  ];
  // 28 redundant 1-hop passages aligned along e_0 saturate the 1-hop top-24 vector fetch window
  for (let i = 1; i <= 28; i += 1) {
    doc1Words.push({
      wordOrd: i,
      seq: i + 1,
      session: 'sess-alpha',
      text: `Routine zephyr_bus telemetry status note #${i} without subsystem parameter details.`,
      vec: makeUnitF32(dim, [[0, 0.96 - i * 0.002], [2 + (i % 10), 0.28]]),
    });
  }
  // Missing 2-hop bridge at wordOrd 29:
  //   - ZERO lexical overlap with "zephyr_bus"
  //   - Weak 1-hop cosine with qVec (~0.35 * 0.707 = 0.247), completely pushed out of the 1-hop top-24 window!
  //   - Strong orthogonal residual cosine with q_perp (~e_1) AND shares rare entity kronos_valve_x9 in SAME source
  doc1Words.push({
    wordOrd: 29,
    seq: 30,
    session: 'sess-alpha',
    text: 'Subsystem kronos_valve_x9 enforces maximum drift window of 9847ms.',
    vec: makeUnitF32(dim, [[1, 0.40], [14, 0.9165]]),
  });
  const hashes1 = seedSource('src-doc-1', doc1Words);

  // Cross-source spoof in src-doc-2 with identical rare entity & vector along e_1
  const doc2Words = [
    {
      wordOrd: 0,
      seq: 1,
      session: 'sess-beta',
      text: 'Cross-doc spoof kronos_valve_x9 unrelated fake figure 1111ms.',
      vec: makeUnitF32(dim, [[1, 0.99], [7, 0.14]]),
    },
  ];
  const hashes2 = seedSource('src-doc-2', doc2Words);

  const model = registerEchoVectorModel(db, {
    modelId: 'test/residual-16d',
    revision: 'v1',
    modelSha256: sha256('test-residual-16d'),
    tokenizerSpec: '{}',
    preprocessSpec: '{}',
    poolingSpec: '{}',
    normalize: true,
    dimension: dim,
    maxSeqLength: 512,
  }, { preferMetaOnly: true });

  putWindowVectors(
    db,
    'src-doc-1',
    model.modelKey,
    dim,
    doc1Words.map((w) => ({
      wordOrd: w.wordOrd,
      windowOrd: 0,
      charStart: 0,
      charEnd: w.text.length,
      text: w.text,
      sourceContentHash: hashes1.get(w.wordOrd),
      vector: w.vec,
    })),
    { preferMetaOnly: true },
  );
  putWindowVectors(
    db,
    'src-doc-2',
    model.modelKey,
    dim,
    doc2Words.map((w) => ({
      wordOrd: w.wordOrd,
      windowOrd: 0,
      charStart: 0,
      charEnd: w.text.length,
      text: w.text,
      sourceContentHash: hashes2.get(w.wordOrd),
      vector: w.vec,
    })),
    { preferMetaOnly: true },
  );

  // Helper: ensure default isResidualSecondHopEnabled is false
  assert.equal(isResidualSecondHopEnabled({}), false);
  assert.equal(isResidualSecondHopEnabled({ enableResidualSecondHop: true }), true);
  assert.equal(isResidualSecondHopEnabled({ enableResidualSecondHop: false }), false);

  // 7a. Default configuration (OFF): zero regression, no residualHopDiagnostics or calibrationScale injected
  // Use limit=3 and vecLimit=4 so 1-hop is saturated by the 4 zephyr_bus items along e_0!
  const baselineRes = await echoHybridSearch(db, 'zephyr_bus', {
    echoSourceId: 'src-doc-1',
    queryVector: qVec,
    modelKey: model.modelKey,
    preferMetaOnly: true,
    useIsotropy: false,
    limit: 3,
    vectorLimit: 4,
    ftsLimit: 4,
  });
  assert.equal(baselineRes.ok, true);
  assert.equal(baselineRes.residualHopDiagnostics, undefined);
  assert.equal(baselineRes.calibrationScale, undefined);
  const baselineHasBridge = baselineRes.results.some((r) => r.snippet.includes('9847ms'));
  assert.equal(baselineHasBridge, false, '1-hop baseline should miss 2-hop orthogonal bridge under tight top-3 budget');

  // 7b. With enableResidualSecondHop: true -> orthogonal residual projection recalls 2-hop bridge (9847ms)
  //     and pipes residualScores + entityClosure into query-conditioned BP
  const residualRes = await echoHybridSearch(db, 'zephyr_bus', {
    echoSourceId: 'src-doc-1',
    queryVector: qVec,
    modelKey: model.modelKey,
    preferMetaOnly: true,
    useIsotropy: false,
    limit: 5,
    vectorLimit: 4,
    ftsLimit: 4,
    enableResidualSecondHop: true,
    residualAnchorLimit: 2,
  });

  assert.equal(residualRes.ok, true);
  assert.ok(residualRes.residualHopDiagnostics, 'residualHopDiagnostics must be emitted');
  assert.equal(residualRes.residualHopDiagnostics.enabled, true);
  assert.ok(residualRes.residualHopDiagnostics.basisRank >= 1);
  assert.ok(residualRes.residualHopDiagnostics.residualNorm > 0.5, `expected strong orthogonal residual norm, got ${residualRes.residualHopDiagnostics.residualNorm}`);
  assert.equal(residualRes.residualHopDiagnostics.degenerate, false);
  assert.ok(residualRes.residualHopDiagnostics.bridgedCount >= 1, 'residual hop must recover missing 2-hop bridge');

  // Bridge containing 9847ms MUST now be recalled in final results
  const bridgeItem = residualRes.results.find((r) => r.snippet.includes('9847ms'));
  assert.ok(bridgeItem, '2-hop same-source bridge (9847ms) must be recalled when enableResidualSecondHop=true');
  assert.equal(bridgeItem.echoSourceId, 'src-doc-1');
  assert.ok(bridgeItem.residualSecondHopScore > 0.5);
  assert.ok(Array.isArray(bridgeItem.evidenceFeatures) && bridgeItem.evidenceFeatures.length === 6);
  assert.equal(bridgeItem.calibrationScale, 'heuristic');
  assert.equal(residualRes.calibrationScale, 'heuristic');

  // Relational operator received queryConditioning and used sub-stochastic row normalization
  assert.ok(residualRes.relationalRerank);
  assert.equal(residualRes.relationalRerank.queryConditioned, true);
  assert.equal(residualRes.relationalRerank.subStochasticRowNorm, true);

  // Cross-source spoof from src-doc-2 MUST NOT appear
  assert.equal(residualRes.results.some((r) => r.snippet.includes('1111ms')), false);

  // Frozen calibrationProfile switches calibrationScale to 'calibrated_nats'
  const calRes = await echoHybridSearch(db, 'zephyr_bus', {
    echoSourceId: 'src-doc-1',
    queryVector: qVec,
    modelKey: model.modelKey,
    preferMetaOnly: true,
    useIsotropy: false,
    limit: 5,
    vectorLimit: 4,
    ftsLimit: 4,
    enableResidualSecondHop: true,
    calibrationProfile: {
      version: 'v43-frozen',
      frozen: true,
      calibratorHash: 'sha256:frozen-test',
      weights: [1.4, 1.5, 0.8, 1.2, 0.5, 0.6],
      bias: -1.8,
      temperature: 1.0,
    },
  });
  assert.equal(calRes.calibrationScale, 'calibrated_nats');
  assert.ok(calRes.results.every((r) => r.calibrationScale === 'calibrated_nats' && Array.isArray(r.evidenceFeatures) && r.evidenceFeatures.length === 6));

  // Pure JSON structuredClone invariant
  assert.doesNotThrow(() => structuredClone(residualRes));
  assert.doesNotThrow(() => structuredClone(calRes));
});
