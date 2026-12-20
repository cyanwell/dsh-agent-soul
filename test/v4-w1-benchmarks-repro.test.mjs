import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { runTernaryBenchmark } from '../tools/bench-ternary-recall.mjs';
import { createDeterministicEmbedder, formatBenchmarkReport, parseCliArgs, runBenchmark } from '../tools/echo-golden-benchmark.mjs';
import { prefixReuseCli } from '../tools/bench-huanqi-prefix-reuse.mjs';
import { publicRunnerCli, runPublicBenchmark } from '../tools/bench-public-runner.mjs';

test('ternary benchmark preserves Track B and reports measured latency percentiles and speedup', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'ternary-repro-'));
  try {
    const jsonPath = path.join(tmp, 'result.json');
    const result = await runTernaryBenchmark([
      '--synthetic', '--track=b', '--queries=8', '--workers=1', '--gammas=0.5', '--m-list=100', '--precond=both', '--out', jsonPath,
    ]);
    assert.deepEqual(JSON.parse(fs.readFileSync(jsonPath, 'utf8')), result);
    const track = result.results[0].tracks.trackB;
    assert.equal(track.leaveWindowRadius, 2);
    assert.equal(track.queryCount, 8);
    assert.ok(track.grid[0].oneTritRaw[0].recall100.mean > 0);
    assert.equal(Object.keys(track.latency).length, 6);
    for (const latency of Object.values(track.latency)) {
      assert.equal(latency.samples, 8);
      for (const field of ['stage0Ms', 'stage1Ms', 'e2eMs', 'floatScanMs']) {
        const row = latency[field];
        assert.ok(row.p50 > 0 && row.p50 <= row.p95 && row.p95 <= row.p99);
      }
      for (const p of ['p50', 'p95', 'p99']) {
        assert.ok(latency.e2eMs[p] >= latency.stage0Ms[p] && latency.e2eMs[p] >= latency.stage1Ms[p]);
        assert.equal(latency.speedup[p], latency.floatScanMs[p] / latency.e2eMs[p]);
      }
    }
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('HuanQi compares ten tool-heavy turns, measures raw bytes and round-trips every pointer', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'huanqi-repro-'));
  try {
    const jsonPath = path.join(tmp, 'prefix.json');
    const log = [];
    const result = await prefixReuseCli(['--json-out', jsonPath], { log: (line) => log.push(line) });
    assert.deepEqual(JSON.parse(fs.readFileSync(jsonPath, 'utf8')), result);
    assert.match(log.join('\n'), /Cross-turn prefix/);
    assert.deepEqual(await prefixReuseCli([], { log: () => {} }), result);
    const [old, current] = result.modes;
    assert.equal(old.mode, 'turn-fold');
    assert.equal(current.mode, 'cache-aware-turn-fold');
    assert.ok(current.crossTurnPrefixReuseRatio > old.crossTurnPrefixReuseRatio);
    assert.ok(old.foldCount > current.foldCount);
    for (const mode of result.modes) {
      assert.equal(mode.turns, 10);
      assert.equal(mode.requests, 30);
      assert.equal(mode.rows.filter((r) => r.crossTurn).length, 9);
      assert.deepEqual(mode.ptrRoundTrip, { verified: 20, total: 20, retentionRate: 1 });
      assert.equal(mode.rows.reduce((sum, r) => sum + r.newFolds, 0), mode.foldCount);
      for (const row of mode.rows.slice(1)) {
        assert.equal(row.prefixReuseRatio, row.prefixBytes / row.previousRequestBytes);
        assert.equal(row.estimatedCacheHitRatio, row.prefixBytes / row.requestBytes);
      }
    }
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('Golden reports the full 1x/10x/30x curve, tags synthetic scores and compares the same embedder', async () => {
  const warnings = [];
  // This test compares the same embedding budget and measures every call.
  const opts = parseCliArgs(['--embedder=synthetic', '--scale-curve=1,10,30', '--evidence-route=hybrid']);
  const embedder = createDeterministicEmbedder();
  const queryCalls = new Map();
  const embedQuery = embedder.embedQuery;
  embedder.embedQuery = async (text) => {
    queryCalls.set(text, (queryCalls.get(text) || 0) + 1);
    return embedQuery(text);
  };
  const report = await runBenchmark({ ...opts, embedder, warn: (warning) => warnings.push(warning) });
  assert.equal(report.totalQueries, 80);
  assert.deepEqual(report.scaleCurve.map((r) => r.scale), [1, 10, 30]);
  const base = report.scaleCurve[0].corpusDocuments;
  for (const row of report.scaleCurve) {
    assert.equal(row.corpusDocuments, base * row.scale);
    assert.equal(row.distractorDocuments, base * (row.scale - 1));
    assert.equal(row.legacy.embedder, row.hybrid.embedder);
    for (const result of [row.legacy, row.hybrid]) {
      assert.equal(result.embedder, embedder.modelId);
      for (const key of ['RecallAt5', 'MRRAt10', 'AbstainRate']) assert.ok(result[key] >= 0 && result[key] <= 1);
      assert.ok(result.P95LatencyMs > 0);
    }
  }
  assert.ok(queryCalls.size > 70 && [...queryCalls.values()].every((calls) => calls >= 6));
  assert.equal(report.productionCertified, false);
  assert.equal(report.diagnosticSyntheticEmbedder, true);
  assert.match(warnings[0], /^\x1b\[31m\[DIAGNOSTIC_SYNTHETIC_EMBEDDER\]/);
  assert.match(formatBenchmarkReport(report), /x30.*hybrid/);
  await assert.rejects(runBenchmark({ embedderMode: 'real', embedder }), /synthetic source/);
});

test('public runner pins inputs and enforces Zero-Override and measured write tiers', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'public-repro-'));
  try {
    const dataset = path.join(tmp, 'dataset.json');
    fs.writeFileSync(dataset, JSON.stringify([{ id: 1 }, { id: 2 }, { id: 3 }]), 'utf8');
    for (const [i, suite] of ['hive-memory-bench', 'LoCoMo', 'LongMemEval_S'].entries()) {
      const runner = path.join(tmp, `runner-${i}.mjs`);
      fs.writeFileSync(runner, `
        export const protocol = { suite: ${JSON.stringify(suite)}, version: 'test-1', zeroOverride: true };
        export async function evaluateItem(item, hooks) {
          if (hooks.writeTier === 'cloud_light_extract') {
            await hooks.runWriteLlm({ location: 'cloud', purpose: 'extract' }, async () => ({ extracted: item.id }));
          }
          return { id: item.id, prediction: 'ok', score: 1 };
        }
        export async function runBenchmark(request) {
          const count = request.writeTier === 'cloud_light_extract' ? 3 : 0;
          return { metrics: { recall: 0.75 }, audit: {
            writeTier: request.writeTier, datasetSha256: request.datasetSha256,
            zeroOverride: true, overrides: request.seed === 9 ? ['judge prompt'] : [],
            evaluatedCount: request.evaluations.length, writeLlmCalls: count, cloudWriteLlmCalls: count, cloudExtractionCalls: count,
          } };
        }
      `, 'utf8');
      const tier = i === 1 ? 'cloud_light_extract' : 'local_zero_llm';
      let output;
      const res = await publicRunnerCli(['--suite', suite, '--dataset', dataset, '--runner', runner, '--write-tier', tier],
        { stdout: { write: (s) => { output = JSON.parse(s); } } });
      assert.deepEqual(res, output);
      assert.equal(res.suite, suite.toLowerCase());
      assert.equal(res.writeTier, tier);
      assert.equal(res.zeroOverride, true);
      assert.equal(res.writeStage.cloudExtractionCalls, i === 1 ? 3 : 0);
      assert.match(res.datasetSha256, /^[a-f0-9]{64}$/);
      await assert.rejects(runPublicBenchmark({ suite, datasetPath: dataset, runnerPath: runner, writeTier: tier, seed: 9 }), /zero overrides/);
    }
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
