// src/organs/echo-live.mjs —— ECHO 实时增量（阶段 3）：把「会话日志 → v10 派生索引」挂进常驻进程
//
// ★★ 为什么是子进程，不是进程内直接调
//   node:sqlite 的 API 是**同步**的。importer 的一个事务要写数万行 words + 两张 FTS +
//   审计行；本机实测单次 1.1 秒起，全量首建更长。同步函数一旦开始就没法中断 ——
//   放进程内，它就变成阶段 1/2 花了两天压掉的那类阻塞（/api/status 被钉死、
//   bridge keeper 判 core 死了、再拉一个 core、两个 core 抢端口）。
//   所以：**写库这件事整个搬到子进程**。父进程只做三件轻活：起进程、读回执、记状态。
//   这与 echo-stats-probe.mjs 是同一条判据 —— 那条已经验证过。
//
// ★★ 为什么读回执而不是读库
//   父进程若自己去查 echo 索引「有多少词」，那又是一次同步 SQL。回执是子进程写的
//   一个小 JSON（几百字节），父进程读文件即可。**读数与写库分离**，两边各自可测。
//
// ★ 边界（写死在这里，别处不再各写一套）
//   · 原始会话日志：子进程只读，一个字节都不写
//   · 02-墨.jsonl：这条链**从不打开**（墨账本不入 SQLite）
//   · data/meta.sqlite：唯一的派生库，只经 importer 的事务写（自带库层护栏与回滚）
//   · 单飞：上一轮没回来，这一轮直接跳过 —— 不排队。
//
// ★ 关停：kill 子进程即可。游标在库里、不在内存里，所以「丢一轮」有界：
//   下一轮从上一代已提交的游标继续，不会重读全量。

import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import crypto from 'node:crypto';
import { spawn } from 'node:child_process';
import { Worker } from 'node:worker_threads';
import { acquireEchoWindowLock, releaseEchoWindowLock } from './echo-window-vectorize-lock.mjs';
import { acquireMetaWriteLock, releaseMetaWriteLock } from '../db/meta-lock.mjs';
import {
  beginIngestReceipt,
  completeIngestReceipt,
  recoverPendingIngestReceipts,
} from '../db/ingest.mjs';
import { readEmbedderPreference } from '../memory/echo-embedder-manager.mjs';
import { resolveEmbedderModelDir } from '../memory/echo-embed-core.mjs';

const SQLITE_HEADER_PREFIX = 'SQLite format 3\0';
const DEFAULT_EMPTY_BACKOFF_SEC = Object.freeze([120, 300, 900, 1800]); // 2m → 5m → 15m → 30m
const SIG_SKIP_DIRS = new Set(['node_modules', '.git', '.cache']);

/**
 * 廉价只读源目录内容签名（只 stat/readdir，不读文件内容，不持写锁）。
 * 用于在获取 meta.sqlite.write.lock 之前判断空源/失败源是否发生变化。
 */
export function computeSourceDirSignature(rootDir, { maxDepth = 6 } = {}) {
  if (!rootDir) return 'NONE';
  const abs = path.resolve(String(rootDir));
  let rootStat;
  try {
    rootStat = fs.statSync(abs);
  } catch {
    return 'MISSING';
  }
  if (!rootStat.isDirectory()) return 'NOT_DIR:' + rootStat.size + ':' + Math.trunc(rootStat.mtimeMs);

  const hash = crypto.createHash('sha256');
  let entryCount = 0;
  const walk = (dir, relBase, depth) => {
    if (depth > maxDepth) return;
    let ents;
    try {
      ents = fs.readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    ents.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    for (const en of ents) {
      const name = en.name;
      const rel = relBase ? relBase + '/' + name : name;
      const full = path.join(dir, name);
      if (en.isDirectory()) {
        if (SIG_SKIP_DIRS.has(name)) continue;
        entryCount += 1;
        hash.update('D:' + rel + '\n');
        walk(full, rel, depth + 1);
      } else if (en.isFile()) {
        entryCount += 1;
        try {
          const st = fs.statSync(full);
          hash.update('F:' + rel + ':' + st.size + ':' + Math.trunc(st.mtimeMs) + '\n');
        } catch {
          hash.update('F:' + rel + ':ERR\n');
        }
      }
    }
  };
  walk(abs, '', 0);
  if (entryCount === 0) return 'EMPTY:0';
  return 'N:' + entryCount + ':' + hash.digest('hex').slice(0, 24);
}

/**
 * 异步零阻塞版源目录内容签名：全程 fs.promises + 有界并发 + 定期 setImmediate 让出事件循环。
 * 与同步版 computeSourceDirSignature 保持字节级一致的字典序排序与 SHA-256 输出。
 */
export async function computeSourceDirSignatureAsync(
  rootDir,
  { maxDepth = 6, concurrency = 32, yieldMs = 6 } = {},
) {
  if (!rootDir) return 'NONE';
  const abs = path.resolve(String(rootDir));
  let rootStat;
  try {
    rootStat = await fs.promises.stat(abs);
  } catch {
    return 'MISSING';
  }
  if (!rootStat.isDirectory()) return 'NOT_DIR:' + rootStat.size + ':' + Math.trunc(rootStat.mtimeMs);

  const effConcurrency = Number.isFinite(Number(concurrency)) && Number(concurrency) > 0
    ? Math.floor(Number(concurrency))
    : 32;
  const effYieldMs = Number.isFinite(Number(yieldMs)) && Number(yieldMs) > 0
    ? Number(yieldMs)
    : 6;

  let lastYield = performance.now();
  const maybeYield = async () => {
    const now = performance.now();
    if (now - lastYield >= effYieldMs) {
      await new Promise((r) => setImmediate(r));
      lastYield = performance.now();
    }
  };

  const hash = crypto.createHash('sha256');
  let entryCount = 0;

  const walk = async (dir, relBase, depth) => {
    if (depth > maxDepth) return;
    await maybeYield();
    let ents;
    try {
      ents = await fs.promises.readdir(dir, { withFileTypes: true });
    } catch {
      return;
    }
    ents.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));

    // 对当前目录下的文件以有界并发异步 stat，避免海量文件逐个串行 await 或同步阻塞事件循环
    const fileIndices = [];
    for (let i = 0; i < ents.length; i += 1) {
      if (ents[i].isFile()) fileIndices.push(i);
    }
    const statLines = new Array(ents.length);
    if (fileIndices.length > 0) {
      let cursor = 0;
      const workerCount = Math.min(effConcurrency, fileIndices.length);
      const workers = new Array(workerCount);
      for (let w = 0; w < workerCount; w += 1) {
        workers[w] = (async () => {
          while (cursor < fileIndices.length) {
            const idx = fileIndices[cursor];
            cursor += 1;
            const en = ents[idx];
            const rel = relBase ? relBase + '/' + en.name : en.name;
            const full = path.join(dir, en.name);
            try {
              const st = await fs.promises.stat(full);
              statLines[idx] = 'F:' + rel + ':' + st.size + ':' + Math.trunc(st.mtimeMs) + '\n';
            } catch {
              statLines[idx] = 'F:' + rel + ':ERR\n';
            }
            await maybeYield();
          }
        })();
      }
      await Promise.all(workers);
    }

    for (let i = 0; i < ents.length; i += 1) {
      const en = ents[i];
      const name = en.name;
      const rel = relBase ? relBase + '/' + name : name;
      const full = path.join(dir, name);
      if (en.isDirectory()) {
        if (SIG_SKIP_DIRS.has(name)) continue;
        entryCount += 1;
        hash.update('D:' + rel + '\n');
        await walk(full, rel, depth + 1);
      } else if (en.isFile()) {
        entryCount += 1;
        hash.update(statLines[i] || ('F:' + rel + ':ERR\n'));
      }
      if ((i & 31) === 31) await maybeYield();
    }
  };

  await walk(abs, '', 0);
  if (entryCount === 0) return 'EMPTY:0';
  return 'N:' + entryCount + ':' + hash.digest('hex').slice(0, 24);
}

