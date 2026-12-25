import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { performance, monitorEventLoopDelay } from 'node:perf_hooks';
import { setTimeout as delay, setImmediate as yieldImmediate } from 'node:timers/promises';
import test from 'node:test';
import { fileURLToPath, pathToFileURL } from 'node:url';

import {
  CpuWorkerPool,
  disposeSharedCpuWorkerPool,
  normalizeVectorsBatchSync,
  resolveMaxCpuWorkers,
  scoreDotProductBatchSync,
  tokenizeCountBatchSync,
} from '../src/runtime/cpu-worker-pool.mjs';
import { buildSearchText, openMetaStore, registerEchoVectorModel } from '../src/db/index.mjs';
import {
  clearVectorCache,
  loadWindowMatrix,
  loadWordMatrix,
  scoreWindowMatrixBatch,
  scoreWordMatrixBatch,
  topKFromScores,
} from '../src/db/echo-vector-cache.mjs';
import { beginWindowRebuild, putWindowVectors } from '../src/db/echo-windows.mjs';
import { putEchoSourceVectors } from '../src/db/echo-vectors.mjs';
import {
  disposeFtsWorkerPool,
  disposeHybridWorker,
  getFtsWorkerPoolStats,
  getHybridWorkerStats,
  queryHybridInWorker,
} from '../src/db/echo-query-worker.mjs';
import {
  EMBEDDER_PROFILES,
  buildModelFingerprint,
  createEchoEmbedder,
  normalizeVectorsBatch,
  truncateAndNormalizeMatryoshka,
  truncateAndNormalizeMatryoshkaBatch,
} from '../tools/echo-embed.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const sha256 = (v) => createHash('sha256').update(v).digest('hex');

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function unitVec(dim, idx = 0) {
  const v = new Float32Array(dim);
  v[idx % dim] = 1;
  return v;
}

async function measureWithEventLoopDelay(fn) {
  const h = monitorEventLoopDelay({ resolution: 10 });
  let maxTimerLagMs = 0;
  let last = performance.now();
  let ticks = 0;
  const iv = setInterval(() => {
    const now = performance.now();
    maxTimerLagMs = Math.max(maxTimerLagMs, now - last - 10);
    last = now;
    ticks += 1;
  }, 10);
  h.enable();
  await yieldImmediate();
  const t0 = performance.now();
  const res = await fn();
  const ms = performance.now() - t0;
  // Wait one timer turn so monitorEventLoopDelay flushes the delay sample after a sync stall.
  await delay(20);
  clearInterval(iv);
  h.disable();
  return {
    res,
    ms,
    eldMaxMs: h.max / 1e6,
    eldP99Ms: h.percentile(99) / 1e6,
    timerMaxLagMs: maxTimerLagMs,
    ticks,
  };
}

function seedEchoDb(dbPath, { sourceId = 'src-mt', wordCount = 4, dim = 16 } = {}) {
  const store = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
  const db = store.db;
  const stamp = '2026-12-25T00:00:00.000Z';
  const hash = sha256(sourceId);
  db.prepare(`INSERT INTO echo_index_sources
    (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,
     summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)
    VALUES (?, ?, 'v4', 'v4log', 1, 'committed', ?, '{}', ?, 0, ?, ?, 1024, ?, ?, 'test')
  `).run(sourceId, 'D:/synthetic/' + sourceId, wordCount, wordCount, wordCount, hash, stamp, stamp);

  const insWord = db.prepare(`INSERT INTO echo_words
    (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)
    VALUES (?,?,?,?,?,?,?,?,?,?,?,?,0,?,?,?)`);
  const insFts = db.prepare('INSERT INTO echo_words_fts (rowid,search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?,?)');

  const words = [];
  for (let i = 0; i < wordCount; i += 1) {
    const text = `MT_OPT_TOKEN 第 ${i} 条合成测试对话，用于验证多线程向量缓存与并发检索稳定性。`;
    const contentHash = sha256(text);
    const info = insWord.run(
      sourceId, i, i + 1, stamp, 'sess-mt', 'ws-mt', i + 1, i + 1,
      sourceId + '.jsonl', 'user', 'message', text.length, text, contentHash, 'dialogue',
    );
    insFts.run(info.lastInsertRowid, buildSearchText(text).searchText, text, sourceId, i, 'sess-mt', i + 1);
    words.push({ wordOrd: i, text, contentHash });
  }

  const modelSpec = {
    modelId: 'BAAI/bge-small-zh-v1.5',
    revision: 'mt-rev',
    modelSha256: sha256('mt-model'),
    dimension: dim,
    maxSeqLength: 512,
    tokenizerSpec: '{}',
    preprocessSpec: JSON.stringify({ granularity: 'sentence-window' }),
    poolingSpec: '{}',
    normalize: true,
  };
  const { modelKey } = registerEchoVectorModel(db, modelSpec);

  return { store, db, modelKey, modelSpec, sourceId, words };
}

