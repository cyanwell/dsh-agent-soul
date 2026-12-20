// src/db/echo-query-worker.mjs —— 大库非阻塞 ECHO 真索引检索 Worker
// 避免在十余 GB 生产 meta.sqlite 上，每次 /api/echo/search 都在 Node 主线程触发
// echo_words_fts 全表 GROUP BY 扫描（耗时 14–107 秒），彻底消除主线程冻结。

import { embeddingIdentity, matchesRegisteredSpace, getFallbackProvider } from './echo-vector-space.mjs';
import { isMainThread, parentPort, SHARE_ENV, Worker, workerData } from 'node:worker_threads';
import { fileURLToPath } from 'node:url';
import { statSync } from 'node:fs';
import { openDatabase } from './engine.mjs';
import { resolveTernaryKernelEndpoint } from './echo-ternary-client.mjs';

const ECHO_BUSY_TIMEOUT_MS = 20;
const HYBRID_DEADLINE_MS = 15_000;
export const FTS_DEFAULT_TIMEOUT_MS = 10_000;
export const FTS_MAX_TIMEOUT_MS = 30_000;
const FTS_BUDGET_HEADROOM_MS = 500;
const MAX_FTS_CONCURRENCY = 4;
const DEFAULT_SNIPPET_CHARS = 280;
let hybridWorker;
let idleFtsWorker = null;
let activeFtsWorkers = 0;
let ftsWorkerGeneration = 0;
let nextRequestId = 0;
let nextObserverId = 0;
const windowObservers = new WeakMap();
const shortReadLeases = new WeakMap();

/** Strip non-cloneable function fields (e.g. `.project`) before postMessage structured clone. */
export function sanitizeIsotropyFrameForWorker(frame) {
  if (!frame || typeof frame !== 'object') return frame;
  const clean = {};
  for (const [key, val] of Object.entries(frame)) {
    if (typeof val === 'function') continue;
    if (val && typeof val === 'object' && !ArrayBuffer.isView(val) && !(val instanceof ArrayBuffer) && !Array.isArray(val)) {
      const nested = {};
      for (const [nk, nv] of Object.entries(val)) {
        if (typeof nv !== 'function') nested[nk] = nv;
      }
      clean[key] = nested;
    } else {
      clean[key] = val;
    }
  }
  return clean;
}

function sanitizeRecallSnapshotForWorker(snapshot) {
  if (!snapshot || typeof snapshot !== 'object') return snapshot;
  if (typeof snapshot.toWorkerData === 'function') {
    try { return snapshot.toWorkerData(); } catch {}
  }
  const clean = {};
  for (const [key, val] of Object.entries(snapshot)) {
    if (typeof val === 'function') continue;
    if (key === 'frameSnapshot' && val && typeof val === 'object') {
      clean[key] = sanitizeIsotropyFrameForWorker(val);
    } else {
      clean[key] = val;
    }
  }
  return clean;
}

export function isEchoReadLocked(err) {
  return /^(?:STORE_BUSY|SQLITE_(?:BUSY|LOCKED)(?:_\w+)?)$/.test(err?.code || '') || (Number(err?.errcode) & 255) === 5
    || (Number(err?.errcode) & 255) === 6 || /database (?:table )?is (?:locked|busy)/i.test(err?.message || '');
}

export function emptyEchoRecall(code) {
  if (code !== 'ECHO_QUERY_ABORTED') console.warn('[echo-query] recall degraded: ' + code);
  return { ok: true, abstained: true, abstainReason: code, verdict: 'abstain', confidence: 0, results: [], items: [] };
}

export function awaitEchoAbortable(value, signal) {
  if (!signal) return value;
  const work = Promise.resolve(value);
  return new Promise((resolve, reject) => {
    const abort = () => reject(signal.reason);
    if (signal.aborted) abort();
    else signal.addEventListener('abort', abort, { once: true });
    const finish = (settle) => (result) => {
      signal.removeEventListener('abort', abort);
      settle(result);
    };
    work.then(finish(resolve), finish(reject));
  });
}

export function withShortEchoReadTimeout(db, read) {
  let lease = shortReadLeases.get(db);
  if (!lease) {
    const original = Number(db.prepare('PRAGMA busy_timeout').get().timeout);
    if (original === 0) return read();
    db.exec('PRAGMA busy_timeout = 0');
    lease = { count: 0, original };
    shortReadLeases.set(db, lease);
  }
  lease.count += 1;
  const release = () => {
    if (--lease.count !== 0) return;
    shortReadLeases.delete(db);
    if (db.isOpen !== false) db.exec('PRAGMA busy_timeout = ' + lease.original);
  };
  let result;
  try { result = read(); }
  catch (err) { release(); throw err; }
  if (result && typeof result.then === 'function') return Promise.resolve(result).finally(release);
  release();
  return result;
}

function updateWorkerLifetime(state) {
  if (state.stopped) return;
  if (state.retiring && ![...state.pending.values()].some((pending) => !pending.cancelCode)) {
    if (!state.terminating) {
      state.terminating = true;
      state.worker.terminate().catch(() => {});
    }
  } else if (state.pending.size === 0) {
    state.worker.unref();
  }
}

