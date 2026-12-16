import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import { openDatabase } from '../src/db/engine.mjs';
import { openMetaStore, registerEchoVectorModel } from '../src/db/index.mjs';
import {
  buildIsotropyFrame,
  projectVector,
  ensureIsotropySchema,
  saveIsotropyFrame,
  loadActiveIsotropyFrame,
} from '../src/db/echo-isotropy.mjs';
import {
  clearVectorCacheAll,
  loadWindowMatrix,
  projectedWindowMatrix,
  lookupProjectedWindowVector,
} from '../src/db/echo-vector-cache.mjs';
import { searchWindowVectors } from '../src/db/echo-window-search.mjs';
import {
  quantizeToBalancedTernary,
  normalizedTernaryCosine,
  ternaryStreamingTopK,
  projectUnitSoftWhiteDirection,
  calibratedDirectionGate,
  buildRelationalKernel,
  iterateRelationalActivation,
  selfDrivingRelationalRerank,
  pacBayesPairedUpperBound,
} from '../src/db/echo-math-kernel.mjs';
import { linearizeExactSupersessionOrder } from '../src/db/echo-signed-rerank.mjs';
import { packMemoryCandidatesForContext } from '../src/agent/context-manager.mjs';

const sha256 = (data) => createHash('sha256').update(data).digest('hex');

function makeConeVectors(n, d, seed = 42, scale = 1) {
  let s = seed >>> 0;
  const rng = () => (s = (Math.imul(s, 1664525) + 1013904223) >>> 0) / 4294967296;
  return Array.from({ length: n }, () => {
    const v = new Float32Array(d);
    for (let i = 0; i < d; i += 1) v[i] = (rng() - 0.5) / Math.sqrt(d);
    v[0] = 0.85;
    v[1] = (rng() - 0.5) * 1.4;
    const norm = Math.hypot(...v);
    for (let i = 0; i < d; i += 1) v[i] = (v[i] / norm) * scale;
    return v;
  });
}

test('1. Scale invariance counterexample (100x scaling) & legacy inputNormalized=false compatibility', () => {
  const dim = 64;
  const corpus = makeConeVectors(96, dim, 11);
  const frameNorm = buildIsotropyFrame(corpus, { source: 's1', modelKey: 'm1', inputNormalized: true });
  const frameLegacy = buildIsotropyFrame(corpus, { source: 's1', modelKey: 'm1', inputNormalized: false });

  assert.equal(frameNorm.inputNormalized, true);
  assert.equal(frameLegacy.inputNormalized, false);
  assert.notEqual(frameNorm.frameId, frameLegacy.frameId);
  assert.notEqual(frameNorm.frameContentHash, frameLegacy.frameContentHash);

  const v = corpus[0].slice();
  const v100f64 = Float64Array.from(v, (x) => x * 100);
  const v100 = Float32Array.from(v, (x) => x * 100);

  // projectUnitSoftWhiteDirection is strictly invariant under positive scaling (100x)
  const d1 = projectUnitSoftWhiteDirection(v, frameNorm);
  const d100f64 = projectUnitSoftWhiteDirection(v100f64, frameNorm);
  const d100 = projectUnitSoftWhiteDirection(v100, frameNorm);
  assert.ok(d1 && d100f64 && d100);
  for (let i = 0; i < dim; i += 1) {
    assert.ok(Math.abs(d1[i] - d100f64[i]) < 1e-12, `f64 dim ${i} differed: ${d1[i]} vs ${d100f64[i]}`);
    assert.ok(Math.abs(d1[i] - d100[i]) < 1e-6, `f32 dim ${i} differed: ${d1[i]} vs ${d100[i]}`);
  }

  // projectVector with inputNormalized=true is also invariant under 100x scaling
  const p1 = projectVector(v, frameNorm);
  const p100 = projectVector(v100, frameNorm);
  for (let i = 0; i < dim; i += 1) {
    assert.ok(Math.abs(p1[i] - p100[i]) < 1e-6);
  }

  // Legacy frame (inputNormalized=false) preserves exact legacy unnormalized affine subtraction behavior
  const leg1 = projectVector(v, frameLegacy);
  const leg100 = projectVector(v100, frameLegacy);
  let maxDiffLegacy = 0;
  for (let i = 0; i < dim; i += 1) maxDiffLegacy = Math.max(maxDiffLegacy, Math.abs(leg1[i] - leg100[i]));
  assert.ok(maxDiffLegacy > 0.01, 'legacy frame should keep unnormalized affine behavior for 100x vector');

  // Zero and non-finite vectors are safely rejected
  assert.equal(projectUnitSoftWhiteDirection(new Float32Array(dim), frameNorm), null);
  const nanVec = v.slice();
  nanVec[0] = NaN;
  assert.equal(projectUnitSoftWhiteDirection(nanVec, frameNorm), null);
});

