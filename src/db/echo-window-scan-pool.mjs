// echo-window-scan-pool.mjs — 2026-11-27
// Parallel scan for the sentence-window matrix.
//
// Why a synchronous API: searchWindowVectors() is synchronous and has several callers.
// Turning it async would ripple through every caller for a pure speed-up. Node allows
// Atomics.wait() on the main thread, so the main thread blocks while N workers score
// disjoint row ranges into a shared buffer; wall time becomes max(slice) instead of sum.
//
// Correctness: each worker runs the SAME per-row expression as the serial loop, so the
// scores are bit-identical. A worker failure or timeout falls back to the serial path -
// the optimisation must never be able to change or lose a result.
import os from 'node:os';
import { Worker } from 'node:worker_threads';

const WORKER_URL = new URL('./echo-window-scan-worker.mjs', import.meta.url);
let pool = null;
let poolIdleTimer = null;
const bufferIds = new WeakMap();
let nextBufferId = 1;
function bufferId(buffer) { let id = bufferIds.get(buffer); if (!id) { id = nextBufferId++; bufferIds.set(buffer, id); } return id; }

function wantedWorkers() {
  const cpus = typeof os.availableParallelism === 'function' ? os.availableParallelism() : os.cpus().length;
  const max = Math.max(1, Math.min(8, (cpus || 2) - 1));
  const requested = Number(process.env.AGENT_SOUL_WINDOW_WORKERS);
  return Number.isInteger(requested) && requested > 0 ? Math.min(max, requested) : Math.min(6, max);
}

function destroyPool() {
  if (poolIdleTimer) { clearTimeout(poolIdleTimer); poolIdleTimer = null; }
  if (!pool) return;
  for (const w of pool.workers) { try { w.terminate(); } catch { /* ignore */ } }
  pool = null;
}

function schedulePoolIdle() {
  if (poolIdleTimer) clearTimeout(poolIdleTimer);
  const idleMs = Math.max(10000, Number(process.env.AGENT_SOUL_WINDOW_WORKERS_IDLE_MS) || 120000);
  poolIdleTimer = setTimeout(() => destroyPool(), idleMs);
  poolIdleTimer.unref?.();
}

function ensurePool(flat, norms, n, dim) {
  const sab = flat.buffer;
  const key = [bufferId(sab), flat.byteOffset, bufferId(norms.buffer), norms.byteOffset, dim, n].join(':');
  if (pool && pool.key === key) return pool;
  destroyPool();
  const scoresSab = new SharedArrayBuffer(n * 8);
  const ctrlSab = new SharedArrayBuffer(8);
  const ctrl = new Int32Array(ctrlSab);
  const count = wantedWorkers();
  const workers = [];
  try {
    for (let i = 0; i < count; i += 1) {
      const w = new Worker(WORKER_URL, { workerData: { sab, flatOff: flat.byteOffset, normsSab: norms.buffer, normsOff: norms.byteOffset, dim, scoresSab, ctrlSab } });
      workers.push(w);
      w.on('error', () => { /* a dead worker shows up as a timeout; we fall back */ });
      w.unref();
    }
  } catch (err) {
    for (const w of workers) {
      try { w.removeAllListeners(); } catch { /* ignore */ }
      try {
        const termination = w.terminate();
        if (termination && typeof termination.catch === 'function') termination.catch(() => {});
      } catch { /* ignore */ }
    }
    throw err;
  }
  pool = { key, count, workers, scoresSab, ctrl, n, scores: new Float64Array(scoresSab, 0, n) };
  return pool;
}

/**
 * Score all n rows in parallel. Returns a Float64Array of scores, or null when the
 * fast path is unavailable (non-shared buffer, worker trouble, timeout).
 * Never throws: callers treat null as "use the serial loop".
 */
export function parallelScores(flat, norms, n, dim, q, timeoutMs = 5000) {
  try {
    if (typeof SharedArrayBuffer !== 'function') return null;
    if (!(flat.buffer instanceof SharedArrayBuffer)) return null;
    if (!Array.isArray(q) && !(q instanceof Float32Array) && !(q instanceof Float64Array)) return null;
    if (n < 10000) return null;
    const p = ensurePool(flat, norms, n, dim);
    if (!p) return null;
    const { count, workers, ctrl, scores } = p;
    Atomics.store(ctrl, 0, 0);
    const qcopy = new Float64Array(q);
    const slice = Math.ceil(n / count);
    for (let i = 0; i < count; i += 1) {
      const start = i * slice;
      if (start >= n) { Atomics.add(ctrl, 0, 1); continue; }
      const end = Math.min(n, start + slice);
      workers[i].postMessage({ q: qcopy, start, end });
    }
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      const done = Atomics.load(ctrl, 0);
      if (done >= count) break;
      if (Date.now() > deadline) { destroyPool(); return null; }
      Atomics.wait(ctrl, 0, done, 50);
    }
    schedulePoolIdle();
    return scores;
  } catch {
    destroyPool();
    return null;
  }
}

export function shutdownScanPool() { destroyPool(); }

export function scanPoolStats() {
  return pool ? { workers: pool.count, n: pool.n } : null;
}