import { fingerprintDarwinDataset, getDarwinApprovalBinding, darwinApprovalPayload } from '../src/db/echo-evolution.mjs';
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import { EventEmitter } from 'node:events';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { createEchoGraphHmmTracker } from '../src/db/echo-graph-hmm.mjs';
import { checkHardRegression, getGenomeFilePath, loadActiveGenome, runEvolutionCycle, saveActiveGenome } from '../src/db/echo-evolution.mjs';
import { FITNESS_TIERS } from '../src/db/echo-fitness.mjs';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';
import { withFeedbackFixture, qualifyingAuditEvaluator } from '../tools/echo-rsi-feedback-audit.mjs';
import { createDeterministicEmbedder } from '../tools/echo-golden-benchmark.mjs';

test('recording assistant outcomes leaves fitness, ranks and tiers unchanged by default', async () => {
  await withFeedbackFixture(async ({ kernel, query }) => {
    const recall = await kernel.recall({ query });
    const [item] = recall.results;
    assert.ok(item.ptr);
    const before = kernel.fitnessStore.snapshot().records;
    for (const opts of [{}, { diagnosticOnly: false }]) {
      const r = await kernel.recall({ query });
      const out = kernel.observeOutcome({ traceId: r.traceId, usedIds: [item.ptr], ...opts });
      assert.equal(out.diagnosticOnly, true);
      assert.deepEqual(out.shifts, []);
      assert.equal(out.observations.find((x) => x.id === item.ptr).source, 'cited');
    }
    assert.equal(kernel.getOutcomeDiagnostics().length, 2);
    const fitness = kernel.fitnessStore;
    assert.equal(fitness.recordReward(item.ptr, { source: 'cited', diagnosticOnly: false }).diagnosticOnly, true);
    assert.equal(fitness.recordPenalty(item.ptr, { source: 'ignored', force: true }).diagnosticOnly, true);
    assert.deepEqual(fitness.snapshot().records, before);
    assert.equal(fs.existsSync(fitness.filePath), false);
    assert.equal(fitness.getOutcomeDiagnostics().length, 2);

    for (let i = 0; i < 4; i += 1) fitness.recordPenalty(item.ptr, {
      source: 'ignored', diagnosticOnly: false, verifiedHumanAction: true, allowAutoDormantOnIgnored: true,
    });
    assert.equal(fitness.get(item.ptr).tier, FITNESS_TIERS.L2);
    const neutral = await kernel.recall({ query });
    const legacy = await kernel.recall({ query, useLegacyImplicitFitness: true });
    assert.equal(neutral.results.find((r) => r.ptr === item.ptr).fitnessScore, 0.5);
    assert.ok(!legacy.results.some((r) => r.ptr === item.ptr));

    const pinId = 'card:approved';
    assert.equal(kernel.applyFitnessAction({ verifiedHumanAction: true, id: pinId, action: 'pin' }).record.tier, FITNESS_TIERS.L0);
    assert.equal(kernel.applyFitnessAction({ verifiedHumanAction: true, id: item.ptr, action: 'dormant' }).record.tier, FITNESS_TIERS.L2);
    assert.ok(!(await kernel.recall({ query })).results.some((r) => r.ptr === item.ptr));
    assert.equal(kernel.applyFitnessAction({ verifiedHumanAction: true, id: item.ptr, action: 'wake' }).record.tier, FITNESS_TIERS.L1);
    assert.ok((await kernel.recall({ query })).results.some((r) => r.ptr === item.ptr));
  });
});

