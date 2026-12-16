// Corpus geometry is a disposable view. No writes to the vector store's source tables.
import { createHash } from 'node:crypto';

export function computeAdaptiveWhitenParams(n) {
  return { M: Math.min(24, Math.max(4, Math.floor(Math.sqrt(n) / 3))), eps: n < 2000 ? 0.025 : 0.005 };
}

function generator(seed) {
  return () => {
    seed ^= seed << 13;
    seed ^= seed >>> 17;
    seed ^= seed << 5;
    return (seed >>> 0) / 4294967296;
  };
}

function dot(x, y) {
  let s = 0;
  for (let j = 0; j < x.length; j++) s += x[j] * y[j];
  return s;
}

function orthonormalize(rows) {
  const basis = [];
  for (const x of rows) {
    for (const u of basis) {
      const c = dot(x, u);
      for (let j = 0; j < x.length; j++) x[j] -= c * u[j];
    }
    const norm = Math.sqrt(dot(x, x));
    if (norm < 1e-12) continue;
    for (let j = 0; j < x.length; j++) x[j] /= norm;
    basis.push(x);
  }
  return basis;
}

// Block power step Xᵀ(XQ), or the final small Rayleigh matrix (XQ)ᵀ(XQ).
// Four simultaneous columns reuse each load of X. Never form a d × d covariance.
function covarianceStep(rows, basis, final) {
  const d = rows[0].length;
  const m = basis.length;
  const width = (m + 3) & ~3;
  const q = basis.slice();
  while (q.length < width) q.push(new Float64Array(d));
  const out = Array.from({ length: width }, () => new Float64Array(final ? m : d));
  const coeff = new Float64Array(width);
  for (const x of rows) {
    for (let i = 0; i < width; i += 4) {
      const a = q[i], b = q[i+1], c = q[i+2], e = q[i+3];
      let s = 0, t = 0, u = 0, v = 0;
      for (let j = 0; j < d; j++) {
        const z = x[j];
        s += z * a[j]; t += z * b[j]; u += z * c[j]; v += z * e[j];
      }
      if (final) {
        coeff[i] = s; coeff[i+1] = t; coeff[i+2] = u; coeff[i+3] = v;
      } else {
        const w = out[i], y = out[i+1], h = out[i+2], f = out[i+3];
        for (let j = 0; j < d; j++) {
          const z = x[j];
          w[j] += z * s; y[j] += z * t; h[j] += z * u; f[j] += z * v;
        }
      }
    }
    if (final) {
      for (let i = 0; i < m; i++) {
        for (let j = 0; j < m; j++) out[i][j] += coeff[i] * coeff[j];
      }
    }
  }
  return out.slice(0, m);
}

// Symmetric Jacobi rotations lift the small problem's eigenvectors into the basis.
function diagonalize(a, basis) {
  const m = a.length;
  function rotate(x, y, c, s) {
    for (let j = 0; j < x.length; j++) {
      const tmp = c * x[j] - s * y[j];
      y[j] = s * x[j] + c * y[j];
      x[j] = tmp;
    }
  }
  for (let sweep = 0; sweep < 24; sweep++) {
    let changed = false;
    for (let i = 0; i < m; i++) {
      for (let j = i + 1; j < m; j++) {
        if (Math.abs(a[i][j]) < 1e-12) continue;
        changed = true;
        const phi = 0.5 * Math.atan2(2 * a[i][j], a[j][j] - a[i][i]);
        const c = Math.cos(phi), s = Math.sin(phi);
        rotate(basis[i], basis[j], c, s);
        rotate(a[i], a[j], c, s);
        for (const row of a) {
          const tmp = c * row[i] - s * row[j];
          row[j] = s * row[i] + c * row[j];
          row[i] = tmp;
        }
      }
    }
    if (!changed) break;
  }
  return basis.map((u, i) => ({ u, value: a[i][i] })).sort((x, y) => y.value - x.value);
}

function scales(values, eps) {
  return Float32Array.from(values, v => Math.sqrt(eps / (v + eps)) - 1);
}