function settleHybrid(state, id, result, code) {
  const pending = state.pending.get(id);
  if (!pending) return;
  clearTimeout(pending.timer);
  pending.signal?.removeEventListener('abort', pending.abort);
  state.pending.delete(id);
  updateWorkerLifetime(state);
  pending.resolve(code ? emptyEchoRecall(code) : result);
}

function getHybridWorker() {
  if (hybridWorker) return hybridWorker;
  const worker = new Worker(new URL(import.meta.url), {
    workerData: { hybrid: true }, execArgv: [], env: SHARE_ENV,
  });
  const state = { worker, pending: new Map(), cancelled: new Map(), stopped: false, retiring: false, terminating: false };
  hybridWorker = state;
  const stop = () => {
    if (state.stopped) return;
    state.stopped = true;
    if (hybridWorker === state) hybridWorker = undefined;
    for (const [id, pending] of state.pending) {
      settleHybrid(state, id, null, pending.cancelCode || 'ECHO_QUERY_WORKER_UNAVAILABLE');
    }
    for (const timer of state.cancelled.values()) clearTimeout(timer);
    state.cancelled.clear();
  };
  worker.on('error', stop);
  worker.on('exit', stop);
  worker.on('message', async (msg) => {
    if (state.stopped) return;
    const pending = state.pending.get(msg.id);
    if (msg.callback) {
      if (!pending || pending.cancelCode) return;
      try {
        const value = await pending.callbacks[msg.callback](...msg.args);
        if (state.pending.has(msg.id) && !pending.cancelCode) worker.postMessage({ callbackId: msg.callbackId, value });
      } catch (err) {
        if (state.pending.has(msg.id) && !pending.cancelCode) {
          worker.postMessage({ callbackId: msg.callbackId, error: {
            message: String(err?.message || err),
            code: typeof err?.code === 'string' ? err.code : undefined,
            errcode: typeof err?.errcode === 'number' ? err.errcode : undefined,
          } });
        }
      }
    } else {
      clearTimeout(state.cancelled.get(msg.id));
      state.cancelled.delete(msg.id);
      settleHybrid(state, msg.id, msg.result, pending?.cancelCode || msg.code);
    }
  });
  return state;
}

// data_version values are local to a SQLite connection. Only compare samples
// from the same caller connection, which remains open while the worker reads.
function readWindowObserver(db, dbPath) {
  if (db.isTransaction || db.isOpen === false) return null;
  try {
    const file = statSync(dbPath, { bigint: true });
    const identity = `${file.dev}:${file.ino}:${file.birthtimeNs}`;
    let observer = windowObservers.get(db);
    if (!observer) {
      observer = { id: ++nextObserverId, identity };
      windowObservers.set(db, observer);
    }
    if (observer.identity !== identity) return null;
    const versions = withShortEchoReadTimeout(db, () => [
      db.prepare('PRAGMA data_version').get().data_version,
      db.prepare('SELECT total_changes() AS n').get().n,
    ]);
    return [observer.id, identity, file.mtimeNs, file.ctimeNs, file.size, ...versions].join(':');
  } catch {
    return null;
  }
}


