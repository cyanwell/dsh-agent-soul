// src/runtime/cpu-worker-task.mjs
// Pure CPU batch kernels shared by main-thread fast paths and CpuWorkerPool workers.
import { isMainThread, parentPort, workerData } from 'node:worker_threads';

/**
 * Compute L2 norm for a single row inside a flat matrix without allocations.
 */
export function computeRowNorm(matrix, offset, dim) {
  let s0 = 0;
  let s1 = 0;
  let s2 = 0;
  let s3 = 0;
  const limit = dim - (dim & 3);
  let i = 0;
  for (; i < limit; i += 4) {
    const a = matrix[offset + i];
    const b = matrix[offset + i + 1];
    const c = matrix[offset + i + 2];
    const d = matrix[offset + i + 3];
    s0 += a * a;
    s1 += b * b;
    s2 += c * c;
    s3 += d * d;
  }
  let sum = (s0 + s1) + (s2 + s3);
  for (; i < dim; i += 1) {
    const v = matrix[offset + i];
    sum += v * v;
  }
  return Math.sqrt(sum);
}

/**
 * Compute L2 norms for a contiguous slice of rows [startRow, startRow + rowCount).
 */
export function computeVectorNormsBatchSync({ matrix, dim, startRow = 0, rowCount, out = null }) {
  if (!matrix || typeof matrix.length !== 'number') {
    throw new TypeError('matrix must be a typed array');
  }
  if (!Number.isInteger(dim) || dim <= 0) {
    throw new RangeError('dim must be a positive integer');
  }
  const totalRows = Math.floor(matrix.length / dim);
  const start = Math.max(0, Math.trunc(startRow));
  const count = rowCount === undefined ? Math.max(0, totalRows - start) : Math.max(0, Math.trunc(rowCount));
  if (start + count > totalRows) {
    throw new RangeError(`row range [${start}, ${start + count}) exceeds matrix rows (${totalRows})`);
  }
  const result = out || new Float64Array(count);
  for (let r = 0; r < count; r += 1) {
    result[r] = computeRowNorm(matrix, (start + r) * dim, dim);
  }
  return result;
}

/**
 * Batch dot product (or cosine similarity when `cosine` is true or `norms` is supplied).
 * Uses 4-way unrolled accumulation in Float64 for throughput and < 1e-12 relative accuracy.
 */
export function scoreDotProductBatchSync({
  query,
  matrix,
  norms = null,
  dim,
  startRow = 0,
  rowCount,
  cosine = false,
  out = null,
}) {
  if (!query || typeof query.length !== 'number' || query.length < dim) {
    throw new TypeError('query must have length >= dim');
  }
  if (!matrix || typeof matrix.length !== 'number') {
    throw new TypeError('matrix must be a typed array');
  }
  if (!Number.isInteger(dim) || dim <= 0) {
    throw new RangeError('dim must be a positive integer');
  }
  const totalRows = Math.floor(matrix.length / dim);
  const start = Math.max(0, Math.trunc(startRow));
  const count = rowCount === undefined ? Math.max(0, totalRows - start) : Math.max(0, Math.trunc(rowCount));
  if (start + count > totalRows) {
    throw new RangeError(`row range [${start}, ${start + count}) exceeds matrix rows (${totalRows})`);
  }
  if (norms && norms.length < start + count) {
    throw new RangeError('norms length is smaller than requested row range');
  }

  const useCosine = Boolean(cosine || norms);
  let qnorm = 1;
  if (useCosine) {
    qnorm = computeRowNorm(query, 0, dim) || 1;
  }

  const result = out || new Float64Array(count);
  const limit = dim - (dim & 3);

  for (let r = 0; r < count; r += 1) {
    const rowIdx = start + r;
    const off = rowIdx * dim;
    let s0 = 0;
    let s1 = 0;
    let s2 = 0;
    let s3 = 0;
    let i = 0;
    for (; i < limit; i += 4) {
      s0 += query[i] * matrix[off + i];
      s1 += query[i + 1] * matrix[off + i + 1];
      s2 += query[i + 2] * matrix[off + i + 2];
      s3 += query[i + 3] * matrix[off + i + 3];
    }
    let dot = (s0 + s1) + (s2 + s3);
    for (; i < dim; i += 1) {
      dot += query[i] * matrix[off + i];
    }
    if (!useCosine) {
      result[r] = dot;
    } else {
      const vnorm = norms ? norms[rowIdx] : computeRowNorm(matrix, off, dim);
      result[r] = vnorm === 0 ? 0 : dot / (qnorm * vnorm);
    }
  }
  return result;
}