// ---------------------------------------------------------------------------
// 1. Bounded sizing, small-batch fast path, transfer list, idle exit, dispose
// ---------------------------------------------------------------------------

test('CpuWorkerPool enforces bounded worker limit, env override, and small-batch fast path', async (t) => {
  const cores = typeof os.availableParallelism === 'function' ? os.availableParallelism() : os.cpus().length;
  const expectedHardCap = Math.max(1, Math.min(Math.max(1, cores - 1), 6));
  const prevEnv = process.env.AGENT_SOUL_NODE_MAX_WORKERS;
  t.after(() => {
    if (prevEnv === undefined) delete process.env.AGENT_SOUL_NODE_MAX_WORKERS;
    else process.env.AGENT_SOUL_NODE_MAX_WORKERS = prevEnv;
  });

  delete process.env.AGENT_SOUL_NODE_MAX_WORKERS;
  assert.equal(resolveMaxCpuWorkers(), expectedHardCap);
  process.env.AGENT_SOUL_NODE_MAX_WORKERS = '999';
  assert.equal(resolveMaxCpuWorkers(), expectedHardCap, 'huge env override must stay clamped to hardware cap');
  process.env.AGENT_SOUL_NODE_MAX_WORKERS = '2';
  assert.equal(resolveMaxCpuWorkers(), Math.min(expectedHardCap, 2));

  const pool = new CpuWorkerPool({ maxWorkers: 2, idleTimeoutMs: 5000 });
  t.after(() => pool.dispose());

  // Small batches MUST stay on main-thread fast path (0 workers spawned)
  const smallDim = 64;
  const smallRows = 16;
  const smallMat = new Float32Array(smallRows * smallDim);
  const smallQ = new Float32Array(smallDim);
  smallQ[0] = 1;
  smallMat[0] = 0.75;
  const dotRes = await pool.scoreDotProductBatch({ query: smallQ, matrix: smallMat, dim: smallDim, rowCount: smallRows });
  assert.equal(dotRes[0], 0.75);
  const normRes = await pool.normalizeVectorsBatch({ data: smallMat, dim: smallDim, rowCount: 1 });
  assert.equal(normRes[0], 1);
  const tokRes = await pool.tokenizeCountBatch({ texts: ['hello world 你好世界'] });
  assert.equal(tokRes.length, 1);
  assert.ok(tokRes[0].tokenCount >= 4);

  assert.equal(pool.stats().spawnedTotal, 0, 'small batches must NOT spawn workers');
  assert.equal(pool.stats().mainThreadFastPathTasks, 3);

  // Heavy concurrent wave must never exceed maxWorkers
  const bigMat = new Float32Array(512 * 128);
  bigMat[0] = 1;
  const q = new Float32Array(128);
  q[0] = 1;
  const jobs = Array.from({ length: 12 }, () =>
    pool.scoreDotProductBatch({ query: q, matrix: bigMat, dim: 128, rowCount: 512, forceWorker: true, shardCount: 1 }),
  );
  const results = await Promise.all(jobs);
  assert.equal(results.length, 12);
  assert.ok(results.every((r) => r[0] === 1));
  assert.ok(pool.stats().spawnedTotal <= pool.maxWorkers, `expected spawnedTotal <= ${pool.maxWorkers}, got ${pool.stats().spawnedTotal}`);
  assert.ok(pool.stats().totalWorkers <= pool.maxWorkers);
  assert.equal(pool.stats().completedTasks, 12);
});

