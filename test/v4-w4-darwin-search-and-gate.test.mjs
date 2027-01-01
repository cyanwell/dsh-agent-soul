import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  DEFAULT_ECHO_GENOME,
  GENOME_BOUNDS,
} from '../src/db/echo-evolution.mjs';
import {
  SLOW_VAR_WHITELIST,
  MIN_QUTRIT_PROB_FLOOR,
  MapElitesArchive,
  validateSlowVarWhitelist,
  qutritNormSq,
  qutritProbabilities,
  applyQutritGivensRotationSO3,
  runOfflineProposer,
} from '../src/memory/research/darwin-search.mjs';
import {
  openGeneVault,
  computeGenomeSha256,
  defaultFrameContentHash,
} from '../src/memory/echo-gene-vault.mjs';
import {
  evaluateMergeGate,
  verifyReleaseTicket,
  mergeGateCli,
} from '../tools/echo-rsi-merge-gate.mjs';
import { createOfflineAblationBenchmark } from '../tools/echo-rsi-ablation.mjs';

const TEST_SECRET = 'merge-gate-hmac-secret-0123456789abcdef0123456789';

function smoothLandscape(genome) {
  const targets = { fts: 0.64, vec: 0.62, led: 0.42, high: 0.68, abs: 0.28, sup: 0.36, boost: 0.85, rrfK: 48 };
  const penalty =
    Math.pow((genome.intentWeights.exact_symbol.fts - targets.fts) / 0.2, 2)
    + Math.pow((genome.intentWeights.semantic.vector - targets.vec) / 0.2, 2)
    + Math.pow((genome.intentWeights.temporal.ledger - targets.led) / 0.2, 2)
    + Math.pow((genome.cragHighConf - targets.high) / 0.2, 2)
    + Math.pow((genome.cragAbstainConf - targets.abs) / 0.2, 2)
    + Math.pow((genome.supersededPenalty - targets.sup) / 0.2, 2)
    + Math.pow((genome.exactSymbolBoost - targets.boost) / 0.4, 2)
    + Math.pow((genome.rrfK - targets.rrfK) / 30, 2);
  return Number((100 - penalty * 3.5).toFixed(6));
}

function buildCleanSplits() {
  const t0 = '2026-12-12T23:59:59.999Z';
  return {
    T0: t0,
    splits: {
      dev: [{ id: 'dev-1', sessionId: 's-dev-1', text: 'Alpha protocol cold start verification token one.', timestamp: '2026-12-10T10:00:00Z' }],
      holdout: [{ id: 'hold-1', sessionId: 's-hold-1', text: 'Bravo quarterly archival retrieval sample two.', timestamp: '2026-12-11T10:00:00Z' }],
      forward: [{
        id: 'fwd-1',
        sessionId: 's-fwd-1',
        text: 'Charlie post-cutoff temporal session query three.',
        sessionStart: '2026-12-13T08:00:00Z',
        asOf: '2026-12-13T08:00:00Z',
        evidence: [{ documentId: 'doc-fwd-1', text: 'Verified post-T0 observation record.', timestamp: '2026-12-13T08:00:00Z' }],
      }],
      adversarial: [{ id: 'adv-1', sessionId: 's-adv-1', text: 'Delta unsupported out-of-domain sentinel probe four.', timestamp: '2026-12-12T09:00:00Z' }],
    },
  };
}

function passingPairedEvaluations() {
  return {
    baseline: {
      dev: { score: 80.0, pairedScores: [78, 80, 79, 81, 82, 80] },
      holdout: { score: 79.0, pairedScores: [78, 79, 80, 79, 78, 80] },
      forward: { score: 78.5, pairedScores: [78, 79, 78, 79, 78, 79] },
      adversarial: { score: 90.0, severeViolations: 0 },
    },
    candidate: {
      dev: { score: 84.5, pairedScores: [83, 85, 84, 85, 86, 84] },
      holdout: { score: 80.2, pairedScores: [80, 80, 81, 80, 79, 81] },
      forward: { score: 79.1, pairedScores: [79, 79, 79, 80, 79, 79] },
      adversarial: { score: 91.0, severeViolations: 0 },
    },
  };
}

