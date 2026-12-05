// src/db/meta-lock.mjs —— 跨进程 meta.sqlite 单写者文件锁
// ============================================================================
// ★ 为什么需要：
//   tools/db-sync.mjs（index-autosync 定时建库/增量同步）与 src/organs/echo-live.mjs
//   （ECHO 实时增量 / v4 同步 / 补向量）是两个独立的写库子进程链路，都会写同一本 meta.sqlite。
//   单靠 SQLite busy_timeout 在长事务写 FTS 时仍会频繁撞出 SQLITE_BUSY / STORE_BUSY。
//   本模块用原子文件锁（openSync 'wx' + PID 存活探测 + 陈旧超时回收）跨进程串行化写阶段。
//
// ★ 契约：
//   · 锁文件包含 { pid, owner, acquiredAt, iso, nonce }；
//   · 若持锁进程已死（process.kill(pid, 0) → ESRCH）或锁龄超过 staleMs（默认 10 分钟），
//     原子 rename 移走陈旧锁后重试，防止被强杀的子进程留下永久死锁；
//   · 释放时校验 pid 与 nonce，绝不误删别的进程刚拿到的新锁。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { openDatabase } from './engine.mjs';

const DEFAULT_WAIT_MS = 15000;
const DEFAULT_POLL_MS = 80;
const DEFAULT_STALE_MS = 10 * 60 * 1000;

export const SQLITE_LEASE_DEFAULT_BUSY_TIMEOUT_MS = 5000;
export const SQLITE_LEASE_DEFAULT_WAIT_MS = 15000;
export const SQLITE_LEASE_DEFAULT_POLL_MS = 40;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function isDbFilePath(p) {
  return /\.(?:sqlite|sqlite3|db)$/i.test(String(p || ''));
}

/** 计算 meta.sqlite 对应的写锁路径（传数据目录或库文件路径均可）。 */
export function metaLockPathFor(dirOrDbPath) {
  const raw = String(dirOrDbPath || '').trim();
  if (!raw) throw new TypeError('metaLockPathFor requires a non-empty directory or database path');
  const abs = path.resolve(raw);
  if (isDbFilePath(abs)) return abs + '.write.lock';
  return path.join(abs, 'meta.sqlite.write.lock');
}

function pidAlive(pid) {
  const n = Number(pid);
  if (!Number.isInteger(n) || n <= 0) return false;
  if (n === process.pid) return true;
  try {
    process.kill(n, 0);
    return true;
  } catch (e) {
    return Boolean(e && e.code === 'EPERM');
  }
}

function readLockInfo(lockPath) {
  try {
    const txt = fs.readFileSync(lockPath, 'utf8');
    const parsed = JSON.parse(txt);
    if (parsed && typeof parsed === 'object') return parsed;
  } catch {}
  return null;
}

/** 只读查看当前写锁状态（供状态面板与单测观测）。 */
export function inspectMetaWriteLock(dirOrDbPath, opts = {}) {
  const lockPath = metaLockPathFor(dirOrDbPath);
  const staleMs = Number(opts.staleMs) > 0 ? Number(opts.staleMs) : DEFAULT_STALE_MS;
  if (!fs.existsSync(lockPath)) return { locked: false, lockPath, holder: null, stale: false };
  const info = readLockInfo(lockPath);
  let mtimeMs = 0;
  try { mtimeMs = fs.statSync(lockPath).mtimeMs; } catch {}
  const acquiredAt = (info && Number(info.acquiredAt)) || mtimeMs || 0;
  const ageMs = acquiredAt ? Math.max(0, Date.now() - acquiredAt) : 0;
  const alive = info ? pidAlive(info.pid) : false;
  const stale = (!alive && ageMs >= 100) || ageMs > staleMs;
  return {
    locked: !stale,
    lockPath,
    holder: info ? { pid: info.pid, owner: info.owner, acquiredAt: info.acquiredAt, iso: info.iso } : null,
    alive,
    ageMs,
    stale,
  };
}