/**
 * Batch L2 normalization (with optional Matryoshka truncation to `targetDim <= dim`)
 * or unit-norm validation (`checkUnitNorm: true`).
 */
export function normalizeVectorsBatchSync({
  data,
  dim,
  startRow = 0,
  rowCount,
  targetDim = null,
  checkUnitNorm = false,
  unitNormTolerance = 0.02,
  out = null,
}) {
  if (!data || typeof data.length !== 'number') {
    throw new TypeError('data must be a typed array');
  }
  if (!Number.isInteger(dim) || dim <= 0) {
    throw new RangeError('dim must be a positive integer');
  }
  const effDim = targetDim === null || targetDim === undefined ? dim : Number(targetDim);
  if (!Number.isInteger(effDim) || effDim <= 0 || effDim > dim) {
    const err = new Error(`INVALID_TARGET_DIM: ${effDim} (source dim ${dim})`);
    err.code = 'EMBED_DIMENSION_MISMATCH';
    throw err;
  }
  const totalRows = Math.floor(data.length / dim);
  const start = Math.max(0, Math.trunc(startRow));
  const count = rowCount === undefined ? Math.max(0, totalRows - start) : Math.max(0, Math.trunc(rowCount));
  if (start + count > totalRows) {
    throw new RangeError(`row range [${start}, ${start + count}) exceeds data rows (${totalRows})`);
  }

  const result = out || new Float32Array(count * effDim);
  const shouldNormalize = !checkUnitNorm || effDim < dim;

  for (let r = 0; r < count; r += 1) {
    const srcOff = (start + r) * dim;
    const dstOff = r * effDim;
    let normSq = 0;
    for (let i = 0; i < effDim; i += 1) {
      const v = data[srcOff + i];
      if (!Number.isFinite(v)) {
        const err = new Error('EMBED_NONFINITE');
        err.code = 'EMBED_NONFINITE';
        throw err;
      }
      normSq += v * v;
      if (!shouldNormalize) result[dstOff + i] = v;
    }
    const norm = Math.sqrt(normSq);
    if (!shouldNormalize) {
      if (!Number.isFinite(norm) || Math.abs(norm - 1) > unitNormTolerance) {
        const err = new Error('EMBED_NOT_NORMALIZED');
        err.code = 'EMBED_NOT_NORMALIZED';
        throw err;
      }
    } else {
      if (!Number.isFinite(norm) || norm <= 1e-12) {
        const err = new Error('EMBED_ZERO_NORM');
        err.code = 'EMBED_ZERO_NORM';
        throw err;
      }
      const invNorm = 1 / norm;
      for (let i = 0; i < effDim; i += 1) {
        result[dstOff + i] = data[srcOff + i] * invNorm;
      }
    }
  }
  return result;
}

const ASCII_TOKEN_RE = /[A-Za-z0-9_]+/g;
const CJK_RUN_RE = /[\u4e00-\u9fff]+/g;

/**
 * Batch Unicode tokenizer and term-frequency counter (ASCII words + CJK unigrams/bigrams).
 */