function isEmptySourceFailure(code, errorMsg) {
  const c = String(code || '').trim().toUpperCase();
  if (c === 'E_NO_SESSIONS' || c === 'E_UNEXPECTED' || c === 'ZERO_ROWS') return true;
  const msg = String(errorMsg || '');
  return /E_NO_SESSIONS|ZERO_ROWS|no indexable rows|no session\[|no user\/assistant/i.test(msg);
}

function isAppendMismatchFailure(code, errorMsg) {
  const c = String(code || '').trim().toUpperCase();
  if (['APPEND_COUNT_MISMATCH','APPEND_GAP','APPEND_WITHOUT_BASE'].includes(c)) return true;
  return /APPEND_COUNT_MISMATCH|APPEND_GAP|APPEND_WITHOUT_BASE|append mode needs an already-committed generation/i.test(String(errorMsg || ''));
}

function isValidSqliteFile(filePath) {
  if (!filePath) return false;
  let fd = null;
  try {
    if (!fs.existsSync(filePath)) return false;
    const st = fs.statSync(filePath);
    if (!st.isFile() || st.size < 16) return false;
    fd = fs.openSync(filePath, 'r');
    const buf = Buffer.alloc(16);
    const n = fs.readSync(fd, buf, 0, 16, 0);
    return n === 16 && buf.toString('utf8') === SQLITE_HEADER_PREFIX;
  } catch {
    return false;
  } finally {
    if (fd !== null) {
      try { fs.closeSync(fd); } catch {}
    }
  }
}

/** Reconcile any crashed/pending WAL ingest receipts recorded for ECHO live sync. */
export async function recoverEchoLiveReceipts(dbPath, opts = {}) {
  if (!isValidSqliteFile(dbPath)) {
    return { ok: true, skipped: 'db-not-ready', pendingFound: 0, recovered: [], reconciled: [], failed: [] };
  }
  return await recoverPendingIngestReceipts(dbPath, opts);
}

/** 回执文件：状态台 / 排障都读它。★ 只写这一个文件，不碰别的。 */
export function receiptFileOf(dataDir) {
  return path.join(dataDir, 'echo-live.json');
}

/**
 * 建一个 ECHO 实时增量器官。
 *
 * @param {object} o
 * @param {string} o.dataDir      回执落这里
 * @param {string} o.dbPath       v10 meta.sqlite（派生库）
 * @param {string} o.sourceRoot   DSH 会话日志根（只读）
 * @param {string} o.scriptPath   tools/echo-live-sync.mjs 的绝对路径
 * @param {string} [o.vectorizeScriptPath] tools/echo-vectorize-production.mjs 的绝对路径（可选）
 *   ★ 2026-11-20 加：实时链只进词层，不进向量层。不跟这一步，「最近说的话」能 FTS 召回、
 *     却进不了向量召回 —— 而向量检索会被覆盖率闸明确拒绝（ECHO_VECTOR_SOURCE_INCOMPLETE）。
 *     所以增量进词之后必须跟着补向量，否则向量层永远是「上次跑完那一刻」的快照。
 * @param {number} [o.intervalSec=120]
 * @param {string} [o.nodePath]   用哪个 node 起子进程（默认 process.execPath）
 * @param {function} [o.log]
 */
export function createEchoLive(o) {
  const opts = o || {};
  const dataDir = String(opts.dataDir || '');
  const dbPath = String(opts.dbPath || '');
  const sourceRoot = String(opts.sourceRoot || '');
  const scriptPath = String(opts.scriptPath || '');
  const vectorizeScriptPath = String(opts.vectorizeScriptPath || '');
  const windowVectorizeScriptPath = String(opts.windowVectorizeScriptPath || '');
  const embedderManager = opts.embedderManager || null;
  const modelsRoot = opts.modelsRoot ? String(opts.modelsRoot) : null;
  const intervalSec = Number(opts.intervalSec) > 0 ? Number(opts.intervalSec) : 120;
// ★★ 2026-12-09 / v4.2.9：v4 同步的前缀从写死改成可配，默认覆盖 agy-/ab-/原生 s_/codex- 全源。
const v4Prefixes = (Array.isArray(opts.v4Prefixes) && opts.v4Prefixes.length ? opts.v4Prefixes : ['agy-', 'ab-', 's_', 'codex-'])
  .map((p) => String(p)).filter((p) => p.length > 0);
  const nodePath = String(opts.nodePath || process.execPath);
  // ★ 2026-12-02：图记忆库（独立小文件）。给了才补图；没给就完全不碰。
  const graphPath = String(opts.graphPath || '');
  const syncGraphOn = opts.syncGraph !== false;
  const v4ScriptPath = opts.v4ScriptPath
    ? String(opts.v4ScriptPath)
    : (scriptPath ? path.join(path.dirname(scriptPath), 'echo-v4-sync.mjs') : '');
  const v4SessionsRoot = opts.v4SessionsRoot
    ? String(opts.v4SessionsRoot)
    : (dataDir ? path.join(dataDir, 'sessions') : '');
  const appendRecoveryCooldownMs = Number.isFinite(Number(opts.appendRecoveryCooldownMs))
    ? Math.max(0, Math.floor(Number(opts.appendRecoveryCooldownMs)))
    : 300_000;
  const appendRecoveryMaxPerSig = Number.isFinite(Number(opts.appendRecoveryMaxPerSig))
    ? Math.max(1, Math.floor(Number(opts.appendRecoveryMaxPerSig)))
    : 1;
  // ★ 2026-11-17：把「正在跑 ECHO 子进程」这一段标进阻塞探针的 phase，
  //   否则它造成的同步阻塞在 loop-stall.log 里会被记成 running，归不了因。
  const setPhase = typeof opts.setPhase === 'function' ? opts.setPhase : () => {};
  const log = typeof opts.log === 'function' ? opts.log : (() => {});
  const receiptFile = dataDir ? receiptFileOf(dataDir) : '';

  let timer = null;
  let child = null;
  let running = false;
  let stopped = false;
  let activeMetaLock = null;
  const lockWaitMs = Number.isFinite(Number(opts.lockWaitMs)) ? Math.max(0, Number(opts.lockWaitMs)) : 3000;
  const enableWalReceipts = opts.enableWalReceipts !== false;
  const walLeaseTimeoutMs = Number.isFinite(Number(opts.walLeaseTimeoutMs))
    ? Math.max(50, Math.floor(Number(opts.walLeaseTimeoutMs)))
    : 2000;
  const nowFn = typeof opts.nowFn === 'function' ? opts.nowFn : () => Date.now();
  const emptyBackoffSec = Array.isArray(opts.emptyBackoffSec) && opts.emptyBackoffSec.length
    ? opts.emptyBackoffSec.map((n) => Math.max(1, Number(n) || 120))
    : DEFAULT_EMPTY_BACKOFF_SEC;
  const dshEmptyBackoff = {
    failures: 0,
    nextAllowedAt: 0,
    failedSignature: null,
    lastCode: null,
    lastBackoffSec: 0,
  };
  let lastV4Signature = null;
  const bySource = {};
  const sourceRecoveryGuard = new Map();

  function v4SourceKeyOf(prefix) {
    const p = String(prefix || 'v4');
    return p === 'dsh' ? 'v4:dsh' : p;
  }

  function snapshotBySource() {
    const out = {};
    for (const [k, v] of Object.entries(bySource)) {
      out[k] = Object.assign({}, v);
    }
    return out;
  }

  function deriveOverallHealth() {
    const entries = Object.values(bySource);
    const failed = entries.filter((e) => e && e.ok === false);
    const recovered = entries.filter((e) => e && e.recoveredAt);
    return {
      ok: failed.length === 0,
      totalSources: entries.length,
      healthySources: entries.length - failed.length,
      failedSources: failed.map((e) => ({
        source: e.source,
        kind: e.kind,
        code: e.code || null,
        lastError: e.lastError || null,
        lastSuccessAt: e.lastSuccessAt || null,
        recoveredAt: e.recoveredAt || null,
      })),
      recoveredSources: recovered.map((e) => e.source),
    };
  }

  // A DSH no-op never clears a failing peer. Keep the DSH counters separate
  // from the overall code, including cycles on which the v4 worker backed off.
  function projectHealth(rec, v4 = null) {
    const health = deriveOverallHealth();
    const failed = health.failedSources.find(f => f.code === 'SCHEMA_TOO_NEW') || health.failedSources[0];
    const dshCode = bySource.dsh?.code || rec.dshCode || rec.code || null;
    const workerFailure = v4 && !v4.ok && !v4.skipped;
    const ok = health.ok && !workerFailure;
    const code = !ok ? (failed?.code || v4?.code || 'V4_SYNC_ERROR')
      : (v4?.code === 'IMPORTED' ? 'IMPORTED' : dshCode);
    const error = ok ? null : (health.failedSources.map(f => '[' + f.source + '] ' + (f.lastError || f.code)).join('; ')
      || v4?.error || rec.error || code);
    return { ...rec, dshCode, ok, code, error: error?.slice(0, 420) || null,
      ...(failed && failed.kind === 'v4' ? { stage: 'v4' } : {}),
      health, bySource: snapshotBySource(), ...(v4 ? {v4} : {}) };
  }

  function recordSourceResult(sourceKey, kind, result) {
    const at = new Date(nowFn()).toISOString();
    const prev = bySource[sourceKey] || {
      source: sourceKey,
      kind,
      ok: true,
      code: null,
      generation: null,
      lastAttemptAt: null,
      lastSuccessAt: null,
      lastErrorAt: null,
      lastError: null,
      recoveredAt: null,
      recoveryCount: 0,
      consecutiveFailures: 0,
    };
    const isOk = Boolean(result && result.ok !== false);
    const errText = isOk
      ? null
      : String((result && (result.error || result.message || result.code)) || 'sync failed').slice(0, 300);
    const next = Object.assign({}, prev, {
      source: sourceKey,
      kind,
      ok: isOk,
      code: (result && result.code) || prev.code || null,
      generation: (result && result.generation !== undefined && result.generation !== null)
        ? result.generation
        : prev.generation,
      lastAttemptAt: at,
      lastSuccessAt: isOk ? at : prev.lastSuccessAt,
      lastErrorAt: isOk ? prev.lastErrorAt : at,
      lastError: errText,
      recoveredAt: (isOk && result && result.recovered === true) ? at : prev.recoveredAt,
      recoveryCount: (isOk && result && result.recovered === true) ? (prev.recoveryCount + 1) : prev.recoveryCount,
      consecutiveFailures: isOk ? 0 : (prev.consecutiveFailures + 1),
    });
    bySource[sourceKey] = next;
    return next;
  }

  function canAttemptAppendRecovery(sourceKey, sig) {
    const now = nowFn();
    const g = sourceRecoveryGuard.get(sourceKey);
    if (!g) return true;
    if (g.sig === sig && g.attempts >= appendRecoveryMaxPerSig && now < g.cooldownUntil) {
      return false;
    }
    return true;
  }

  function markAppendRecoveryAttempt(sourceKey, sig) {
    const now = nowFn();
    const prev = sourceRecoveryGuard.get(sourceKey);
    const sameSig = prev && prev.sig === sig && now < prev.cooldownUntil;
    sourceRecoveryGuard.set(sourceKey, {
      sig,
      attempts: sameSig ? (prev.attempts + 1) : 1,
      lastAt: now,
      cooldownUntil: now + appendRecoveryCooldownMs,
    });
  }

  const stats = {
    rounds: 0, imported: 0, unchanged: 0, failed: 0, lockSkipped: 0,
    lastCode: null, lastAt: null, lastMs: null, lastError: null,
    lastWords: null, lastGeneration: null, consecutiveFailures: 0,
    emptyBackoffSkips: 0, emptyBackoffResets: 0, emptyBackoffFailures: 0, emptyBackoffUntil: null,
    v4Runs: 0, v4LockSkips: 0,
    vectorRuns: 0, vectorFailures: 0, lastVector: null,
    windowRuns: 0, windowFailures: 0, lastWindow: null,
    readyNotifiedAt: null,
    walPendingRecovered: 0, lastWalBatchId: null, lastWalRecovery: null, lastWalReceiptError: null,
  };
  const releaseActiveMetaLock = () => {
    if (activeMetaLock) {
      try { releaseMetaWriteLock(activeMetaLock); } catch {}
      activeMetaLock = null;
    }
  };

  async function recoverPendingReceipts(recoveryOpts = {}) {
    if (!enableWalReceipts || !isValidSqliteFile(dbPath)) {
      return { ok: true, skipped: 'db-not-ready', pendingFound: 0, recovered: [], reconciled: [], failed: [] };
    }
    try {
      const res = await recoverPendingIngestReceipts(dbPath, {
        leaseOpts: { waitMs: walLeaseTimeoutMs, busyTimeoutMs: Math.min(1000, walLeaseTimeoutMs) },
        ...recoveryOpts,
      });
      const handled = (res.recovered ? res.recovered.length : 0) + (res.reconciled ? res.reconciled.length : 0);
      if (handled > 0) stats.walPendingRecovered += handled;
      stats.lastWalRecovery = {
        at: new Date().toISOString(),
        ok: res.ok,
        pendingFound: res.pendingFound,
        recovered: res.recovered ? res.recovered.length : 0,
        reconciled: res.reconciled ? res.reconciled.length : 0,
        failed: res.failed ? res.failed.length : 0,
      };
      if (res.pendingFound > 0) {
        log('[echo-live] WAL pending receipts reconciled: found=' + res.pendingFound + ' recovered=' + (res.recovered?.length || 0) + ' markedFailed=' + (res.reconciled?.length || 0));
      }
      return res;
    } catch (e) {
      const msg = String((e && e.message) || e).slice(0, 200);
      stats.lastWalReceiptError = msg;
      log('[echo-live] WAL receipt recovery failed: ' + msg);
      return { ok: false, error: msg, pendingFound: 0, recovered: [], reconciled: [], failed: [] };
    }
  }

  async function finalizeWalReceipt(batchId, ok, summary = {}) {
    if (!batchId || !enableWalReceipts || !isValidSqliteFile(dbPath)) return null;
    try {
      return await completeIngestReceipt(dbPath, batchId, {
        state: ok ? 'done' : 'failed',
        error: ok ? null : (summary.error || summary.code || 'sync-failed'),
        meta: summary,
        leaseOpts: { waitMs: walLeaseTimeoutMs, busyTimeoutMs: Math.min(1000, walLeaseTimeoutMs) },
      });
    } catch (e) {
      const msg = String((e && e.message) || e).slice(0, 200);
      stats.lastWalReceiptError = msg;
      log('[echo-live] WAL receipt finalize failed (' + batchId + '): ' + msg);
      return null;
    }
  }

  /**
   * 补向量：把这一轮新进的词写成 BGE 向量。
   * ★ 与同步严格分开计：向量失败**不改**同步的 ok/code，只记 lastVector。
   *   判据：两件事各有各的权威（词层覆盖 vs 向量层覆盖），混成一个数会互相掩盖。
   */
  function vectorize() {
    return new Promise((resolve) => {
      const t0 = Date.now();
      const vChild = spawn(nodePath, [vectorizeScriptPath, '--yes-production', '--db=' + dbPath], {
        windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'],
        env: Object.assign({}, process.env, { AGENT_SOUL_ECHO_LIVE: '1' }),
      });
      let vOut = '';
      vChild.stdout.on('data', (d) => { vOut = (vOut + d.toString('utf8')).slice(-262144); });
      vChild.stderr.on('data', () => {});
      vChild.on('error', (e) => resolve({ ok: false, code: 'VECTOR_CHILD_ERROR', error: String((e && e.message) || e) }));
      vChild.on('close', (code) => {
        const line = lastJsonLine(vOut);
        if (line) resolve(Object.assign({ ok: true, ms: Date.now() - t0 }, line));
        else resolve({ ok: false, code: 'VECTOR_EXIT_' + code, error: String(vOut).slice(-200) || 'no output', ms: Date.now() - t0 });
      });
    });
  }

  /** 上一轮回执。读不到就 null —— 不编一个空对象冒充「没变化」。 */
  /**
   * 2026-11-27: sentence-window vectors (the second vector layer).
   * Isolation rule is the same as long-text vectors: a failure here is recorded
   * in lastWindow only and never changes the sync verdict.
   * Uses --incremental: resumes from the covered MAX(word_ord), never clears
   * existing windows, and is bounded per call. This runs every 120s, so it
   * must never use full-rebuild arguments.
   */
  function resolveActiveWindowTier() {
    try {
      const activeTier = embedderManager && typeof embedderManager.getActiveTier === 'function'
        ? embedderManager.getActiveTier()
        : (dataDir ? readEmbedderPreference(dataDir).activeTier : 'bge-small-zh');
      if (activeTier === 'qwen3-0.6b') {
        if (embedderManager && typeof embedderManager.inspectTier === 'function') {
          const inst = embedderManager.inspectTier('qwen3-0.6b');
          if (inst && inst.installed) {
            return { tier: 'qwen3-0.6b', modelDir: inst.modelDir || null };
          }
        } else {
          const dir = resolveEmbedderModelDir('qwen3-0.6b', { dataDir: dataDir || null, modelsRoot });
          if (dir) return { tier: 'qwen3-0.6b', modelDir: dir };
        }
      }
    } catch { /* fallback to bge-small-zh */ }
    return { tier: 'bge-small-zh', modelDir: null };
  }

  function windowize() {
    const lock = acquireEchoWindowLock(dbPath);
    if (!lock.ok) return Promise.resolve({ ok: true, code: 'WINDOW_VECTORIZE_LOCKED', skipped: 'busy', error: lock.reason });
    const tierInfo = resolveActiveWindowTier();
    return new Promise((resolve) => {
      const t0 = Date.now();
      let wChild = null;
      let settled = false;
      const finishWindow = (result) => {
        if (settled) return;
        settled = true;
        releaseEchoWindowLock(lock);
        resolve(result);
      };
      try {
        const wArgs = [
          windowVectorizeScriptPath,
          '--yes-production',
          '--incremental',
          '--tier=' + tierInfo.tier,
          '--max-words',
          '1000',
          '--db',
          dbPath,
        ];
        const wEnv = Object.assign({}, process.env, {
          AGENT_SOUL_ECHO_LIVE: '1',
          AGENT_SOUL_ECHO_WINDOW_LOCK_NONCE: lock.nonce,
          AGENT_SOUL_ECHO_WINDOW_LOCK_OWNER_PID: String(lock.pid),
          ECHO_EMBED_TIER: tierInfo.tier,
          ...(dataDir ? { AGENT_SOUL_DATA: dataDir } : {}),
          ...(tierInfo.tier === 'qwen3-0.6b' && tierInfo.modelDir ? { ECHO_QWEN3_MODEL_DIR: tierInfo.modelDir } : {}),
        });
        wChild = spawn(nodePath, wArgs, {
          windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'],
          env: wEnv,
        });
      } catch (e) {
        finishWindow({ ok: false, tier: tierInfo.tier, code: 'WINDOW_SPAWN_FAILED', error: String((e && e.message) || e) });
        return;
      }
      let wOut = '';
      wChild.stdout.on('data', (d) => { wOut = (wOut + d.toString('utf8')).slice(-262144); });
      wChild.stderr.on('data', () => {});
      wChild.on('error', (e) => finishWindow({ ok: false, tier: tierInfo.tier, code: 'WINDOW_CHILD_ERROR', error: String((e && e.message) || e) }));
      wChild.on('close', (code) => {
        const line = lastJsonLine(wOut);
        if (line) finishWindow(Object.assign({ ok: true, tier: tierInfo.tier, ms: Date.now() - t0 }, line));
        else finishWindow({ ok: false, tier: tierInfo.tier, code: 'WINDOW_EXIT_' + code, error: String(wOut).slice(-200) || 'no output', ms: Date.now() - t0 });
      });
    });
  }

  function lastReceipt() {
    if (!receiptFile) return null;
    try { return JSON.parse(fs.readFileSync(receiptFile, 'utf8')); } catch { return null; }
  }

  function writeReceipt(rec) {
    if (!receiptFile) return;
    try {
      fs.mkdirSync(path.dirname(receiptFile), { recursive: true });
      fs.writeFileSync(receiptFile, JSON.stringify(rec, null, 1), 'utf8');
    } catch { /* 回执写不进去不许影响主服务 */ }
  }

  /** 从一段输出里取最后一个 JSON 对象（子进程可能先打警告再打回执）。 */
  function lastJsonLine(text) {
    const s = String(text == null ? '' : text);
    const whole = s.trim();
    if (whole) { try { const j = JSON.parse(whole); if (j && typeof j === 'object') return j; } catch { /* 不是纯 JSON */ } }
    // ★★ 2026-11-17（真 bug）：**回执可能是多行格式化的 JSON**。
    //   原实现按「行」找，只认首字符是 '{' 的行 —— 于是 pretty 打印的回执
    //   最后一行是 '}'，一行都匹配不上，解析恒为 null，
    //   于是一次**成功**的同步被记成 EXIT_0 失败（生产实测：库从 gen4 推到 gen6，回执说失败）。
    //   ★ 判据：从最近的 '{' 一直解析到**结尾**，而不是只解析那一行。
    const starts = [];
    for (let i = 0; i < s.length; i += 1) {
      if (s[i] === '{' && (i === 0 || s[i - 1] === '\n')) starts.push(i);
    }
    for (let k = starts.length - 1; k >= 0; k -= 1) {
      try { const j = JSON.parse(s.slice(starts[k])); if (j && typeof j === 'object') return j; } catch { /* 继续往前一个 */ }
    }
    return null;
  }

  /**
   * 跑一轮。★ 单飞：running 为真时直接返回 { skipped: 'busy' }，不排队。
   */
  /**
   * 补图（异步、不阻塞、失败只记一条日志）。
   * ★ 单飞：上一轮还没跑完就跳过 —— 补图是幂等的（rowid 水位），跳过不会有洞。
   */
  async function runV4Sync(v4Sig = null) {
    if (!v4ScriptPath || !v4SessionsRoot || !fs.existsSync(v4ScriptPath) || !fs.existsSync(v4SessionsRoot)) {
      return null;
    }
    const perSource = {};
    const failedSources = [];
    const importedSources = [];
    const recoveredSources = [];
    let totalMs = 0;
    let totalSkippedUnchanged = 0;
    let totalAppended = 0;
    let totalWords = 0;
    let totalSummaries = 0;
    let latestGeneration = null;
    let anyResult = false;

    for (const pre of v4Prefixes) {
      const sourceKey = v4SourceKeyOf(pre);
      let r;
      try {
        r = await runV4SyncOne(pre, { fullRebuild: false });
      } catch (e) {
        r = { ok: false, code: 'V4_SYNC_ERROR', error: String((e && e.message) || e).slice(0, 200), ms: 0 };
      }
      if (!r) continue;
      anyResult = true;

      // ★ v4.3.2 自愈护栏：若子进程报 APPEND_COUNT_MISMATCH / APPEND_GAP（例如自定义/旧脚本未内部自愈），
      //   在防死循环护栏允许下自动单次降级为该单源 --full-rebuild 干净重导。
      if (r.ok === false && !r.recoveryAttempted && isAppendMismatchFailure(r.code, r.error || r.message)) {
        const sigKey = String(v4Sig || 'v4') + ':' + sourceKey;
        if (canAttemptAppendRecovery(sourceKey, sigKey)) {
          markAppendRecoveryAttempt(sourceKey, sigKey);
          log('[echo-live] v4(' + pre + ') 检测到 ' + (r.code || 'APPEND_COUNT_MISMATCH') + '，自动触发单源干净全量恢复');
          let recRes;
          try {
            recRes = await runV4SyncOne(pre, { fullRebuild: true });
          } catch (e) {
            recRes = { ok: false, code: 'V4_RECOVERY_ERROR', error: String((e && e.message) || e).slice(0, 200), ms: 0 };
          }
          if (recRes && recRes.ok !== false) {
            r = Object.assign({}, recRes, {
              recovered: true,
              recoveryReason: r.code || 'APPEND_COUNT_MISMATCH',
              ms: (Number(r.ms) || 0) + (Number(recRes.ms) || 0),
            });
          } else {
            r = Object.assign({}, recRes || r, {
              ok: false,
              recoveryAttempted: true,
              recoveryReason: r.code || 'APPEND_COUNT_MISMATCH',
              ms: (Number(r.ms) || 0) + (Number(recRes && recRes.ms) || 0),
            });
          }
        } else {
          r = Object.assign({}, r, {
            ok: false,
            recoveryBlocked: 'loop-guard',
          });
          log('[echo-live] v4(' + pre + ') 已触发自愈冷却护栏，跳过重复全量重建以防死循环');
        }
      }

      const entry = recordSourceResult(sourceKey, 'v4', r);
      perSource[sourceKey] = entry;
      totalMs += Number(r.ms) || 0;
      if (r.generation !== undefined && r.generation !== null) latestGeneration = r.generation;
      if (r.tail) {
        totalSkippedUnchanged += Number(r.tail.skippedUnchanged) || 0;
        totalAppended += Number(r.tail.appended) || 0;
        totalWords += Number(r.tail.words) || 0;
        totalSummaries += Number(r.tail.summaries) || 0;
      }
      if (r.ok === false) {
        failedSources.push({
          source: sourceKey,
          prefix: pre,
          code: r.code || 'V4_SYNC_FAILED',
          error: entry.lastError,
          recoveryBlocked: r.recoveryBlocked || null,
        });
      } else {
        if (r.code === 'IMPORTED') importedSources.push(sourceKey);
        if (r.recovered === true) recoveredSources.push(sourceKey);
      }
    }

    if (!anyResult) return null;

    // ★★ Bug 2 根治：绝不让后续成功源（如 ab-）覆盖先前失败源（如 agy-）的状态！
    //   只要任一前缀失败，汇总结果 v4Res.ok 必须为 false，并完整暴露 failedSources 与 bySource。
    const allOk = failedSources.length === 0;
    const anyImported = importedSources.length > 0;
    const firstFailed = failedSources[0] || null;
    return {
      ok: allOk,
      code: allOk ? (anyImported ? 'IMPORTED' : 'UNCHANGED') : (firstFailed.code || 'V4_PARTIAL_FAILURE'),
      wrote: anyImported,
      generation: latestGeneration,
      ms: totalMs,
      recovered: recoveredSources.length > 0,
      recoveredSources,
      importedSources,
      failedSources,
      error: allOk
        ? null
        : failedSources.map((f) => '[' + f.source + '] ' + f.code + ': ' + (f.error || 'failed')).join('; ').slice(0, 400),
      tail: {
        skippedUnchanged: totalSkippedUnchanged,
        appended: totalAppended,
        words: totalWords,
        summaries: totalSummaries,
      },
      bySource: perSource,
    };
  }

  function scheduleWindowizeAsync(why = 'v4-imported') {
    if (stopped || !windowVectorizeScriptPath) return;
    windowize().then((w) => {
      stats.windowRuns += 1;
      if (!w.ok) stats.windowFailures += 1;
      stats.lastWindow = {
        at: new Date().toISOString(), ok: w.ok === true, code: w.code || null,
        why,
        ms: w.ms === undefined ? null : w.ms,
        windowsWritten: w.windowsWritten === undefined ? null : w.windowsWritten,
        skipped: w.skipped || null,
        error: w.error || null,
      };
      try { const cur = lastReceipt() || {}; cur.window = stats.lastWindow; writeReceipt(cur); } catch { /* ignore */ }
      if (!w.ok) log('[echo-live] v4 window vector failed (' + (w.code || '?') + '): ' + String(w.error || '').slice(0, 160));
    }).catch((wErr) => {
      stats.windowRuns += 1;
      stats.windowFailures += 1;
      const errMsg = String((wErr && wErr.message) || wErr || 'windowize rejected').slice(0, 160);
      stats.lastWindow = {
        at: new Date().toISOString(), ok: false, code: 'WINDOW_EXCEPTION',
        why,
        ms: null, windowsWritten: null, skipped: null, error: errMsg,
      };
      log('[echo-live] v4 window vector exception: ' + errMsg);
    });
  }

  function runV4SyncOne(v4Prefix, options = {}) {
    return new Promise((resolve) => {
      const t0 = Date.now();
      let vChild;
      const args = [v4ScriptPath, '--db', dbPath, '--sessions-root', v4SessionsRoot, '--prefix', v4Prefix, '--json'];
      if (options && options.fullRebuild === true) args.push('--full-rebuild');
      try {
        vChild = spawn(nodePath, args, {
          windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'],
          env: Object.assign({}, process.env, { AGENT_SOUL_ECHO_LIVE: '1' }),
        });
      } catch (e) {
        resolve({ ok: false, code: 'V4_SPAWN_FAILED', error: String((e && e.message) || e), ms: Date.now() - t0 });
        return;
      }
      let vOut = '', vErr = '';
      vChild.stdout.on('data', (d) => { vOut = (vOut + d.toString('utf8')).slice(-65536); });
      vChild.stderr.on('data', (d) => { vErr = (vErr + d.toString('utf8')).slice(-4096); });
      vChild.on('error', (e) => resolve({ ok: false, code: 'V4_CHILD_ERROR', error: String((e && e.message) || e), ms: Date.now() - t0 }));
      vChild.on('close', (code) => {
        const j = lastJsonLine(vOut) || lastJsonLine(vErr);
        if (j) resolve(Object.assign({ ms: Date.now() - t0 }, j));
        else resolve({ ok: false, code: 'V4_EXIT_' + code, error: String(vErr || vOut).slice(-200) || 'no output', ms: Date.now() - t0 });
      });
    });
  }

  let graphBusy = false;
  let graphWorker = null;
  function scheduleGraphSync() {
    if (graphBusy || !graphPath || stopped) return;
    graphBusy = true;
    // ★ 2026-12-07 性能优化：移入独立 Worker 线程，彻底消除主线程打开 12GB WAL meta.sqlite 导致的 3.5s 事件循环阻塞与主进程堆内存驻留！
    const echoGraphUrl = new URL('../db/echo-graph.mjs', import.meta.url).href;
    const dbIndexUrl = new URL('../db/index.mjs', import.meta.url).href;
    const workerCode = [
      'import { parentPort, workerData } from "node:worker_threads";',
      'const mod = await import(workerData.echoGraphUrl);',
      'const idx = await import(workerData.dbIndexUrl);',
      'const store = idx.openMetaStore({ path: workerData.graphPath, mode: "readwrite" });',
      'try {',
      '  const metaStore = idx.openMetaStore({ path: workerData.dbPath, mode: "readonly" });',
      '  let r;',
      '  try { r = mod.syncGraph(metaStore.db, store.db); }',
      '  finally { try { metaStore.close(); } catch {} }',
      '  parentPort.postMessage({ ok: true, marks: r.marks || null, totalMs: r.totalMs || 0 });',
      '} catch (e) {',
      '  parentPort.postMessage({ ok: false, error: String((e && e.message) || e).slice(0, 160) });',
      '} finally {',
      '  try { store.close(); } catch {}',
      '}',
    ].join('\n');
    try {
      const w = new Worker(workerCode, {
        eval: true,
        workerData: { dbPath, graphPath, echoGraphUrl, dbIndexUrl },
      });
      graphWorker = w;
      w.unref?.();
      let settled = false;
      const done = () => {
        if (settled) return;
        settled = true;
        if (graphWorker === w) graphWorker = null;
        graphBusy = false;
      };
      w.on('message', (msg) => {
        if (msg && msg.ok) {
          const wm = msg.marks && msg.marks.words ? msg.marks.words : {};
          if (wm.to > wm.from) log('[echo-live] 图补到 ' + wm.to + '（' + msg.totalMs + 'ms · worker）');
          stats.lastGraph = { at: new Date().toISOString(), ok: true, from: wm.from, to: wm.to, ms: msg.totalMs };
        } else {
          const errMsg = String((msg && msg.error) || 'graph worker failed').slice(0, 160);
          stats.lastGraph = { at: new Date().toISOString(), ok: false, error: errMsg };
          log('[echo-live] 补图失败（不影响同步）：' + errMsg.slice(0, 120));
        }
        done();
      });
      w.on('error', (e) => {
        const errMsg = String((e && e.message) || e).slice(0, 160);
        stats.lastGraph = { at: new Date().toISOString(), ok: false, error: errMsg };
        log('[echo-live] 补图 Worker 异常（不影响同步）：' + errMsg.slice(0, 120));
        done();
      });
      w.on('exit', () => { done(); });
    } catch (e) {
      graphBusy = false;
      const errMsg = String((e && e.message) || e).slice(0, 160);
      stats.lastGraph = { at: new Date().toISOString(), ok: false, error: errMsg };
    }
  }

  function resetEmptySourceBackoff(reason) {
    if (dshEmptyBackoff.failures === 0 && dshEmptyBackoff.nextAllowedAt === 0 && !dshEmptyBackoff.failedSignature) return;
    dshEmptyBackoff.failures = 0;
    dshEmptyBackoff.nextAllowedAt = 0;
    dshEmptyBackoff.failedSignature = null;
    dshEmptyBackoff.lastCode = null;
    dshEmptyBackoff.lastBackoffSec = 0;
    stats.emptyBackoffFailures = 0;
    stats.emptyBackoffUntil = null;
    if (reason === 'source-changed') {
      stats.emptyBackoffResets += 1;
      stats.consecutiveFailures = 0;
      nextTimerAllowedAt = 0;
      log('[echo-live] 源目录出现新文件/变动，已立即重置空源退避并恢复同步');
    }
  }

  function hasV4SourceConfigured() {
    return Boolean(v4ScriptPath && v4SessionsRoot && fs.existsSync(v4ScriptPath) && fs.existsSync(v4SessionsRoot));
  }

  /**
   * 独立执行 v4(agy) 源同步：与 DSH 源彻底解耦，仅在 v4 目录签名变化时短时获取写锁。
   */
  let v4SchemaRetryAt = 0;
  async function runV4SyncIsolated(forceCheck = false) {
    if (stopped || !hasV4SourceConfigured()) return null;
    if (!forceCheck && nowFn() < v4SchemaRetryAt) {
      return { ...stats.lastV4, ok: false, code: 'SCHEMA_TOO_NEW',
        skipped: 'schema-backoff', retryAt: new Date(v4SchemaRetryAt).toISOString(), wrote: false };
    }
    const v4Sig = await computeSourceDirSignatureAsync(v4SessionsRoot);
    if (stopped) return null;
    if (!forceCheck && v4Sig === 'EMPTY:0') return null;
    if (!forceCheck && lastV4Signature !== null && v4Sig === lastV4Signature) return null;

    let v4Lock = null;
    try {
      v4Lock = await acquireMetaWriteLock(dbPath, 'echo-live-v4', { waitMs: lockWaitMs });
    } catch (e) {
      log('[echo-live] v4 同步获取写锁异常（跳过）：' + String((e && e.message) || e).slice(0, 160));
      return { ok: false, skipped: 'meta-lock-error', error: String((e && e.message) || e) };
    }
    if (!v4Lock.ok) {
      stats.v4LockSkips += 1;
      stats.lockSkipped += 1;
      return { ok: false, skipped: 'meta-lock-busy', holder: v4Lock.holder };
    }
    if (stopped) {
      try { releaseMetaWriteLock(v4Lock); } catch {}
      return { ok: false, skipped: 'stopped' };
    }
    activeMetaLock = v4Lock;
    stats.v4Runs += 1;
    try {
      const v4Res = await runV4Sync(v4Sig);
      if (v4Res) {
        stats.lastV4 = v4Res;
        // A new frame cannot fix an incompatible reader. Keep manual checks
        // available; a compatible restart immediately clears the local timer.
        v4SchemaRetryAt = v4Res.failedSources?.some(f => f.code === 'SCHEMA_TOO_NEW') ? nowFn() + 15 * 60_000 : 0;
        stats.v4SchemaRetryAt = v4SchemaRetryAt ? new Date(v4SchemaRetryAt).toISOString() : null;
        if (v4Res.ok === true) lastV4Signature = v4Sig;
        try {
          const cur = projectHealth(lastReceipt() || {}, v4Res);
          stats.lastCode = cur.code;
          stats.lastError = cur.error;
          writeReceipt(cur);
        } catch {}
        if (v4Res.ok && v4Res.code === 'IMPORTED') {
          log('[echo-live] v4 第 ' + v4Res.generation + ' 代 · +' + (v4Res.tail?.words || 0) + ' 词 · ' + v4Res.ms + 'ms');
        } else if (!v4Res.ok) {
          log('[echo-live] v4 存在失败源（未掩盖）：' + String(v4Res.error || v4Res.code || 'failed').slice(0, 200));
        }
      }
      return v4Res;
    } catch (v4Err) {
      const errMsg = String((v4Err && v4Err.message) || v4Err || 'v4 sync rejected').slice(0, 200);
      log('[echo-live] v4 同步异常：' + errMsg);
      return { ok: false, code: 'V4_SYNC_ERROR', error: errMsg };
    } finally {
      releaseActiveMetaLock();
    }
  }

  let nextTimerAllowedAt = 0;
  async function runOnce(why) {
    if (stopped) return { skipped: 'stopped' };
    if (running) return { skipped: 'busy' };
    if (!dbPath || !sourceRoot || !scriptPath) return { skipped: 'unconfigured' };

    // Reserve the round before the first await. Concurrent directory scans can
    // finish out of order, and must never exchange the caller and the follower.
    running = true;
    try { return await runReservedRound(why); }
    finally { running = false; }
  }

  async function runReservedRound(why) {
    const now = nowFn();
    const isManualForce = why === 'manual' || why === 'force';

    // ★ P1-1：获取 meta.sqlite.write.lock 之前先做廉价只读源目录签名预检（异步零阻塞）。
    //   1. 若上次报 E_UNEXPECTED / E_NO_SESSIONS 空源错误且目录签名已变，立即重置退避恢复同步；
    //   2. 若目录签名未变且仍在退避期内，直接跳过 DSH 同步且**绝不拿写锁**（v4 源如有变动独立短锁同步）。
    const currentSourceSig = await computeSourceDirSignatureAsync(sourceRoot);
    if (stopped) return { skipped: 'stopped' };
    if (dshEmptyBackoff.failures > 0) {
      if (dshEmptyBackoff.failedSignature !== null && currentSourceSig !== dshEmptyBackoff.failedSignature) {
        resetEmptySourceBackoff('source-changed');
      } else if (!isManualForce && now < dshEmptyBackoff.nextAllowedAt) {
        stats.emptyBackoffSkips += 1;
        let v4Res = null;
        if (hasV4SourceConfigured()) {
          v4Res = await runV4SyncIsolated(false);
          if (v4Res && v4Res.ok && graphPath && syncGraphOn) scheduleGraphSync();
          if (v4Res && v4Res.ok && v4Res.code === 'IMPORTED' && windowVectorizeScriptPath) {
            scheduleWindowizeAsync('v4-imported-backoff');
          }
        }
        return {
          skipped: 'empty-source-backoff',
          code: dshEmptyBackoff.lastCode,
          retryAt: new Date(dshEmptyBackoff.nextAllowedAt).toISOString(),
          backoffSec: dshEmptyBackoff.lastBackoffSec,
          emptyFailures: dshEmptyBackoff.failures,
          sourceUnchanged: true,
          lockAcquired: false,
          ...(v4Res ? { v4: v4Res } : {}),
        };
      }
    }

    // 连续失败退避（仅限 timer 自动轮次，手动触发始终立即执行）：防空源每轮白烧 12s CPU
    if (why === 'timer' && stats.consecutiveFailures >= 2 && now < nextTimerAllowedAt) {
      return { skipped: 'failure-backoff', retryAt: new Date(nextTimerAllowedAt).toISOString(), lockAcquired: false };
    }

    // ★ 2026-12-02 加固：进入写库子进程前先拿跨进程 meta.sqlite 单写者锁，避免与 db-sync.mjs 撞出 SQLITE_BUSY。
    let metaLock = null;
    try {
      metaLock = await acquireMetaWriteLock(dbPath, 'echo-live', { waitMs: lockWaitMs });
    } catch (e) {
      log('[echo-live] 获取写锁异常（本轮跳过）：' + String((e && e.message) || e).slice(0, 160));
      return { skipped: 'meta-lock-error', error: String((e && e.message) || e) };
    }
    if (!metaLock.ok) {
      stats.lockSkipped += 1;
      const holder = metaLock.holder ? (metaLock.holder.owner + '#' + metaLock.holder.pid) : 'other';
      log('[echo-live] meta.sqlite 写锁被 ' + holder + ' 占用，跳过本轮（避免 SQLITE_BUSY）');
      return { skipped: 'meta-lock-busy', holder: metaLock.holder };
    }
    if (stopped) {
      releaseMetaWriteLock(metaLock);
      return { skipped: 'stopped' };
    }
    activeMetaLock = metaLock;

    // Two-phase WAL receipt Phase 1: reconcile any prior crashed pending batch and record 'pending' before spawning writer.
    let walBatchId = null;
    if (enableWalReceipts && isValidSqliteFile(dbPath)) {
      await recoverPendingReceipts();
      const candidateBatchId = 'echo-live-' + Date.now() + '-' + crypto.randomBytes(4).toString('hex');
      try {
        await beginIngestReceipt(dbPath, {
          batchId: candidateBatchId,
          sourceKey: 'echo-live:' + (path.basename(sourceRoot || 'default') || 'default'),
          meta: { why: why || 'timer', pid: process.pid, round: stats.rounds + 1 },
          leaseOpts: { waitMs: walLeaseTimeoutMs, busyTimeoutMs: Math.min(1000, walLeaseTimeoutMs) },
        });
        walBatchId = candidateBatchId;
        stats.lastWalBatchId = walBatchId;
      } catch (e) {
        const msg = String((e && e.message) || e).slice(0, 200);
        stats.lastWalReceiptError = msg;
        log('[echo-live] WAL receipt begin failed (continuing sync): ' + msg);
      }
    }

    stats.rounds += 1;
    try { setPhase('echo-live'); } catch { /* ignore */ }
    const t0 = Date.now();

    return new Promise((resolve) => {
      let out = '', err = '', settled = false;
      // 每轮一个临时回执文件；读完即删，不留在 data 目录里污染。
      const receiptPath = path.join(os.tmpdir(), 'echo-live-receipt-' + process.pid + '-' + Date.now() + '.json');
      const finish = (r) => {
        if (settled) return;
        settled = true;
        // Keep running = true until vectorize/windowize, runV4Sync(), AND finalizeWalReceipt() complete.
        // 回执文件读完即删（失败路径也删，避免 tmp 里堆一堆半截文件）。
        try { fs.rmSync(receiptPath, { force: true }); } catch { /* ignore */ }
        child = null;
        const ms = Date.now() - t0;
        stats.lastAt = new Date().toISOString();
        stats.lastMs = ms;
        const dshOk = r.ok !== false;
        recordSourceResult('dsh', 'dsh', {
          ok: dshOk,
          code: r.code || null,
          generation: r.generation === undefined ? null : r.generation,
          error: r.error || r.message || null,
          recovered: Boolean(r.recovered),
        });
        const healthAfterDsh = deriveOverallHealth();
        const rec = {
          at: stats.lastAt, why: why || 'timer', ms,
          code: r.code || null, ok: healthAfterDsh.ok,
          dshOk,
          recovered: Boolean(r.recovered),
          recoveryReason: r.recoveryReason || null,
          generation: r.generation === undefined ? null : r.generation,
          // Keep attempt/commit authority visible to the parent organ; old fields remain below.
          attemptId: r.attemptId === undefined ? null : r.attemptId,
          attempt: r.attempt === undefined ? null : r.attempt,
          commitId: r.commitId === undefined ? null : r.commitId,
          commit: r.commit === undefined ? null : r.commit,
          authority: r.authority === undefined ? null : r.authority,
          words: r.counts ? r.counts.words : null,
          summaries: r.counts ? r.counts.summaries : null,
          bytesRead: r.tail ? r.tail.bytesRead : null,
          appended: r.tail ? r.tail.appended : null,
          skippedUnchanged: r.tail ? r.tail.skippedUnchanged : null,
          error: r.error || r.message || null,
          stage: r.stage || null,
          bySource: snapshotBySource(),
          health: healthAfterDsh,
        };
        stats.lastCode = rec.code;
        stats.lastError = rec.error;
        if (rec.code) stats.lastGeneration = rec.generation;
        if (rec.words !== null) stats.lastWords = rec.words;
        if (dshOk) {
          stats.consecutiveFailures = 0;
          nextTimerAllowedAt = 0;
          resetEmptySourceBackoff('succeeded');
          if (rec.code === 'IMPORTED') stats.imported += 1; else stats.unchanged += 1;
        } else {
          stats.failed += 1;
          stats.consecutiveFailures += 1;
          if (isEmptySourceFailure(rec.code, rec.error)) {
            dshEmptyBackoff.failures += 1;
            const idx = Math.min(dshEmptyBackoff.failures - 1, emptyBackoffSec.length - 1);
            const waitSec = emptyBackoffSec[idx];
            dshEmptyBackoff.lastBackoffSec = waitSec;
            dshEmptyBackoff.lastCode = rec.code || 'E_UNEXPECTED';
            dshEmptyBackoff.failedSignature = currentSourceSig;
            dshEmptyBackoff.nextAllowedAt = nowFn() + waitSec * 1000;
            stats.emptyBackoffFailures = dshEmptyBackoff.failures;
            stats.emptyBackoffUntil = new Date(dshEmptyBackoff.nextAllowedAt).toISOString();
            nextTimerAllowedAt = Math.max(nextTimerAllowedAt, dshEmptyBackoff.nextAllowedAt);
          } else {
            const backoffSec = Math.min(1800, intervalSec * Math.pow(2, Math.min(stats.consecutiveFailures - 1, 4)));
            nextTimerAllowedAt = nowFn() + backoffSec * 1000;
          }
        }
        try { setPhase('running'); } catch { /* ignore */ }
        writeReceipt(projectHealth(rec));
        if (!dshOk) log('[echo-live] ' + (rec.code || 'FAILED') + '（' + (rec.stage || '?') + '，' + ms + 'ms）：' + String(rec.error || '').slice(0, 200));
        else if (rec.code === 'IMPORTED') log('[echo-live] 第 ' + rec.generation + ' 代 · ' + rec.words + ' 词 · 读 ' + rec.bytesRead + 'B · ' + ms + 'ms');

        // ★ P1-1 解耦：DSH 源 WAL 收口后立刻释放 meta.sqlite 写锁；
        //   再单独为 v4(agy) 源按需短时获取写锁，避免 DSH 空源失败长时间霸锁拖累其他写者。
        const finalizeDshThenV4 = (walOk, walSummary, finalPayload, writeExtraReceipt) => {
          finalizeWalReceipt(walBatchId, walOk, walSummary)
            .catch(() => null)
            .finally(() => {
              releaseActiveMetaLock();
              if (writeExtraReceipt) {
                try {
                  const cur = lastReceipt() || {};
                  cur.vector = stats.lastVector;
                  cur.window = stats.lastWindow;
                  writeReceipt(cur);
                } catch { /* ignore */ }
              }
              runV4SyncIsolated(isManualForce && v4SchemaRetryAt > 0)
                .catch((v4Err) => {
                  const errMsg = String((v4Err && v4Err.message) || v4Err || 'v4 sync rejected').slice(0, 200);
                  log('[echo-live] v4 同步异常：' + errMsg);
                  return { ok: false, code: 'V4_SYNC_ERROR', error: errMsg };
                })
                .then((v4Res) => {
                  const shouldGraphSync = Boolean((rec && rec.dshOk) || (v4Res && v4Res.ok));
                  if (shouldGraphSync && graphPath && syncGraphOn) scheduleGraphSync();
                  if (v4Res && v4Res.ok && v4Res.code === 'IMPORTED' && windowVectorizeScriptPath) {
                    scheduleWindowizeAsync('v4-imported');
                  }
                  const enriched = projectHealth(finalPayload, v4Res);
                  stats.lastCode = enriched.code;
                  stats.lastError = enriched.error;
                  writeReceipt(projectHealth(lastReceipt() || finalPayload, v4Res));
                  resolve(enriched);
                });
            });
        };

        // ★ 2026-11-20：同步成功且确实进了新词才补向量；全程在同一个 meta.sqlite 写锁保护下完成再释放。
        if (dshOk && rec.code === 'IMPORTED' && vectorizeScriptPath) {
          const finishAll = () => {
            finalizeDshThenV4(
              dshOk,
              {
                code: rec.code,
                generation: rec.generation,
                words: rec.words,
                ms: rec.ms,
                error: rec.error,
              },
              Object.assign({}, rec, { walBatchId, vector: stats.lastVector, window: stats.lastWindow }),
              true,
            );
          };

          vectorize().then((v) => {
            stats.vectorRuns += 1;
            if (!v.ok) stats.vectorFailures += 1;
            stats.lastVector = {
              at: new Date().toISOString(), ok: v.ok === true, code: v.code || null,
              ms: v.ms === undefined ? null : v.ms,
              vectors: v.vectors === undefined ? null : v.vectors,
              expected: v.expected === undefined ? null : v.expected,
              complete: v.complete === undefined ? null : v.complete,
              error: v.error || null,
            };
            if (!v.ok) log('[echo-live] 向量补跑失败（' + (v.code || '?') + '）：' + String(v.error || '').slice(0, 160));
            try { setPhase('running'); } catch { /* ignore */ }
            try { const cur = lastReceipt() || {}; cur.vector = stats.lastVector; writeReceipt(cur); } catch { /* ignore */ }
            if (!windowVectorizeScriptPath) { finishAll(); return; }
            windowize().then((w) => {
              stats.windowRuns += 1;
              if (!w.ok) stats.windowFailures += 1;
              stats.lastWindow = {
                at: new Date().toISOString(), ok: w.ok === true, code: w.code || null,
                ms: w.ms === undefined ? null : w.ms,
                windowsWritten: w.windowsWritten === undefined ? null : w.windowsWritten,
                skipped: w.skipped || null,
                error: w.error || null,
              };
              if (!w.ok) log('[echo-live] window vector failed (' + (w.code || '?') + '): ' + String(w.error || '').slice(0, 160));
              try { setPhase('running'); } catch { /* ignore */ }
              finishAll();
            }).catch((wErr) => {
              stats.windowRuns += 1;
              stats.windowFailures += 1;
              const errMsg = String((wErr && wErr.message) || wErr || 'windowize rejected').slice(0, 160);
              stats.lastWindow = {
                at: new Date().toISOString(), ok: false, code: 'WINDOW_EXCEPTION',
                ms: null, windowsWritten: null, skipped: null, error: errMsg,
              };
              log('[echo-live] window vector exception: ' + errMsg);
              try { setPhase('running'); } catch { /* ignore */ }
              finishAll();
            });
          }).catch((vErr) => {
            stats.vectorRuns += 1;
            stats.vectorFailures += 1;
            const errMsg = String((vErr && vErr.message) || vErr || 'vectorize rejected').slice(0, 160);
            stats.lastVector = {
              at: new Date().toISOString(), ok: false, code: 'VECTOR_EXCEPTION',
              ms: null, vectors: null, expected: null, complete: null, error: errMsg,
            };
            log('[echo-live] 向量补跑异常：' + errMsg);
            try { setPhase('running'); } catch { /* ignore */ }
            finishAll();
          });
          return;
        }
        finalizeDshThenV4(
          dshOk,
          {
            code: rec.code,
            generation: rec.generation,
            words: rec.words,
            ms: rec.ms,
            error: rec.error,
          },
          Object.assign({}, rec, { walBatchId }),
          false,
        );
      };

      try {
        child = spawn(nodePath, [scriptPath, '--db', dbPath, '--source-root', sourceRoot, '--json', '--receipt-file', receiptPath], {
          windowsHide: true,
          stdio: ['ignore', 'pipe', 'pipe'],
          env: Object.assign({}, process.env, { AGENT_SOUL_ECHO_LIVE: '1' }),
        });
      } catch (e) {
        finish({ ok: false, code: 'SPAWN_FAILED', error: String((e && e.message) || e) });
        return;
      }

      child.stdout.on('data', (d) => { out = (out + d.toString('utf8')).slice(-1048576); });
      child.stderr.on('data', (d) => { err = (err + d.toString('utf8')).slice(-4096); });
      child.on('error', (e) => finish({ ok: false, code: 'CHILD_ERROR', error: String((e && e.message) || e) }));
      child.on('close', (code) => {
        let parsed = null;
        try { if (receiptPath && fs.existsSync(receiptPath)) parsed = JSON.parse(fs.readFileSync(receiptPath, 'utf8')); } catch { parsed = null; }
        if (!parsed) parsed = lastJsonLine(out);
        if (parsed && parsed.ok === false) return finish(parsed);
        if (code !== 0 || !parsed) {
          const e = lastJsonLine(err);
          return finish({
            ok: false,
            code: (e && e.code) || ('EXIT_' + code),
            stage: e && e.stage,
            error: (e && e.message) || String(err).slice(-300) || 'no output',
          });
        }
        finish(parsed);
      });
    });
  }

  function start() {
    if (timer || stopped) return { started: false, reason: timer ? 'already' : 'stopped' };
    // 首次延后 30 秒：启动期（建索引 / 书房核对 / 同步首轮）已经够忙，别在这时候再起一个写库进程。
    const first = setTimeout(() => { runOnce('first'); }, 30_000);
    first.unref?.();
    timer = setInterval(() => { runOnce('timer'); }, intervalSec * 1000);
    timer.unref?.();
    return { started: true, intervalSec, dbPath, sourceRoot };
  }

  /**
   * 供 index-autosync 首次建库完成后回调：重新评估就绪状态，若未启动则尝试启动或触发一轮。
   */
  function reevaluateReady(why = 'index-db-built') {
    if (stopped) return { ok: false, reason: 'stopped' };
    stats.readyNotifiedAt = new Date().toISOString();
    const dbReady = Boolean(dbPath && fs.existsSync(dbPath));
    if (!dbReady) return { ok: false, reason: 'db-missing' };
    if (!timer) start();
    if (!running && opts.triggerOnReady !== false) {
      Promise.resolve(runOnce(why)).catch(() => {});
      return { ok: true, triggered: true, dbReady: true };
    }
    return { ok: true, triggered: false, dbReady: true };
  }

  function stop(reason) {
    stopped = true;
    if (timer) { clearInterval(timer); timer = null; }
    if (child) { try { child.kill(); } catch { /* 杀不掉就算了，它会自己退 */ } child = null; }
    if (graphWorker) { try { graphWorker.terminate(); } catch {} graphWorker = null; }
    graphBusy = false;
    running = false;
    releaseActiveMetaLock();
    return { stopped: true, why: reason || 'stop' };
  }

  function view() {
    const health = deriveOverallHealth();
    return {
      enabled: Boolean(timer), intervalSec,
      ok: health.ok,
      health,
      bySource: snapshotBySource(),
      dbPath: dbPath || null, sourceRoot: sourceRoot || null,
      v4Prefixes: v4Prefixes.slice(),
      receiptFile: receiptFile || null,
      running,
      stats: Object.assign({}, stats),
      last: lastReceipt(),
    };
  }

  return { start, stop, runOnce, reevaluateReady, view, receiptFile, recoverPendingReceipts };
}