/** Dispatch file-backed hybrid retrieval while keeping model callbacks with their owners. */
export function queryHybridInWorker(db, query, options, defaultGenome) {
  const dbPath = db.location?.();
  if (!dbPath || db.isTransaction || options.vectorSearchFn) return null;
  const {
    db: _db,
    store,
    dbOrStore,
    embedder,
    reranker,
    rerankerFn,
    resolveEmbedderForModel,
    fallbackEmbedders,
    vectorDb,
    signal,
    isotropyFrame,
    recallSnapshot,
    ...rest
  } = options;
  const vectorHandle = vectorDb?.db ?? vectorDb;
  const vectorDbPath = vectorHandle?.location?.();
  if (vectorDb && (!vectorDbPath || vectorHandle.isTransaction)) return null;
  const callbacks = {};
  if (typeof embedder?.embedQueries === 'function') callbacks.embed = embedder.embedQueries.bind(embedder);
  if (typeof rerankerFn === 'function') callbacks.rerank = rerankerFn;
  const hasFallbackMap = Boolean(
    fallbackEmbedders && (
      (fallbackEmbedders instanceof Map && fallbackEmbedders.size > 0)
      || (!(fallbackEmbedders instanceof Map) && typeof fallbackEmbedders === 'object' && Object.keys(fallbackEmbedders).length > 0)
    ),
  );
  const hasFallbackEmbedder = typeof resolveEmbedderForModel === 'function' || hasFallbackMap;
  if (hasFallbackEmbedder) {
    callbacks.embedFallback = async (modelMeta, texts) => {
      let provider = getFallbackProvider(fallbackEmbedders, modelMeta);
      if (!provider && typeof resolveEmbedderForModel === 'function') {
        provider = await resolveEmbedderForModel(modelMeta);
      }
      if (!provider || !matchesRegisteredSpace(provider.embedder || provider, modelMeta.space)) return [];
      if (Array.isArray(provider) || ArrayBuffer.isView(provider)) {
        return [{ vector: provider }];
      }
      if (provider.vector && (Array.isArray(provider.vector) || ArrayBuffer.isView(provider.vector))) {
        return [{ vector: provider.vector }];
      }
      const embObj = typeof provider.embedQueries === 'function'
        ? provider
        : (provider.embedder && typeof provider.embedder.embedQueries === 'function' ? provider.embedder : null);
      if (!embObj) return [];
      const embedded = await embObj.embedQueries(Array.isArray(texts) ? texts : [String(texts ?? '')]);
      if (!Array.isArray(embedded)) return [];
      return embedded.map((item) => {
        if (!item) return null;
        if (Array.isArray(item) || ArrayBuffer.isView(item)) return { vector: item };
        if (item.vector && (Array.isArray(item.vector) || ArrayBuffer.isView(item.vector))) {
          return { vector: item.vector };
        }
        return null;
      });
    };
  }
  const workerOptions = {
    ...rest,
    ...(isotropyFrame !== undefined ? { isotropyFrame: sanitizeIsotropyFrameForWorker(isotropyFrame) } : {}),
    ...(recallSnapshot !== undefined ? { recallSnapshot: sanitizeRecallSnapshotForWorker(recallSnapshot) } : {}),
    genome: rest.genome ?? defaultGenome,
    ternaryEndpoint: resolveTernaryKernelEndpoint(rest.ternaryEndpoint || rest.kernelEndpoint || null),
    ...(callbacks.embed ? { embedder: {
      fingerprint: embeddingIdentity(embedder),
      deferred: embedder.deferred === true,
      dimension: embedder.dimension || embedder.fingerprint?.dimension || embedder.modelSpec?.dimension,
      modelId: embedder.fingerprint?.modelId || embedder.modelSpec?.modelId || embedder.modelId,
    } } : {}),
    ...(hasFallbackEmbedder ? { hasFallbackEmbedder: true } : {}),
    ...(callbacks.rerank ? { rerank: true } : {}),
  };
  const explicitDeadlineMs = Number.isFinite(Number(rest.timeoutMs)) && Number(rest.timeoutMs) > 0
    ? Math.trunc(Number(rest.timeoutMs))
    : (Number.isFinite(Number(rest.budgetMs)) && Number(rest.budgetMs) > 0
      ? Math.trunc(Number(rest.budgetMs))
      : HYBRID_DEADLINE_MS);
  const observe = rest.enableVector !== false && (rest.queryVector || callbacks.embed || callbacks.embedFallback);
  const startedAt = Date.now();
  // An explicit split handle may switch frames independently of the meta DB.
  const readVersion = () => {
    const meta = readWindowObserver(db, dbPath);
    if (!meta || !vectorDbPath) return meta;
    const split = readWindowObserver(vectorHandle, vectorDbPath);
    return split ? meta + '|' + split : null;
  };
  const dispatch = (windowVersion, deadlineMs = explicitDeadlineMs) => dispatchQuery(
    { dbPath, vectorDbPath, query, options: workerOptions, windowVersion }, callbacks, signal, deadlineMs,
  );
  const version = observe ? readVersion() : null;
  if (!version) return dispatch(null);
  return dispatch(version).then((result) => {
    if (!result || result.abstainReason?.startsWith('ECHO_QUERY_') || readVersion() === version) return result;
    // A writer committed while this request was in flight. Re-run once using
    // the worker's own SQLite validation, without borrowing the caller stamp.
    return dispatch(null, Math.max(1, explicitDeadlineMs - (Date.now() - startedAt)));
  });
}

export function buildEchoL0InWorker(dbPath, signal) {
  return dispatchQuery({ dbPath, buildL0: true }, {}, signal);
}

function dispatchQuery(request, callbacks, signal, deadlineMs = HYBRID_DEADLINE_MS) {
  if (signal?.aborted) return Promise.resolve(emptyEchoRecall('ECHO_QUERY_ABORTED'));
  return new Promise((resolve) => {
    let state;
    try { state = getHybridWorker(); }
    catch { resolve(emptyEchoRecall('ECHO_QUERY_WORKER_UNAVAILABLE')); return; }
    const { worker } = state;
    const id = ++nextRequestId;
    const cancelled = new Int32Array(new SharedArrayBuffer(4));
    const cancel = (code) => {
      const pending = state.pending.get(id);
      if (!pending || pending.cancelCode) return;
      pending.cancelCode = code;
      Atomics.store(cancelled, 0, 1);
      clearTimeout(pending.timer);
      // Drain healthy siblings on this worker. Fresh requests go to a different
      // worker once a cancellation fails to acknowledge within its grace period.
      state.cancelled.set(id, setTimeout(() => {
        state.cancelled.delete(id);
        state.retiring = true;
        if (hybridWorker === state) hybridWorker = undefined;
        updateWorkerLifetime(state);
      }, 1000).unref());
      try { worker.postMessage({ cancel: id }); }
      catch { settleHybrid(state, id, null, code); return; }
      if (code === 'ECHO_QUERY_TIMEOUT') settleHybrid(state, id, null, code);
      else pending.timer = setTimeout(() => settleHybrid(state, id, null, code), 75);
    };
    const abort = () => cancel('ECHO_QUERY_ABORTED');
    const timer = setTimeout(() => cancel('ECHO_QUERY_TIMEOUT'), deadlineMs);
    state.pending.set(id, { resolve, timer, callbacks, signal, abort });
    signal?.addEventListener('abort', abort, { once: true });
    worker.ref();
    try { worker.postMessage({ id, cancelled, ...request }); }
    catch { settleHybrid(state, id, null, 'ECHO_QUERY_WORKER_INPUT'); }
  });
}