test('graph diagnostics preserve edge weights, calls, damping and active chain; explicit human actions still persist', async () => {
  await withFeedbackFixture(async ({ env, tracker, dispatcher, graph, graphRows, query }) => {
    const options = { sessionId: 'test-graph', text: query, metaDb: env.db, graphDb: graph, nowMs: Date.parse('2026-12-10T00:05:00Z') };
    const pulse = await dispatcher.observeAndDeliver(options);
    assert.ok(pulse.activeChain?.primaryPtr);
    const before = graphRows();
    const state = tracker.getSessionState(options.sessionId, options.nowMs);
    const writes = graph.prepare('SELECT total_changes() AS n').get().n;
    const call = { sessionId: options.sessionId, graphDb: graph, nowMs: options.nowMs };
    const ptr = pulse.activeChain.primaryPtr;
    for (const assistantText of [ptr, `Reject ${ptr}`, 'unrelated', '', 'unrelated again']) {
      const out = dispatcher.evaluateImplicitAdoption({ ...call, assistantText });
      assert.equal(out.diagnosticOnly, true);
      assert.equal(out.callsUpdated, 0);
      assert.equal(out.edgesReinforced, 0);
      assert.equal(out.damped, false);
    }
    assert.deepEqual(graphRows(), before);
    assert.equal(graph.prepare('SELECT total_changes() AS n').get().n, writes);
    assert.deepEqual(tracker.getSessionState(options.sessionId, options.nowMs), state);

    const fallback = createEchoGraphHmmTracker({ useLegacyImplicitFitness: true });
    const oldWeights = fallback.observeTurn(options).topCandidates;
    const newWeights = tracker.observeTurn({ ...options, sessionId: 'test-neutral' }).topCandidates;
    assert.ok(oldWeights.some((c) => c.damping === 0.55));
    assert.ok(newWeights.every((c) => c.damping === 1));

    const human = dispatcher.evaluateImplicitAdoption({ ...call, assistantText: ptr, verifiedHumanAction: true });
    assert.equal(human.callsUpdated, 1);
    assert.notDeepEqual(graphRows().nodes, before.nodes);
    const suppressed = dispatcher.evaluateImplicitAdoption({ ...call, assistantText: ptr, verifiedHumanAction: true, readonly: true });
    assert.equal(suppressed.callsUpdated, 0);
    for (let i = 0; i < 2; i += 1) dispatcher.evaluateImplicitAdoption({ ...call, assistantText: '', verifiedHumanAction: true });
    const damp = dispatcher.evaluateImplicitAdoption({ ...call, assistantText: '', verifiedHumanAction: true });
    assert.equal(damp.persistedDamping, true);
  });
});

// The test harness provides evaluation provenance and a verifier across the release boundary.
const TEST_PROVENANCE = {
  ...fingerprintDarwinDataset({ corpus: { words: [{ text: 'Review staging turnover records.' }] },
    queries: [{ query: 'Which staging task finished?' }] }),
  embedderBackend: 'onnx',
  embedderSha256: createHash('sha256').update('fixture-model-artifact').digest('hex'),
};
function signTestTicket(binding) {
  const approver = 'release-test-operator';
  const payload = darwinApprovalPayload(approver, binding);
  return { schema: 'echo-darwin-release/1', approver, ...binding,
    signature: createHash('sha256').update('isolated-verifier:' + payload).digest('hex') };
}
function verifyTestTicket(ticket, binding) {
  return ticket.signature === signTestTicket(binding).signature;
}
function approvalFor(genome) {
  return { promoteApproved: true, evaluationProvenance: TEST_PROVENANCE, verifyApprovalTicket: verifyTestTicket,
    approvalTicket: signTestTicket(getDarwinApprovalBinding(genome, TEST_PROVENANCE)) };
}