function tryReclaimStale(lockPath, staleMs) {
  let st = null;
  try { st = fs.statSync(lockPath); } catch { return true; } // 文件已不在
  const info = readLockInfo(lockPath);
  const acquiredAt = (info && Number(info.acquiredAt)) || st.mtimeMs || 0;
  const ageMs = Math.max(0, Date.now() - acquiredAt);

  // 如果文件刚被创建且内容尚未落完（< 100ms 且 JSON 解析不到），先等一拍，别误抢
  if (!info && ageMs < 150) return false;

  const ownerAlive = info ? pidAlive(info.pid) : false;
  const isStale = !ownerAlive || ageMs > staleMs;
  if (!isStale) return false;

  const tomb = lockPath + '.stale-' + process.pid + '-' + crypto.randomBytes(4).toString('hex');
  try {
    fs.renameSync(lockPath, tomb);
    try { fs.rmSync(tomb, { force: true }); } catch {}
    return true;
  } catch {
    // 别的进程已经移走或删掉；如果仍存在且已陈旧，尝试直接删除
    try {
      const cur = readLockInfo(lockPath);
      if (cur && info && cur.nonce === info.nonce) fs.rmSync(lockPath, { force: true });
    } catch {}
    return false;
  }
}

function tryAcquireOnce(lockPath, payload) {
  fs.mkdirSync(path.dirname(lockPath), { recursive: true });
  let fd = null;
  try {
    fd = fs.openSync(lockPath, 'wx');
    fs.writeFileSync(fd, JSON.stringify(payload), 'utf8');
    return true;
  } catch (e) {
    if (e && e.code === 'EEXIST') return false;
    throw e;
  } finally {
    if (fd !== null) {
      try { fs.closeSync(fd); } catch {}
    }
  }
}

/**
 * 释放通过 acquireMetaWriteLock 拿到的锁句柄（幂等）。
 * 仅在锁文件里的 pid + nonce 与自己匹配时才删除。
 */
export function releaseMetaWriteLock(handle) {
  if (!handle || handle.released) return false;
  handle.released = true;
  if (handle._onExit) {
    try { process.removeListener('exit', handle._onExit); } catch {}
    handle._onExit = null;
  }
  try {
    const cur = readLockInfo(handle.lockPath);
    if (!cur || (Number(cur.pid) === handle.pid && cur.nonce === handle.nonce)) {
      fs.rmSync(handle.lockPath, { force: true });
      return true;
    }
  } catch {}
  return false;
}

/**
 * 获取跨进程 meta.sqlite 写锁。
 *
 * @param {string} dirOrDbPath 数据目录或 meta.sqlite 路径
 * @param {string} owner       持锁方标识（如 'db-sync' / 'echo-live'）
 * @param {{ waitMs?: number, pollMs?: number, staleMs?: number, registerExitCleanup?: boolean }} [opts]
 * @returns {Promise<{ ok: boolean, lockPath: string, pid: number, owner: string, nonce: string, released: boolean, holder?: object, release: () => boolean }>}
 */
export async function acquireMetaWriteLock(dirOrDbPath, owner = 'unknown', opts = {}) {
  const lockPath = metaLockPathFor(dirOrDbPath);
  const waitMs = Number.isFinite(Number(opts.waitMs)) ? Math.max(0, Number(opts.waitMs)) : DEFAULT_WAIT_MS;
  const pollMs = Number.isFinite(Number(opts.pollMs)) ? Math.max(10, Number(opts.pollMs)) : DEFAULT_POLL_MS;
  const staleMs = Number.isFinite(Number(opts.staleMs)) ? Math.max(1000, Number(opts.staleMs)) : DEFAULT_STALE_MS;
  const registerExitCleanup = opts.registerExitCleanup !== false;
  const deadline = Date.now() + waitMs;
  const nonce = crypto.randomBytes(8).toString('hex');

  while (true) {
    const now = Date.now();
    const payload = {
      pid: process.pid,
      owner: String(owner || 'unknown'),
      acquiredAt: now,
      iso: new Date(now).toISOString(),
      nonce,
    };
    if (tryAcquireOnce(lockPath, payload)) {
      const handle = {
        ok: true,
        lockPath,
        pid: process.pid,
        owner: payload.owner,
        nonce,
        acquiredAt: now,
        released: false,
        _onExit: null,
        release() { return releaseMetaWriteLock(handle); },
      };
      if (registerExitCleanup) {
        handle._onExit = () => { try { releaseMetaWriteLock(handle); } catch {} };
        try { process.once('exit', handle._onExit); } catch {}
      }
      return handle;
    }

    // 尝试回收死锁或超时陈旧锁
    if (tryReclaimStale(lockPath, staleMs)) continue;

    if (Date.now() >= deadline) {
      const holder = readLockInfo(lockPath);
      return {
        ok: false,
        lockPath,
        pid: process.pid,
        owner: String(owner || 'unknown'),
        nonce,
        released: true,
        holder: holder ? { pid: holder.pid, owner: holder.owner, acquiredAt: holder.acquiredAt, iso: holder.iso } : null,
        release() { return false; },
      };
    }

    const jitter = Math.floor(Math.random() * Math.min(30, pollMs));
    await sleep(Math.min(pollMs + jitter, Math.max(10, deadline - Date.now())));
  }
}

