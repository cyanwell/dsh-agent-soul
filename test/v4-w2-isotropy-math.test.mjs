import test from 'node:test';
import assert from 'node:assert/strict';
import { openDatabase } from '../src/db/engine.mjs';
import {
  computeAdaptiveWhitenParams, buildIsotropyFrame, projectVector, computeZScore, needsFrameRebuild,
  ensureIsotropySchema, saveIsotropyFrame, loadActiveIsotropyFrame, activateIsotropyFrame,
} from '../src/db/echo-isotropy.mjs';

function cone(n, d, seed = 7) {
  const random = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296;
  return Array.from({ length: n }, () => {
    const x = Float32Array.from({ length: d }, () => (random() - 0.5) / Math.sqrt(d));
    x[0] = 0.86;
    x[1] = (random() - 0.5) * 1.55;
    const norm = Math.hypot(...x);
    return x.map(v => v / norm);
  });
}

function distribution(rows) {
  let mean = 0, sq = 0;
  for (let i = 0; i < rows.length; i++) {
    const x = rows[i], y = rows[(i + 17) % rows.length];
    let dot = 0;
    for (let j = 0; j < x.length; j++) dot += x[j] * y[j];
    mean += dot / rows.length;
    sq += dot ** 2 / rows.length;
  }
  return { mean, std: Math.sqrt(sq - mean ** 2) };
}

test('adaptive floors, deterministic stride, drift and degenerate frames', () => {
  assert.deepEqual(computeAdaptiveWhitenParams(376), { M: 6, eps: 0.025 });
  assert.deepEqual(computeAdaptiveWhitenParams(41731), { M: 24, eps: 0.005 });
  assert.equal(computeAdaptiveWhitenParams(1999).eps, 0.025);
  assert.equal(computeAdaptiveWhitenParams(2000).eps, 0.005);
  assert.equal(buildIsotropyFrame(cone(31, 64)), null);
  assert.equal(buildIsotropyFrame(Array(40).fill(new Float32Array([1, 0]))), null);
  const vectors = cone(376, 64);
  const frame = buildIsotropyFrame(vectors, { maxSamples: 100 });
  assert.deepEqual(frame, buildIsotropyFrame(vectors, { maxSamples: 100 }));
  assert.equal(frame.sampleCount, 100);
  assert.equal(frame.whitenK, 6);
  assert.equal(needsFrameRebuild(frame, 470, frame.mu), false);
  assert.equal(needsFrameRebuild(frame, 471, frame.mu), true);
  assert.equal(needsFrameRebuild(frame, 376, new Float32Array(64)), true);
  for (const invalid of [{ whitenK: 0 }, { eigvecs: [] }, { whitenEps: 0 }]) {
    assert.throws(() => projectVector(vectors[0], { ...frame, ...invalid }), RangeError);
  }
});

test('narrow cone contracts, projection agrees with the damped formula', () => {
  const rows = cone(2400, 512);
  const before = distribution(rows);
  const copy = rows[0].slice();
  const f = buildIsotropyFrame(rows);
  const after = distribution(rows.map(row => projectVector(row, f)));
  assert.ok(before.mean > 0.65 && Math.abs(after.mean) < 0.05);
  assert.ok(after.std < before.std * 0.8, JSON.stringify({ before, after }));
  assert.ok(Math.abs(f.noiseMean) < 0.05 && f.noiseStd >= 1e-4);
  assert.equal(computeZScore(f.noiseMean, f), 0);
  const x = Float64Array.from(copy, (v, i) => v - f.mu[i]);
  const expected = x.slice();
  for (const [k, u] of f.eigvecs.entries()) {
    const dot = x.reduce((s, v, i) => s + v * u[i], 0);
    const alpha = Math.sqrt(f.whitenEps / (f.eigvals[k] + f.whitenEps)) - 1;
    for (let j = 0; j < u.length; j++) expected[j] += alpha * dot * u[j];
  }
  const norm = Math.hypot(...expected);
  const out = new Float32Array(512);
  assert.equal(projectVector(rows[0], f, out), out);
  assert.ok(out.every((v, i) => Math.abs(v - expected[i] / norm) < 1e-6));
  assert.deepEqual(rows[0], copy);
});

test('independent 512d and 1024d histories with atomic activation and rollback', t => {
  const db = openDatabase(':memory:');
  t.after(() => db.close());
  ensureIsotropySchema(db);
  ensureIsotropySchema(db);
  const make = (dim, seed) => buildIsotropyFrame(cone(64, dim, seed), { modelKey: 'model-' + dim, source: 'a' });
  const first = make(512, 1), second = make(512, 2), large = make(1024, 3);
  const load = dim => loadActiveIsotropyFrame(db, 'a', 'model-' + dim, dim);
  saveIsotropyFrame(db, first);
  saveIsotropyFrame(db, large);
  saveIsotropyFrame(db, second, { activate: false });
  assert.deepEqual(load(512), first);
  activateIsotropyFrame(db, second.frameId);
  assert.deepEqual(load(512), second);
  assert.throws(() => activateIsotropyFrame(db, 'missing'));
  assert.deepEqual(load(512), second);
  activateIsotropyFrame(db, first.frameId);
  assert.deepEqual(load(512), first);
  assert.deepEqual(load(1024), large);
  assert.equal(loadActiveIsotropyFrame(db, 'b', first.modelKey, 512), null);
});