test('2. Dual noise calibration persistence & read-only compatibility with legacy schema lacking 3 columns', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v43-iso-'));
  const dbPath = path.join(dir, 'iso.sqlite');
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));

  const dim = 64;
  const corpus = makeConeVectors(80, dim, 99);
  const frame = buildIsotropyFrame(corpus, { source: 'src-a', modelKey: 'mk-64' });
  assert.equal(frame.inputNormalized, true);
  assert.ok(Number.isFinite(frame.dirNoiseMean));
  assert.ok(Number.isFinite(frame.dirNoiseStd) && frame.dirNoiseStd >= 1e-4);

  // Persist and reload on modern schema
  const rw = openDatabase(dbPath);
  ensureIsotropySchema(rw);
  saveIsotropyFrame(rw, frame);
  const loaded = loadActiveIsotropyFrame(rw, 'src-a', 'mk-64', dim);
  assert.deepEqual(loaded, frame);
  rw.close();

  // Construct a pre-v4.3 legacy table WITHOUT input_normalized, dir_noise_mean, dir_noise_std
  const legacyPath = path.join(dir, 'legacy.sqlite');
  const legacyRw = openDatabase(legacyPath);
  legacyRw.exec(`
    CREATE TABLE echo_isotropy_frames (
      frame_id TEXT PRIMARY KEY, model_key TEXT NOT NULL, source TEXT NOT NULL, dim INTEGER NOT NULL,
      whiten_k INTEGER NOT NULL, whiten_eps REAL NOT NULL,
      noise_mean REAL NOT NULL, noise_std REAL NOT NULL,
      sample_count INTEGER NOT NULL, corpus_count INTEGER NOT NULL, corpus_fingerprint TEXT NOT NULL,
      mu_blob BLOB NOT NULL, eigvals_json TEXT NOT NULL, eigvecs_blob BLOB NOT NULL,
      is_active INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
    );
  `);
  const legacyFrame = buildIsotropyFrame(corpus, { source: 'legacy-src', modelKey: 'mk-64', inputNormalized: false });
  const axes = new Float32Array(legacyFrame.whitenK * dim);
  legacyFrame.eigvecs.forEach((u, i) => axes.set(u, i * dim));
  legacyRw.prepare(`
    INSERT INTO echo_isotropy_frames
      (frame_id, model_key, source, dim, whiten_k, whiten_eps, noise_mean, noise_std,
       sample_count, corpus_count, corpus_fingerprint, mu_blob, eigvals_json, eigvecs_blob, is_active)
    VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,1)
  `).run(
    legacyFrame.frameId, legacyFrame.modelKey, legacyFrame.source, dim,
    legacyFrame.whitenK, legacyFrame.whitenEps, legacyFrame.noiseMean, legacyFrame.noiseStd,
    legacyFrame.sampleCount, legacyFrame.corpusCount, legacyFrame.corpusFingerprint,
    legacyFrame.mu, JSON.stringify(legacyFrame.eigvals), axes,
  );
  legacyRw.close();

  // Read-only connection MUST NOT run DDL and MUST map missing columns cleanly
  const legacyRo = openDatabase(legacyPath, { readOnly: true });
  try {
    const roLoaded = loadActiveIsotropyFrame(legacyRo, 'legacy-src', 'mk-64', dim);
    assert.ok(roLoaded);
    assert.equal(roLoaded.inputNormalized, false);
    assert.equal(roLoaded.dirNoiseMean, null);
    assert.equal(roLoaded.dirNoiseStd, null);
  } finally {
    legacyRo.close();
  }

  // Write-path ensureIsotropySchema idempotently adds the 3 missing columns
  const legacyMig = openDatabase(legacyPath);
  try {
    ensureIsotropySchema(legacyMig);
    ensureIsotropySchema(legacyMig);
    const cols = new Set(legacyMig.prepare('PRAGMA table_info(echo_isotropy_frames)').all().map((c) => c.name));
    assert.ok(cols.has('input_normalized'));
    assert.ok(cols.has('dir_noise_mean'));
    assert.ok(cols.has('dir_noise_std'));
  } finally {
    legacyMig.close();
  }
});