test('Qutrit-QIEA maintains unit-sphere norm < 1e-5, prob floor >= 0.02, sign-safe SO(3) rotation, and bitwise reproducibility', async () => {
  let negState = [-0.5, 0.7, -Math.sqrt(1 - 0.25 - 0.49)];
  const pBefore = qutritProbabilities(negState)[2];
  for (let i = 0; i < 15; i += 1) {
    negState = applyQutritGivensRotationSO3(negState, 2, 0.15, MIN_QUTRIT_PROB_FLOOR);
    assert.ok(Math.abs(qutritNormSq(negState) - 1) < 1e-9);
    for (const p of qutritProbabilities(negState)) {
      assert.ok(p >= MIN_QUTRIT_PROB_FLOOR - 1e-12);
    }
  }
  assert.ok(qutritProbabilities(negState)[2] > pBefore);

  const runA = await runOfflineProposer({ method: 'qutrit_qiea', evaluateDevFn: smoothLandscape, budget: 35, seed: 1337 });
  const runB = await runOfflineProposer({ method: 'qutrit_qiea', evaluateDevFn: smoothLandscape, budget: 35, seed: 1337 });

  assert.equal(runA.uniqueEvaluations, 35);
  assert.equal(runA.evaluationsUsed, 35);
  assert.equal(runA.bestCandidate.genomeSha256, runB.bestCandidate.genomeSha256);
  assert.equal(runA.bestCandidate.devScore, runB.bestCandidate.devScore);
  assert.deepEqual(runA.history, runB.history);
  assert.ok(runA.diagnostics.maxNormError < 1e-5);
  assert.ok(runA.diagnostics.minProbObserved >= MIN_QUTRIT_PROB_FLOOR - 1e-12);
});

test('P1-04 & P1-05: MAP-Elites deep-freeze immutability, external task descriptors, and honest uniqueEvaluations vs cacheHits accounting', async () => {
  assert.equal(SLOW_VAR_WHITELIST.length, 8);
  assert.throws(() => validateSlowVarWhitelist([...SLOW_VAR_WHITELIST, { key: 'extra9', min: 0, max: 1 }]), (e) => e.code === 'WHITELIST_VIOLATION');
  assert.throws(() => validateSlowVarWhitelist([{ key: 'bypassGate', min: 0, max: 1 }]), (e) => e.code === 'WHITELIST_VIOLATION');

  // P1-04: Frozen MAP-Elites cannot be mutated via route() return value or cells getter
  const archive = new MapElitesArchive({ minCellSamples: 3, staticBaselineGenome: DEFAULT_ECHO_GENOME });
  const customGenome = { ...DEFAULT_ECHO_GENOME, rrfK: 42 };
  archive.recordOfflineEvaluation({ descriptor: { budgetTier: 'tight', queryProfile: 'symbol_heavy' }, genome: customGenome, score: 91 });
  archive.recordOfflineEvaluation({ descriptor: { budgetTier: 'tight', queryProfile: 'symbol_heavy' }, genome: customGenome, score: 92 });
  assert.equal(archive.route({ budgetTier: 'tight', queryProfile: 'symbol_heavy' }).usedFallbackStatic, true);

  archive.recordOfflineEvaluation({ descriptor: { budgetTier: 'tight', queryProfile: 'symbol_heavy' }, genome: customGenome, score: 93 });
  archive.freeze();

  const routed = archive.route({ budgetTier: 'tight', queryProfile: 'symbol_heavy' });
  assert.equal(routed.usedFallbackStatic, false);
  assert.equal(routed.genome.rrfK, 42);
  assert.throws(() => { routed.genome.rrfK = 99; }, TypeError);
  // P1-04: True JS private #cells — no _cells escape hatch and clearing snapshot Map cannot affect archive!
  assert.equal(archive._cells, undefined);
  const cellsView = archive.cells;
  assert.throws(() => { cellsView.get('tight::symbol_heavy').eliteGenome.rrfK = 88; }, TypeError);
  cellsView.clear();
  assert.equal(archive.summary().qualifiedCells, 1);
  assert.equal(archive.route({ budgetTier: 'tight', queryProfile: 'symbol_heavy' }).genome.rrfK, 42);
  assert.throws(() => archive.refreshOnline(), (e) => e.code === 'MAP_ELITES_ONLINE_MUTATION_FORBIDDEN');

  // P1-04: External task descriptors passed to runOfflineProposer decouple cell bucketing from genome vector
  const seenExternal = [];
  const mpRes = await runOfflineProposer({
    method: 'map_elites',
    budget: 18,
    seed: 12,
    taskDescriptors: [{ budgetTier: 'generous', queryProfile: 'semantic_heavy' }],
    evaluateDevFn: (g, info) => {
      seenExternal.push(info.taskDescriptor);
      return smoothLandscape(g);
    },
  });
  assert.ok(seenExternal.every((d) => d.budgetTier === 'generous' && d.queryProfile === 'semantic_heavy'));
  assert.equal(mpRes.diagnostics.archive.route({ budgetTier: 'generous', queryProfile: 'semantic_heavy' }).usedFallbackStatic, false);
  assert.equal(mpRes.diagnostics.archive.route({ budgetTier: 'tight', queryProfile: 'symbol_heavy' }).usedFallbackStatic, true);

  // P1-05: Honest equal-budget accounting — cache hits never inflate uniqueEvaluations
  let actualEvaluatorCalls = 0;
  const cma = await runOfflineProposer({
    method: 'sep_cma_es',
    budget: 20,
    seed: 2026,
    evaluateDevFn: (g) => {
      actualEvaluatorCalls += 1;
      return smoothLandscape(g);
    },
  });
  assert.equal(cma.uniqueEvaluations, actualEvaluatorCalls);
  assert.equal(cma.evaluationsUsed, actualEvaluatorCalls);
  assert.equal(cma.attemptedProposals, cma.uniqueEvaluations + cma.cacheHits);
  const g = cma.bestCandidate.genome;
  assert.ok(g.cragHighConf >= g.cragAbstainConf + GENOME_BOUNDS.cragMinGap - 1e-9);
});