test('CpuWorkerPool supports zero-copy transferable ArrayBuffer input and detaches buffer', async (t) => {
  const pool = new CpuWorkerPool({ maxWorkers: 2, idleTimeoutMs: 5000 });
  t.after(() => pool.dispose());

  const rows = 512;
  const dim = 64;
  const mat = new Float32Array(rows * dim);
  const q = new Float32Array(dim);
  for (let i = 0; i < dim; i += 1) q[i] = 0.25;
  for (let i = 0; i < mat.length; i += 1) mat[i] = ((i % 7) - 3) * 0.1;
  const ref = scoreDotProductBatchSync({ query: q, matrix: mat, dim, rowCount: rows });

  const out = await pool.scoreDotProductBatch({
    query: q,
    matrix: mat,
    dim,
    rowCount: rows,
    transferInput: true,
    shardCount: 1,
    forceWorker: true,
  });
  assert.equal(mat.byteLength, 0, 'transferInput:true must transfer and detach original ArrayBuffer zero-copy');
  let maxDiff = 0;
  for (let i = 0; i < rows; i += 1) maxDiff = Math.max(maxDiff, Math.abs(out[i] - ref[i]));
  assert.ok(maxDiff < 1e-5, `expected maxDiff < 1e-5, got ${maxDiff}`);
});