/**
 * 在跨进程单写者互斥锁保护下执行写库函数 fn。
 * 拿不到锁时抛出 code = 'META_LOCK_BUSY'（可被上层识别为库忙并延后重试）。
 *
 * @param {string} dataDir  数据目录或 meta.sqlite 路径
 * @param {string} owner    持锁方标识
 * @param {(handle: object) => Promise<any>|any} fn
 * @param {object} [opts]
 */
export async function withMetaWriteLock(dataDir, owner, fn, opts = {}) {
  if (typeof fn !== 'function') throw new TypeError('withMetaWriteLock requires a callback function');
  const handle = await acquireMetaWriteLock(dataDir, owner, opts);
  if (!handle.ok) {
    const holderDesc = handle.holder
      ? `pid=${handle.holder.pid} owner=${handle.holder.owner} since=${handle.holder.iso || handle.holder.acquiredAt}`
      : 'unknown holder';
    const err = new Error(`meta.sqlite write lock busy (${handle.lockPath}, held by ${holderDesc})`);
    err.code = 'META_LOCK_BUSY';
    err.lockPath = handle.lockPath;
    err.holder = handle.holder;
    throw err;
  }
  try {
    return await fn(handle);
  } finally {
    releaseMetaWriteLock(handle);
  }
}

// ============================================================================
// OS-Level SQLite Single-Writer Lease (BEGIN EXCLUSIVE + PRAGMA busy_timeout)
// ============================================================================
// Eliminates stale PID lock-file races across concurrent Node processes:
// SQLite acquires an OS-level exclusive write lock for the transaction and the
// OS kernel releases it automatically if the owning process terminates abruptly.

function unwrapSqliteDb(dbOrPath) {
  if (dbOrPath && typeof dbOrPath === 'object') {
    if (typeof dbOrPath.exec === 'function' && typeof dbOrPath.prepare === 'function') {
      return { db: dbOrPath, dbPath: null, ownsConnection: false };
    }
    if (
      dbOrPath.db
      && typeof dbOrPath.db.exec === 'function'
      && typeof dbOrPath.db.prepare === 'function'
    ) {
      return {
        db: dbOrPath.db,
        dbPath: typeof dbOrPath.path === 'string' ? dbOrPath.path : null,
        ownsConnection: false,
      };
    }
  }
  return null;
}

/** Resolve a directory or database file path into the target SQLite file path. */
export function resolveSqliteDbPath(dirOrDbPath) {
  const raw = String(dirOrDbPath || '').trim();
  if (!raw) throw new TypeError('resolveSqliteDbPath requires a non-empty directory or database path');
  if (raw === ':memory:') return ':memory:';
  const abs = path.resolve(raw);
  if (isDbFilePath(abs)) return abs;
  return path.join(abs, 'meta.sqlite');
}

/** Detect SQLite lock contention errors (SQLITE_BUSY / SQLITE_LOCKED). */
export function isSqliteBusyError(err) {
  if (!err) return false;
  if (err.errcode === 5 || err.errcode === 6) return true;
  if (err.code === 'SQLITE_BUSY' || err.code === 'STORE_BUSY' || err.code === 'SQLITE_LEASE_BUSY') return true;
  const msg = String(err.message || '');
  return /database(?: table)? is locked|SQLITE_BUSY|SQLITE_LOCKED/i.test(msg);
}

function readBusyTimeoutSafe(db) {
  try {
    const row = db.prepare('PRAGMA busy_timeout').get();
    const val = row ? (row.timeout ?? row.busy_timeout) : null;
    return Number.isFinite(Number(val)) ? Number(val) : null;
  } catch {
    return null;
  }
}

