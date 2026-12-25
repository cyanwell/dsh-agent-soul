// src/runtime/cpu-worker-pool.mjs
// Unified bounded node:worker_threads pool for pure CPU batch work.
// - Bounded worker count: clamp(1, min(cores - 1, 6)), overridable via AGENT_SOUL_NODE_MAX_WORKERS
// - Idle workers exit after idleTimeoutMs (default 30s) with unref() timers (0% idle CPU)
// - Zero-copy ArrayBuffer transferList & SharedArrayBuffer support
// - Per-task timeout, AbortSignal cancellation, crash isolation & automatic worker rebuild
// - Small-batch main-thread fast path to avoid cross-thread IPC overhead
import os from 'node:os';
import { Worker } from 'node:worker_threads';
import {
  computeRowNorm,
  computeVectorNormsBatchSync,
  normalizeVectorsBatchSync,
  scoreDotProductBatchSync,
  tokenizeCountBatchSync,
} from './cpu-worker-task.mjs';

const DEFAULT_WORKER_URL = new URL('./cpu-worker-task.mjs', import.meta.url);
const DEFAULT_IDLE_TIMEOUT_MS = 30_000;
const DEFAULT_TASK_TIMEOUT_MS = 15_000;
const DEFAULT_MAX_QUEUE_SIZE = 256;
const HARD_CAP_WORKERS = 6;

const DEFAULT_THRESHOLDS = Object.freeze({
  dotProductElements: 256 * 1024,
  normalizeElements: 128 * 1024,
  tokenizeChars: 32 * 1024,
});

function hasSharedArrayBuffer() {
  return typeof SharedArrayBuffer === 'function';
}

function isSharedView(view) {
  return Boolean(view && hasSharedArrayBuffer() && view.buffer instanceof SharedArrayBuffer);
}

/**
 * Resolve bounded max worker count: clamp(1, min(cores - 1, 6)).
 * AGENT_SOUL_NODE_MAX_WORKERS (or explicit override) may lower/adjust within [1, hardwareCap].
 */
export function resolveMaxCpuWorkers(override = undefined) {
  const cores = typeof os.availableParallelism === 'function'
    ? os.availableParallelism()
    : (os.cpus()?.length || 2);
  const hardCap = Math.max(1, Math.min(Math.max(1, (cores || 2) - 1), HARD_CAP_WORKERS));
  const raw = (override !== undefined && override !== null && override !== '')
    ? override
    : process.env.AGENT_SOUL_NODE_MAX_WORKERS;
  if (raw !== undefined && raw !== null && raw !== '') {
    const parsed = Number(raw);
    if (Number.isInteger(parsed) && parsed >= 1) {
      return Math.min(hardCap, parsed);
    }
  }
  return hardCap;
}

function resolveIdleTimeoutMs(override = undefined) {
  const raw = (override !== undefined && override !== null && override !== '')
    ? override
    : process.env.AGENT_SOUL_NODE_WORKER_IDLE_MS;
  if (raw !== undefined && raw !== null && raw !== '') {
    const parsed = Number(raw);
    if (Number.isFinite(parsed) && parsed >= 0) return Math.trunc(parsed);
  }
  return DEFAULT_IDLE_TIMEOUT_MS;
}

function makePoolError(code, message) {
  const err = new Error(message);
  err.code = code;
  return err;
}

function sliceToTransferable(view, startElem, elemCount) {
  const TypedCtor = view.constructor;
  const copy = new TypedCtor(elemCount);
  copy.set(view.subarray(startElem, startElem + elemCount));
  return copy;
}

function toFloat64ArrayCopy(arr) {
  if (arr instanceof Float64Array) return arr.slice();
  return Float64Array.from(arr);
}