export function tokenizeCountBatchSync({ texts, includeBigrams = true, maxTokensPerText = 4096 }) {
  if (!Array.isArray(texts)) {
    throw new TypeError('texts must be an array of strings');
  }
  const cap = Number.isInteger(maxTokensPerText) && maxTokensPerText > 0 ? maxTokensPerText : 4096;
  const out = new Array(texts.length);

  for (let idx = 0; idx < texts.length; idx += 1) {
    const raw = texts[idx] == null ? '' : String(texts[idx]);
    const counts = Object.create(null);
    let tokenCount = 0;
    let uniqueCount = 0;
    let asciiCount = 0;
    let cjkCount = 0;

    const add = (tok) => {
      if (tokenCount >= cap) return;
      tokenCount += 1;
      const prev = counts[tok];
      if (prev === undefined) {
        counts[tok] = 1;
        uniqueCount += 1;
      } else {
        counts[tok] = prev + 1;
      }
    };

    ASCII_TOKEN_RE.lastIndex = 0;
    let m;
    while (tokenCount < cap && (m = ASCII_TOKEN_RE.exec(raw)) !== null) {
      asciiCount += 1;
      add(m[0].toLowerCase());
    }

    CJK_RUN_RE.lastIndex = 0;
    while (tokenCount < cap && (m = CJK_RUN_RE.exec(raw)) !== null) {
      const run = m[0];
      const len = run.length;
      if (includeBigrams && len >= 2) {
        for (let i = 0; i < len - 1 && tokenCount < cap; i += 1) {
          cjkCount += 1;
          add(run.slice(i, i + 2));
        }
      } else {
        for (let i = 0; i < len && tokenCount < cap; i += 1) {
          cjkCount += 1;
          add(run[i]);
        }
      }
    }

    out[idx] = { tokenCount, uniqueCount, asciiCount, cjkCount, counts };
  }
  return out;
}

function handleWorkerTask(task, payload) {
  switch (task) {
    case 'scoreDotProductBatch': {
      const out = payload.out instanceof Float64Array ? payload.out : null;
      const scores = scoreDotProductBatchSync({
        query: payload.query,
        matrix: payload.matrix,
        norms: payload.norms || null,
        dim: payload.dim,
        startRow: payload.startRow || 0,
        rowCount: payload.rowCount,
        cosine: Boolean(payload.cosine),
        out,
      });
      if (out) {
        return { result: { shared: true, rowCount: scores.length }, transferList: [] };
      }
      return { result: scores, transferList: [scores.buffer] };
    }
    case 'computeVectorNormsBatch': {
      const out = payload.out instanceof Float64Array ? payload.out : null;
      const norms = computeVectorNormsBatchSync({
        matrix: payload.matrix,
        dim: payload.dim,
        startRow: payload.startRow || 0,
        rowCount: payload.rowCount,
        out,
      });
      if (out) {
        return { result: { shared: true, rowCount: norms.length }, transferList: [] };
      }
      return { result: norms, transferList: [norms.buffer] };
    }
    case 'normalizeVectorsBatch': {
      const out = payload.out instanceof Float32Array ? payload.out : null;
      const normalized = normalizeVectorsBatchSync({
        data: payload.data,
        dim: payload.dim,
        startRow: payload.startRow || 0,
        rowCount: payload.rowCount,
        targetDim: payload.targetDim,
        checkUnitNorm: Boolean(payload.checkUnitNorm),
        unitNormTolerance: payload.unitNormTolerance ?? 0.02,
        out,
      });
      if (out) {
        return { result: { shared: true, length: normalized.length }, transferList: [] };
      }
      return { result: normalized, transferList: [normalized.buffer] };
    }
    case 'tokenizeCountBatch': {
      const tokens = tokenizeCountBatchSync({
        texts: payload.texts,
        includeBigrams: payload.includeBigrams !== false,
        maxTokensPerText: payload.maxTokensPerText ?? 4096,
      });
      return { result: tokens, transferList: [] };
    }
    default: {
      const err = new Error(`UNKNOWN_CPU_TASK: ${String(task)}`);
      err.code = 'UNKNOWN_CPU_TASK';
      throw err;
    }
  }
}

if (!isMainThread && parentPort && workerData?.cpuWorkerPool === true) {
  parentPort.on('message', (msg) => {
    const taskId = msg?.taskId;
    if (taskId === undefined) return;
    try {
      const { result, transferList } = handleWorkerTask(msg.task, msg.payload || {});
      parentPort.postMessage({ taskId, ok: true, result }, transferList);
    } catch (err) {
      parentPort.postMessage({
        taskId,
        ok: false,
        error: {
          name: err?.name || 'Error',
          code: err?.code || 'CPU_WORKER_TASK_ERROR',
          message: String(err?.message || err),
        },
      });
    }
  });
}