/**
 * Acquire an OS-level SQLite single-writer lease using `PRAGMA busy_timeout` + `BEGIN EXCLUSIVE`.
 *
 * @param {string|object} dbOrPath  SQLite file path, data directory, DatabaseSync instance, or MetaStore
 * @param {object} [opts]
 * @param {string} [opts.owner='sqlite-writer']
 * @param {number} [opts.busyTimeoutMs=5000]   Per-attempt SQLite PRAGMA busy_timeout (ms)
 * @param {number} [opts.waitMs=15000]         Total asynchronous retry budget (ms)
 * @param {number} [opts.pollMs=40]            Backoff interval between retries (ms)
 * @param {boolean} [opts.allowNested=false]   If given an external db already inside a transaction, use SAVEPOINT
 * @param {boolean} [opts.registerExitCleanup=true]
 */
export async function acquireSqliteWriteLease(dbOrPath, opts = {}) {
  const o = opts && typeof opts === 'object' ? opts : {};
  const owner = String(o.owner || 'sqlite-writer');
  const busyTimeoutMs = Number.isFinite(Number(o.busyTimeoutMs))
    ? Math.max(0, Math.floor(Number(o.busyTimeoutMs)))
    : SQLITE_LEASE_DEFAULT_BUSY_TIMEOUT_MS;
  const waitMs = Number.isFinite(Number(o.waitMs))
    ? Math.max(0, Math.floor(Number(o.waitMs)))
    : SQLITE_LEASE_DEFAULT_WAIT_MS;
  const pollMs = Number.isFinite(Number(o.pollMs))
    ? Math.max(10, Math.floor(Number(o.pollMs)))
    : SQLITE_LEASE_DEFAULT_POLL_MS;
  const allowNested = o.allowNested === true;
  const registerExitCleanup = o.registerExitCleanup !== false;

  const external = unwrapSqliteDb(dbOrPath);
  const ownsConnection = !external;
  const dbPath = external ? external.dbPath : resolveSqliteDbPath(dbOrPath);

  let db = external ? external.db : null;
  if (ownsConnection) {
    if (dbPath !== ':memory:') {
      fs.mkdirSync(path.dirname(dbPath), { recursive: true });
    }
    db = openDatabase(dbPath, { readOnly: false });
  }

  const prevBusyTimeout = ownsConnection ? null : readBusyTimeoutSafe(db);
  const savepointName = 'sqlite_lease_' + crypto.randomBytes(4).toString('hex');
  const deadline = Date.now() + waitMs;
  let lastBusyMsg = '';

  const cleanupUnacquired = () => {
    if (ownsConnection && db) {
      try { db.close(); } catch {}
      db = null;
    } else if (!ownsConnection && prevBusyTimeout !== null) {
      try { db.exec('PRAGMA busy_timeout = ' + Math.max(0, Math.floor(prevBusyTimeout))); } catch {}
    }
  };

  while (true) {
    const remainingMs = Math.max(0, deadline - Date.now());
    const stepBusy = waitMs === 0 ? busyTimeoutMs : Math.min(busyTimeoutMs, Math.max(1, remainingMs));
    let nestedSavepoint = false;

    try {
      db.exec('PRAGMA busy_timeout = ' + Math.max(0, Math.floor(stepBusy)));
      if (!ownsConnection && db.isTransaction === true) {
        if (!allowNested) {
          const err = new Error('External SQLite connection is already inside a transaction');
          err.code = 'SQLITE_LEASE_ALREADY_IN_TX';
          throw err;
        }
        db.exec('SAVEPOINT ' + savepointName);
        nestedSavepoint = true;
      } else {
        db.exec('BEGIN EXCLUSIVE');
      }

      const acquiredAt = Date.now();
      const lease = {
        ok: true,
        kind: nestedSavepoint ? 'sqlite-savepoint' : 'sqlite-exclusive',
        db,
        dbPath,
        owner,
        acquiredAt,
        iso: new Date(acquiredAt).toISOString(),
        ownsConnection,
        nested: nestedSavepoint,
        released: false,
        committed: false,
        rolledBack: false,
        _onExit: null,
        commit() {
          if (lease.released) return false;
          lease.released = true;
          if (lease._onExit) {
            try { process.removeListener('exit', lease._onExit); } catch {}
            lease._onExit = null;
          }
          try {
            if (nestedSavepoint) {
              db.exec('RELEASE SAVEPOINT ' + savepointName);
            } else if (db.isTransaction !== false) {
              db.exec('COMMIT');
            }
            lease.committed = true;
            return true;
          } catch (commitErr) {
            try {
              if (nestedSavepoint) {
                db.exec('ROLLBACK TO SAVEPOINT ' + savepointName);
                db.exec('RELEASE SAVEPOINT ' + savepointName);
              } else if (db.isTransaction === true) {
                db.exec('ROLLBACK');
              }
              lease.rolledBack = true;
            } catch {}
            throw commitErr;
          } finally {
            if (ownsConnection) {
              try { db.close(); } catch {}
            } else if (prevBusyTimeout !== null) {
              try { db.exec('PRAGMA busy_timeout = ' + Math.max(0, Math.floor(prevBusyTimeout))); } catch {}
            }
          }
        },
        rollback() {
          if (lease.released) return false;
          lease.released = true;
          if (lease._onExit) {
            try { process.removeListener('exit', lease._onExit); } catch {}
            lease._onExit = null;
          }
          try {
            if (nestedSavepoint) {
              db.exec('ROLLBACK TO SAVEPOINT ' + savepointName);
              db.exec('RELEASE SAVEPOINT ' + savepointName);
            } else if (db.isTransaction === true) {
              db.exec('ROLLBACK');
            }
            lease.rolledBack = true;
            return true;
          } finally {
            if (ownsConnection) {
              try { db.close(); } catch {}
            } else if (prevBusyTimeout !== null) {
              try { db.exec('PRAGMA busy_timeout = ' + Math.max(0, Math.floor(prevBusyTimeout))); } catch {}
            }
          }
        },
        release(releaseOpts = {}) {
          if (lease.released) return false;
          if (releaseOpts && releaseOpts.rollback === true) return lease.rollback();
          return lease.commit();
        },
      };

      if (ownsConnection && registerExitCleanup) {
        lease._onExit = () => { try { lease.rollback(); } catch {} };
        try { process.once('exit', lease._onExit); } catch {}
      }
      return lease;
    } catch (err) {
      if (!isSqliteBusyError(err)) {
        cleanupUnacquired();
        throw err;
      }
      lastBusyMsg = String((err && err.message) || err);
      if (Date.now() >= deadline) {
        cleanupUnacquired();
        return {
          ok: false,
          code: 'SQLITE_LEASE_BUSY',
          kind: 'sqlite-exclusive',
          db: null,
          dbPath,
          owner,
          ownsConnection,
          released: true,
          committed: false,
          rolledBack: false,
          error: lastBusyMsg,
          commit() { return false; },
          rollback() { return false; },
          release() { return false; },
        };
      }
      const jitter = Math.floor(Math.random() * Math.min(20, pollMs));
      await sleep(Math.min(pollMs + jitter, Math.max(5, deadline - Date.now())));
    }
  }
}