export function buildIsotropyFrame(vectors, opts = {}) {
  const n = vectors.length;
  if (n < 32) return null;
  const dim = vectors[0].length;
  const count = Math.min(n, 12000, Math.trunc(opts.maxSamples ?? 12000));
  if (!(count >= 32) || !dim) return null;
  const { M, eps } = computeAdaptiveWhitenParams(n);
  const source = opts.source ?? opts.echoSourceId ?? '';
  const modelKey = opts.modelKey ?? '';
  const inputNormalized = opts.inputNormalized !== undefined ? Boolean(opts.inputNormalized) : true;
  const hash = createHash('sha256').update(JSON.stringify([source, modelKey, dim, n, count, inputNormalized]));
  const sum = new Float64Array(dim);
  const rows = Array.from({ length: count }, (_, i) => {
    const vec = vectors[Math.floor(i * n / count)];
    if (vec.length !== dim) throw new RangeError('Inconsistent vector dimension');
    const x = new Float32Array(vec);
    if (inputNormalized) {
      let ss = 0;
      for (let j = 0; j < dim; j++) {
        const v = x[j];
        if (!Number.isFinite(v)) throw new RangeError('Non-finite vector');
        ss += v * v;
      }
      const norm = Math.sqrt(ss);
      if (norm > 1e-12) {
        const inv = 1 / norm;
        for (let j = 0; j < dim; j++) x[j] *= inv;
      }
    }
    hash.update(x);
    for (let j = 0; j < dim; j++) sum[j] += x[j];
    return x;
  });
  const mu = Float32Array.from(sum, x => x / count);
  if (!mu.every(Number.isFinite)) throw new RangeError('Non-finite vector');
  for (const x of rows) for (let j = 0; j < dim; j++) x[j] -= mu[j];

  const rand = generator(0x517cc1b7);
  // Sparse random range finder XᵀΩ (one seeded signed bucket per row).
  let basis = Array.from({ length: Math.min(dim, M + 4) }, () => new Float64Array(dim));
  for (const x of rows) {
    const u = basis[Math.floor(rand() * basis.length)];
    const sign = rand() < 0.5 ? -1 : 1;
    for (let j = 0; j < dim; j++) u[j] += sign * x[j];
  }
  for (let i = 0; i < (count < 2000 ? 5 : 1); i++) {
    basis = orthonormalize(covarianceStep(rows, basis, false));
    if (!basis.length) return null;
  }
  const pairs = diagonalize(covarianceStep(rows, basis, true), basis).slice(0, M);
  const eigvals = pairs.map(p => Math.max(0, p.value / count));
  const eigvecs = packAxes(pairs.map(p => p.u), dim);
  const corpusFingerprint = opts.corpusFingerprint ?? hash.digest('hex');
  const frame = {
    source, modelKey, dim, sampleCount: count, corpusCount: n, corpusFingerprint,
    inputNormalized,
    whitenK: pairs.length, whitenEps: eps, mu, eigvals, eigvecs, alpha: scales(eigvals, eps),
  };
  const id = createHash('sha256')
    .update(JSON.stringify([source, modelKey, dim, n, corpusFingerprint, eps, eigvals, inputNormalized]))
    .update(mu);
  for (const u of eigvecs) id.update(u);
  frame.frameId = id.digest('hex');

  const random = generator(0x85ebca6b);
  const projected = [];
  // The builder owns these axes until calibration completes.
  if (!checkBasis({ ...frame, noiseMean: 0, noiseStd: 1 })) return null;
  const at = i => projected[i] ??= projectChecked(vectors[Math.floor(i * n / count)], frame);
  let mean = 0, m2 = 0;
  let dirMean = 0, dirM2 = 0, dirCount = 0;
  const midBuf = new Float64Array(dim);
  for (let i = 1; i <= 5000; i++) {
    const a = Math.floor(random() * count);
    const b = (a + 1 + Math.floor(random() * (count - 1))) % count;
    const ua = at(a);
    const ub = at(b);
    const score = dot(ua, ub);
    const delta = score - mean;
    mean += delta / i;
    m2 += delta * (score - mean);

    // Zero-extra-projection directional midpoint noise calibration: unit(at(q) + at(a)) · at(b)
    let q = Math.floor(random() * count);
    if (count >= 3 && (q === a || q === b)) {
      q = (b + 1) % count;
      if (q === a) q = (q + 1) % count;
    }
    const uq = at(q);
    let ms = 0;
    for (let j = 0; j < dim; j++) {
      const s = uq[j] + ua[j];
      midBuf[j] = s;
      ms += s * s;
    }
    if (ms > 1e-12) {
      const invM = 1 / Math.sqrt(ms);
      let dScore = 0;
      for (let j = 0; j < dim; j++) dScore += (midBuf[j] * invM) * ub[j];
      dirCount += 1;
      const dDelta = dScore - dirMean;
      dirMean += dDelta / dirCount;
      dirM2 += dDelta * (dScore - dirMean);
    }
  }
  frame.noiseMean = mean;
  frame.noiseStd = Math.max(1e-4, Math.sqrt(m2 / 5000));
  frame.dirNoiseMean = dirCount > 0 ? dirMean : frame.noiseMean;
  frame.dirNoiseStd = dirCount > 0 ? Math.max(1e-4, Math.sqrt(dirM2 / dirCount)) : frame.noiseStd;
  frame.frameContentHash = contentHash(frame);
  return frame;
}