test('CpuWorkerPool isolates worker crashes, enforces timeout/abort, and rebuilds cleanly', async (t) => {
  const dir = makeTempDir('v462-mt-fault-');
  const scriptPath = path.join(dir, 'fault-worker.mjs');
  fs.writeFileSync(scriptPath, `
    import { parentPort } from 'node:worker_threads';
    parentPort.on('message', (msg) => {
      const { taskId, task, payload } = msg;
      if (task === 'echo') {
        parentPort.postMessage({ taskId, ok: true, result: payload.value });
      } else if (task === 'throw') {
        parentPort.postMessage({ taskId, ok: false, error: { code: 'BOOM', message: 'task threw' } });
      } else if (task === 'crash') {
        process.exit(2);
      } else if (task === 'hang') {
        const end = Date.now() + 5000;
        while (Date.now() < end) {}
        parentPort.postMessage({ taskId, ok: true, result: 'late' });
      }
    });
  `, 'utf8');

  const pool = new CpuWorkerPool({ maxWorkers: 1, idleTimeoutMs: 5000, workerUrl: pathToFileURL(scriptPath) });
  t.after(async () => {
    await pool.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  // 1) Task error leaves worker healthy
  await assert.rejects(() => pool.runTask('throw', {}), (e) => e.code === 'BOOM');
  assert.equal(await pool.runTask('echo', { value: 42 }), 42);

  // 2) Worker crash rejects only that task and auto-rebuilds on next task
  await assert.rejects(() => pool.runTask('crash', {}), (e) => e.code === 'CPU_WORKER_EXITED' || e.code === 'CPU_WORKER_CRASHED');
  assert.ok(pool.stats().crashedWorkers >= 1);
  assert.equal(await pool.runTask('echo', { value: 'recovered' }), 'recovered');

  // 3) Timeout terminates hung worker and rebuilds cleanly
  await assert.rejects(() => pool.runTask('hang', {}, { timeoutMs: 80 }), (e) => e.code === 'CPU_WORKER_TIMEOUT');
  assert.ok(pool.stats().timedOutTasks >= 1);
  assert.equal(await pool.runTask('echo', { value: 'post-timeout' }), 'post-timeout');

  // 4) AbortSignal cancels queued task cleanly
  const ac = new AbortController();
  const slow = pool.runTask('hang', {}, { timeoutMs: 120 }).catch((e) => e.code);
  const queued = pool.runTask('echo', { value: 'skip' }, { signal: ac.signal });
  ac.abort(new Error('caller cancelled'));
  await assert.rejects(() => queued, (e) => e.code === 'CPU_WORKER_ABORTED');
  assert.equal(await slow, 'CPU_WORKER_TIMEOUT');
  assert.equal(await pool.runTask('echo', { value: 'ok' }), 'ok');
});

test('CpuWorkerPool auto-evicts idle workers, unrefs so process exits cleanly, and dispose() is idempotent', async () => {
  const pool = new CpuWorkerPool({ maxWorkers: 2, idleTimeoutMs: 120 });
  const mat = new Float32Array(256 * 64);
  const q = new Float32Array(64);
  await pool.scoreDotProductBatch({ query: q, matrix: mat, dim: 64, rowCount: 256, forceWorker: true, shardCount: 1 });
  assert.equal(pool.stats().totalWorkers, 1);

  await delay(300);
  assert.equal(pool.stats().totalWorkers, 0, 'idle worker must exit automatically after idleTimeoutMs');
  assert.ok(pool.stats().idleEvictedWorkers >= 1);

  await pool.dispose();
  await pool.dispose(); // idempotent
  await assert.rejects(
    () => pool.runTask('echo', {}),
    (e) => e.code === 'CPU_WORKER_POOL_DISPOSED',
  );

  // Verify unref(): a child process that does NOT call dispose() must exit cleanly without hanging
  const poolUrl = pathToFileURL(path.join(REPO_ROOT, 'src', 'runtime', 'cpu-worker-pool.mjs')).href;
  const child = spawnSync(
    process.execPath,
    ['--input-type=module', '-e', `
      import { CpuWorkerPool } from ${JSON.stringify(poolUrl)};
      const pool = new CpuWorkerPool({ maxWorkers: 1, idleTimeoutMs: 30000 });
      const mat = new Float32Array(256 * 32);
      const q = new Float32Array(32);
      await pool.scoreDotProductBatch({ query: q, matrix: mat, dim: 32, rowCount: 256, forceWorker: true, shardCount: 1 });
      console.log('DONE_WITHOUT_DISPOSE');
    `],
    { encoding: 'utf8', timeout: 8000 },
  );
  assert.equal(child.status, 0, `unref child must exit 0, stderr=${child.stderr}`);
  assert.match(child.stdout, /DONE_WITHOUT_DISPOSE/);
});

// ---------------------------------------------------------------------------
// 2. Real benchmark: single-thread vs multi-thread throughput & eventLoopDelay
// ---------------------------------------------------------------------------

test('Benchmark: large dot-product & normalize achieve numerical parity (<1e-5) and slash main-thread eventLoopDelay', async (t) => {
  const pool = new CpuWorkerPool({ idleTimeoutMs: 5000 });
  t.after(() => pool.dispose());

  // Dot/Cosine 120,000 x 512 (SharedArrayBuffer zero-copy)
  const rows = 120_000;
  const dim = 512;
  const mat = new Float32Array(new SharedArrayBuffer(rows * dim * 4));
  const norms = new Float64Array(new SharedArrayBuffer(rows * 8));
  for (let i = 0; i < mat.length; i += 64) mat[i] = ((i % 200) - 100) * 0.01;
  norms.fill(1);
  const q = new Float32Array(dim);
  for (let i = 0; i < dim; i += 1) q[i] = Math.sin(i * 0.1);

  // Warm up workers and JIT
  scoreDotProductBatchSync({ query: q, matrix: mat, norms, dim, rowCount: 4096, cosine: true });
  await pool.scoreDotProductBatch({ query: q, matrix: mat, norms, dim, rowCount: 4096, cosine: true, forceWorker: true, shardCount: pool.maxWorkers });

  const dotSingle = await measureWithEventLoopDelay(() =>
    scoreDotProductBatchSync({ query: q, matrix: mat, norms, dim, rowCount: rows, cosine: true }),
  );
  const dotMulti = await measureWithEventLoopDelay(() =>
    pool.scoreDotProductBatch({ query: q, matrix: mat, norms, dim, rowCount: rows, cosine: true, shardCount: pool.maxWorkers }),
  );

  let dotMaxDiff = 0;
  for (let i = 0; i < rows; i += 1) dotMaxDiff = Math.max(dotMaxDiff, Math.abs(dotSingle.res[i] - dotMulti.res[i]));
  assert.ok(dotMaxDiff < 1e-5, `dot maxDiff must be < 1e-5, got ${dotMaxDiff}`);

  console.log('[BENCH DOT 120k x 512]', JSON.stringify({
    workers: pool.maxWorkers,
    singleMs: +dotSingle.ms.toFixed(2),
    multiMs: +dotMulti.ms.toFixed(2),
    speedup: +(dotSingle.ms / dotMulti.ms).toFixed(2),
    singleEldMaxMs: +dotSingle.eldMaxMs.toFixed(2),
    multiEldMaxMs: +dotMulti.eldMaxMs.toFixed(2),
    singleTimerLagMs: +dotSingle.timerMaxLagMs.toFixed(2),
    multiTimerLagMs: +dotMulti.timerMaxLagMs.toFixed(2),
    maxDiff: dotMaxDiff,
  }));

  // Normalize 32,768 x 1024 (SharedArrayBuffer zero-copy)
  const nRows = 32_768;
  const nDim = 1024;
  const data = new Float32Array(new SharedArrayBuffer(nRows * nDim * 4));
  for (let i = 0; i < data.length; i += 53) data[i] = ((i % 100) - 50) * 0.05 + 0.1;

  normalizeVectorsBatchSync({ data, dim: nDim, rowCount: 512 });
  await pool.normalizeVectorsBatch({ data, dim: nDim, rowCount: 512, forceWorker: true, shardCount: pool.maxWorkers });

  const normSingle = await measureWithEventLoopDelay(() =>
    normalizeVectorsBatchSync({ data, dim: nDim, rowCount: nRows }),
  );
  const normMulti = await measureWithEventLoopDelay(() =>
    pool.normalizeVectorsBatch({ data, dim: nDim, rowCount: nRows, shardCount: pool.maxWorkers }),
  );

  let normMaxDiff = 0;
  for (let i = 0; i < normSingle.res.length; i += 17) {
    normMaxDiff = Math.max(normMaxDiff, Math.abs(normSingle.res[i] - normMulti.res[i]));
  }
  assert.ok(normMaxDiff < 1e-5, `normalize maxDiff must be < 1e-5, got ${normMaxDiff}`);

  console.log('[BENCH NORM 32k x 1024]', JSON.stringify({
    workers: pool.maxWorkers,
    singleMs: +normSingle.ms.toFixed(2),
    multiMs: +normMulti.ms.toFixed(2),
    speedup: +(normSingle.ms / normMulti.ms).toFixed(2),
    singleEldMaxMs: +normSingle.eldMaxMs.toFixed(2),
    multiEldMaxMs: +normMulti.eldMaxMs.toFixed(2),
    singleTimerLagMs: +normSingle.timerMaxLagMs.toFixed(2),
    multiTimerLagMs: +normMulti.timerMaxLagMs.toFixed(2),
    maxDiff: normMaxDiff,
  }));

  // Multi-thread must dramatically reduce main-thread event loop stall on both workloads
  assert.ok(dotMulti.timerMaxLagMs < dotSingle.timerMaxLagMs, 'multi-thread dot must lower main-thread event loop stall');
  assert.ok(normMulti.timerMaxLagMs < normSingle.timerMaxLagMs, 'multi-thread normalize must lower main-thread event loop stall');

  // Tokenize batch parity (structured clone normalizes null-prototype maps to plain objects)
  const texts = Array.from({ length: 40 }, (_, i) => `ECHO memory 检索测试第${i}批 node worker_threads 多线程优化`);
  const tokSync = tokenizeCountBatchSync({ texts });
  const tokMt = await pool.tokenizeCountBatch({ texts, forceWorker: true, shardCount: 2 });
  assert.deepEqual(
    JSON.parse(JSON.stringify(tokMt)),
    JSON.parse(JSON.stringify(tokSync)),
  );
});

// ---------------------------------------------------------------------------
// 3. Integration & regression checks: echo-vector-cache, echo-query-worker, echo-embed
// ---------------------------------------------------------------------------

test('echo-vector-cache uses SharedArrayBuffer matrices, matches sync scoring, and preserves P2 double-check', async (t) => {
  const dir = makeTempDir('v462-mt-cache-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const dim = 16;
  const { store, sourceId, modelKey, modelSpec, words } = seedEchoDb(dbPath, { wordCount: 8, dim });

  putWindowVectors(store.db, sourceId, modelKey, dim, words.map((w, i) => ({
    wordOrd: w.wordOrd,
    windowOrd: 0,
    charStart: 0,
    charEnd: 20,
    text: w.text.slice(0, 20),
    sourceContentHash: w.contentHash,
    vector: unitVec(dim, i),
  })));
  putEchoSourceVectors(store.db, sourceId, modelSpec, words.map((w, i) => ({
    wordOrd: w.wordOrd,
    contentHash: w.contentHash,
    vector: unitVec(dim, i),
  })));

  const ro = openMetaStore({ path: dbPath, mode: 'readonly' });
  t.after(async () => {
    clearVectorCache();
    ro.close();
    store.close();
    await disposeSharedCpuWorkerPool();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  const winMat = loadWindowMatrix(ro.db, sourceId, modelKey);
  const wordMat = loadWordMatrix(ro.db, sourceId, modelKey);
  assert.ok(winMat.flat.buffer instanceof SharedArrayBuffer, 'window matrix must stay SharedArrayBuffer-backed');
  assert.ok(wordMat.flat.buffer instanceof SharedArrayBuffer, 'word matrix must stay SharedArrayBuffer-backed');

  const q = unitVec(dim, 3);
  const winScoresSync = await scoreWindowMatrixBatch(winMat, q, { syncOnly: true });
  const winScoresMt = await scoreWindowMatrixBatch(winMat, q, { forceWorker: true, shardCount: 2 });
  const wordScoresMt = await scoreWordMatrixBatch(wordMat, q, { forceWorker: true, shardCount: 2 });
  assert.equal(winScoresSync[3], 1);
  assert.equal(winScoresMt[3], 1);
  assert.equal(wordScoresMt[3], 1);
  const top = topKFromScores(winScoresMt, 3);
  assert.equal(top[0].index, 3);
  assert.equal(top[0].score, 1);

  // P2 double-check invariant:
  // (a) If source generation changes during a stamp race, loadWindowMatrix must NEVER
  //     return the stale generation-1 matrix; it must invalidate and reload generation 2.
  const origPrepare = ro.db.prepare.bind(ro.db);
  let dv = 10;
  let bumpedGen = false;
  ro.db.prepare = (sql) => {
    const stmt = origPrepare(sql);
    const up = String(sql).trim().toUpperCase();
    if (up === 'PRAGMA DATA_VERSION') {
      return {
        get: () => {
          dv += 1;
          if (!bumpedGen && dv > 12) {
            bumpedGen = true;
            store.db.prepare('UPDATE echo_index_sources SET generation = generation + 1 WHERE echo_source_id=?').run(sourceId);
          }
          return { data_version: dv };
        },
      };
    }
    return stmt;
  };
  try {
    const refreshed = loadWindowMatrix(ro.db, sourceId, modelKey);
    assert.equal(refreshed.sourceGeneration, 2, 'must reload fresh generation=2 matrix, never return stale generation=1');
  } finally {
    ro.db.prepare = origPrepare;
  }

  // (b) If fallbackAuthority advances to generation=3 right before the post-retry fallback check,
  //     loadWindowMatrix must fail closed with ECHO_WINDOW_STALE (never return gen=2 candidate).
  let dv2 = 100;
  let authChecks = 0;
  let bumpedGen3 = false;
  ro.db.prepare = (sql) => {
    const stmt = origPrepare(sql);
    const up = String(sql).trim().toUpperCase();
    if (up === 'PRAGMA DATA_VERSION') {
      return {
        get: () => {
          dv2 += 1;
          return { data_version: dv2 };
        },
      };
    }
    if (up.includes('FROM ECHO_INDEX_SOURCES') && up.includes('GENERATION')) {
      return {
        get: (...args) => {
          authChecks += 1;
          if (!bumpedGen3 && authChecks >= 9) {
            bumpedGen3 = true;
            store.db.prepare('UPDATE echo_index_sources SET generation = generation + 1 WHERE echo_source_id=?').run(sourceId);
          }
          return stmt.get(...args);
        },
      };
    }
    return stmt;
  };
  try {
    assert.throws(
      () => loadWindowMatrix(ro.db, sourceId, modelKey),
      (err) => err && err.code === 'ECHO_WINDOW_STALE',
      'fallbackAuthority generation mismatch after exhausted retries must fail closed with ECHO_WINDOW_STALE',
    );
  } finally {
    ro.db.prepare = origPrepare;
  }

  // rebuilding=1 must still fail closed with ECHO_WINDOW_STALE
  beginWindowRebuild(store.db, sourceId, modelKey);
  assert.throws(
    () => loadWindowMatrix(ro.db, sourceId, modelKey),
    (err) => err && err.code === 'ECHO_WINDOW_STALE',
  );
});

test('echo-query-worker handles concurrent queries with stageTimings and exposes idle lifecycle controls', async (t) => {
  const dir = makeTempDir('v462-mt-qworker-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const { store } = seedEchoDb(dbPath, { wordCount: 4, dim: 8 });
  const ro = openMetaStore({ path: dbPath, mode: 'readonly' });
  t.after(() => {
    disposeHybridWorker();
    disposeFtsWorkerPool();
    ro.close();
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  const results = await Promise.all([
    queryHybridInWorker(ro.db, 'MT_OPT_TOKEN', { enableVector: false, timeoutMs: 5000 }, null),
    queryHybridInWorker(ro.db, 'MT_OPT_TOKEN', { enableVector: false, timeoutMs: 5000 }, null),
    queryHybridInWorker(ro.db, 'MT_OPT_TOKEN', { enableVector: false, timeoutMs: 5000 }, null),
  ]);
  for (const r of results) {
    assert.equal(r.ok, true);
    assert.ok(r.stageTimings && r.stageTimings.ftsMs >= 0);
    assert.equal(r.stageTimings.timedOut, false);
  }
  assert.ok(getHybridWorkerStats().idleTimeoutMs > 0);
  assert.ok(getFtsWorkerPoolStats().idleTimeoutMs > 0);
  disposeHybridWorker();
  disposeFtsWorkerPool();
  assert.equal(getHybridWorkerStats().alive, false);
});

test('echo-embed exposes dispose()/release() on bge tier and matches Matryoshka batch normalization (<1e-5)', async (t) => {
  const dir = makeTempDir('v462-mt-embed-');
  t.after(async () => {
    await disposeSharedCpuWorkerPool();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  // Verify createEchoEmbedder({ tier: 'bge-small-zh' }) now forwards dispose() / release()
  const profile = EMBEDDER_PROFILES['bge-small-zh'];
  const modelDir = path.join(dir, profile.dirName);
  fs.mkdirSync(path.join(modelDir, 'onnx'), { recursive: true });
  const modelBytes = Buffer.from('fake-bge');
  const tokBytes = Buffer.from('{}');
  const cfgBytes = Buffer.from('{"hidden_size":512}');
  fs.writeFileSync(path.join(modelDir, profile.onnxFile), modelBytes);
  fs.writeFileSync(path.join(modelDir, 'tokenizer.json'), tokBytes);
  fs.writeFileSync(path.join(modelDir, 'config.json'), cfgBytes);
  const fp = buildModelFingerprint({
    modelDir, modelBytes, tokenizerBytes: tokBytes, configBytes: cfgBytes, transformersVersion: '3.0.0-test',
  });
  let released = 0;
  const mockPipe = async (texts) => {
    const data = new Float32Array(texts.length * 512);
    for (let i = 0; i < texts.length; i += 1) data[i * 512] = 1;
    return { dims: [texts.length, 512], data };
  };
  mockPipe.dispose = async () => { released += 1; };

  const emb = await createEchoEmbedder({
    tier: 'bge-small-zh',
    modelDir,
    expectedModelFingerprint: fp,
    transformersVersion: '3.0.0-test',
    pipelineFactory: async () => mockPipe,
  });
  assert.equal(typeof emb.dispose, 'function');
  assert.equal(typeof emb.release, 'function');
  const out = await emb.embedQueries(['测试释放']);
  assert.equal(out[0].vector.length, 512);
  await emb.dispose();
  await emb.release();
  assert.equal(released, 1);
  await assert.rejects(() => emb.embedQueries(['after-dispose']), /EMBEDDER_DISPOSED/);

  // Verify Matryoshka batch truncation & normalization matches single-vector path within 1e-5
  const rows = 256;
  const srcDim = 1024;
  const dstDim = 256;
  const raw = new Float32Array(new SharedArrayBuffer(rows * srcDim * 4));
  for (let i = 0; i < raw.length; i += 1) raw[i] = Math.sin(i * 0.013) + 0.25;
  const batchOut = await truncateAndNormalizeMatryoshkaBatch(raw, srcDim, dstDim, { forceWorker: true, shardCount: 2 });
  assert.equal(batchOut.length, rows * dstDim);
  let maxDiff = 0;
  for (let r = 0; r < rows; r += 31) {
    const expected = truncateAndNormalizeMatryoshka(raw.subarray(r * srcDim, (r + 1) * srcDim), dstDim);
    for (let j = 0; j < dstDim; j += 1) {
      maxDiff = Math.max(maxDiff, Math.abs(batchOut[r * dstDim + j] - expected[j]));
    }
  }
  assert.ok(maxDiff < 1e-5, `Matryoshka batch maxDiff must be < 1e-5, got ${maxDiff}`);

  const unitChecked = await normalizeVectorsBatch(batchOut, dstDim, {
    rowCount: rows, checkUnitNorm: true, forceWorker: true, shardCount: 2,
  });
  assert.equal(unitChecked.length, batchOut.length);
});