test('3. Independent calibrated Z-gate zeros low-similarity edges with zero 0.5 floor', () => {
  const stats = { mean: 0.1, std: 0.1, tau: 1.5, beta: 2.0 };
  // Below threshold (z = 0, z = 1.5) MUST be strictly 0 — never 0.5!
  const gLow = calibratedDirectionGate(0.1, stats);
  const gBoundary = calibratedDirectionGate(0.25, stats);
  const gNeg = calibratedDirectionGate(-0.5, stats);
  assert.equal(gLow.value, 0);
  assert.equal(gLow.passed, false);
  assert.equal(gBoundary.value, 0);
  assert.equal(gNeg.value, 0);

  // Above threshold rises smoothly and monotonically in (0.5, 1)
  const gAbove1 = calibratedDirectionGate(0.30, stats);
  const gAbove2 = calibratedDirectionGate(0.50, stats);
  assert.equal(gAbove1.passed, true);
  assert.ok(gAbove1.value > 0 && gAbove1.value < gAbove2.value && gAbove2.value <= 1);

  // Invalid inputs safely return 0 (no NaN)
  assert.equal(calibratedDirectionGate(NaN, stats).value, 0);
  assert.equal(calibratedDirectionGate(0.9, { mean: 0, std: 0, tau: 1, beta: 2 }).value, 0);
});

