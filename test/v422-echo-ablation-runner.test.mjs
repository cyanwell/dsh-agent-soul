import test from 'node:test';
import assert from 'node:assert/strict';
import { runEchoAblation, ECHO_ABLATION_CORPUS, ECHO_ABLATION_QUERIES } from '../benchmarks/v3/echo-ablation-runner.mjs';

test('offline ECHO ablation report is byte deterministic for frozen inputs', () => {
  const first = runEchoAblation();
  const second = runEchoAblation();
  assert.equal(JSON.stringify(first), JSON.stringify(second));
  assert.match(first.fingerprints.corpusHash, /^[a-f0-9]{64}$/);
  assert.match(first.fingerprints.querySetHash, /^[a-f0-9]{64}$/);
  assert.match(first.fingerprints.configHash, /^[a-f0-9]{64}$/);
  assert.equal(first.methodology.retrievalEngine, 'fuseHybridCandidates + signedEdgeRerank + evaluateCragGate');
  assert.equal(first.arms.full_v422.p50LatencyMs, null, 'unmeasured timings are represented as unavailable');
});

test('all arms share valid cases and input order does not change report metrics', () => {
  const baseline = runEchoAblation();
  const shuffled = runEchoAblation({
    corpus: [...ECHO_ABLATION_CORPUS].reverse(),
    queries: [...ECHO_ABLATION_QUERIES].reverse(),
  });
  assert.deepEqual(shuffled, baseline);
  for (const arm of Object.values(baseline.arms)) {
    assert.deepEqual(arm.validQueryIds, baseline.validQueryIds);
    for (const metric of ['recallAt1', 'recallAt5', 'mrrAt10', 'staleFactSuppression', 'abstainAccuracy', 'provenanceCompleteness', 'p50LatencyMs', 'p95LatencyMs']) {
      assert.ok(metric in arm, `missing ${metric}`);
      assert.ok(arm[metric] === null || Number.isFinite(arm[metric]), `${metric} must be finite or null`);
    }
  }
  assert.notEqual(baseline.fingerprints.corpusHash, '0'.repeat(64));
  assert.ok(baseline.arms.full_v422.provenanceCompleteness > 0, 'provenance is measured from retrieved engine candidates');
  assert.ok(baseline.arms.lexical_baseline.staleFactSuppression < baseline.arms.full_v422.staleFactSuppression, 'the lexical arm must expose stale ranking from actual retrieval order');
});