export class CpuWorkerPool {
  constructor(options = {}) {
    this.maxWorkers = resolveMaxCpuWorkers(options.maxWorkers);
    this.idleTimeoutMs = resolveIdleTimeoutMs(options.idleTimeoutMs);
    this.defaultTaskTimeoutMs = Number.isFinite(Number(options.defaultTaskTimeoutMs)) && Number(options.defaultTaskTimeoutMs) > 0
      ? Math.trunc(Number(options.defaultTaskTimeoutMs))
      : DEFAULT_TASK_TIMEOUT_MS;
    this.maxQueueSize = Number.isInteger(options.maxQueueSize) && options.maxQueueSize >= 1
      ? options.maxQueueSize
      : DEFAULT_MAX_QUEUE_SIZE;
    this.workerUrl = options.workerUrl || DEFAULT_WORKER_URL;
    this.workerData = options.workerData && typeof options.workerData === 'object'
      ? { cpuWorkerPool: true, ...options.workerData }
      : { cpuWorkerPool: true };
    this.thresholds = {
      ...DEFAULT_THRESHOLDS,
      ...(options.thresholds && typeof options.thresholds === 'object' ? options.thresholds : {}),
    };

    this._slots = [];
    this._queue = [];
    this._nextTaskId = 1;
    this._nextSlotId = 1;
    this._disposed = false;
    this._disposePromise = null;
    this._stats = {
      spawnedTotal: 0,
      crashedWorkers: 0,
      idleEvictedWorkers: 0,
      completedTasks: 0,
      failedTasks: 0,
      timedOutTasks: 0,
      abortedTasks: 0,
      mainThreadFastPathTasks: 0,
    };
  }

  get disposed() {
    return this._disposed;
  }

  stats() {
    let busyWorkers = 0;
    let idleWorkers = 0;
    for (const slot of this._slots) {
      if (slot.exited) continue;
      if (slot.busy) busyWorkers += 1;
      else idleWorkers += 1;
    }
    return {
      maxWorkers: this.maxWorkers,
      idleTimeoutMs: this.idleTimeoutMs,
      totalWorkers: busyWorkers + idleWorkers,
      busyWorkers,
      idleWorkers,
      queueLength: this._queue.length,
      disposed: this._disposed,
      ...this._stats,
    };
  }

  _clearSlotIdleTimer(slot) {
    if (slot.idleTimer) {
      clearTimeout(slot.idleTimer);
      slot.idleTimer = null;
    }
  }

  _removeSlot(slot) {
    this._clearSlotIdleTimer(slot);
    slot.exited = true;
    const idx = this._slots.indexOf(slot);
    if (idx !== -1) this._slots.splice(idx, 1);
  }

  _scheduleIdleExit(slot) {
    this._clearSlotIdleTimer(slot);
    if (slot.exited || this._disposed) return;
    slot.worker.unref();
    if (this.idleTimeoutMs <= 0) return;
    slot.idleTimer = setTimeout(() => {
      slot.idleTimer = null;
      if (slot.exited || slot.busy || this._disposed) return;
      this._stats.idleEvictedWorkers += 1;
      this._removeSlot(slot);
      slot.worker.terminate().catch(() => {});
    }, this.idleTimeoutMs);
    if (typeof slot.idleTimer.unref === 'function') slot.idleTimer.unref();
  }

  _cleanupTask(task) {
    if (task.timer) {
      clearTimeout(task.timer);
      task.timer = null;
    }
    if (task.signal && task.onAbort) {
      task.signal.removeEventListener('abort', task.onAbort);
      task.onAbort = null;
    }
  }

