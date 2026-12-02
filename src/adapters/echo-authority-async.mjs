// src/adapters/echo-authority-async.mjs —— 非阻塞 ECHO 权威源状态缓存与单飞行 Worker 调度
// ============================================================================
// 目标：
//   1) GET /api/echo/authority-view 绝不在 Node 主线程执行数十秒同步 FTS5 全表扫描；
//   2) 同一 dbPath 进程级单飞行去重，避免前端轮询或多标签页并发叠加全表查询；
//   3) 60s TTL + 文件 mtime/size 校验 + SWR（有旧精确快照立即 <1ms 返回，后台静默刷新）；
//   4) 首次冷启动大库时，优先返回 Worker 的 fast 摘要（~250ms），后台算完精确值自动落入缓存；
//   5) 优雅退出时可一键终止所有活跃 Worker，绝不阻碍进程退出。

import fs from 'node:fs';
import path from 'node:path';
import { Worker } from 'node:worker_threads';

const WORKER_URL = new URL('../db/echo-status-worker.mjs', import.meta.url);
const DEFAULT_TTL_MS = 60_000;
const DEFAULT_WAIT_EXACT_MS = 1_800;

/** @type {Map<string, { exact: any, exactAt: number, fast: any, fastAt: number, mtimeKey: string, inflight: { worker: Worker, exactPromise: Promise<any>, fastPromise: Promise<any>, resolveFast: (v:any)=>void } | null }>} */
const cache = new Map();

function statSignature(dbPath) {
  const parts = [];
  for (const suffix of ['', '-wal']) {
    try {
      const st = fs.statSync(dbPath + suffix);
      parts.push(st.size + ':' + Math.floor(st.mtimeMs));
    } catch {
      parts.push('0:0');
    }
  }
  return parts.join('|');
}

function getEntry(key) {
  let e = cache.get(key);
  if (!e) {
    e = { exact: null, exactAt: 0, fast: null, fastAt: 0, mtimeKey: '', inflight: null };
    cache.set(key, e);
  }
  return e;
}

function startWorker(key, dbPath, entry, mtimeKey, opts = {}) {
  if (entry.inflight) return entry.inflight;

  let resolveFast;
  let fastSettled = false;
  const fastPromise = new Promise((r) => {
    resolveFast = (v) => {
      if (!fastSettled) {
        fastSettled = true;
        r(v);
      }
    };
  });

  const worker = new Worker(WORKER_URL, {
    workerData: {
      dbPath,
      largeDbThresholdBytes: opts.largeDbThresholdBytes,
    },
  });
  // 不阻止进程自然退出
  worker.unref?.();

  let exactResolved = false;
  const exactPromise = new Promise((resolve) => {
    const finish = (data) => {
      if (exactResolved) return;
      exactResolved = true;
      if (entry.inflight && entry.inflight.worker === worker) {
        entry.inflight = null;
      }
      resolveFast(data);
      resolve(data);
    };

    worker.on('message', (msg) => {
      if (!msg || typeof msg !== 'object') return;
      if (msg.kind === 'fast' && msg.data) {
        entry.fast = msg.data;
        entry.fastAt = Date.now();
        resolveFast(msg.data);
        return;
      }
      if (msg.kind === 'exact') {
        entry.exact = msg.data;
        entry.exactAt = Date.now();
        entry.mtimeKey = statSignature(dbPath) || mtimeKey;
        finish(msg.data);
        return;
      }
      if (msg.kind === 'error') {
        finish(entry.exact || entry.fast || { available: null, aligned: null, rows: null });
      }
    });

    worker.on('error', () => {
      finish(entry.exact || entry.fast || { available: null, aligned: null, rows: null });
    });

    worker.on('exit', () => {
      finish(entry.exact || entry.fast || { available: null, aligned: null, rows: null });
    });
  });

  const job = { worker, exactPromise, fastPromise, resolveFast };
  entry.inflight = job;
  return job;
}

/**
 * 非阻塞获取 ECHO 权威源状态（Worker 线程 + 单飞行 + TTL/SWR 缓存）。
 *
 * @param {string} dbPath
 * @param {{ ttlMs?: number, waitExactMs?: number, force?: boolean, largeDbThresholdBytes?: number }} [opts]
 * @returns {Promise<object>}
 */
export async function readEchoSourceStatusNonBlocking(dbPath, opts = {}) {
  const resolved = path.resolve(String(dbPath || ''));
  if (!resolved || !fs.existsSync(resolved)) {
    return { available: null, aligned: null, rows: null };
  }
  const ttlMs = Number.isFinite(Number(opts.ttlMs)) ? Math.max(0, Number(opts.ttlMs)) : DEFAULT_TTL_MS;
  const waitExactMs = Number.isFinite(Number(opts.waitExactMs)) ? Math.max(50, Number(opts.waitExactMs)) : DEFAULT_WAIT_EXACT_MS;
  const force = opts.force === true;

  const entry = getEntry(resolved);
  const now = Date.now();
  const sig = statSignature(resolved);

  // 1) 精确缓存命中（在 TTL 内或底层 DB/WAL 未发生变化）
  if (!force && entry.exact && (now - entry.exactAt < ttlMs || entry.mtimeKey === sig)) {
    return entry.exact;
  }

  // 2) 启动或复用单飞行后台 Worker
  const job = startWorker(resolved, resolved, entry, sig, opts);

  // 3) SWR：已有旧精确快照且不强制等新结果，0ms 立即返回旧值，Worker 后台更新
  if (!force && entry.exact) {
    return entry.exact;
  }

  // 4) 冷启动：小库通常 <30ms 直接拿到 exact；超大库优先拿到 fast 摘要（~250ms）立即返回，
  //    避免把 HTTP 请求和前端页面吊死在 107 秒的 FTS5 全表扫描上。
  if (!force && entry.fast && now - entry.fastAt < ttlMs) {
    return entry.fast;
  }

  let timer = null;
  try {
    const first = await Promise.race([
      job.exactPromise.then((data) => ({ tag: 'exact', data })),
      job.fastPromise.then((data) => ({ tag: 'fast', data })),
      new Promise((resolve) => {
        timer = setTimeout(() => resolve({ tag: 'timeout', data: null }), waitExactMs);
        timer.unref?.();
      }),
    ]);

    if (first.tag === 'exact') return first.data;
    if (first.tag === 'fast') {
      // 给小库再留一点点窗口看 exact 是否紧跟着就到（最多 120ms），否则立刻返回 fast
      const quickExact = await Promise.race([
        job.exactPromise.then((data) => ({ hit: true, data })),
        new Promise((resolve) => {
          const t2 = setTimeout(() => resolve({ hit: false, data: null }), 120);
          t2.unref?.();
        }),
      ]);
      return quickExact.hit ? quickExact.data : first.data;
    }
    return entry.exact || entry.fast || { available: null, aligned: null, rows: null };
  } finally {
    if (timer) clearTimeout(timer);
  }
}

export function clearEchoAuthorityAsyncCache(dbPath) {
  if (dbPath) {
    const key = path.resolve(String(dbPath));
    const entry = cache.get(key);
    if (entry && entry.inflight) {
      try { entry.inflight.worker.terminate(); } catch {}
    }
    cache.delete(key);
    return;
  }
  disposeEchoAuthorityWorkers();
}

export function disposeEchoAuthorityWorkers() {
  for (const entry of cache.values()) {
    if (entry && entry.inflight && entry.inflight.worker) {
      try { entry.inflight.worker.terminate(); } catch {}
      entry.inflight = null;
    }
  }
  cache.clear();
}