/**
 * Run `fn(lease)` inside an OS-level SQLite `BEGIN EXCLUSIVE` single-writer lease.
 * Commits automatically on success, rolls back cleanly in `finally` on error.
 * Throws `err.code = 'SQLITE_LEASE_BUSY'` when the lease cannot be acquired in time.
 *
 * Supports both `(dbOrPath, fn, opts)` and `(dbOrPath, owner, fn, opts)`.
 */
export async function withSqliteWriteLease(dbOrPath, fnOrOwner, optsOrFn, maybeOpts) {
  let fn;
  let opts;
  if (typeof fnOrOwner === 'function') {
    fn = fnOrOwner;
    opts = (optsOrFn && typeof optsOrFn === 'object') ? { ...optsOrFn } : {};
  } else if (typeof fnOrOwner === 'string' && typeof optsOrFn === 'function') {
    fn = optsOrFn;
    opts = { ...(maybeOpts && typeof maybeOpts === 'object' ? maybeOpts : {}), owner: fnOrOwner };
  } else {
    throw new TypeError('withSqliteWriteLease requires a callback function');
  }

  const lease = await acquireSqliteWriteLease(dbOrPath, opts);
  if (!lease.ok) {
    const err = new Error(
      `SQLite write lease busy (${lease.dbPath || 'external-db'}, owner=${lease.owner}): ${lease.error || 'database is locked'}`,
    );
    err.code = 'SQLITE_LEASE_BUSY';
    err.dbPath = lease.dbPath;
    err.owner = lease.owner;
    throw err;
  }

  let succeeded = false;
  try {
    const result = await fn(lease);
    if (!lease.released) lease.commit();
    succeeded = true;
    return result;
  } finally {
    if (!succeeded && !lease.released) {
      try { lease.rollback(); } catch {}
    } else if (!lease.released) {
      try { lease.rollback(); } catch {}
    }
  }
}