  _spawnSlot() {
    const worker = new Worker(this.workerUrl, {
      workerData: this.workerData,
      execArgv: [],
    });
    const slot = {
      id: this._nextSlotId++,
      worker,
      busy: false,
      activeTask: null,
      idleTimer: null,
      exited: false,
      terminatedByPool: false,
    };
    this._stats.spawnedTotal += 1;
    this._slots.push(slot);

    const handleFatal = (err, reasonCode = 'CPU_WORKER_CRASHED') => {
      if (slot.exited) return;
      const wasExpected = slot.terminatedByPool || this._disposed;
      const active = slot.activeTask;
      slot.activeTask = null;
      slot.busy = false;
      this._removeSlot(slot);
      if (!wasExpected) {
        this._stats.crashedWorkers += 1;
      }
      if (active && !active.settled) {
        active.settled = true;
        this._cleanupTask(active);
        this._stats.failedTasks += 1;
        const msg = err?.message ? String(err.message) : `worker exited unexpectedly`;
        active.reject(makePoolError(reasonCode, msg));
      }
      if (!this._disposed) {
        this._drainQueue();
      }
    };

    worker.on('message', (msg) => {
      if (slot.exited) return;
      const active = slot.activeTask;
      if (!active || msg?.taskId !== active.id) return;
      slot.activeTask = null;
      slot.busy = false;
      if (active.settled) {
        this._scheduleIdleExit(slot);
        this._drainQueue();
        return;
      }
      active.settled = true;
      this._cleanupTask(active);
      if (msg.ok) {
        this._stats.completedTasks += 1;
        active.resolve(msg.result);
      } else {
        this._stats.failedTasks += 1;
        const err = new Error(msg.error?.message || 'CPU worker task failed');
        err.name = msg.error?.name || 'Error';
        err.code = msg.error?.code || 'CPU_WORKER_TASK_ERROR';
        active.reject(err);
      }
      this._drainQueue();
      if (!slot.busy && !slot.exited && !this._disposed) {
        this._scheduleIdleExit(slot);
      }
    });

    worker.on('error', (err) => handleFatal(err, 'CPU_WORKER_CRASHED'));
    worker.on('exit', (code) => {
      if (slot.exited) return;
      const err = new Error(`CPU worker exited with code ${code}`);
      handleFatal(err, 'CPU_WORKER_EXITED');
    });

    return slot;
  }

  _acquireSlot() {
    for (const slot of this._slots) {
      if (!slot.exited && !slot.busy) {
        this._clearSlotIdleTimer(slot);
        return slot;
      }
    }
    if (this._slots.length < this.maxWorkers) {
      return this._spawnSlot();
    }
    return null;
  }

  _dispatchToSlot(slot, task) {
    slot.busy = true;
    slot.activeTask = task;
    slot.worker.ref();

    const failAndReplace = (code, message, statKey) => {
      if (task.settled) return;
      task.settled = true;
      this._cleanupTask(task);
      this._stats[statKey] += 1;
      this._stats.failedTasks += 1;
      slot.terminatedByPool = true;
      slot.activeTask = null;
      slot.busy = false;
      this._removeSlot(slot);
      slot.worker.terminate().catch(() => {});
      task.reject(makePoolError(code, message));
      if (!this._disposed) this._drainQueue();
    };

    if (task.timeoutMs > 0) {
      task.timer = setTimeout(() => {
        failAndReplace('CPU_WORKER_TIMEOUT', `CPU task ${task.task} timed out after ${task.timeoutMs}ms`, 'timedOutTasks');
      }, task.timeoutMs);
      if (typeof task.timer.unref === 'function') task.timer.unref();
    }

    if (task.signal) {
      task.onAbort = () => {
        failAndReplace('CPU_WORKER_ABORTED', String(task.signal.reason?.message || 'CPU task aborted'), 'abortedTasks');
      };
      if (task.signal.aborted) {
        task.onAbort();
        return;
      }
      task.signal.addEventListener('abort', task.onAbort, { once: true });
    }

    try {
      slot.worker.postMessage(
        { taskId: task.id, task: task.task, payload: task.payload },
        task.transferList,
      );
    } catch (err) {
      if (!task.settled) {
        task.settled = true;
        this._cleanupTask(task);
        this._stats.failedTasks += 1;
        slot.activeTask = null;
        slot.busy = false;
        this._scheduleIdleExit(slot);
        task.reject(err);
        this._drainQueue();
      }
    }
  }

  _drainQueue() {
    if (this._disposed) return;
    while (this._queue.length > 0) {
      const slot = this._acquireSlot();
      if (!slot) break;
      const next = this._queue.shift();
      if (!next || next.settled) continue;
      if (next.signal?.aborted) {
        next.settled = true;
        this._cleanupTask(next);
        this._stats.abortedTasks += 1;
        this._stats.failedTasks += 1;
        next.reject(makePoolError('CPU_WORKER_ABORTED', String(next.signal.reason?.message || 'CPU task aborted')));
        continue;
      }
      this._dispatchToSlot(slot, next);
    }
  }