// Optional SIMD for the two bandwidth-bound loops of a rank-one update.
// Emit the small, import-free kernel here so no compiler, package or binary
// asset is needed. Each JS isolate has its own scratch row and packed axes.
function makeRankOneKernel() {
  const size = n => n < 128 ? [n] : [128 | (n & 127), n >> 7];
  const section = (id, bytes) => [id, ...size(bytes.length), ...bytes];
  const get = i => [0x20, i], set = i => [0x21, i];
  const simd = op => [0xfd, ...size(op)];
  const add = simd(0xe4), sub = simd(0xe5), mul = simd(0xe6);
  // Parameters: row length in bytes, axis address, alpha.
  // Locals: byte offset, four vector accumulators (last reused as scale).
  const at = get(3);
  const axis = [...get(1), ...at, 0x6a]; // i32.add
  const output = [...get(0), ...at, 0x6a]; // second scratch row
  const load = (addr, off) => [...addr, ...simd(0), 4, off];
  const loop = emit => [
    0x41, 0, ...set(3), 0x03, 0x40, // offset = 0; loop
    ...[0, 1, 2, 3].flatMap(i => emit(i * 16, i + 4)),
    ...at, 0x41, 0xc0, 0, 0x6a, ...set(3), // offset += 64
    ...at, ...get(0), 0x49, 0x0d, 0, 0x0b, // br_if offset < length
  ];
  const lane = i => [...get(4), ...simd(0x1f), i];
  const sumLanes = [
    ...get(4), ...get(5), ...add, ...get(6), ...get(7), ...add, ...add, ...set(4),
    ...lane(0), ...lane(1), 0x92, ...lane(2), ...lane(3), 0x92, 0x92,
  ];
  const locals = [2, 1, 0x7f, 4, 0x7b]; // i32, v128 × 4
  const body = [
    ...locals,
    ...loop((off, acc) => [
      ...get(acc), ...load(at, off), ...load(axis, off), ...mul, ...add, ...set(acc),
    ]),
    ...sumLanes,
    ...get(2), 0x94, ...simd(0x13), ...set(7), // splat(alpha * dot)
    ...loop(off => [
      ...output, ...load(output, off), ...load(axis, off), ...get(7), ...mul, ...add, ...simd(11), 4, off,
    ]),
    0x0b,
  ];
  const subtractMean = [
    ...locals,
    ...loop(off => [
      ...at, ...load(at, off), ...load(axis, off), ...sub, ...simd(11), 4, off,
    ]),
    0x0b,
  ];
  const normalize = [
    ...locals,
    ...loop((off, acc) => [
      ...get(acc), ...load(output, off), ...load(output, off), ...mul, ...add, ...set(acc),
    ]),
    ...sumLanes, 0x91, ...set(2), // sqrt(dot(row, row))
    ...get(2), 0x43, 0, 0, 0, 0, 0x5e, 0x04, 0x40, // if norm > 0
    0x43, 0, 0, 0x80, 0x3f, ...get(2), 0x95, ...simd(0x13), ...set(7), // splat(1 / norm)
    ...loop(off => [...output, ...load(output, off), ...get(7), ...mul, ...simd(11), 4, off]),
    0x0b, 0x0b,
  ];
  const module = new WebAssembly.Module(Uint8Array.from([
    0, 97, 115, 109, 1, 0, 0, 0,
    ...section(1, [1, 0x60, 3, 0x7f, 0x7f, 0x7d, 0]),
    ...section(3, [3, 0, 0, 0]), ...section(5, [1, 0, 2]),
    ...section(7, [4, 1, 109, 2, 0, 1, 102, 0, 0, 1, 110, 0, 1, 1, 99, 0, 2]),
    ...section(10, [3, ...size(body.length), ...body, ...size(normalize.length), ...normalize,
      ...size(subtractMean.length), ...subtractMean]),
  ]));
  const { m, f, n, c } = new WebAssembly.Instance(module).exports; // memory, update, normalize, subtract mean
  const packed = new Float32Array(m.buffer);
  let previous, centered, row;
  return (vec, out, mu, axes, alpha) => {
    const d = out.length;
    if (axes !== previous) {
      for (const axis of axes) {
        if (axis.length !== d) throw new RangeError('Invalid SIMD axis length');
      }
      centered = packed.subarray(0, d);
      row = packed.subarray(d, 2 * d);
      packed.set(mu, 2 * d);
      for (let i = 0; i < axes.length; i++) packed.set(axes[i], (i + 3) * d);
      previous = axes;
    }
    centered.set(vec);
    c(d * 4, d * 8, 0);
    row.set(centered);
    for (let i = 0; i < axes.length; i++) f(d * 4, (i + 3) * d * 4, alpha[i]);
    n(d * 4, 0, 0);
    out.set(row);
  };
}