test('qualified unsigned and explicitly synthetic candidates stay proposals at both release layers', async () => {
  await withFeedbackFixture(async ({ env, kernel }) => {
    const dataDir = env.tmpDir;
    const cycle = { dataDir, evaluateGenomeFn: qualifyingAuditEvaluator, generations: 3, populationSize: 6, seed: 42 };
    const draft = await runEvolutionCycle({ ...cycle, dryRun: true });
    const verified = approvalFor(draft.champion.genome);
    for (const options of [
      {},
      { promoteApproved: true, evaluationProvenance: verified.evaluationProvenance },
      { ...verified, evaluationProvenance: null },
      { ...verified, evaluationProvenance: { ...verified.evaluationProvenance, isSyntheticFixture: true } },
      { ...verified, evaluationProvenance: { ...verified.evaluationProvenance, embedderModelId: 'bench/deterministic-dense-v1' } },
    ]) {
      const result = await runEvolutionCycle({ ...cycle, ...options });
      assert.equal(result.qualifiesForPromotion, true);
      assert.equal(result.promoted, false);
      assert.ok(result.proposal && fs.existsSync(result.proposal.path));
      assert.equal(saveActiveGenome(dataDir, { genome: result.champion.genome, ...options }).ok, false);
      assert.equal(loadActiveGenome(dataDir).exists, false);
    }
    const synthetic = await kernel.evolveNow({ ...verified, fixturePath: 'builtin-mini', embedder: createDeterministicEmbedder(),
      generations: 1, populationSize: 4 });
    assert.equal(synthetic.promoted, false);
    assert.equal(synthetic.promotionBlockedReason, 'SYNTHETIC_EVALUATOR_BLOCKED_FROM_PRODUCTION');
    assert.ok(synthetic.proposal);
    assert.equal(loadActiveGenome(dataDir).exists, false);

    const released = await runEvolutionCycle({ ...cycle, ...verified });
    assert.equal(released.promoted, true);
    assert.equal(released.proposal, null);
    assert.equal(loadActiveGenome(dataDir).generation, 1);
    const active = fs.readFileSync(getGenomeFilePath(dataDir));
    await runEvolutionCycle(cycle);
    assert.deepEqual(fs.readFileSync(getGenomeFilePath(dataDir)), active);
  });
});

test('scheduler and HTTP body cannot authorize promotion; regression limits reject 5pp and 3pp', async () => {
  await withFeedbackFixture(async ({ env }) => {
    const candidate = await runEvolutionCycle({ evaluateGenomeFn: qualifyingAuditEvaluator,
      generations: 3, populationSize: 6, seed: 42, dryRun: true });
    const verified = approvalFor(candidate.champion.genome);
    let nowMs = Date.parse('2026-12-12T00:00:00Z');
    const kernel = createEchoMemoryKernel({
      dataDir: env.tmpDir,
      darwinScheduler: { startupDelayMs: 60_000, intervalMs: 1000, nowFn: () => nowMs, evolveOptions: {
        ...verified, evaluateGenomeFn: qualifyingAuditEvaluator, generations: 3, populationSize: 6, seed: 42,
      } },
    });
    try {
      const baseline = { metrics: { RecallAt5: 0.9 }, diagnostics: { FalseAbstainRate: 0.1 } };
      const candidate = { metrics: { RecallAt5: 0.85 }, diagnostics: { FalseAbstainRate: 0.13 } };
      const check = checkHardRegression(baseline, candidate);
      assert.equal(check.passed, false);
      assert.ok(check.violations.some((v) => v.metric === 'RecallAt5'));
      assert.ok(check.violations.some((v) => v.metric === 'FalseAbstainRate'));

      // An unverified HTTP request must reach the kernel as proposal-only.
      const req = new EventEmitter();
      Object.assign(req, { method: 'POST', url: '/api/echo/darwin/evolve', headers: {}, socket: { remoteAddress: '127.0.0.1' } });
      let passed;
      const res = { writeHead() {}, end() {} };
      const handling = handleEchoQueryHttp(req, res, {
        auth: { ok: () => true }, echoKernel: { async evolveNow(options) { passed = options; return { ok: true }; } },
      });
      queueMicrotask(() => { req.emit('data', JSON.stringify(verified)); req.emit('end'); });
      assert.equal(await handling, true);
      assert.equal(passed.promoteApproved, false);
      assert.equal(passed.approvalTicket, null);

      kernel.setAutoWeeklyPolicy({ enabled: true });
      nowMs += 2000;
      // Enabling the schedule must never turn an existing approved fixture into a release.
      const scheduled = await kernel.checkAndRunDueAutoEvolution();
      assert.equal(scheduled.triggered, true);
      assert.equal(scheduled.result.qualifiesForPromotion, true);
      assert.equal(scheduled.result.promoted, false);
      assert.equal(scheduled.result.promotionBlockedReason, 'PROMOTION_APPROVAL_REQUIRED');
      assert.ok(scheduled.result.proposal);
      assert.equal(loadActiveGenome(env.tmpDir).exists, false);
    } finally {
      kernel.close();
    }
  });
});