  runTask(taskName, payload, options = {}) {
    if (this._disposed) {
      return Promise.reject(makePoolError('CPU_WORKER_POOL_DISPOSED', 'CpuWorkerPool has been disposed'));
    }
    const signal = options.signal || null;
    if (signal?.aborted) {
      this._stats.abortedTasks += 1;
      this._stats.failedTasks += 1;
      return Promise.reject(makePoolError('CPU_WORKER_ABORTED', String(signal.reason?.message || 'CPU task aborted')));
    }
    if (this._queue.length >= this.maxQueueSize) {
      return Promise.reject(makePoolError('CPU_WORKER_QUEUE_FULL', `CpuWorkerPool queue exceeded ${this.maxQueueSize}`));
    }
    const timeoutMs = Number.isFinite(Number(options.timeoutMs)) && Number(options.timeoutMs) > 0
      ? Math.trunc(Number(options.timeoutMs))
      : this.defaultTaskTimeoutMs;
    const transferList = Array.isArray(options.transferList) ? options.transferList : [];

    return new Promise((resolve, reject) => {
      const task = {
        id: this._nextTaskId++,
        task: taskName,
        payload,
        transferList,
        timeoutMs,
        signal,
        onAbort: null,
        timer: null,
        settled: false,
        resolve,
        reject,
      };
      const slot = this._acquireSlot();
      if (slot) {
        this._dispatchToSlot(slot, task);
      } else {
        if (signal) {
          task.onAbort = () => {
            if (task.settled) return;
            task.settled = true;
            this._cleanupTask(task);
            const idx = this._queue.indexOf(task);
            if (idx !== -1) this._queue.splice(idx, 1);
            this._stats.abortedTasks += 1;
            this._stats.failedTasks += 1;
            task.reject(makePoolError('CPU_WORKER_ABORTED', String(signal.reason?.message || 'CPU task aborted')));
          };
          signal.addEventListener('abort', task.onAbort, { once: true });
        }
        this._queue.push(task);
      }
    });
  }