let rankOneKernel;
const projectionCoefficients = new Float64Array(24);
let inputNormScratch = new Float32Array(0);

export function projectVector(vec, frame, out) {
  const projection = prepareIsotropyProjection(frame);
  if (!projection) throw new RangeError('Invalid damped isotropy frame');
  return projection.project(vec, out);
}

function projectChecked(vec, frame, out = new Float32Array(vec.length)) {
  const { dim, mu, whitenK, eigvecs, alpha } = frame;
  if (dim !== vec.length || !(out instanceof Float32Array) || out.length !== dim) {
    throw new RangeError('Expected matching vector dimension');
  }
  let inputVec = vec;
  if (frame.inputNormalized === true) {
    let ss = 0;
    for (let j = 0; j < dim; j++) {
      const v = vec[j];
      ss += v * v;
    }
    const norm = Math.sqrt(ss);
    if (norm > 1e-12) {
      if (inputNormScratch.length !== dim) inputNormScratch = new Float32Array(dim);
      const inv = 1 / norm;
      for (let j = 0; j < dim; j++) inputNormScratch[j] = vec[j] * inv;
      inputVec = inputNormScratch;
    }
  }
  // Every coefficient uses the same centered input, including when rounding
  // leaves small off-diagonal products between accepted axes.
  const aligned = inputVec instanceof Float32Array && dim % 16 === 0 && dim * (whitenK + 3) <= 32768;
  if (aligned && rankOneKernel === undefined) {
    try { rankOneKernel = makeRankOneKernel(); } catch { rankOneKernel = null; }
  }
  if (aligned && rankOneKernel) {
    rankOneKernel(inputVec, out, mu, eigvecs, alpha);
    return out;
  }
  for (let j = 0; j < dim; j++) out[j] = inputVec[j] - mu[j];
  for (let k = 0; k < whitenK; k++) projectionCoefficients[k] = alpha[k] * dot(out, eigvecs[k]);
  for (let k = 0; k < whitenK; k++) {
    const u = eigvecs[k];
    const a = projectionCoefficients[k];
    for (let j = 0; j < dim; j++) out[j] += a * u[j];
  }
  const inv = 1 / (Math.sqrt(dot(out, out)) || 1);
  for (let j = 0; j < dim; j++) out[j] *= inv;
  return out;
}

