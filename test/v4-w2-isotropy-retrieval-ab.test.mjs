import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import path from 'node:path';
import { registerEchoVectorModel } from '../src/db/index.mjs';
import { openVectorsStore, upsertWindowVectors } from '../src/db/vectors-store.mjs';
import { searchWindowVectors, searchWindowVectorsAsync } from '../src/db/echo-window-search.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { loadWindowMatrix, projectedWindowMatrix, clearVectorCacheAll } from '../src/db/echo-vector-cache.mjs';
import { buildIsotropyFrame, projectVector, saveIsotropyFrame, activateIsotropyFrame } from '../src/db/echo-isotropy.mjs';
import { separation } from '../tools/bench-isotropy-ab.mjs';
import { buildBenchmarkEnv, createDeterministicEmbedder } from '../tools/echo-golden-benchmark.mjs';

const sha = x => createHash('sha256').update(x).digest('hex');
const dot = (a, b) => a.reduce((s, x, i) => s + x * b[i], 0);
const unit = a => {
  const norm = Math.sqrt(dot(a, a));
  return a.map(v => v / norm);
};

function generator(seed, dim) {
  const rand = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296;
  return (topic = null) => {
    const x = Float32Array.from({ length: dim }, () => (rand() - 0.5) / Math.sqrt(dim));
    x[0] = 0.94;
    x[1] = 1.5 * (rand() - 0.5);
    if (topic) for (let j = 2; j < dim; j++) x[j] += topic[j];
    return unit(x);
  };
}

test('independent nuisance direction obscures positive queries in the raw cone', t => {
  const next = generator(456, 128);
  const rows = Array.from({ length: 512 }, () => next());
  const pos = rows.slice(0, 128).map(x => next(x));
  const neg = Array.from({ length: 128 }, () => next());
  const f = buildIsotropyFrame(rows);
  function measure(transform) {
    const docs = rows.map(transform);
    const best = q => {
      const v = transform(q);
      return Math.max(...docs.map(doc => dot(v, doc)));
    };
    return separation(pos.map(best), neg.map(best));
  }
  const raw = measure(x => x);
  const center = measure(x => unit(x.map((v, j) => v - f.mu[j])));
  const soft = measure(x => projectVector(x, f));
  t.diagnostic(JSON.stringify({ raw, center, soft }));
  assert.ok(soft.rocAuc > raw.rocAuc + 0.1 && soft.rocAuc >= center.rocAuc);
  assert.ok(soft.cohenD > raw.cohenD + 0.5 && soft.cohenD >= center.cohenD);
});

for (const split of [false, true]) {
  test('frame-consistent float retrieval and immutable BLOBs in ' + (split ? 'vectors' : 'meta'), async t => {
    const source = 'echo-golden-bench-src';
    const dim = 64;
    const next = generator(209, dim);
    const vectors = Array.from({ length: 49 }, () => next());
    const words = vectors.map((_, i) => ({ id: String(i), sessionId: 'cone', seq: i + 1,
      t: '2026-10-01T00:00:00Z', text: '几何验证样本编号 ' + i }));
    const env = await buildBenchmarkEnv({ corpus: { words } }, createDeterministicEmbedder());
    const external = split ? openVectorsStore(path.join(env.tmpDir, 'vectors.sqlite')) : null;
    t.after(() => { clearVectorCacheAll(); external?.close(); env.cleanup(); });
    const db = env.db, target = external?.db ?? db;
    const spec = { ...createDeterministicEmbedder(dim).modelSpec, preprocessSpec: '{"granularity":"sentence-window"}' };
    const { modelKey } = registerEchoVectorModel(db, spec, split ? { vectorDb: target } : { preferMetaOnly: true });
    const opts = { echoSourceId: source, modelKey, limit: 10, preferMetaOnly: !split, vectorDb: external?.db };
    function add(i) {
      const text = words[i].text;
      const hash = sha(source + '|' + i + '|' + text);
      if (split) {
        upsertWindowVectors(target, [{ echoSourceId: source, wordOrd: i, windowOrd: 0, modelKey,
          charStart: 0, charEnd: text.length, windowTextSha256: sha(text), sourceContentHash: hash,
          vectorDimension: dim, vector: vectors[i] }]);
      } else {
        target.prepare(`INSERT INTO echo_word_windows
          (echo_source_id, word_ord, window_ord, model_key, char_start, char_end, window_text_sha256,
           source_content_hash, vector_dimension, vector_blob, vector_sha256, created_at)
          VALUES (?, ?, 0, ?, 0, ?, ?, ?, ?, ?, ?, ?)`)
          .run(source, i, modelKey, text.length, sha(text), hash, dim, vectors[i], sha(vectors[i]), words[i].t);
      }
    }
    const blobs = () => target.prepare('SELECT vector_blob FROM echo_word_windows WHERE word_ord < 48 ORDER BY word_ord').all();
    const q = vectors[48];
    const first = buildIsotropyFrame(vectors.slice(0, 48), { source, modelKey });
    for (let i = 0; i < 31; i++) add(i);
    assert.equal(searchWindowVectors(db, q, { ...opts, isotropyFrame: first }).geometry.mode, 'raw');
    for (let i = 31; i < 48; i++) add(i);
    const original = blobs();
    const raw = searchWindowVectors(db, q, opts);
    assert.equal(raw.geometry.mode, 'raw');
    assert.equal(raw.results[0].score, raw.results[0].rawScore);
    assert.equal(raw.results[0].zScore, null);
    saveIsotropyFrame(target, first);
    const check = (res, f) => {
      assert.equal(res.geometry.mode, 'softwhite');
      assert.equal(res.geometry.frameId, f.frameId);
      assert.equal(res.results.length, 10);
      const qp = projectVector(q, f);
      for (const hit of res.results) {
        const x = vectors[hit.wordOrd];
        const exact = dot(qp, projectVector(x, f));
        assert.ok(Math.abs(hit.score - exact) < 1e-5);
        assert.ok(Math.abs(hit.rawScore - dot(q, x)) < 1e-5);
        assert.ok(Math.abs(hit.zScore - (exact - f.noiseMean) / f.noiseStd) < 1e-4);
      }
    };
    check(searchWindowVectors(db, q, opts), first);
    check(await searchWindowVectorsAsync(db, q, opts), first);
    assert.deepEqual(searchWindowVectors(db, q, { ...opts, useIsotropy: false }).results, raw.results);
    if (!split) {
      const m = loadWindowMatrix(db, source, modelKey);
      const view = projectedWindowMatrix(m, first);
      assert.notEqual(view.flat.buffer, m.flat.buffer);
      assert.equal(projectedWindowMatrix(m, first), view);
    }
    const worker = () => echoHybridSearch(db, words[0].text, { ...opts, offload: true, queryVector: q });
    const result = await worker();
    assert.equal(result.geometry?.frameId, first.frameId, JSON.stringify(result.channels));
    assert.equal(result.crag.locks.geometryMode, 'softwhite');
    const second = buildIsotropyFrame(vectors.slice(8, 48), { source, modelKey });
    saveIsotropyFrame(target, second);
    check(searchWindowVectors(db, q, opts), second);
    assert.equal((await worker()).geometry.frameId, second.frameId);
    activateIsotropyFrame(target, first.frameId);
    check(searchWindowVectors(db, q, opts), first);
    add(48);
    const appended = searchWindowVectors(db, q, opts);
    check(appended, first);
    assert.equal(appended.results[0].wordOrd, 48);
    assert.deepEqual(blobs(), original);
  });
}