  /**
   * Batch dot-product or cosine scoring with small-batch main-thread fast path
   * and zero-copy SharedArrayBuffer / transferable ArrayBuffer multi-shard dispatch.
   */
  async scoreDotProductBatch({
    query,
    matrix,
    norms = null,
    dim,
    rowCount = undefined,
    cosine = false,
    timeoutMs = undefined,
    signal = null,
    shardCount = undefined,
    transferInput = false,
    forceWorker = false,
  }) {
    if (!Number.isInteger(dim) || dim <= 0) {
      throw new RangeError('dim must be a positive integer');
    }
    const totalRows = Math.floor(matrix.length / dim);
    const n = rowCount === undefined ? totalRows : Math.max(0, Math.trunc(rowCount));
    const elements = n * dim;

    if (n === 0 || this._disposed || (!forceWorker && (elements < this.thresholds.dotProductElements || n < 256))) {
      this._stats.mainThreadFastPathTasks += 1;
      return scoreDotProductBatchSync({ query, matrix, norms, dim, startRow: 0, rowCount: n, cosine });
    }

    const useCosine = Boolean(cosine || norms);
    const requestedShards = Number.isInteger(shardCount) && shardCount >= 1
      ? shardCount
      : Math.ceil(elements / Math.max(1, this.thresholds.dotProductElements));
    const shards = Math.max(1, Math.min(this.maxWorkers, n, requestedShards));
    const matrixShared = isSharedView(matrix);
    const normsShared = !norms || isSharedView(norms);
    const qTyped = (query instanceof Float32Array || query instanceof Float64Array)
      ? query
      : Float64Array.from(query);

    if (shards === 1) {
      if (matrixShared && normsShared) {
        const out = hasSharedArrayBuffer()
          ? new Float64Array(new SharedArrayBuffer(n * 8))
          : null;
        const res = await this.runTask('scoreDotProductBatch', {
          query: qTyped, matrix, norms, dim, startRow: 0, rowCount: n, cosine: useCosine, out,
        }, { timeoutMs, signal });
        return out || res;
      }
      const transferList = [];
      let matrixPayload = matrix;
      let normsPayload = norms;
      if (transferInput && matrix.byteOffset === 0 && matrix.byteLength === matrix.buffer.byteLength) {
        transferList.push(matrix.buffer);
      } else if (!matrixShared) {
        matrixPayload = sliceToTransferable(matrix, 0, n * dim);
        transferList.push(matrixPayload.buffer);
      }
      if (norms && !normsShared) {
        if (transferInput && norms.byteOffset === 0 && norms.byteLength === norms.buffer.byteLength) {
          transferList.push(norms.buffer);
        } else {
          normsPayload = sliceToTransferable(norms, 0, n);
          transferList.push(normsPayload.buffer);
        }
      }
      return this.runTask('scoreDotProductBatch', {
        query: qTyped, matrix: matrixPayload, norms: normsPayload, dim, startRow: 0, rowCount: n, cosine: useCosine,
      }, { transferList, timeoutMs, signal });
    }

    const sliceRows = Math.ceil(n / shards);
    const sharedOut = (matrixShared && normsShared && hasSharedArrayBuffer())
      ? new Float64Array(new SharedArrayBuffer(n * 8))
      : null;

    const jobs = [];
    for (let s = 0; s < shards; s += 1) {
      const start = s * sliceRows;
      if (start >= n) break;
      const count = Math.min(sliceRows, n - start);
      const qCopy = toFloat64ArrayCopy(qTyped);
      const transferList = [qCopy.buffer];
      if (sharedOut) {
        jobs.push(this.runTask('scoreDotProductBatch', {
          query: qCopy,
          matrix,
          norms,
          dim,
          startRow: start,
          rowCount: count,
          cosine: useCosine,
          out: sharedOut.subarray(start, start + count),
        }, { transferList, timeoutMs, signal }));
      } else {
        const subMatrix = matrixShared ? matrix : sliceToTransferable(matrix, start * dim, count * dim);
        if (!matrixShared) transferList.push(subMatrix.buffer);
        let subNorms = null;
        if (norms) {
          subNorms = normsShared ? norms : sliceToTransferable(norms, start, count);
          if (!normsShared) transferList.push(subNorms.buffer);
        }
        jobs.push(this.runTask('scoreDotProductBatch', {
          query: qCopy,
          matrix: subMatrix,
          norms: subNorms,
          dim,
          startRow: (matrixShared && normsShared) ? start : 0,
          rowCount: count,
          cosine: useCosine,
        }, { transferList, timeoutMs, signal }).then((chunk) => ({ start, chunk })));
      }
    }

    const results = await Promise.all(jobs);
    if (sharedOut) return sharedOut;
    const merged = new Float64Array(n);
    for (const { start, chunk } of results) {
      merged.set(chunk, start);
    }
    return merged;
  }