export function computeZScore(score, frame) {
  return (score - frame.noiseMean) / Math.max(1e-4, frame.noiseStd);
}

export function needsFrameRebuild(frame, currentCount, currentSampleMean, driftThreshold = 0.05) {
  if (!frame) return currentCount >= 32;
  const n = frame.corpusCount ?? frame.sampleCount;
  if (currentCount < 32 || Math.abs(currentCount - n) > n * 0.25) return true;
  if (!currentSampleMean) return false;
  if (currentSampleMean.length !== frame.dim) return true;
  let drift = 0;
  for (let j = 0; j < frame.dim; j++) drift += (frame.mu[j] - currentSampleMean[j]) ** 2;
  return drift > driftThreshold ** 2;
}

export function ensureIsotropySchema(db) {
  db.exec(`
    CREATE TABLE IF NOT EXISTS echo_isotropy_frames (
      frame_id TEXT PRIMARY KEY, model_key TEXT NOT NULL, source TEXT NOT NULL, dim INTEGER NOT NULL,
      whiten_k INTEGER NOT NULL CHECK(whiten_k > 0), whiten_eps REAL NOT NULL CHECK(whiten_eps > 0),
      noise_mean REAL NOT NULL, noise_std REAL NOT NULL CHECK(noise_std >= 0.0001),
      sample_count INTEGER NOT NULL, corpus_count INTEGER NOT NULL, corpus_fingerprint TEXT NOT NULL,
      mu_blob BLOB NOT NULL, eigvals_json TEXT NOT NULL, eigvecs_blob BLOB NOT NULL,
      is_active INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
      input_normalized INTEGER NOT NULL DEFAULT 0, dir_noise_mean REAL, dir_noise_std REAL
    );
    CREATE UNIQUE INDEX IF NOT EXISTS echo_isotropy_one_active
      ON echo_isotropy_frames(source, model_key, dim) WHERE is_active = 1;
  `);
  const cols = new Set(db.prepare('PRAGMA table_info(echo_isotropy_frames)').all().map(r => r.name));
  if (!cols.has('input_normalized')) {
    db.exec('ALTER TABLE echo_isotropy_frames ADD COLUMN input_normalized INTEGER NOT NULL DEFAULT 0');
  }
  if (!cols.has('dir_noise_mean')) {
    db.exec('ALTER TABLE echo_isotropy_frames ADD COLUMN dir_noise_mean REAL');
  }
  if (!cols.has('dir_noise_std')) {
    db.exec('ALTER TABLE echo_isotropy_frames ADD COLUMN dir_noise_std REAL');
  }
}

function atomic(db, fn) {
  db.exec('SAVEPOINT echo_frame_switch');
  try {
    const result = fn();
    db.exec('RELEASE echo_frame_switch');
    return result;
  } catch (error) {
    db.exec('ROLLBACK TO echo_frame_switch; RELEASE echo_frame_switch');
    throw error;
  }
}

function switchFrame(db, frameId) {
  const row = db.prepare('SELECT source,model_key,dim FROM echo_isotropy_frames WHERE frame_id=?').get(frameId);
  if (!row) throw new RangeError('Unknown isotropy frame');
  db.prepare('UPDATE echo_isotropy_frames SET is_active=0 WHERE source=? AND model_key=? AND dim=? AND is_active=1')
    .run(row.source, row.model_key, row.dim);
  db.prepare('UPDATE echo_isotropy_frames SET is_active=1 WHERE frame_id=?').run(frameId);
  return frameId;
}