test('4. Banach contraction rho < 1, certified error bound on positive cycle, source dedup & selfDrivingRelationalRerank', () => {
  // Construct a 2-node positive cycle (RFC 1.2 divergence counterexample under naive iteration)
  const e1 = new Float32Array([1, 0, 0, 0]);
  const e2 = new Float32Array([0.85, 0.52678, 0, 0]);
  const e3 = new Float32Array([0.80, 0.60, 0, 0]);
  const eOrth = new Float32Array([0, 0, 1, 0]);

  const candidates = [
    { id: 'c0', sourceId: 's', vector: e1, score: 0.85, evidenceScore: 0.85, activation: 0.85 },
    { id: 'c1', sourceId: 's', vector: e2, score: 0.60, evidenceScore: 0.60, activation: 0.60 },
    { id: 'c2', sourceId: 's', vector: e3, score: 0.0, evidenceScore: 0.0, activation: 0.0 },
    { id: 'orth', sourceId: 's', vector: eOrth, score: 0.50, evidenceScore: 0.50, activation: 0.50 },
  ];
  const edges = [
    { fromId: 'c0', toId: 'c1', confidence: 0.95, sourceId: 's' },
    { fromId: 'c1', toId: 'c0', confidence: 0.95, sourceId: 's' },
    { fromId: 'c1', toId: 'c2', confidence: 0.90, sourceId: 's' },
    { fromId: 'c0', toId: 'orth', confidence: 0.95, sourceId: 's' },
  ];

  const kernel = buildRelationalKernel(candidates, e1, edges, {
    kappaIn: 0.35,
    kappaOut: 0.35,
    implicitStats: { mean: 0.0, std: 0.15, tau: 1.5, beta: 2.0 },
    directionStats: { mean: 0.0, std: 0.15, tau: 1.5, beta: 2.0 },
  });

  assert.ok(kernel.actualKappaIn <= 0.35 + 1e-12);
  assert.ok(kernel.actualKappaOut <= 0.35 + 1e-12);
  // Orthogonal node must NOT receive fake 0.5-floor positive edge
  assert.equal(kernel.incoming[3].size, 0);

  const w0 = [0.85, 0.60, 0.0, 0.50];
  const iter3 = iterateRelationalActivation(w0, kernel, { p: 2, eta: 0.60, relaxation: 1.0, maxHops: 3, tolerance: 0.02 });
  const iterRef = iterateRelationalActivation(w0, kernel, { p: 2, eta: 0.60, relaxation: 1.0, maxHops: 60, tolerance: 1e-12 });

  assert.ok(iter3.rho >= 0 && iter3.rho < 1, `rho must be in [0, 1), got ${iter3.rho}`);
  let empiricalErr = 0;
  for (let i = 0; i < w0.length; i += 1) {
    empiricalErr = Math.max(empiricalErr, Math.abs(iter3.activations[i] - iterRef.activations[i]));
  }
  assert.ok(
    empiricalErr <= iter3.certifiedErrorBound + 1e-12,
    `empirical error ${empiricalErr} exceeded certified bound ${iter3.certifiedErrorBound}`,
  );
  // c2 was pulled up purely via relational support
  assert.ok(iter3.activations[2] > 0);
  // orth stayed untouched at 0.50
  assert.equal(iter3.activations[3], 0.50);

  // Source deduplication test: two duplicate windows from same clueGroup must collapse into one
  const dupCands = [
    { id: 'dup-a', sourceId: 's', clueGroup: 'doc-1', vector: e1, activation: 0.9 },
    { id: 'dup-b', sourceId: 's', clueGroup: 'doc-1', vector: e1, activation: 0.9 },
    { id: 'target', sourceId: 's', clueGroup: 'doc-2', vector: e2, activation: 0.0 },
  ];
  const dupKernel = buildRelationalKernel(dupCands, e1, [], {
    implicitStats: { mean: 0, std: 0.15, tau: 1.0, beta: 2.0 },
  });
  assert.ok(dupKernel.dedupedEdges >= 1, 'duplicate windows from same clueGroup should be deduplicated');
  assert.equal(dupKernel.incoming[2].size, 1);

  // Full orchestrator: preserves evidenceScore, distinguishes direct vs relational_support, terminal supersede
  const now = Date.now();
  const rerank = selfDrivingRelationalRerank({
    queryVec: e1,
    candidates,
    edges,
    supersedes: [{ sourceId: 's', newId: 'c1', oldId: 'c0', confidence: 0.9, recordedAtMs: now - 1000 }],
    opts: {
      validAtMs: now,
      knownAtMs: now,
      implicitStats: { mean: 0.0, std: 0.15, tau: 1.5, beta: 2.0 },
      directionStats: { mean: 0.0, std: 0.15, tau: 1.5, beta: 2.0 },
    },
  });

  assert.equal(rerank.status, 'ok');
  assert.equal(rerank.diagnostics.cycleBroken, false);
  assert.ok(rerank.diagnostics.rho < 1);
  const byId = new Map(rerank.ranked.map((r, pos) => [r.id, { ...r, pos }]));
  // Original evidenceScore strictly untouched
  assert.equal(byId.get('c0').evidenceScore, 0.85);
  assert.equal(byId.get('c1').evidenceScore, 0.60);
  assert.equal(byId.get('c2').evidenceScore, 0.0);
  assert.equal(byId.get('orth').evidenceScore, 0.50);
  // Role distinction
  assert.equal(byId.get('c0').retrievalRole, 'direct');
  assert.equal(byId.get('c2').retrievalRole, 'relational_support');
  // Exact supersession puts c1 strictly ahead of c0 without touching orth
  assert.ok(byId.get('c1').pos < byId.get('c0').pos);
  assert.equal(byId.get('orth').terminalPenalty, 1);
});