  /**
   * Batch L2 normalization (with optional Matryoshka truncation or unit-norm validation).
   */
  async normalizeVectorsBatch({
    data,
    dim,
    rowCount = undefined,
    targetDim = null,
    checkUnitNorm = false,
    unitNormTolerance = 0.02,
    transferInput = false,
    timeoutMs = undefined,
    signal = null,
    shardCount = undefined,
    forceWorker = false,
  }) {
    if (!Number.isInteger(dim) || dim <= 0) {
      throw new RangeError('dim must be a positive integer');
    }
    const effDim = targetDim === null || targetDim === undefined ? dim : Number(targetDim);
    const totalRows = Math.floor(data.length / dim);
    const n = rowCount === undefined ? totalRows : Math.max(0, Math.trunc(rowCount));
    const elements = n * dim;

    if (n === 0 || this._disposed || (!forceWorker && (elements < this.thresholds.normalizeElements || n < 64))) {
      this._stats.mainThreadFastPathTasks += 1;
      return normalizeVectorsBatchSync({
        data, dim, startRow: 0, rowCount: n, targetDim: effDim, checkUnitNorm, unitNormTolerance,
      });
    }

    const requestedShards = Number.isInteger(shardCount) && shardCount >= 1
      ? shardCount
      : Math.ceil(elements / Math.max(1, this.thresholds.normalizeElements));
    const shards = Math.max(1, Math.min(this.maxWorkers, n, requestedShards));
    const dataShared = isSharedView(data);

    if (shards === 1) {
      const transferList = [];
      let payloadData = data;
      if (!dataShared) {
        if (transferInput && data.byteOffset === 0 && data.byteLength === data.buffer.byteLength) {
          transferList.push(data.buffer);
        } else {
          payloadData = sliceToTransferable(data, 0, n * dim);
          transferList.push(payloadData.buffer);
        }
      }
      return this.runTask('normalizeVectorsBatch', {
        data: payloadData, dim, startRow: 0, rowCount: n, targetDim: effDim, checkUnitNorm, unitNormTolerance,
      }, { transferList, timeoutMs, signal });
    }

    const sliceRows = Math.ceil(n / shards);
    const sharedOut = (dataShared && hasSharedArrayBuffer())
      ? new Float32Array(new SharedArrayBuffer(n * effDim * 4))
      : null;

    const jobs = [];
    for (let s = 0; s < shards; s += 1) {
      const start = s * sliceRows;
      if (start >= n) break;
      const count = Math.min(sliceRows, n - start);
      const transferList = [];
      if (sharedOut) {
        jobs.push(this.runTask('normalizeVectorsBatch', {
          data,
          dim,
          startRow: start,
          rowCount: count,
          targetDim: effDim,
          checkUnitNorm,
          unitNormTolerance,
          out: sharedOut.subarray(start * effDim, (start + count) * effDim),
        }, { transferList, timeoutMs, signal }));
      } else {
        const subData = dataShared ? data : sliceToTransferable(data, start * dim, count * dim);
        if (!dataShared) transferList.push(subData.buffer);
        jobs.push(this.runTask('normalizeVectorsBatch', {
          data: subData,
          dim,
          startRow: dataShared ? start : 0,
          rowCount: count,
          targetDim: effDim,
          checkUnitNorm,
          unitNormTolerance,
        }, { transferList, timeoutMs, signal }).then((chunk) => ({ start, chunk })));
      }
    }

    const results = await Promise.all(jobs);
    if (sharedOut) return sharedOut;
    const merged = new Float32Array(n * effDim);
    for (const { start, chunk } of results) {
      merged.set(chunk, start * effDim);
    }
    return merged;
  }

  /**
   * Batch L2 norm computation over flat matrix rows.
   */
  async computeVectorNormsBatch({
    matrix,
    dim,
    rowCount = undefined,
    timeoutMs = undefined,
    signal = null,
    shardCount = undefined,
    forceWorker = false,
  }) {
    if (!Number.isInteger(dim) || dim <= 0) {
      throw new RangeError('dim must be a positive integer');
    }
    const totalRows = Math.floor(matrix.length / dim);
    const n = rowCount === undefined ? totalRows : Math.max(0, Math.trunc(rowCount));
    const elements = n * dim;

    if (n === 0 || this._disposed || (!forceWorker && (elements < this.thresholds.dotProductElements || n < 256))) {
      this._stats.mainThreadFastPathTasks += 1;
      return computeVectorNormsBatchSync({ matrix, dim, startRow: 0, rowCount: n });
    }

    const requestedShards = Number.isInteger(shardCount) && shardCount >= 1
      ? shardCount
      : Math.ceil(elements / Math.max(1, this.thresholds.dotProductElements));
    const shards = Math.max(1, Math.min(this.maxWorkers, n, requestedShards));
    const matrixShared = isSharedView(matrix);
    const sliceRows = Math.ceil(n / shards);
    const sharedOut = (matrixShared && hasSharedArrayBuffer())
      ? new Float64Array(new SharedArrayBuffer(n * 8))
      : null;

    const jobs = [];
    for (let s = 0; s < shards; s += 1) {
      const start = s * sliceRows;
      if (start >= n) break;
      const count = Math.min(sliceRows, n - start);
      const transferList = [];
      if (sharedOut) {
        jobs.push(this.runTask('computeVectorNormsBatch', {
          matrix, dim, startRow: start, rowCount: count, out: sharedOut.subarray(start, start + count),
        }, { transferList, timeoutMs, signal }));
      } else {
        const subMatrix = matrixShared ? matrix : sliceToTransferable(matrix, start * dim, count * dim);
        if (!matrixShared) transferList.push(subMatrix.buffer);
        jobs.push(this.runTask('computeVectorNormsBatch', {
          matrix: subMatrix, dim, startRow: matrixShared ? start : 0, rowCount: count,
        }, { transferList, timeoutMs, signal }).then((chunk) => ({ start, chunk })));
      }
    }

    const results = await Promise.all(jobs);
    if (sharedOut) return sharedOut;
    const merged = new Float64Array(n);
    for (const { start, chunk } of results) merged.set(chunk, start);
    return merged;
  }

