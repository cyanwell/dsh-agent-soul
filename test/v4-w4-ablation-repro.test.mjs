import assert from 'node:assert/strict';
import test from 'node:test';
import { DEFAULT_ECHO_GENOME } from '../src/db/echo-evolution.mjs';
import {
  createOfflineAblationBenchmark,
  evaluateSplitOffline,
  runOfflineAblation,
  ablationCli,
} from '../tools/echo-rsi-ablation.mjs';
import { runShadowComparison } from '../tools/echo-rsi-shadow.mjs';

test('P0-09 & P1-05: echo-rsi-ablation freezes strictly ONE candidate per method across multi-seed search and calls external holdout evaluator EXACTLY ONCE per method (totalHoldoutCalls === methods.length)', async () => {
  const bench = createOfflineAblationBenchmark({ seed: 20261212 });
  let totalHoldoutCalls = 0;
  const holdoutCallDigests = [];
  const spyEvaluateSplit = (genome, splitName) => {
    if (splitName === 'devSearch') return evaluateSplitOffline(genome, bench.devSearch);
    if (splitName === 'devValidation') return evaluateSplitOffline(genome, bench.devValidation);
    if (splitName === 'holdout') {
      totalHoldoutCalls += 1;
      holdoutCallDigests.push(JSON.stringify(genome));
      return evaluateSplitOffline(genome, bench.splits.holdout);
    }
    return evaluateSplitOffline(genome, bench.splits[splitName]);
  };

  const report1 = await runOfflineAblation({
    budget: 24,
    seeds: 5,
    seedBase: 101,
    benchmark: bench,
    evaluateSplitFn: spyEvaluateSplit,
  });
  const report2 = await runOfflineAblation({
    budget: 24,
    seeds: 5,
    seedBase: 101,
  });

  assert.equal(report1.schema, 'echo-rsi-ablation/2');
  assert.equal(report1.splitAuditOk, true);
  assert.equal(report1.antiSnoopingVerified, true);
  assert.equal(report1.eligibleForProductionTicket, false);
  assert.equal(report1.selectionCriterion, 'pre_holdout_dev_validation_plus_simplicity');

  // P0-09: Spy confirms total real holdout evaluator invocations === methods.length (6, NOT 7!)
  assert.equal(totalHoldoutCalls, report1.config.methods.length);
  assert.equal(holdoutCallDigests.length, 6);
  assert.equal(report1.seedRuns.length, 6 * 5);
  assert.equal(report1.holdoutAuditLog.length, 6);
  for (const entry of report1.holdoutAuditLog) {
    assert.equal(entry.holdoutEvaluationsUsed, 1);
  }

  for (const method of Object.keys(report1.methods)) {
    const m1 = report1.methods[method];
    const m2 = report2.methods[method];
    assert.equal(m1.holdoutEvaluationsPerMethod, 1);
    assert.equal(m1.uniqueHoldoutCandidateDigestsPerMethod, 1);
    assert.equal(m1.dev.mean, m2.dev.mean);
    assert.equal(m1.devValidation.mean, m2.devValidation.mean);
    assert.equal(m1.holdoutAudit.score, m2.holdoutAudit.score);
    assert.match(m1.devValidation.formatted, /±/);
    assert.ok(m1.budgetAccounting.meanUniqueEvaluations <= 24);
    assert.ok(m1.budgetAccounting.meanAttemptedProposals >= m1.budgetAccounting.meanUniqueEvaluations);
  }

  assert.ok(typeof report1.recommendation.preHoldoutSelectedProposer === 'string');
  assert.ok(typeof report1.recommendation.preferredOfflineProposer === 'string');
  assert.ok(typeof report1.recommendation.rationale === 'string' && report1.recommendation.rationale.length > 0);
});

test('ablationCli produces valid JSON and exit code 0', async () => {
  const chunks = [];
  const code = await ablationCli(['--budget=16', '--seeds=3'], {
    stdout: { write: (s) => chunks.push(s) },
  });
  assert.equal(code, 0);
  const parsed = JSON.parse(chunks.join(''));
  assert.equal(parsed.antiSnoopingVerified, true);
  assert.equal(parsed.holdoutAuditLog.length, 6);
  assert.equal(parsed.config.seeds.length, 3);
});

test('echo-rsi-shadow runs read-only active vs candidate replay and reports per-query diffs, latency percentiles, and abstention drift', async () => {
  const bench = createOfflineAblationBenchmark({ seed: 20261212 });
  const queries = bench.splits.holdout;

  const candidateGenome = {
    ...DEFAULT_ECHO_GENOME,
    cragAbstainConf: 0.42,
    cragHighConf: 0.68,
    supersededPenalty: 0.45,
  };

  const shadow = await runShadowComparison({
    queries,
    activeGenome: DEFAULT_ECHO_GENOME,
    candidateGenome,
  });

  assert.equal(shadow.schema, 'echo-rsi-shadow-report/1');
  assert.equal(shadow.readOnly, true);
  assert.equal(shadow.queryCount, queries.length);
  assert.equal(shadow.perQueryDiffs.length, queries.length);
  assert.ok(shadow.latency.active.p50Ms >= 0);
  assert.ok(shadow.latency.active.p95Ms >= shadow.latency.active.p50Ms);
  assert.ok(shadow.latency.active.p99Ms >= shadow.latency.active.p95Ms);
  assert.ok(shadow.abstention.candidateRate >= shadow.abstention.activeRate);

  const selfShadow = await runShadowComparison({
    queries,
    activeGenome: DEFAULT_ECHO_GENOME,
    candidateGenome: DEFAULT_ECHO_GENOME,
  });
  assert.equal(selfShadow.regressionSummary.totalDiffs, 0);
  assert.equal(selfShadow.regressionSummary.regressedCount, 0);
  assert.equal(selfShadow.abstention.drift, 0);
  assert.equal(selfShadow.regressionSummary.passed, true);
});