test('5. Kahn exact supersession topological linearization, same-source isolation, and cycle fallback', () => {
  const cands = [
    { id: 'old-fact', echoSourceId: 'src-1', rankScore: 0.95, evidenceScore: 0.95 },
    { id: 'new-fact', echoSourceId: 'src-1', rankScore: 0.25, evidenceScore: 0.25 },
    { id: 'sibling-topic', echoSourceId: 'src-1', rankScore: 0.80, evidenceScore: 0.80 },
    { id: 'other-src-old', echoSourceId: 'src-2', rankScore: 0.90, evidenceScore: 0.90 },
  ];

  // Exact same-source supersede + rejected cross-source & positive topic edges
  const res = linearizeExactSupersessionOrder(cands, [
    { newId: 'new-fact', oldId: 'old-fact', sourceId: 'src-1', kind: 'supersedes' },
    { newId: 'new-fact', oldId: 'other-src-old', sourceId: 'src-1', kind: 'supersedes' }, // cross-source -> ignored
    { fromIdx: 1, toIdx: 2, polarity: 1, kind: 'topic' }, // positive edge -> ignored
  ]);

  assert.equal(res.cycleBroken, false);
  assert.equal(res.stats.appliedEdgeCount, 1);
  assert.equal(res.stats.skippedCrossSource, 1);
  assert.equal(res.stats.skippedNonSupersede, 1);

  const ids = res.items.map((x) => x.id);
  assert.ok(ids.indexOf('new-fact') < ids.indexOf('old-fact'), `expected new-fact before old-fact, got ${ids}`);
  // Unrelated same-topic positive memory keeps its high rank undisturbed
  assert.equal(ids[0], 'other-src-old');
  assert.equal(ids[1], 'sibling-topic');
  assert.equal(res.items.find((x) => x.id === 'sibling-topic').rankScore, 0.80);

  // Cycle detection degrades safely back to rankScore descending with cycleBroken: true
  const cyc = linearizeExactSupersessionOrder(cands, [
    { newId: 'new-fact', oldId: 'old-fact', sourceId: 'src-1', kind: 'supersedes' },
    { newId: 'old-fact', oldId: 'new-fact', sourceId: 'src-1', kind: 'supersedes' },
  ]);
  assert.equal(cyc.cycleBroken, true);
  assert.deepEqual(cyc.items.map((x) => x.id), ['old-fact', 'other-src-old', 'sibling-topic', 'new-fact']);
});

test('6. pacBayesPairedUpperBound monotonicity, bounds, and edge validation', () => {
  const empty = pacBayesPairedUpperBound([]);
  assert.equal(empty.valid, false);
  assert.equal(empty.upperBound, 1);
  assert.equal(empty.nonInferior, false);

  const allWinSmall = pacBayesPairedUpperBound(new Array(20).fill(-1), { hypothesisCount: 5, delta: 0.05 });
  const allWinLarge = pacBayesPairedUpperBound(new Array(200).fill(-1), { hypothesisCount: 5, delta: 0.05 });
  const tieLarge = pacBayesPairedUpperBound(new Array(200).fill(0), { hypothesisCount: 5, delta: 0.05 });
  const slightlyWorse = pacBayesPairedUpperBound(new Array(200).fill(0.25), { hypothesisCount: 5, delta: 0.05 });
  const allLose = pacBayesPairedUpperBound(new Array(50).fill(1), { hypothesisCount: 5, delta: 0.05 });

  assert.equal(allWinLarge.valid, true);
  assert.equal(allWinLarge.nonInferior, true);
  assert.ok(allWinLarge.upperBound < allWinSmall.upperBound, 'larger N must tighten bound');
  assert.ok(allWinLarge.upperBound < tieLarge.upperBound);
  assert.ok(tieLarge.upperBound < slightlyWorse.upperBound);
  assert.ok(slightlyWorse.upperBound <= allLose.upperBound);
  assert.equal(allLose.upperBound, 1);
  assert.equal(allLose.nonInferior, false);

  assert.throws(() => pacBayesPairedUpperBound([1.5]), RangeError);
  assert.throws(() => pacBayesPairedUpperBound([-1.1]), RangeError);
  assert.throws(() => pacBayesPairedUpperBound([NaN]), RangeError);
});