function serveHybridQueries() {
  const callbacks = new Map();
  const active = new Map();
  let nextCallbackId = 0;
  const rpc = (id, callback, args) => new Promise((resolve, reject) => {
    const callbackId = ++nextCallbackId;
    callbacks.set(callbackId, { id, resolve, reject });
    parentPort.postMessage({ id, callbackId, callback, args });
  });
  parentPort.on('message', async (msg) => {
    if (msg.cancel) {
      const controller = active.get(msg.cancel);
      if (!controller) return;
      controller.abort();
      for (const [key, pending] of callbacks) {
        if (pending.id !== msg.cancel) continue;
        callbacks.delete(key);
        pending.reject(controller.signal.reason);
      }
      return;
    }
    if (msg.callbackId) {
      const pending = callbacks.get(msg.callbackId);
      if (!pending) return;
      callbacks.delete(msg.callbackId);
      if (msg.error !== undefined) pending.reject(Object.assign(new Error(msg.error.message), {
        code: msg.error.code, errcode: msg.error.errcode,
      }));
      else pending.resolve(msg.value);
      return;
    }
    const { id, dbPath, vectorDbPath, query, options, buildL0, cancelled, windowVersion } = msg;
    const controller = new AbortController();
    const { signal } = controller;
    const checkCancelled = () => {
      if (Atomics.load(cancelled, 0)) controller.abort();
      signal.throwIfAborted();
    };
    let embedCallbackMs = 0;
    const modelCallback = (kind) => async (...args) => {
      checkCancelled();
      const cbStart = Date.now();
      try {
        return await rpc(id, kind, args);
      } finally {
        if (kind === 'embed' || kind === 'embedFallback') embedCallbackMs += Date.now() - cbStart;
      }
    };
    active.set(id, controller);
    let db;
    let vectorStore;
    let response;
    try {
      checkCancelled();
      db = openDatabase(dbPath, { readOnly: true });
      db.exec('PRAGMA busy_timeout = ' + ECHO_BUSY_TIMEOUT_MS);
      // Check for an exclusive lock before channel helpers can absorb SQLite errors.
      db.prepare('SELECT name FROM sqlite_schema LIMIT 1').get();
      if (buildL0) {
        const { createReflexArcEngine } = await import('./echo-reflex.mjs');
        checkCancelled();
        db.exec('BEGIN DEFERRED');
        try {
          db.prepare('SELECT name FROM sqlite_schema LIMIT 1').get();
          const engine = createReflexArcEngine({ db, autoSyncFitness: false });
          checkCancelled();
          const l0Index = engine.getL0IndexSnapshot();
          response = l0Index.lastRefreshedAt
            ? { id, result: { ok: true, l0Index } }
            : { id, code: 'ECHO_QUERY_BUSY' };
        } finally { db.exec('ROLLBACK'); }
        return;
      }
      const [{ echoHybridSearch }, { openVectorsStore, resolveVectorsDbForMetaDb }] = await Promise.all([
        import('./echo-hybrid-search.mjs'),
        import('./vectors-store.mjs'),
      ]);
      if (windowVersion) {
        const { setWindowObserverVersion } = await import('./echo-vector-cache.mjs');
        setWindowObserverVersion(db, windowVersion);
      }
      checkCancelled();
      const splitPath = vectorDbPath || (options.preferMetaOnly !== true ? resolveVectorsDbForMetaDb(db) : null);
      if (splitPath) {
        try { vectorStore = openVectorsStore(splitPath, { readOnly: true, timeoutMs: ECHO_BUSY_TIMEOUT_MS }); }
        catch (err) { if (vectorDbPath || isEchoReadLocked(err)) throw err; }
      }
      if (windowVersion && vectorDbPath && vectorStore) {
        const { setWindowObserverVersion } = await import('./echo-vector-cache.mjs');
        setWindowObserverVersion(vectorStore.db, windowVersion);
      }
      const result = await echoHybridSearch(db, query, {
        ...options,
        signal,
        checkCancelled,
        ...(options.embedder ? { embedder: { ...options.embedder, embedQueries: modelCallback('embed') } } : {}),
        ...(options.hasFallbackEmbedder === true ? {
          resolveEmbedderForModel: async (modelMeta) => ({
            embedQueries: (texts) => modelCallback('embedFallback')(modelMeta, texts),
          }),
        } : {}),
        ...(options.rerank ? { rerankerFn: modelCallback('rerank') } : {}),
        preferMetaOnly: !vectorStore,
        vectorDb: vectorStore?.db,
      });
      checkCancelled();
      if (result && typeof result === 'object') {
        const existingTimings = result.stageTimings && typeof result.stageTimings === 'object' ? result.stageTimings : {};
        result.stageTimings = {
          ...existingTimings,
          vectorMs: existingTimings.vectorMs ?? Number(result.channels?.vector?.ms ?? embedCallbackMs),
          workerFallback: false,
          timedOut: false,
        };
      }
      if (options.workerHydrateLimit) {
        const { hydrateFullTextsForL2 } = await import('./echo-reflex.mjs');
        checkCancelled();
        const items = result.results.length || !options.includeRawOnAbstain ? result.results : result.rawCandidates;
        if (items?.length) {
          const head = hydrateFullTextsForL2(db, items.slice(0, options.workerHydrateLimit));
          items.splice(0, head.length, ...head);
        }
        result.workerHydrated = true;
      }
      response = { id, result };
    } catch (err) {
      response = { id, code: signal.aborted ? 'ECHO_QUERY_ABORTED'
        : isEchoReadLocked(err) ? 'ECHO_QUERY_BUSY' : 'ECHO_QUERY_WORKER_FAILED' };
    } finally {
      try { vectorStore?.close(); } catch {}
      try { db?.close(); } catch {}
      active.delete(id);
      if (response) parentPort.postMessage(response);
    }
  });
}