  /**
   * Batch Unicode/CJK+ASCII token counting with small-batch fast path.
   */
  async tokenizeCountBatch({
    texts,
    includeBigrams = true,
    maxTokensPerText = 4096,
    timeoutMs = undefined,
    signal = null,
    shardCount = undefined,
    forceWorker = false,
  }) {
    if (!Array.isArray(texts)) throw new TypeError('texts must be an array of strings');
    if (texts.length === 0) return [];
    let totalChars = 0;
    for (let i = 0; i < texts.length; i += 1) totalChars += texts[i] ? String(texts[i]).length : 0;

    if (this._disposed || (!forceWorker && (totalChars < this.thresholds.tokenizeChars || texts.length < 2))) {
      this._stats.mainThreadFastPathTasks += 1;
      return tokenizeCountBatchSync({ texts, includeBigrams, maxTokensPerText });
    }

    const requestedShards = Number.isInteger(shardCount) && shardCount >= 1
      ? shardCount
      : Math.ceil(totalChars / Math.max(1, this.thresholds.tokenizeChars));
    const shards = Math.max(1, Math.min(this.maxWorkers, texts.length, requestedShards));
    if (shards === 1) {
      return this.runTask('tokenizeCountBatch', { texts, includeBigrams, maxTokensPerText }, { timeoutMs, signal });
    }

    const sliceLen = Math.ceil(texts.length / shards);
    const jobs = [];
    for (let s = 0; s < shards; s += 1) {
      const start = s * sliceLen;
      if (start >= texts.length) break;
      const end = Math.min(texts.length, start + sliceLen);
      jobs.push(
        this.runTask('tokenizeCountBatch', {
          texts: texts.slice(start, end),
          includeBigrams,
          maxTokensPerText,
        }, { timeoutMs, signal }).then((chunk) => ({ start, chunk })),
      );
    }
    const parts = await Promise.all(jobs);
    const merged = new Array(texts.length);
    for (const { start, chunk } of parts) {
      for (let i = 0; i < chunk.length; i += 1) merged[start + i] = chunk[i];
    }
    return merged;
  }

  dispose() {
    if (this._disposePromise) return this._disposePromise;
    this._disposed = true;
    const queued = this._queue.splice(0);
    for (const task of queued) {
      if (!task.settled) {
        task.settled = true;
        this._cleanupTask(task);
        this._stats.failedTasks += 1;
        task.reject(makePoolError('CPU_WORKER_POOL_DISPOSED', 'CpuWorkerPool disposed'));
      }
    }
    const slots = this._slots.slice();
    this._slots.length = 0;
    const terminations = slots.map((slot) => {
      this._clearSlotIdleTimer(slot);
      slot.exited = true;
      slot.terminatedByPool = true;
      if (slot.activeTask && !slot.activeTask.settled) {
        const active = slot.activeTask;
        slot.activeTask = null;
        active.settled = true;
        this._cleanupTask(active);
        this._stats.failedTasks += 1;
        active.reject(makePoolError('CPU_WORKER_POOL_DISPOSED', 'CpuWorkerPool disposed'));
      }
      slot.worker.removeAllListeners();
      return slot.worker.terminate().catch(() => {});
    });
    this._disposePromise = Promise.all(terminations).then(() => undefined);
    return this._disposePromise;
  }
}

let sharedPool = null;

export function getSharedCpuWorkerPool(options = undefined) {
  if (!sharedPool || sharedPool.disposed) {
    sharedPool = new CpuWorkerPool(options);
  }
  return sharedPool;
}

export async function disposeSharedCpuWorkerPool() {
  if (!sharedPool) return;
  const p = sharedPool;
  sharedPool = null;
  await p.dispose();
}

export {
  computeRowNorm,
  computeVectorNormsBatchSync,
  normalizeVectorsBatchSync,
  scoreDotProductBatchSync,
  tokenizeCountBatchSync,
};
