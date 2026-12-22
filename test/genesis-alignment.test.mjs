import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { openMetaStore } from '../src/db/index.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { DEFAULT_ECHO_GENOME, GENOME_BOUNDS, validateAndClampGenome } from '../src/db/echo-evolution.mjs';
import {
  assertSafeParameterSpecs, createHoldoutSealLedger, ECHO_RSI_PARAMETER_SPECS,
  RSI_PARAMETER_SPECS, runEchoGenomeRsiSearch, validateCandidateParams, canonicalJson, sha256Hex,
} from '../src/memory/echo-offline-rsi.mjs';

test('ECHO search bounds survive runtime normalization and cannot be widened', () => {
  const specs = ECHO_RSI_PARAMETER_SPECS;
  const { min, max } = GENOME_BOUNDS.rrfK;
  for (const rrfK of [min, max, DEFAULT_ECHO_GENOME.rrfK]) {
    const params = validateCandidateParams({ rrfK }, specs);
    assert.equal(validateAndClampGenome(params).rrfK, rrfK);
  }
  for (const rrfK of [min - 1, max + 1, min + 0.5]) {
    assert.throws(() => validateCandidateParams({ rrfK }, specs), { code: 'PARAM_OUT_OF_RANGE' });
    assert.throws(() => assertSafeParameterSpecs({ rrfK: { type: 'discrete', values: [rrfK] } }));
  }
  assert.throws(() => assertSafeParameterSpecs({ rrfK: { ...specs.rrfK, max: 120 } }));
});

test('reject silent fallback and research-only dimensions before evaluation', async () => {
  const evaluator = () => assert.fail('unexpected evaluation');
  for (const baselineGenome of [{ rrfK: 60 }, { ...DEFAULT_ECHO_GENOME, rrfK: 101 },
    { ...DEFAULT_ECHO_GENOME, cragMinGap: 0.08 }]) {
    await assert.rejects(runEchoGenomeRsiSearch({ evaluator, baselineGenome }), { code: 'ECHO_BASELINE_MISMATCH' });
  }
  await assert.rejects(runEchoGenomeRsiSearch({ evaluator, parameterSpecs: RSI_PARAMETER_SPECS }),
    { code: 'ECHO_PARAM_MISMATCH' });
});

test('all splits retain the complete baseline and expose only the tested winner', async t => {
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'genesis-align-'));
  t.after(() => fs.rmSync(dataDir, { recursive: true, force: true }));
  const baselineGenome = structuredClone(DEFAULT_ECHO_GENOME);
  baselineGenome.rrfK = 73;
  baselineGenome.negationBoost = 1.42;
  const original = structuredClone(baselineGenome);
  const hashes = new Map();
  const gateOptions = { minEffect: 0.01 };
  const dataset = Array.from({ length: 480 }, (_, i) => ({ id: String(i), clusterId: 'c' + i }));
  const result = await runEchoGenomeRsiSearch({
    baselineGenome, holdoutLedger: createHoldoutSealLedger({ dataDir }),
    dataset, gateOptions,
    evaluator(genome, items, meta) {
      assert.deepEqual(genome, validateAndClampGenome(genome));
      assert.deepEqual({ ...genome, rrfK: 73 }, original);
      assert.equal(meta.genomeHash, sha256Hex(canonicalJson(genome)));
      assert.ok(Object.isFrozen(genome.intentWeights.semantic));
      if (meta.isBaseline) assert.equal(genome.rrfK, 73);
      const seen = hashes.get(meta.genomeHash) ?? new Set();
      seen.add(meta.split);
      hashes.set(meta.genomeHash, seen);
      const accuracy = genome.rrfK === 73 ? 0.1 : 0.95;
      const clusterScores = Object.fromEntries(items.map(x => [x.clusterId, accuracy]));
      if (meta.split === 'lockedHoldout') {
        assert.ok(items.length && items.every(item => item.clusterId === 'c' + item.id));
        if (meta.isBaseline) items.splice(0);
      }
      return { clusterScores,
        metrics: { accuracy, provenance: 1, tokens: 100, latencyMs: 10 } };
    },
  });
  assert.equal(result.promotedGenome, null);
  assert.ok(result.selectedCandidate);
  baselineGenome.negationBoost = 1.1;
  gateOptions.minEffect = 1;
  for (const item of dataset) item.id = 'replaced';
  assert.throws(() => { result.baselineParams.rrfK = 39; }, TypeError);
  await result.unsealHoldoutOnce();
  assert.equal(result.promoted, true);
  assert.equal(result.promotedGenome.rrfK, result.selectedCandidate.params.rrfK);
  const store = openMetaStore({ path: path.join(dataDir, 'meta.sqlite'), mode: 'readwrite' });
  try {
    store.migrate();
    const search = await echoHybridSearch(store.db, 'GENESIS_ALIGNMENT', {
      echoSourceId: 'alignment', genome: result.promotedGenome,
    });
    assert.equal(search.weights.rrfK, result.selectedCandidate.params.rrfK);
  } finally {
    store.close();
  }
  assert.deepEqual([...hashes.get(sha256Hex(canonicalJson(result.promotedGenome)))],
    ['dev', 'val', 'lockedHoldout']);
});