function createFtsWorkerSlot() {
  const generation = ++ftsWorkerGeneration;
  const worker = new Worker(new URL(import.meta.url), {
    workerData: { slot: 'fts' },
    execArgv: [],
    env: SHARE_ENV,
  });
  let resolveReady;
  const readyPromise = new Promise((resolve) => { resolveReady = resolve; });
  const slot = { worker, generation, stopped: false, busy: false, ready: false, readyPromise };
  const markReady = (msg) => {
    if (msg && msg.type === 'ready') {
      slot.ready = true;
      worker.off('message', markReady);
      resolveReady(true);
    }
  };
  const markDead = () => {
    slot.stopped = true;
    if (idleFtsWorker === slot) idleFtsWorker = null;
    resolveReady(false);
  };
  worker.on('message', markReady);
  worker.on('error', markDead);
  worker.on('exit', markDead);
  worker.unref();
  return slot;
}

function acquireFtsWorkerSlot() {
  if (idleFtsWorker && !idleFtsWorker.stopped && !idleFtsWorker.busy) {
    const slot = idleFtsWorker;
    idleFtsWorker = null;
    slot.busy = true;
    return slot;
  }
  const slot = createFtsWorkerSlot();
  slot.busy = true;
  return slot;
}

function releaseFtsWorkerSlot(slot) {
  if (!slot) return;
  slot.busy = false;
  if (slot.stopped) return;
  if (!idleFtsWorker) {
    idleFtsWorker = slot;
    slot.worker.unref();
    return;
  }
  slot.stopped = true;
  slot.worker.terminate().catch(() => {});
}

function respawnCleanIdleFtsWorker() {
  if (idleFtsWorker && !idleFtsWorker.stopped) return;
  try {
    idleFtsWorker = createFtsWorkerSlot();
  } catch {
    idleFtsWorker = null;
  }
}

export function disposeFtsWorkerPool() {
  if (idleFtsWorker) {
    const slot = idleFtsWorker;
    idleFtsWorker = null;
    slot.stopped = true;
    slot.worker.terminate().catch(() => {});
  }
}

export function getFtsWorkerPoolStats() {
  return {
    hasIdleWorker: Boolean(idleFtsWorker && !idleFtsWorker.stopped),
    idleGeneration: idleFtsWorker && !idleFtsWorker.stopped ? idleFtsWorker.generation : null,
    activeCount: activeFtsWorkers,
    totalSpawned: ftsWorkerGeneration,
  };
}

function buildFtsTimeoutResult(displayQuery, surface, ms) {
  return {
    ok: true,
    timedOut: true,
    query: displayQuery,
    surface,
    scanPath: null,
    matchMode: null,
    exhausted: false,
    matchCountComplete: false,
    aligned: null,
    items: [],
    results: [],
    count: 0,
    scanned: 0,
    candidateCount: 0,
    counts: { total: 0, words: 0, summaries: 0, candidates: 0, scanned: 0, batches: 0 },
    fallback: {
      used: false,
      from: 'strict_and',
      to: null,
      reason: 'timeout',
      matchedCount: 0,
      complete: false,
    },
    ms,
  };
}

/**
 * Independent FTS-only Worker slot (never loads vectors or isotropy frames).
 * Calls `searchEcho()` directly inside the worker and hard-terminates the worker
 * if wall-clock `timeoutMs` (default 10000ms, max 30000ms) is exceeded, then respawns a clean slot.
 */