// Reactivate any retained version to roll back. Savepoints compose with caller transactions.
export function activateIsotropyFrame(db, frameId) {
  return atomic(db, () => switchFrame(db, frameId));
}

export function saveIsotropyFrame(db, frame, { activate = true } = {}) {
  ensureIsotropySchema(db);
  const f = frame;
  if (!f?.source || !f.modelKey || !validIsotropyFrame(f, f.source, f.modelKey, f.dim)) {
    throw new RangeError('Cannot persist invalid or unscoped isotropy frame');
  }
  const axes = new Float32Array(f.whitenK * f.dim);
  f.eigvecs.forEach((u, i) => axes.set(u, i * f.dim));
  return atomic(db, () => {
    db.prepare(`INSERT INTO echo_isotropy_frames
      (frame_id, model_key, source, dim, whiten_k, whiten_eps, noise_mean, noise_std,
       sample_count, corpus_count, corpus_fingerprint, mu_blob, eigvals_json, eigvecs_blob,
       input_normalized, dir_noise_mean, dir_noise_std)
      VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(frame_id) DO NOTHING`)
      .run(f.frameId, f.modelKey, f.source, f.dim, f.whitenK, f.whitenEps, f.noiseMean, f.noiseStd,
        f.sampleCount, f.corpusCount, f.corpusFingerprint, f.mu, JSON.stringify(f.eigvals), axes,
        f.inputNormalized ? 1 : 0,
        f.dirNoiseMean != null && Number.isFinite(Number(f.dirNoiseMean)) ? Number(f.dirNoiseMean) : null,
        f.dirNoiseStd != null && Number.isFinite(Number(f.dirNoiseStd)) ? Number(f.dirNoiseStd) : null);
    return activate ? switchFrame(db, f.frameId) : f.frameId;
  });
}

// A caller-owned frame (including one received via structured clone) is mutable.
// Keep a private copy for both sides of a scan. A frame ID or an array identity
// alone cannot prove that its current contents are still the ones we validated.
const prepared = new WeakSet();
const checkedFrames = new WeakMap();

function checkBasis(f) {
  const { dim, whitenK: k, whitenEps: eps, eigvals, eigvecs, alpha, mu } = f;
  if (!Number.isInteger(dim) || dim < 1 || !Number.isInteger(k) || k < 1 || k > Math.min(dim, 24)
      || !Number.isFinite(eps) || eps <= 0 || !Number.isFinite(f.noiseMean)
      || !Number.isFinite(f.noiseStd) || f.noiseStd < 1e-4
      || !(mu instanceof Float32Array) || mu.length !== dim || !mu.every(Number.isFinite)
      || !Array.isArray(eigvals) || eigvals.length !== k || !Array.isArray(eigvecs) || eigvecs.length !== k
      || !(alpha instanceof Float32Array) || alpha.length !== k || !(alpha[0] < 0)) return false;
  for (let i = 0; i < k; i++) {
    const u = eigvecs[i], value = eigvals[i];
    if (!(u instanceof Float32Array) || u.length !== dim || !u.every(Number.isFinite)
        || Math.abs(Math.sqrt(dot(u, u)) - 1) >= 1e-2
        || !Number.isFinite(value) || value < 0 || alpha[i] <= -1
        || alpha[i] !== Math.fround(Math.sqrt(eps / (value + eps)) - 1)) return false;
    for (let j = 0; j < i; j++) if (Math.abs(dot(u, eigvecs[j])) >= 1e-2) return false;
  }
  if (f.dirNoiseMean != null && !Number.isFinite(Number(f.dirNoiseMean))) return false;
  if (f.dirNoiseStd != null && (!Number.isFinite(Number(f.dirNoiseStd)) || Number(f.dirNoiseStd) < 1e-4)) return false;
  return true;
}