test('P0-02, P0-03, P0-04, P0-09: merge-gate blocks synthetic ablation benchmark, missing provenance, proposal policy relaxation, missing paired CI, and produces deterministic single-use ticket', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'w4-gate-hard-'));
  try {
    const vault = openGeneVault({ dataDir: tmp, corpusCompatEpoch: 1, ticketSecret: TEST_SECRET });
    const candidateGenome = { ...DEFAULT_ECHO_GENOME, rrfK: 50, supersededPenalty: 0.35 };
    const validProv = {
      embedderMode: 'onnx',
      fixtureType: 'external_verified',
      modelKey: 'onnx/qwen3-embed-v1',
      embedderModelId: 'onnx/qwen3-embed-v1',
    };
    const reg = vault.registerCandidate({
      versionId: 'gen-1',
      genomeParams: candidateGenome,
      geometryFrameId: 'frame-prod-v1',
      frameContentHash: defaultFrameContentHash('frame-prod-v1'),
      modelKey: validProv.modelKey,
      provenance: validProv,
    });
    assert.equal(reg.ok, true);

    const approval = {
      approver: 'lead-reviewer',
      approved: true,
      approvedAt: '2026-12-13T02:00:00Z',
      genomeSha256: computeGenomeSha256(reg.version.genomeParams),
    };

    // P0-03a: Missing provenance MUST fail closed (never auto-fabricated!)
    const missingProv = evaluateMergeGate({
      candidateGenome: reg.version.genomeParams,
      candidateVersionId: 'gen-1',
      candidateSha256: reg.version.sha256,
      provenance: null,
      splitData: buildCleanSplits(),
      evaluations: passingPairedEvaluations(),
      approvalRecord: approval,
      ticketSecret: TEST_SECRET,
    });
    assert.equal(missingProv.ok, false);
    assert.equal(missingProv.reason, 'UNVERIFIED_PROVENANCE');
    assert.equal(missingProv.releaseTicket, null);

    // P0-03b: createOfflineAblationBenchmark() MUST be hard-rejected even if caller passes onnx provenance!
    const synBench = createOfflineAblationBenchmark({ seed: 20261212 });
    const synBenchReject = evaluateMergeGate({
      candidateGenome: reg.version.genomeParams,
      candidateVersionId: 'gen-1',
      candidateSha256: reg.version.sha256,
      provenance: validProv,
      splitData: synBench,
      evaluations: passingPairedEvaluations(),
      approvalRecord: approval,
      ticketSecret: TEST_SECRET,
    });
    assert.equal(synBenchReject.ok, false);
    assert.equal(synBenchReject.decision, 'REJECT: SYNTHETIC_NOT_ELIGIBLE');
    assert.equal(synBenchReject.releaseTicket, null);

    // P0-04a: Missing pairedScores (ci === null) MUST FAIL CLOSED
    const noPaired = evaluateMergeGate({
      candidateGenome: reg.version.genomeParams,
      candidateVersionId: 'gen-1',
      candidateSha256: reg.version.sha256,
      provenance: validProv,
      splitData: buildCleanSplits(),
      evaluations: {
        baseline: { dev: { score: 80 }, holdout: { score: 79 }, forward: { score: 78.5 }, adversarial: { score: 90, severeViolations: 0 } },
        candidate: { dev: { score: 85 }, holdout: { score: 81 }, forward: { score: 80 }, adversarial: { score: 91, severeViolations: 0 } },
      },
      approvalRecord: approval,
      ticketSecret: TEST_SECRET,
    });
    assert.equal(noPaired.ok, false);
    assert.equal(noPaired.reason, 'INSUFFICIENT_PAIRED_SAMPLES');

    // P0-04b: Untrusted proposal JSON attempting to relax maxForwardDrop=50 & maxSevereAdversarialViolations=4 is IGNORED/CLAMPED
    const relaxedPolicyEval = passingPairedEvaluations();
    relaxedPolicyEval.candidate.forward.score = 60.0;
    relaxedPolicyEval.candidate.adversarial.severeViolations = 3;
    const relaxedDirect = evaluateMergeGate({
      candidateGenome: reg.version.genomeParams,
      candidateVersionId: 'gen-1',
      candidateSha256: reg.version.sha256,
      provenance: validProv,
      splitData: buildCleanSplits(),
      evaluations: relaxedPolicyEval,
      approvalRecord: approval,
      policy: { maxForwardDrop: 50, maxSevereAdversarialViolations: 4 },
      ticketSecret: TEST_SECRET,
    });
    assert.equal(relaxedDirect.ok, false);
    assert.equal(relaxedDirect.reason, 'FORWARD_REGRESSION');

    // Verify CLI also ignores proposal.policy
    const propFile = path.join(tmp, 'proposal.json');
    const splitFile = path.join(tmp, 'splits.json');
    fs.writeFileSync(propFile, JSON.stringify({
      candidateVersionId: 'gen-1',
      candidateSha256: reg.version.sha256,
      candidateGenome: reg.version.genomeParams,
      geometryFrameId: 'frame-prod-v1',
      frameContentHash: reg.version.frameContentHash,
      provenance: validProv,
      approvalRecord: approval,
      evaluations: relaxedPolicyEval,
      policy: { maxForwardDrop: 50, maxSevereAdversarialViolations: 4 },
    }), 'utf8');
    fs.writeFileSync(splitFile, JSON.stringify(buildCleanSplits()), 'utf8');
    const cliOut = [];
    const cliCode = mergeGateCli([`--proposal=${propFile}`, `--splits=${splitFile}`], { stdout: { write: (s) => cliOut.push(s) } });
    assert.equal(cliCode, 1);
    assert.equal(JSON.parse(cliOut.join('')).ok, false);

    // P0-02 & P0-09: Passing gate issues HMAC-signed ticket with deterministic ticketId; re-running produces same ticketId
    const gatePass1 = evaluateMergeGate({
      candidateGenome: reg.version.genomeParams,
      candidateVersionId: reg.version.versionId,
      candidateSha256: reg.version.sha256,
      corpusCompatEpoch: 1,
      geometryFrameId: reg.version.geometryFrameId,
      frameContentHash: reg.version.frameContentHash,
      modelKey: validProv.modelKey,
      provenance: validProv,
      splitData: buildCleanSplits(),
      evaluations: passingPairedEvaluations(),
      approvalRecord: approval,
      ticketSecret: TEST_SECRET,
    });
    const gatePass2 = evaluateMergeGate({
      candidateGenome: reg.version.genomeParams,
      candidateVersionId: reg.version.versionId,
      candidateSha256: reg.version.sha256,
      corpusCompatEpoch: 1,
      geometryFrameId: reg.version.geometryFrameId,
      frameContentHash: reg.version.frameContentHash,
      modelKey: validProv.modelKey,
      provenance: validProv,
      splitData: buildCleanSplits(),
      evaluations: passingPairedEvaluations(),
      approvalRecord: approval,
      ticketSecret: TEST_SECRET,
    });
    assert.equal(gatePass1.ok, true);
    assert.equal(gatePass1.releaseTicket.ticketId, gatePass2.releaseTicket.ticketId);
    assert.equal(verifyReleaseTicket(gatePass1.releaseTicket, {
      expectedVersionId: 'gen-1',
      expectedCandidateSha256: reg.version.sha256,
      expectedFrameId: reg.version.geometryFrameId,
      expectedFrameContentHash: reg.version.frameContentHash,
      expectedModelKey: validProv.modelKey,
      expectedApprover: approval.approver,
      ticketSecret: TEST_SECRET,
    }).ok, true);

    // Consume ticket once; re-issued deterministic ticket from gatePass2 CANNOT replay!
    const promo1 = vault.promote({
      versionId: 'gen-1',
      releaseTicket: gatePass1.releaseTicket,
      approvalRecord: approval,
      expectedActiveEpoch: 1,
    });
    assert.equal(promo1.ok, true);
    vault.rollback({ expectedActiveEpoch: 2, revokeCurrent: false });
    const promo2 = vault.promote({
      versionId: 'gen-1',
      releaseTicket: gatePass2.releaseTicket,
      approvalRecord: approval,
      expectedActiveEpoch: 3,
    });
    assert.equal(promo2.ok, false);
    assert.equal(promo2.reason, 'RELEASE_TICKET_ALREADY_CONSUMED');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