export function queryFtsInWorker(opts = {}) {
  const t0 = Date.now();
  const o = opts && typeof opts === 'object' ? opts : {};
  const dbPath = o.dbPath ? String(o.dbPath) : '';
  const rawTerms = o.terms !== undefined ? o.terms : (o.q !== undefined ? o.q : o.query);
  const displayQuery = Array.isArray(rawTerms)
    ? rawTerms.map((x) => String(x || '').trim()).filter(Boolean).join(' ')
    : String(rawTerms == null ? '' : rawTerms).trim();
  const rawSurface = String(o.surface || 'both').trim().toLowerCase();
  const surface = rawSurface === 'all' ? 'both' : rawSurface;

  if (!dbPath || !displayQuery) {
    return Promise.resolve({
      ok: false,
      code: 'INVALID_INPUT',
      error: 'dbPath and query/terms are required',
      ms: Date.now() - t0,
    });
  }
  if (surface !== 'both' && surface !== 'words' && surface !== 'summaries') {
    return Promise.resolve({
      ok: false,
      code: 'INVALID_INPUT',
      error: 'surface must be words | summaries | both',
      ms: Date.now() - t0,
    });
  }
  if (activeFtsWorkers >= MAX_FTS_CONCURRENCY) {
    return Promise.resolve({
      ok: false,
      code: 'ECHO_SEARCH_BUSY',
      error: 'echo fts worker capacity reached',
      ms: Date.now() - t0,
    });
  }

  const timeoutMs = Number.isFinite(Number(o.timeoutMs)) && Number(o.timeoutMs) > 0
    ? Math.max(1, Math.min(FTS_MAX_TIMEOUT_MS, Math.trunc(Number(o.timeoutMs))))
    : FTS_DEFAULT_TIMEOUT_MS;
  const headroomMs = Math.min(FTS_BUDGET_HEADROOM_MS, Math.floor(timeoutMs * 0.15));
  const budgetMs = Number.isFinite(Number(o.budgetMs)) && Number(o.budgetMs) >= 0
    ? Math.trunc(Number(o.budgetMs))
    : Math.max(50, timeoutMs - headroomMs);

  return new Promise((resolve) => {
    let slot;
    try {
      slot = acquireFtsWorkerSlot();
    } catch (err) {
      resolve({
        ok: false,
        code: 'ECHO_SEARCH_FAILED',
        error: String((err && err.message) || err).slice(0, 300),
        ms: Date.now() - t0,
      });
      return;
    }

    activeFtsWorkers += 1;
    const id = ++nextRequestId;
    let settled = false;
    let timer = null;
    let startupTimer = null;

    const cleanupListeners = () => {
      slot.worker.off('message', onMessage);
      slot.worker.off('error', onError);
      slot.worker.off('exit', onExit);
    };

    const finish = (value, { keepSlot = true, respawn = false } = {}) => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      if (startupTimer) clearTimeout(startupTimer);
      cleanupListeners();
      activeFtsWorkers = Math.max(0, activeFtsWorkers - 1);
      if (keepSlot && !slot.stopped) {
        releaseFtsWorkerSlot(slot);
      } else {
        slot.busy = false;
        slot.stopped = true;
        slot.worker.terminate().catch(() => {});
        if (respawn) respawnCleanIdleFtsWorker();
      }
      resolve(value);
    };

    const onMessage = (msg) => {
      if (!msg || msg.id !== id) return;
      if (msg.ok) {
        const items = Array.isArray(msg.items) ? msg.items : (Array.isArray(msg.results) ? msg.results : []);
        finish({
          ...msg,
          ok: true,
          timedOut: Boolean(msg.timedOut),
          matchCountComplete: Boolean(msg.matchCountComplete),
          items,
          results: items,
          count: items.length,
          scanned: Number(msg.scanned ?? msg.counts?.scanned ?? 0),
          candidateCount: Number(msg.candidateCount ?? msg.counts?.candidates ?? 0),
          fallback: msg.fallback || {
            used: false,
            from: 'strict_and',
            to: null,
            reason: msg.timedOut ? 'timeout' : null,
            matchedCount: items.length,
            complete: !msg.timedOut,
          },
          ms: Date.now() - t0,
        }, { keepSlot: true });
      } else {
        finish({
          ok: false,
          code: msg.code || 'ECHO_SEARCH_FAILED',
          error: msg.error || 'ECHO FTS search failed',
          ms: Date.now() - t0,
        }, { keepSlot: true });
      }
    };

    const onError = (err) => {
      finish({
        ok: false,
        code: 'ECHO_SEARCH_FAILED',
        error: String((err && err.message) || err).slice(0, 300),
        ms: Date.now() - t0,
      }, { keepSlot: false, respawn: true });
    };

    const onExit = (code) => {
      finish({
        ok: false,
        code: 'ECHO_SEARCH_FAILED',
        error: 'echo fts worker exited with code ' + code,
        ms: Date.now() - t0,
      }, { keepSlot: false, respawn: true });
    };

    const startQueryAndTimer = () => {
      if (settled) return;
      if (slot.stopped) {
        finish({
          ok: false,
          code: 'ECHO_FTS_WORKER_STOPPED',
          error: 'ECHO_FTS_WORKER_STOPPED',
          timedOut: false,
          items: [],
          results: [],
          count: 0,
          ms: Date.now() - t0,
        }, { keepSlot: false, respawn: true });
        return;
      }
      timer = setTimeout(() => {
        finish(buildFtsTimeoutResult(displayQuery, surface, Date.now() - t0), {
          keepSlot: false,
          respawn: true,
        });
      }, timeoutMs);
      try {
        slot.worker.postMessage({
          id,
          dbPath,
          terms: rawTerms,
          surface,
          limit: o.limit ?? 20,
          includeNonDialogue: Boolean(o.includeNonDialogue),
          echoSourceId: o.echoSourceId || null,
          sources: Array.isArray(o.sources) ? o.sources : null,
          since: o.since || null,
          until: o.until || null,
          budgetMs,
          enableSoftOrFallback: o.enableSoftOrFallback,
          includeCold: o.includeCold,
          forceCold: o.forceCold,
          libraryDir: o.libraryDir || null,
          viewer: o.viewer,
        });
      } catch (err) {
        finish({
          ok: false,
          code: 'ECHO_SEARCH_FAILED',
          error: String((err && err.message) || err).slice(0, 300),
          ms: Date.now() - t0,
        }, { keepSlot: false, respawn: true });
      }
    };

    slot.worker.on('message', onMessage);
    slot.worker.on('error', onError);
    slot.worker.on('exit', onExit);
    slot.worker.ref();

    if (slot.ready) {
      startQueryAndTimer();
    } else {
      // 冷启动阶段先等 Worker 完成 ESM 模块加载并握手 ready（上限 10s），避免冷启时间误触发查询墙钟超时死循环
      const startupCapMs = Math.max(10_000, timeoutMs);
      startupTimer = setTimeout(() => {
        finish(buildFtsTimeoutResult(displayQuery, surface, Date.now() - t0), {
          keepSlot: false,
          respawn: true,
        });
      }, startupCapMs);
      if (typeof startupTimer.unref === 'function') startupTimer.unref();
      slot.readyPromise.then((ok) => {
        if (startupTimer) { clearTimeout(startupTimer); startupTimer = null; }
        if (settled) return;
        if (!ok || slot.stopped) {
          finish({
            ok: false,
            code: 'ECHO_SEARCH_FAILED',
            error: 'echo fts worker failed before ready',
            ms: Date.now() - t0,
          }, { keepSlot: false, respawn: true });
          return;
        }
        startQueryAndTimer();
      });
    }
  });
}