function contentHash(f) {
  // JSON gives a canonical, ordered finite-number header. The remaining
  // fields are fixed-width Float32 rows, matching the SQLite representation.
  const hash = createHash('sha256').update(JSON.stringify([
    f.dim, f.whitenK, f.whitenEps, f.noiseMean, f.noiseStd, f.eigvals, Boolean(f.inputNormalized),
  ])).update(f.mu);
  for (const u of f.eigvecs) hash.update(u);
  return hash.digest('hex');
}

function bytes(x) {
  return Buffer.from(x.buffer, x.byteOffset, x.byteLength);
}

function packAxes(axes, dim) {
  const flat = new Float32Array(axes.length * dim);
  return axes.map((axis, i) => {
    flat.set(axis, i * dim);
    return flat.subarray(i * dim, (i + 1) * dim);
  });
}

function packedAxisBytes(axes, dim) {
  const { buffer, byteOffset } = axes[0];
  const stride = dim * 4;
  if (!axes.every((u, i) => u.buffer === buffer && u.byteOffset === byteOffset + i * stride)) return null;
  return Buffer.from(buffer, byteOffset, axes.length * stride);
}

function bindProjection(f) {
  const inputNormalized = Boolean(f.inputNormalized);
  const dirNoiseMean = f.dirNoiseMean != null && Number.isFinite(Number(f.dirNoiseMean)) ? Number(f.dirNoiseMean) : null;
  const dirNoiseStd = f.dirNoiseStd != null && Number.isFinite(Number(f.dirNoiseStd)) ? Number(f.dirNoiseStd) : null;
  const snapshot = {
    dim: f.dim, whitenK: f.whitenK, whitenEps: f.whitenEps,
    noiseMean: f.noiseMean, noiseStd: f.noiseStd, frameId: f.frameId,
    source: f.source, modelKey: f.modelKey, sampleCount: f.sampleCount,
    inputNormalized, dirNoiseMean, dirNoiseStd,
  };
  const original = [f.mu, f.alpha, ...f.eigvecs];
  snapshot.mu = new Float32Array(f.mu);
  snapshot.alpha = new Float32Array(f.alpha);
  snapshot.eigvecs = packAxes(f.eigvecs, f.dim);
  const packedInput = packedAxisBytes(f.eigvecs, f.dim);
  const inputBytes = packedInput ? [bytes(f.mu), bytes(f.alpha), packedInput] : original.map(bytes);
  const copyBytes = packedInput ? [bytes(snapshot.mu), bytes(snapshot.alpha), packedAxisBytes(snapshot.eigvecs, f.dim)]
    : [snapshot.mu, snapshot.alpha, ...snapshot.eigvecs].map(bytes);
  snapshot.eigvals = [...f.eigvals];
  if (!checkBasis(snapshot)) return null;
  const projection = Object.freeze({
    frameId: f.frameId, frameContentHash: contentHash(snapshot), dim: f.dim,
    source: f.source, modelKey: f.modelKey, whitenK: f.whitenK, whitenEps: f.whitenEps,
    noiseMean: f.noiseMean, noiseStd: f.noiseStd,
    inputNormalized, dirNoiseMean, dirNoiseStd,
    project: (vec, out) => projectChecked(vec, snapshot, out),
  });
  prepared.add(projection);
  // Fast repeat calls compare the exact bytes, including in-place mutations.
  checkedFrames.set(f, { projection, unchanged() {
    const curDirMean = f.dirNoiseMean != null && Number.isFinite(Number(f.dirNoiseMean)) ? Number(f.dirNoiseMean) : null;
    const curDirStd = f.dirNoiseStd != null && Number.isFinite(Number(f.dirNoiseStd)) ? Number(f.dirNoiseStd) : null;
    if (f.dim !== snapshot.dim || f.whitenK !== snapshot.whitenK || f.whitenEps !== snapshot.whitenEps
        || f.noiseMean !== snapshot.noiseMean || f.noiseStd !== snapshot.noiseStd || f.frameId !== snapshot.frameId
        || f.source !== snapshot.source || f.modelKey !== snapshot.modelKey || f.sampleCount !== snapshot.sampleCount
        || Boolean(f.inputNormalized) !== snapshot.inputNormalized
        || curDirMean !== snapshot.dirNoiseMean || curDirStd !== snapshot.dirNoiseStd) return false;
    if (f.mu !== original[0] || f.alpha !== original[1]
        || f.mu.length !== snapshot.dim || f.alpha.length !== snapshot.whitenK || !Array.isArray(f.eigvecs)
        || !Array.isArray(f.eigvals) || f.eigvecs.length !== f.whitenK || f.eigvals.length !== f.whitenK) return false;
    for (let i = 0; i < f.whitenK; i++) {
      if (f.eigvecs[i] !== original[i + 2] || f.eigvecs[i].length !== snapshot.dim
          || f.eigvals[i] !== snapshot.eigvals[i]) return false;
    }
    for (let i = 0; i < inputBytes.length; i++) {
      if (!inputBytes[i].equals(copyBytes[i])) return false;
    }
    return true;
  } });
  return projection;
}

