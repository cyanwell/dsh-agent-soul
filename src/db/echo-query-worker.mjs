// src/db/echo-query-worker.mjs —— 大库非阻塞 ECHO 真索引检索 Worker
// 避免在十余 GB 生产 meta.sqlite 上，每次 /api/echo/search 都在 Node 主线程触发
// echo_words_fts 全表 GROUP BY 扫描（耗时 14–107 秒），彻底消除主线程冻结。

import { isMainThread, parentPort, SHARE_ENV, Worker, workerData } from 'node:worker_threads';
import { fileURLToPath } from 'node:url';
import { statSync } from 'node:fs';
import { openMetaStore, buildQueryPlan, containsNeedle, makePtr } from './index.mjs';
import { openDatabase } from './engine.mjs';
import { resolveTernaryKernelEndpoint } from './echo-ternary-client.mjs';
import { openVectorsStore, resolveVectorsDbForMetaDb } from './vectors-store.mjs';

const ECHO_BUSY_TIMEOUT_MS = 20;
const HYBRID_DEADLINE_MS = 15_000;
let hybridWorker;
let nextRequestId = 0;
let nextObserverId = 0;
const windowObservers = new WeakMap();
const shortReadLeases = new WeakMap();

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
  const { db: _db, store, dbOrStore, embedder, reranker, rerankerFn, vectorDb, signal, ...rest } = options;
  const vectorHandle = vectorDb?.db ?? vectorDb;
  const vectorDbPath = vectorHandle?.location?.();
  if (vectorDb && (!vectorDbPath || vectorHandle.isTransaction)) return null;
  const callbacks = {};
  if (typeof embedder?.embedQueries === 'function') callbacks.embed = embedder.embedQueries.bind(embedder);
  if (typeof rerankerFn === 'function') callbacks.rerank = rerankerFn;
  const workerOptions = {
    ...rest,
    genome: rest.genome ?? defaultGenome,
    ternaryEndpoint: resolveTernaryKernelEndpoint(rest.ternaryEndpoint || rest.kernelEndpoint || null),
    ...(callbacks.embed ? { embedder: {
      dimension: embedder.dimension || embedder.fingerprint?.dimension || embedder.modelSpec?.dimension,
      modelId: embedder.fingerprint?.modelId || embedder.modelSpec?.modelId || embedder.modelId,
    } } : {}),
    ...(callbacks.rerank ? { rerank: true } : {}),
  };
  const observe = rest.enableVector !== false && (rest.queryVector || callbacks.embed);
  const startedAt = Date.now();
  // An explicit split handle may switch frames independently of the meta DB.
  const readVersion = () => {
    const meta = readWindowObserver(db, dbPath);
    if (!meta || !vectorDbPath) return meta;
    const split = readWindowObserver(vectorHandle, vectorDbPath);
    return split ? meta + '|' + split : null;
  };
  const dispatch = (windowVersion, deadlineMs) => dispatchQuery(
    { dbPath, vectorDbPath, query, options: workerOptions, windowVersion }, callbacks, signal, deadlineMs,
  );
  const version = observe ? readVersion() : null;
  if (!version) return dispatch(null);
  return dispatch(version).then((result) => {
    if (!result || result.abstainReason?.startsWith('ECHO_QUERY_') || readVersion() === version) return result;
    // A writer committed while this request was in flight. Re-run once using
    // the worker's own SQLite validation, without borrowing the caller stamp.
    return dispatch(null, Math.max(1, HYBRID_DEADLINE_MS - (Date.now() - startedAt)));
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
    const modelCallback = (kind) => (...args) => {
      checkCancelled();
      return rpc(id, kind, args);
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
      const { echoHybridSearch } = await import('./echo-hybrid-search.mjs');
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
        ...(options.rerank ? { rerankerFn: modelCallback('rerank') } : {}),
        preferMetaOnly: !vectorStore,
        vectorDb: vectorStore?.db,
      });
      checkCancelled();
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

const DEFAULT_SNIPPET_CHARS = 280;
const ECHO_SEARCH_BATCH = 64;
const ECHO_SUMMARY_PTR_PREFIX = 'idx';

const ECHO_WORD_MATCH_SQL = [
  'select f.echo_source_id as echo_source_id, f.word_ord as word_ord, f.session as session, f.seq as seq,',
  '       w.t as t, w.kind as kind, w.role as role, w.turn as turn, w.log as log,',
  '       w.len as len, w.truncated as truncated, w.text as raw_text, s.namespace as namespace,',
  '       bm25(echo_words_fts) as score',
  'from echo_words_fts f',
  'join echo_words w on w.echo_source_id = f.echo_source_id and w.word_ord = f.word_ord',
  'join echo_index_sources s on s.echo_source_id = w.echo_source_id',
  'where echo_words_fts match ?',
  '  and (? is null or w.echo_source_id = ?)',
  '  and (? is null or julianday(w.t) >= julianday(?))',
  '  and (? is null or julianday(w.t) <= julianday(?))',
  "  and (? = 1 or w.content_class = 'dialogue')",
  'order by score, w.echo_source_id, w.word_ord',
  'limit ? offset ?',
].join(' ');

const ECHO_WORD_RAW_SQL = [
  'select w.rowid as rid, w.echo_source_id as echo_source_id, w.word_ord as word_ord, w.session as session,',
  '       w.seq as seq, w.t as t, w.kind as kind, w.role as role, w.turn as turn, w.log as log,',
  '       w.len as len, w.truncated as truncated, w.text as raw_text, s.namespace as namespace',
  'from echo_words w join echo_index_sources s on s.echo_source_id = w.echo_source_id',
  'where w.rowid > ?',
  '  and (? is null or w.echo_source_id = ?)',
  '  and (? is null or julianday(w.t) >= julianday(?))',
  '  and (? is null or julianday(w.t) <= julianday(?))',
  "  and (? = 1 or w.content_class = 'dialogue')",
  'order by w.rowid limit ?',
].join(' ');

const ECHO_SUMMARY_MATCH_SQL = [
  'select f.echo_source_id as echo_source_id, f.cmp_id as cmp_id, m.t as t, m.session as session,',
  '       m.shadowed_tokens as shadowed_tokens, m.shadowed_chars as shadowed_chars, m.status as status,',
  '       m.summary as raw_text, s.namespace as namespace,',
  '       bm25(echo_summaries_fts) as score',
  'from echo_summaries_fts f',
  'join echo_summaries m on m.echo_source_id = f.echo_source_id and m.cmp_id = f.cmp_id',
  'join echo_index_sources s on s.echo_source_id = m.echo_source_id',
  'where echo_summaries_fts match ?',
  '  and (? is null or m.echo_source_id = ?)',
  '  and (? is null or julianday(m.t) >= julianday(?))',
  '  and (? is null or julianday(m.t) <= julianday(?))',
  'order by score, m.echo_source_id, m.cmp_id',
  'limit ? offset ?',
].join(' ');

const ECHO_SUMMARY_RAW_SQL = [
  'select m.rowid as rid, m.echo_source_id as echo_source_id, m.cmp_id as cmp_id, m.t as t, m.session as session,',
  '       m.shadowed_tokens as shadowed_tokens, m.shadowed_chars as shadowed_chars, m.status as status,',
  '       m.summary as raw_text, s.namespace as namespace',
  'from echo_summaries m join echo_index_sources s on s.echo_source_id = m.echo_source_id',
  'where m.rowid > ?',
  '  and (? is null or m.echo_source_id = ?)',
  '  and (? is null or julianday(m.t) >= julianday(?))',
  '  and (? is null or julianday(m.t) <= julianday(?))',
  'order by m.rowid limit ?',
].join(' ');

function verifyFastAlignment(db) {
  const required = [
    'echo_index_sources',
    'echo_words',
    'echo_words_fts',
    'echo_summaries',
    'echo_summaries_fts',
    'echo_summary_src_seqs',
  ];
  const present = new Set(
    db.prepare("SELECT name FROM sqlite_master WHERE type IN ('table','view')").all().map((r) => r.name)
  );
  const missing = required.filter((name) => !present.has(name));
  if (missing.length > 0) {
    return { ok: false, code: 'ECHO_INDEX_MISSING', error: 'missing ECHO tables: ' + missing.join(', ') };
  }

  const sources = db.prepare([
    'SELECT s.echo_source_id AS sid, s.words_count AS dw, s.summaries_count AS ds, s.src_seq_count AS dq,',
    '(SELECT COUNT(*) FROM echo_words w WHERE w.echo_source_id=s.echo_source_id) AS w,',
    '(SELECT COUNT(*) FROM echo_summaries m WHERE m.echo_source_id=s.echo_source_id) AS sm,',
    '(SELECT COALESCE(SUM(m.src_seq_count),0) FROM echo_summaries m WHERE m.echo_source_id=s.echo_source_id) AS dsq,',
    '(SELECT COUNT(*) FROM echo_summary_src_seqs q WHERE q.echo_source_id=s.echo_source_id) AS sq',
    'FROM echo_index_sources s',
  ].join(' ')).all();

  let sumW = 0;
  let sumS = 0;
  for (const s of sources) {
    const w = Number(s.w || 0);
    const sm = Number(s.sm || 0);
    const sq = Number(s.sq || 0);
    const dsq = Number(s.dsq || 0);
    if (w !== Number(s.dw || 0) || sm !== Number(s.ds || 0) || sq !== Number(s.dq || 0) || sq !== dsq) {
      return { ok: false, code: 'ECHO_INDEX_STALE', error: 'ECHO source base counts differ from declared counts' };
    }
    sumW += w;
    sumS += sm;
  }

  if (present.has('echo_words_fts_docsize')) {
    const wf = Number(db.prepare('SELECT COUNT(*) AS n FROM echo_words_fts_docsize').get().n);
    if (wf !== sumW) {
      return { ok: false, code: 'ECHO_INDEX_STALE', error: 'echo_words_fts docsize mismatch' };
    }
  }
  if (present.has('echo_summaries_fts_docsize')) {
    const sf = Number(db.prepare('SELECT COUNT(*) AS n FROM echo_summaries_fts_docsize').get().n);
    if (sf !== sumS) {
      return { ok: false, code: 'ECHO_INDEX_STALE', error: 'echo_summaries_fts docsize mismatch' };
    }
  }

  return { ok: true, aligned: true, sourceIds: sources.map((s) => String(s.sid)) };
}

function parseIsoBound(value, field) {
  if (!value) return null;
  const ms = Date.parse(String(value));
  if (!Number.isFinite(ms)) {
    const err = new Error(field + ' is not a valid ISO-8601 time');
    err.code = 'INVALID_INPUT';
    throw err;
  }
  return new Date(ms).toISOString();
}

function capSnippet(raw) {
  const txt = String(raw || '');
  return txt.length > DEFAULT_SNIPPET_CHARS ? txt.slice(0, DEFAULT_SNIPPET_CHARS) + '…' : txt;
}

function scanWords(db, plan, filters, limit) {
  const out = { results: [], candidates: 0, scanned: 0, batches: 0, exhausted: false };
  if (plan.matchMode === 'bigram') {
    const stmt = db.prepare(ECHO_WORD_MATCH_SQL);
    let offset = 0;
    for (;;) {
      const rows = stmt.all(
        plan.expression,
        filters.echoSourceId, filters.echoSourceId,
        filters.since, filters.since,
        filters.until, filters.until,
        filters.includeNonDialogue ? 1 : 0,
        ECHO_SEARCH_BATCH, offset
      );
      out.batches += 1;
      if (rows.length === 0) { out.exhausted = true; return out; }
      out.candidates += rows.length;
      out.scanned += rows.length;
      offset += rows.length;
      for (const row of rows) {
        if (!containsNeedle(row.raw_text, plan.needle)) continue;
        out.results.push({
          surface: 'words',
          ptr: makePtr(row.namespace, row.session, Number(row.seq)),
          echoSourceId: row.echo_source_id,
          namespace: row.namespace,
          session: row.session,
          seq: Number(row.seq),
          wordOrd: Number(row.word_ord),
          cmpId: null,
          t: row.t,
          role: row.role !== undefined ? row.role : null,
          kind: row.kind !== undefined ? row.kind : null,
          status: null,
          truncated: Number(row.truncated) === 1,
          snippet: capSnippet(row.raw_text),
          score: row.score === undefined ? null : row.score,
          matchMode: plan.matchMode,
        });
        if (out.results.length >= limit) return out;
      }
      if (rows.length < ECHO_SEARCH_BATCH) { out.exhausted = true; return out; }
    }
  }
  const stmt = db.prepare(ECHO_WORD_RAW_SQL);
  let cursor = -1;
  for (;;) {
    const rows = stmt.all(
      cursor,
      filters.echoSourceId, filters.echoSourceId,
      filters.since, filters.since,
      filters.until, filters.until,
      filters.includeNonDialogue ? 1 : 0,
      ECHO_SEARCH_BATCH
    );
    out.batches += 1;
    if (rows.length === 0) { out.exhausted = true; return out; }
    out.candidates += rows.length;
    out.scanned += rows.length;
    for (const row of rows) {
      cursor = row.rid;
      if (!containsNeedle(row.raw_text, plan.needle)) continue;
      out.results.push({
        surface: 'words',
        ptr: makePtr(row.namespace, row.session, Number(row.seq)),
        echoSourceId: row.echo_source_id,
        namespace: row.namespace,
        session: row.session,
        seq: Number(row.seq),
        wordOrd: Number(row.word_ord),
        cmpId: null,
        t: row.t,
        role: row.role !== undefined ? row.role : null,
        kind: row.kind !== undefined ? row.kind : null,
        status: null,
        truncated: Number(row.truncated) === 1,
        snippet: capSnippet(row.raw_text),
        score: null,
        matchMode: plan.matchMode,
      });
      if (out.results.length >= limit) return out;
    }
    if (rows.length < ECHO_SEARCH_BATCH) { out.exhausted = true; return out; }
  }
}

function scanSummaries(db, plan, filters, limit) {
  const out = { results: [], candidates: 0, scanned: 0, batches: 0, exhausted: false };
  const push = (row, score) => {
    out.results.push({
      surface: 'summaries',
      ptr: ECHO_SUMMARY_PTR_PREFIX + ':' + row.cmp_id,
      echoSourceId: row.echo_source_id,
      namespace: row.namespace,
      session: row.session,
      seq: null,
      wordOrd: null,
      cmpId: row.cmp_id,
      t: row.t,
      role: null,
      kind: null,
      status: row.status !== undefined ? row.status : null,
      truncated: false,
      snippet: capSnippet(row.raw_text),
      score: score === undefined ? null : score,
      matchMode: plan.matchMode,
    });
  };
  if (plan.matchMode === 'bigram') {
    const stmt = db.prepare(ECHO_SUMMARY_MATCH_SQL);
    let offset = 0;
    for (;;) {
      const rows = stmt.all(
        plan.expression,
        filters.echoSourceId, filters.echoSourceId,
        filters.since, filters.since,
        filters.until, filters.until,
        ECHO_SEARCH_BATCH, offset
      );
      out.batches += 1;
      if (rows.length === 0) { out.exhausted = true; return out; }
      out.candidates += rows.length;
      out.scanned += rows.length;
      offset += rows.length;
      for (const row of rows) {
        if (!containsNeedle(row.raw_text, plan.needle)) continue;
        push(row, row.score);
        if (out.results.length >= limit) return out;
      }
      if (rows.length < ECHO_SEARCH_BATCH) { out.exhausted = true; return out; }
    }
  }
  const stmt = db.prepare(ECHO_SUMMARY_RAW_SQL);
  let cursor = -1;
  for (;;) {
    const rows = stmt.all(
      cursor,
      filters.echoSourceId, filters.echoSourceId,
      filters.since, filters.since,
      filters.until, filters.until,
      ECHO_SEARCH_BATCH
    );
    out.batches += 1;
    if (rows.length === 0) { out.exhausted = true; return out; }
    out.candidates += rows.length;
    out.scanned += rows.length;
    for (const row of rows) {
      cursor = row.rid;
      if (!containsNeedle(row.raw_text, plan.needle)) continue;
      push(row, null);
      if (out.results.length >= limit) return out;
    }
    if (rows.length < ECHO_SEARCH_BATCH) { out.exhausted = true; return out; }
  }
}

function main() {
  const { dbPath, q, surface = 'all', limit = 20, includeNonDialogue = false, echoSourceId = null, since = null, until = null } = workerData || {};
  if (!dbPath || !q) {
    parentPort.postMessage({ ok: false, code: 'INVALID_INPUT', error: 'dbPath and q are required' });
    return;
  }
  let store = null;
  try {
    const plan = buildQueryPlan(q);
    const sinceIso = parseIsoBound(since, 'since');
    const untilIso = parseIsoBound(until, 'until');
    if (sinceIso && untilIso && sinceIso > untilIso) {
      parentPort.postMessage({ ok: false, code: 'INVALID_INPUT', error: 'since is later than until' });
      return;
    }
    store = openMetaStore({ path: dbPath, mode: 'readonly' });
    store.assertOpen();
    store.ensureReady();

    const align = verifyFastAlignment(store.db);
    if (!align.ok) {
      parentPort.postMessage({ ok: false, code: align.code, error: align.error });
      return;
    }
    if (echoSourceId && !align.sourceIds.includes(echoSourceId)) {
      parentPort.postMessage({ ok: false, code: 'ECHO_SOURCE_NOT_FOUND', error: 'no ECHO source indexed with id ' + echoSourceId });
      return;
    }

    const filters = { echoSourceId: echoSourceId || null, since: sinceIso, until: untilIso, includeNonDialogue: Boolean(includeNonDialogue) };
    const wantWords = surface !== 'summaries';
    const wantSummaries = surface !== 'words';

    if (plan.matchMode === 'empty') {
      parentPort.postMessage({
        ok: true,
        query: plan.query,
        scanPath: 'raw-scan',
        matchMode: 'empty',
        exhausted: true,
        aligned: true,
        counts: { total: 0, words: 0, summaries: 0, candidates: 0, scanned: 0, batches: 0 },
        results: [],
      });
      return;
    }

    const wRes = wantWords ? scanWords(store.db, plan, filters, limit) : { results: [], candidates: 0, scanned: 0, batches: 0, exhausted: true };
    const sRes = wantSummaries ? scanSummaries(store.db, plan, filters, limit) : { results: [], candidates: 0, scanned: 0, batches: 0, exhausted: true };
    const results = wRes.results.concat(sRes.results);
    parentPort.postMessage({
      ok: true,
      query: plan.query,
      scanPath: plan.matchMode === 'bigram' ? 'bigram-fts' : 'raw-scan',
      matchMode: plan.matchMode,
      exhausted: wRes.exhausted && sRes.exhausted,
      aligned: true,
      counts: {
        total: results.length,
        words: wRes.results.length,
        summaries: sRes.results.length,
        candidates: wRes.candidates + sRes.candidates,
        scanned: wRes.scanned + sRes.scanned,
        batches: wRes.batches + sRes.batches,
      },
      results,
    });
  } catch (e) {
    parentPort.postMessage({
      ok: false,
      code: (e && typeof e.code === 'string' && e.code) || 'ECHO_SEARCH_FAILED',
      error: String((e && e.message) || e).slice(0, 300),
    });
  } finally {
    if (store) {
      try { store.close(); } catch {}
    }
  }
}

const entryPath = (value) => process.platform === 'win32' ? value?.toLowerCase() : value;
if (!isMainThread && parentPort && entryPath(process.argv[1]) === entryPath(fileURLToPath(import.meta.url))) {
  if (workerData?.hybrid === true) serveHybridQueries();
  else main();
}