function capSnippet(raw) {
  const txt = String(raw || '');
  return txt.length > DEFAULT_SNIPPET_CHARS ? txt.slice(0, DEFAULT_SNIPPET_CHARS) + '…' : txt;
}

function formatWorkerFtsHit(h) {
  const raw = h.rawText != null ? String(h.rawText) : String(h.snippet || '');
  return {
    surface: h.surface,
    ptr: h.ptr,
    echoSourceId: h.echoSourceId,
    namespace: h.namespace !== undefined ? h.namespace : null,
    session: h.session,
    seq: h.seq !== undefined ? h.seq : null,
    wordOrd: h.wordOrd !== undefined ? h.wordOrd : null,
    cmpId: h.cmpId !== undefined ? h.cmpId : null,
    t: h.t,
    role: h.role !== undefined ? h.role : null,
    kind: h.kind !== undefined ? h.kind : null,
    status: h.status !== undefined ? h.status : null,
    truncated: Boolean(h.truncated),
    snippet: capSnippet(raw),
    rawText: raw,
    score: h.score === undefined ? null : h.score,
    matchMode: h.matchMode,
    ...(h.matchedTerms !== undefined ? { matchedTerms: h.matchedTerms } : {}),
    ...(Array.isArray(h.matchedTermList) ? { matchedTermList: h.matchedTermList } : {}),
  };
}

function hasRequiredEchoTables(db) {
  const required = [
    'echo_index_sources',
    'echo_words',
    'echo_words_fts',
    'echo_summaries',
    'echo_summaries_fts',
    'echo_summary_src_seqs',
  ];
  const present = new Set(
    db.prepare("SELECT name FROM sqlite_master WHERE type IN ('table','view')").all().map((r) => r.name),
  );
  return required.filter((name) => !present.has(name));
}