export function prepareIsotropyProjection(f, source = f?.source, modelKey = f?.modelKey, dim = f?.dim) {
  if (!f?.frameId || f.dim !== dim || (f.source && f.source !== source) || (f.modelKey && f.modelKey !== modelKey)) return null;
  if (prepared.has(f)) return f;
  const cached = checkedFrames.get(f);
  if (cached?.unchanged()) return cached.projection;
  if (!Number.isSafeInteger(f.sampleCount) || f.sampleCount < 32 || !checkBasis(f)) return null;
  return bindProjection(f);
}

export function validIsotropyFrame(f, source, modelKey, dim) {
  return Boolean(prepareIsotropyProjection(f, source, modelKey, dim));
}

// Read-only workers must never attempt a migration on a pre-Wave-2 database.
export function loadActiveIsotropyFrame(db, source, modelKey, dim) {
  if (!db.prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='echo_isotropy_frames'").get()) return null;
  const row = db.prepare(`SELECT * FROM echo_isotropy_frames
    WHERE source=? AND model_key=? AND dim=? AND is_active=1`).get(source, modelKey, dim);
  if (!row || row.mu_blob.length !== dim * 4 || row.eigvecs_blob.length !== row.whiten_k * dim * 4) return null;
  const mu = new Float32Array(Uint8Array.from(row.mu_blob).buffer);
  const axes = new Float32Array(Uint8Array.from(row.eigvecs_blob).buffer);
  let eigvals;
  try { eigvals = JSON.parse(row.eigvals_json); } catch { return null; }
  if (!Array.isArray(eigvals) || !eigvals.every(x => Number.isFinite(x) && x >= 0)
      || !mu.every(Number.isFinite) || !axes.every(Number.isFinite)) return null;
  const dirNoiseMean = row.dir_noise_mean != null && Number.isFinite(Number(row.dir_noise_mean))
    ? Number(row.dir_noise_mean)
    : null;
  const dirNoiseStd = row.dir_noise_std != null && Number.isFinite(Number(row.dir_noise_std)) && Number(row.dir_noise_std) >= 1e-4
    ? Number(row.dir_noise_std)
    : null;
  const frame = {
    source, modelKey, dim, frameId: row.frame_id, sampleCount: row.sample_count, corpusCount: row.corpus_count,
    corpusFingerprint: row.corpus_fingerprint, inputNormalized: row.input_normalized === 1 || row.input_normalized === true,
    whitenK: row.whiten_k, whitenEps: row.whiten_eps,
    noiseMean: row.noise_mean, noiseStd: row.noise_std, dirNoiseMean, dirNoiseStd,
    mu, eigvals, alpha: scales(eigvals, row.whiten_eps),
    eigvecs: eigvals.map((_, i) => axes.subarray(i * dim, (i + 1) * dim)),
  };
  const projection = prepareIsotropyProjection(frame, source, modelKey, dim);
  if (!projection) return null;
  frame.frameContentHash = projection.frameContentHash;
  return frame;
}