test('7. Normalized ternary cosine, streaming Top-K, isDialogue window filtering, and zero-reprojection lookup', (t) => {
  // Normalized ternary cosine prevents dense-vector bias and returns 0 on zero non-zero counts
  const q = new Int8Array([1, 1, 0, 0, 0, 0, 0, 0]);
  const sparseMatch = new Int8Array([1, 1, 0, 0, 0, 0, 0, 0]);       // cos = 2 / sqrt(2*2) = 1.0
  const denseNoisy = new Int8Array([1, 1, 1, 1, 1, 1, 1, 1]);        // cos = 2 / sqrt(2*8) = 0.5
  const zeroTrits = new Int8Array([0, 0, 0, 0, 0, 0, 0, 0]);

  assert.ok(Math.abs(normalizedTernaryCosine(q, sparseMatch) - 1.0) < 1e-12);
  assert.ok(Math.abs(normalizedTernaryCosine(q, denseNoisy) - 0.5) < 1e-12);
  assert.equal(normalizedTernaryCosine(q, zeroTrits), 0);
  assert.equal(normalizedTernaryCosine(zeroTrits, sparseMatch), 0);

  // Bit-plane overload matches trit-array overload identically
  const qP = quantizeToBalancedTernary(q, { deadzone: 0.5 });
  const sP = quantizeToBalancedTernary(sparseMatch, { deadzone: 0.5 });
  const dP = quantizeToBalancedTernary(denseNoisy, { deadzone: 0.5 });
  const zP = quantizeToBalancedTernary(zeroTrits, { deadzone: 0.5 });
  assert.ok(Math.abs(normalizedTernaryCosine(qP, sP) - 1.0) < 1e-12);
  assert.ok(Math.abs(normalizedTernaryCosine(qP, dP) - 0.5) < 1e-12);
  assert.equal(normalizedTernaryCosine(qP, zP), 0);

  const streamTop = ternaryStreamingTopK(qP, [
    { id: 'dense', planes: dP },
    { id: 'zero', planes: zP },
    { id: 'sparse', planes: sP },
  ], 2);
  assert.deepEqual(streamTop.map((r) => r.id), ['sparse', 'dense']);

  // Window vector cache isDialogue mask + searchWindowVectors filtering + lookupProjectedWindowVector reuse
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v43-win-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  t.after(() => {
    clearVectorCacheAll();
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  store.migrate();
  const db = store.db;
  const sid = 'src-v43-win';
  const dim = 64;
  const now = '2026-12-16T00:00:00.000Z';
  const vectors = makeConeVectors(40, dim, 77);

  db.prepare(`
    INSERT INTO echo_index_sources
      (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
       words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES (?, '/virtual/v43', 'v4', 'log', 1, 'committed', 40, '{}', 40, 0, 40, ?, 100, ?, ?, 'test')
  `).run(sid, sha256(sid), now, now);

  const { modelKey } = registerEchoVectorModel(db, {
    modelId: 'v43-win-model',
    revision: '1',
    modelSha256: sha256('v43-win-model'),
    dimension: dim,
    maxSeqLength: 512,
    tokenizerSpec: '{}',
    preprocessSpec: '{"granularity":"sentence-window"}',
    poolingSpec: '{}',
    normalize: true,
  }, { preferMetaOnly: true });

  const insWord = db.prepare(`
    INSERT INTO echo_words
      (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class)
    VALUES (?, ?, ?, ?, 'sess-1', 'ws', ?, 1, 'v43.jsonl', 'user', 'message', ?, 0, ?, ?, ?)
  `);
  const insWin = db.prepare(`
    INSERT INTO echo_word_windows
      (echo_source_id, word_ord, window_ord, model_key, char_start, char_end, window_text_sha256,
       source_content_hash, vector_dimension, vector_blob, vector_sha256, created_at)
    VALUES (?, ?, 0, ?, 0, ?, ?, ?, ?, ?, ?, ?)
  `);

  for (let i = 0; i < vectors.length; i += 1) {
    const contentClass = i === 0 ? 'injection' : (i === 1 ? 'other' : 'dialogue');
    const txt = `window record ${i}`;
    const h = sha256(txt);
    insWord.run(sid, i, i + 1, now, i + 1, txt.length, txt, h, contentClass);
    const blob = Buffer.from(vectors[i].buffer, vectors[i].byteOffset, vectors[i].byteLength);
    insWin.run(sid, i, modelKey, txt.length, h, h, dim, blob, sha256(blob), now);
  }

  const frame = buildIsotropyFrame(vectors, { source: sid, modelKey });
  saveIsotropyFrame(db, frame);

  const raw = loadWindowMatrix(db, sid, modelKey);
  assert.ok(raw.isDialogue instanceof Uint8Array);
  assert.equal(raw.isDialogue[0], 0); // injection
  assert.equal(raw.isDialogue[1], 0); // other
  assert.equal(raw.isDialogue[2], 1); // dialogue

  // Default search skips injection/other even when querying with vectors[0]
  const filtered = searchWindowVectors(db, vectors[0], { echoSourceId: sid, modelKey, preferMetaOnly: true, limit: 5 });
  assert.equal(filtered.results.some((r) => r.wordOrd === 0 || r.wordOrd === 1), false);

  // includeNonDialogue: true returns injection window #0 as top hit
  const unfiltered = searchWindowVectors(db, vectors[0], {
    echoSourceId: sid, modelKey, preferMetaOnly: true, limit: 5, includeNonDialogue: true,
  });
  assert.equal(unfiltered.results[0].wordOrd, 0);

  // Zero-reprojection lookup matches cached projectedWindowMatrix slice bit-for-bit
  const view = projectedWindowMatrix(raw, frame);
  const lookedUp = lookupProjectedWindowVector(raw, frame, 5, 0);
  const refLookedUp = filtered._projectedRef.lookup(5, 0);
  assert.ok(lookedUp instanceof Float32Array && lookedUp.length === dim);
  assert.equal(lookedUp.buffer, view.flat.buffer, 'must return zero-copy slice from cached buffer');
  assert.deepEqual(lookedUp, refLookedUp);
  assert.equal(lookupProjectedWindowVector(raw, frame, 999, 0), null);

  // structuredClone must succeed cleanly (non-enumerable _projectedRef never leaks across worker boundary)
  const cloned = structuredClone(filtered);
  assert.equal(cloned._projectedRef, undefined);
  assert.equal(cloned.results.length, filtered.results.length);
});

test('8. packMemoryCandidatesForContext uses shallow copy with rankScore ?? score without mutating evidenceScore', () => {
  const origA = {
    id: 'a-high-evidence-low-rank',
    ptr: 'log:s1#seq=1',
    text: 'Old fact about server port 8080 that was superseded by a newer configuration change.',
    score: 0.90,
    evidenceScore: 0.90,
    rankScore: 0.10,
  };
  const origB = {
    id: 'b-relational-support',
    ptr: 'log:s1#seq=2',
    text: 'New server port 9443 confirmed via multi-hop relational support.',
    score: 0.25,
    evidenceScore: 0.25,
    rankScore: 0.95,
  };
  const snapshotA = { ...origA };
  const snapshotB = { ...origB };

  // Tight budget that can fit only one full item -> must prefer origB via rankScore=0.95
  const packed = packMemoryCandidatesForContext([origA, origB], [], {
    packerMode: 'dsb',
    budget: 55,
    envelopeTokens: 8,
  });

  assert.ok(packed && packed.ok);
  assert.deepEqual(origA, snapshotA, 'original candidate A must never be mutated in place');
  assert.deepEqual(origB, snapshotB, 'original candidate B must never be mutated in place');
  assert.equal(packed.selected.some((s) => s.id === 'b-relational-support'), true);
});