function serveFtsQueries() {
  let echoModPromise = null;
  const loadEchoMod = () => {
    if (!echoModPromise) echoModPromise = import('./echo.mjs');
    return echoModPromise;
  };
  // 预热加载 echo.mjs（绝不加载向量/白化帧模块），完成后通知父线程就绪
  loadEchoMod()
    .then(() => parentPort.postMessage({ type: 'ready' }))
    .catch(() => parentPort.postMessage({ type: 'ready' }));

  parentPort.on('message', async (msg) => {
    const id = msg?.id;
    let db = null;
    try {
      const { searchEcho } = await loadEchoMod();
      const {
        dbPath,
        terms,
        surface = 'both',
        limit = 20,
        includeNonDialogue = false,
        echoSourceId = null,
        sources = null,
        since = null,
        until = null,
        budgetMs = FTS_DEFAULT_TIMEOUT_MS - FTS_BUDGET_HEADROOM_MS,
        enableSoftOrFallback,
        includeCold,
        forceCold,
        libraryDir,
        viewer,
      } = msg || {};

      db = openDatabase(dbPath, { readOnly: true });
      db.exec('PRAGMA busy_timeout = ' + ECHO_BUSY_TIMEOUT_MS);

      const missing = hasRequiredEchoTables(db);
      if (missing.length > 0) {
        parentPort.postMessage({
          id,
          ok: false,
          code: 'ECHO_INDEX_MISSING',
          error: 'missing ECHO tables: ' + missing.join(', '),
        });
        return;
      }

      const mappedSurface = surface === 'all' ? 'both' : surface;
      const effectiveSources = Array.isArray(sources) && sources.length > 0
        ? sources
        : (echoSourceId ? [echoSourceId] : undefined);

      const res = searchEcho(db, {
        terms,
        surface: mappedSurface,
        limit,
        sources: effectiveSources,
        since,
        until,
        includeNonDialogue: Boolean(includeNonDialogue),
        budgetMs,
        enableSoftOrFallback,
        includeCold,
        forceCold,
        libraryDir,
        viewer,
      });

      const faces = mappedSurface === 'both'
        ? [res.words, res.summaries].filter(Boolean)
        : [res[mappedSurface]].filter(Boolean);

      // 空库（0 个 committed source）时 surface='both' 的 generations.length===0，合法返回 0 命中
      const isZeroSourceEmpty = res.ok === false
        && res.reason === 'generation-mismatch'
        && faces.every((f) => Array.isArray(f.authorities) && f.authorities.length === 0);

      if (res.ok === false && !isZeroSourceEmpty) {
        parentPort.postMessage({
          id,
          ok: false,
          code: 'ECHO_INDEX_STALE',
          error: res.reason || 'ECHO generation mismatch across sources',
        });
        return;
      }

      const wordsFace = mappedSurface === 'both' ? res.words : (mappedSurface === 'words' ? res.words : null);
      const summariesFace = mappedSurface === 'both' ? res.summaries : (mappedSurface === 'summaries' ? res.summaries : null);
      const wordItems = (wordsFace?.results || []).map(formatWorkerFtsHit);
      const summaryItems = (summariesFace?.results || []).map(formatWorkerFtsHit);
      const items = wordItems.concat(summaryItems);

      const candidates = faces.reduce((acc, f) => acc + Number(f.candidates || 0), 0);
      const scanned = faces.reduce((acc, f) => acc + Number(f.scanned || 0), 0);
      const batches = faces.reduce((acc, f) => acc + Number(f.batches || 0), 0);
      const exhausted = faces.every((f) => Boolean(f.exhausted));
      const timedOut = Boolean(res.timedOut);
      const matchCountComplete = Boolean(res.matchCountComplete);
      const primaryFace = wordsFace || summariesFace || {};
      const receipt = (face,n) => ({
        skipped: !face, hits:n,
        exhausted: !face || (!face.timedOut && Boolean(face.exhausted)),
        scanned:Number(face?.scanned || 0),
      });

      parentPort.postMessage({
        id,
        ok: true,
        query: primaryFace.query || (Array.isArray(terms) ? terms.join(' + ') : String(terms || '')),
        surface: mappedSurface,
        scanPath: primaryFace.scanPath || 'bigram-fts',
        matchMode: primaryFace.matchMode || 'bigram',
        exhausted,
        timedOut,
        matchCountComplete,
        aligned: true,
        perSurface:{words:receipt(wordsFace,wordItems.length), summaries:receipt(summariesFace,summaryItems.length)},
        filters:{limitPerSurface:limit, since:since||null, until:until||null, timeComparedAs:'julianday-instant'},
        fallback: res.fallback || {
          used: false,
          from: 'strict_and',
          to: null,
          reason: timedOut ? 'timeout' : null,
          matchedCount: items.length,
          complete: !timedOut,
        },
        counts: {
          total: items.length,
          words: wordItems.length,
          summaries: summaryItems.length,
          candidates,
          scanned,
          batches,
        },
        scanned,
        candidateCount: candidates,
        count: items.length,
        items,
        results: items,
      });
    } catch (e) {
      parentPort.postMessage({
        id,
        ok: false,
        code: (e && typeof e.code === 'string' && e.code) || 'ECHO_SEARCH_FAILED',
        error: String((e && e.message) || e).slice(0, 300),
      });
    } finally {
      if (db) {
        try { db.close(); } catch {}
      }
    }
  });
}

const entryPath = (value) => process.platform === 'win32' ? value?.toLowerCase() : value;
if (!isMainThread && parentPort && entryPath(process.argv[1]) === entryPath(fileURLToPath(import.meta.url))) {
  if (workerData?.hybrid === true) serveHybridQueries();
  else serveFtsQueries();
}
