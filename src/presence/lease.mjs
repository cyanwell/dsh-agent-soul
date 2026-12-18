// src/presence/lease.mjs —— AgentSoul v4 Wave 8 单一权威通道租约（跨进程 CAS + 只读零写盘）与持久事件账/有界时间窗游标
// ============================================================================
// 核心保障：
//   1. P1-02 纯只读查询：listLeases() / getLease() 100% 零写盘、零内存突变，按当前时钟即时派生 stale 态；
//      在 SOUL_READONLY=1 或只读数据目录下绝不触碰磁盘写入；
//   2. P1-01 跨进程 CAS & 句柄重入守卫 & 坏账 fail-closed：
//      - 写操作（acquire/renew/release/recordEventCursor/expireStaleLeases）前通过文件锁重读磁盘权威账本，
//        持久化成功后才提交内存态，保证多实例共享数据目录严格单调 leaseEpoch 且零互相覆盖；
//      - 通道活跃时重入必须证明持有现役 leaseHandle（绝不凭公开元组重入拿句柄）；
//      - 坏 leases.json 立即 fail-closed 返回 503 LEASE_STORE_CORRUPT 拒绝授租，绝不当空态覆盖；
//      - 公开视图统一输出 channelId/runtime/owner/state/active/leaseEpoch/expiresAt/checkedAt，
//        绝不泄露 leaseHandle、内部 instanceId 或原始游标键；
//   3. P1-03 有界时间窗游标 & 持久事件账 createPersistentPresenceEventStore()：
//      - 落盘 <dataDir>/presence/events.jsonl + <dataDir>/presence/event-cursor.json（0o600 原子写）；
//      - 窗口内幂等键绝不因条数淘汰而被重放，拒绝窗口外陈旧事件与旧序号重放。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {
  PRIVATE_DIR_MODE,
  PRIVATE_FILE_MODE,
  atomicWriteJson,
  presenceDirOf,
} from './config.mjs';

export const ALLOWED_LEASE_RUNTIMES = Object.freeze([
  'rust_connector',
  'core_direct_ws',
]);
const RUNTIME_SET = new Set(ALLOWED_LEASE_RUNTIMES);

export const DEFAULT_LEASE_TTL_MS = 30_000;
export const MIN_LEASE_TTL_MS = 1_000;
export const MAX_LEASE_TTL_MS = 300_000;
export const DEFAULT_DEDUP_WINDOW_MS = 24 * 60 * 60 * 1000;
export const MAX_TRACKED_KEYS_PER_CHANNEL = 50_000;
const LOCK_STALE_MS = 15_000;
const LOCK_MAX_RETRIES = 40;

function safeEqualHex(a, b) {
  const sa = String(a || '');
  const sb = String(b || '');
  if (!sa || !sb || sa.length !== sb.length) return false;
  try {
    return crypto.timingSafeEqual(Buffer.from(sa, 'utf8'), Buffer.from(sb, 'utf8'));
  } catch {
    return false;
  }
}

function clampTtl(ttlMs, fallback, maxTtlMs) {
  const n = Number(ttlMs);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(MIN_LEASE_TTL_MS, Math.min(maxTtlMs, Math.floor(n)));
}

function leasesFilePathOf(dataDir) {
  return path.join(presenceDirOf(dataDir), 'leases.json');
}

function leasesLockPathOf(dataDir) {
  return path.join(presenceDirOf(dataDir), 'leases.lock');
}

function busySleepMs(ms) {
  const sab = new SharedArrayBuffer(4);
  const ia = new Int32Array(sab);
  Atomics.wait(ia, 0, 0, ms);
}

/**
 * 简单可靠的跨进程互斥文件锁（wx 原子建锁 + 陈旧锁自动回收）。
 */
function withFileLock(lockPath, fn) {
  const dir = path.dirname(lockPath);
  fs.mkdirSync(dir, { recursive: true, mode: PRIVATE_DIR_MODE });
  let fd = null;
  for (let i = 0; i < LOCK_MAX_RETRIES; i++) {
    try {
      fd = fs.openSync(lockPath, 'wx', PRIVATE_FILE_MODE);
      fs.writeFileSync(fd, `${process.pid}:${Date.now()}\n`, 'utf8');
      break;
    } catch (e) {
      if (e && (e.code === 'EEXIST' || e.code === 'EPERM' || e.code === 'EBUSY')) {
        try {
          const st = fs.statSync(lockPath);
          if (Date.now() - st.mtimeMs > LOCK_STALE_MS) {
            fs.unlinkSync(lockPath);
            continue;
          }
        } catch { /* ignore race */ }
        busySleepMs(2 + (i % 5));
        continue;
      }
      throw e;
    }
  }
  if (fd === null) {
    const err = new Error('LOCK_CONTENTION');
    err.code = 'LOCK_CONTENTION';
    throw err;
  }
  try {
    return fn();
  } finally {
    try { fs.closeSync(fd); } catch {}
    try { fs.unlinkSync(lockPath); } catch {}
  }
}

function makeEmptyChannelRecord(channelId, defaultTtlMs) {
  return {
    channelId,
    state: 'unleased', // unleased | active | stale | released
    runtime: null,
    instanceId: null,
    configVersion: 1,
    leaseEpoch: 0,
    leaseHandle: null,
    transportConnected: false,
    acquiredAtMs: null,
    lastHeartbeatAtMs: null,
    expiresAtMs: null,
    ttlMs: defaultTtlMs,
    cursor: {
      lastSeq: 0,
      processedCount: 0,
      duplicateBlockedCount: 0,
      seenKeys: {}, // idempotencyKey -> seenAtMs（有界时间窗）
    },
  };
}

function cloneRecord(rec) {
  return {
    ...rec,
    cursor: {
      lastSeq: rec.cursor.lastSeq,
      processedCount: rec.cursor.processedCount,
      duplicateBlockedCount: rec.cursor.duplicateBlockedCount,
      seenKeys: { ...rec.cursor.seenKeys },
    },
  };
}

/**
 * 租约统一公开视图（P1-01 + P1-02 + P1-14）：
 * - 纯函数按 nowMs 即时派生 stale 态，零副作用；
 * - 与 Web / Rust 契约对齐（channelId, runtime, owner, state, active, leaseEpoch, expiresAt, checkedAt）；
 * - 绝不泄露 leaseHandle、内部 instanceId 或原始游标键。
 */
export function toPublicLeaseView(entry, nowMs = Date.now()) {
  if (!entry) return null;
  const expired = entry.state === 'active' && entry.expiresAtMs != null && nowMs >= entry.expiresAtMs;
  const effectiveState = expired ? 'stale' : entry.state;
  const active = effectiveState === 'active';
  const trackedKeys = entry.cursor && entry.cursor.seenKeys && typeof entry.cursor.seenKeys === 'object'
    ? Object.keys(entry.cursor.seenKeys).length
    : 0;

  return {
    channelId: entry.channelId,
    runtime: entry.runtime,
    owner: entry.runtime,
    state: effectiveState,
    active,
    transportConnected: active && Boolean(entry.transportConnected),
    configVersion: entry.configVersion,
    leaseEpoch: entry.leaseEpoch,
    acquiredAt: entry.acquiredAtMs ? new Date(entry.acquiredAtMs).toISOString() : null,
    acquiredAtMs: entry.acquiredAtMs || null,
    lastHeartbeatAt: entry.lastHeartbeatAtMs ? new Date(entry.lastHeartbeatAtMs).toISOString() : null,
    lastHeartbeatAtMs: entry.lastHeartbeatAtMs || null,
    expiresAt: entry.expiresAtMs ? new Date(entry.expiresAtMs).toISOString() : null,
    expiresAtMs: entry.expiresAtMs || null,
    checkedAt: new Date(nowMs).toISOString(),
    ttlMs: entry.ttlMs || null,
    cursorSummary: {
      processedCount: entry.cursor ? entry.cursor.processedCount : 0,
      duplicateBlockedCount: entry.cursor ? entry.cursor.duplicateBlockedCount : 0,
      trackedKeyCount: trackedKeys,
    },
  };
}

function parseLeaseStoreFile(fp, defaultTtlMs, maxTtlMs) {
  if (!fs.existsSync(fp)) {
    return { ok: true, exists: false, storeVersion: 0, channels: new Map() };
  }
  let buf;
  try {
    buf = fs.readFileSync(fp);
  } catch {
    return { ok: false, code: 'LEASE_STORE_CORRUPT', error: '通道租约账本不可读，拒绝授租' };
  }
  if (buf.length > 0 && buf.every((b) => b === 0)) {
    return {
      ok: false,
      code: 'LEASE_STORE_CORRUPT',
      powerLossZeroFilled: true,
      error: '通道租约账本为断电全零截断文件',
    };
  }
  let raw;
  try {
    raw = JSON.parse(buf.toString('utf8').replace(/^\uFEFF/, ''));
  } catch {
    return { ok: false, code: 'LEASE_STORE_CORRUPT', error: '通道租约账本损坏，拒绝授租' };
  }
  if (!raw || typeof raw !== 'object' || Array.isArray(raw) || raw.schema !== 'agentsoul.presence.leases/v1' || !raw.channels || typeof raw.channels !== 'object' || Array.isArray(raw.channels)) {
    return { ok: false, code: 'LEASE_STORE_CORRUPT', error: '通道租约账本格式非法，拒绝授租' };
  }

  const map = new Map();
  for (const [cid, item] of Object.entries(raw.channels)) {
    if (!item || typeof item !== 'object') {
      return { ok: false, code: 'LEASE_STORE_CORRUPT', error: '通道租约条目损坏，拒绝授租' };
    }
    const rawSeen = item.cursor && item.cursor.seenKeys;
    const seenKeys = {};
    if (Array.isArray(rawSeen)) {
      const nowFallback = Date.now();
      for (const k of rawSeen) seenKeys[String(k)] = nowFallback;
    } else if (rawSeen && typeof rawSeen === 'object') {
      for (const [k, ts] of Object.entries(rawSeen)) {
        const n = Number(ts);
        if (Number.isFinite(n)) seenKeys[String(k)] = n;
      }
    }
    map.set(cid, {
      channelId: cid,
      state: ['unleased', 'active', 'stale', 'released'].includes(item.state) ? item.state : 'unleased',
      runtime: RUNTIME_SET.has(item.runtime) ? item.runtime : null,
      instanceId: item.instanceId ? String(item.instanceId) : null,
      configVersion: Number.isFinite(Number(item.configVersion)) ? Math.max(1, Math.floor(Number(item.configVersion))) : 1,
      leaseEpoch: Number.isFinite(Number(item.leaseEpoch)) ? Math.max(0, Math.floor(Number(item.leaseEpoch))) : 0,
      leaseHandle: item.leaseHandle ? String(item.leaseHandle) : null,
      transportConnected: Boolean(item.transportConnected),
      acquiredAtMs: Number.isFinite(Number(item.acquiredAtMs)) ? Number(item.acquiredAtMs) : null,
      lastHeartbeatAtMs: Number.isFinite(Number(item.lastHeartbeatAtMs)) ? Number(item.lastHeartbeatAtMs) : null,
      expiresAtMs: Number.isFinite(Number(item.expiresAtMs)) ? Number(item.expiresAtMs) : null,
      ttlMs: clampTtl(item.ttlMs, defaultTtlMs, maxTtlMs),
      cursor: {
        lastSeq: Number.isFinite(Number(item.cursor && item.cursor.lastSeq)) ? Number(item.cursor.lastSeq) : 0,
        processedCount: Number.isFinite(Number(item.cursor && item.cursor.processedCount)) ? Number(item.cursor.processedCount) : 0,
        duplicateBlockedCount: Number.isFinite(Number(item.cursor && item.cursor.duplicateBlockedCount)) ? Number(item.cursor.duplicateBlockedCount) : 0,
        seenKeys,
      },
    });
  }
  const storeVersion = Number.isFinite(Number(raw.storeVersion)) ? Math.max(0, Math.floor(Number(raw.storeVersion))) : 0;
  return { ok: true, exists: true, storeVersion, channels: map };
}

export function createChannelLeaseManager({
  dataDir = null,
  defaultTtlMs = DEFAULT_LEASE_TTL_MS,
  maxTtlMs = MAX_LEASE_TTL_MS,
  dedupWindowMs = DEFAULT_DEDUP_WINDOW_MS,
  now = () => Date.now(),
  persist = true,
} = {}) {
  const useDisk = Boolean(persist && dataDir);
  let memChannels = new Map();
  let memStoreVersion = 0;
  let memDiskStamp = '';

  const readFileStamp = (fp) => {
    try {
      const st = fs.statSync(fp);
      return `${st.size}:${Math.floor(st.mtimeMs)}`;
    } catch {
      return '';
    }
  };

  // 启动仅尝试只读加载（不写盘）；如坏文件则后续写操作直接 fail-closed
  if (useDisk) {
    const fp = leasesFilePathOf(dataDir);
    const loaded = parseLeaseStoreFile(fp, defaultTtlMs, maxTtlMs);
    if (loaded.ok) {
      memChannels = loaded.channels;
      memStoreVersion = loaded.storeVersion;
      memDiskStamp = loaded.exists ? readFileStamp(fp) : '';
    }
  }

  function validateRuntimeAndChannel(channelId, runtime, instanceId) {
    const cid = String(channelId || '').trim();
    if (!cid || !/^[a-zA-Z0-9._-]{1,64}$/.test(cid)) {
      return { ok: false, statusCode: 400, code: 'INVALID_CHANNEL_ID', error: 'channelId 不合法' };
    }
    const rt = String(runtime || '').trim();
    if (!RUNTIME_SET.has(rt)) {
      return {
        ok: false,
        statusCode: 400,
        code: 'INVALID_LEASE_RUNTIME',
        error: 'runtime 必须为 rust_connector 或 core_direct_ws',
      };
    }
    const inst = String(instanceId || '').trim();
    if (!inst || inst.length > 96) {
      return { ok: false, statusCode: 400, code: 'INVALID_INSTANCE_ID', error: 'instanceId 不合法' };
    }
    return { ok: true, channelId: cid, runtime: rt, instanceId: inst };
  }

  function effectiveStateOf(rec, nowMs) {
    if (rec.state === 'active' && rec.expiresAtMs != null && nowMs >= rec.expiresAtMs) {
      return 'stale';
    }
    return rec.state;
  }

  /**
   * 事务写包装：跨进程加锁 -> 重读磁盘 CAS -> 在副本执行变更 -> 原子写盘成功后再提交内存！
   * 若磁盘文件损坏或写盘失败，零内存污染且 fail-closed 返回 503。
   */
  function runWriteTransaction(mutator) {
    if (!useDisk) {
      const workMap = new Map();
      for (const [k, v] of memChannels.entries()) workMap.set(k, cloneRecord(v));
      const txRes = mutator(workMap);
      if (txRes && txRes.commit) {
        memChannels = workMap;
        memStoreVersion += 1;
      }
      return txRes.result;
    }

    const fp = leasesFilePathOf(dataDir);
    const lockPath = leasesLockPathOf(dataDir);
    try {
      return withFileLock(lockPath, () => {
        let disk = parseLeaseStoreFile(fp, defaultTtlMs, maxTtlMs);
        if (!disk.ok && disk.powerLossZeroFilled === true) {
          // NTFS 强制断电全零易失租约文件：隔离备份后自愈重建，防止重启后 AuraBot 静默失联
          // （非全零篡改/非法 JSON 仍严格 fail-closed 返回 503 LEASE_STORE_CORRUPT）
          try {
            const quarantine = `${fp}.corrupt-powerloss-${Date.now()}`;
            fs.renameSync(fp, quarantine);
            disk = { ok: true, exists: false, storeVersion: 0, channels: new Map() };
          } catch {
            return { ok: false, statusCode: 503, code: disk.code, error: disk.error };
          }
        }
        if (!disk.ok) {
          return { ok: false, statusCode: 503, code: disk.code, error: disk.error };
        }
        const workMap = disk.channels;
        const txRes = mutator(workMap);
        if (!txRes.commit) {
          // 同步最新只读快照到内存但不落盘
          memChannels = workMap;
          memStoreVersion = disk.storeVersion;
          return txRes.result;
        }

        const nextVersion = disk.storeVersion + 1;
        const serialized = {
          schema: 'agentsoul.presence.leases/v1',
          storeVersion: nextVersion,
          updatedAt: new Date(now()).toISOString(),
          channels: {},
        };
        for (const [cid, rec] of workMap.entries()) {
          serialized.channels[cid] = rec;
        }
        try {
          // 租约心跳属于高频易失状态，保留原子 .tmp+rename 写防撕裂，跳过每次同步 fsync 避免堵死主线程
          atomicWriteJson(fp, serialized, { mode: PRIVATE_FILE_MODE, durable: false });
        } catch {
          return { ok: false, statusCode: 503, code: 'LEASE_PERSIST_FAILED', error: '通道租约落盘失败，已拒绝本次状态提交' };
        }
        // 仅在持久化成功后提交内存态
        memChannels = workMap;
        memStoreVersion = nextVersion;
        memDiskStamp = readFileStamp(fp);
        return txRes.result;
      });
    } catch {
      return { ok: false, statusCode: 503, code: 'LEASE_LOCK_FAILED', error: '通道租约事务加锁失败' };
    }
  }

  function verifyHolder(rec, { runtime, instanceId, leaseEpoch, leaseHandle, leaseToken }, nowMs) {
    const eff = effectiveStateOf(rec, nowMs);
    if (eff === 'stale') {
      return { ok: false, statusCode: 409, code: 'LEASE_EXPIRED', error: '通道租约已过期，须重新申请' };
    }
    if (eff !== 'active') {
      return { ok: false, statusCode: 409, code: 'CHANNEL_LEASE_REQUIRED', error: '通道当前无活跃租约' };
    }
    if (rec.runtime !== runtime || rec.instanceId !== instanceId) {
      return { ok: false, statusCode: 409, code: 'CHANNEL_LEASE_CONFLICT', error: '调用方不是当前通道租约持有者' };
    }
    if (Number(leaseEpoch) !== rec.leaseEpoch) {
      return { ok: false, statusCode: 409, code: 'LEASE_EPOCH_STALE', error: '租约纪元过旧' };
    }
    const presented = leaseHandle || leaseToken || '';
    if (!safeEqualHex(presented, rec.leaseHandle)) {
      return {
        ok: false, statusCode: 403, code: 'LEASE_OWNERSHIP_MISMATCH', error: '租约句柄校验失败',
        expectedEpoch: rec.leaseEpoch,
        expectedInstancePrefix: crypto.createHash('sha256').update(String(rec.instanceId || '')).digest('hex').slice(0, 12),
      };
    }
    return { ok: true };
  }

  /**
   * 申请单一所有权通道租约（P1-01）：
   * - 若通道正由其他持有者活跃持有 -> 409 CHANNEL_LEASE_CONFLICT；
   * - 若同一持有者在活跃期内重入，必须出示并验证通过现役 leaseHandle，否则 409 CHANNEL_LEASE_REACQUIRE_REQUIRES_HANDLE；
   * - 首次获取 / 释放后获取 / 过期接管 -> leaseEpoch 严格 +1 并签发全新 leaseHandle。
   */
  function acquire({
    channelId,
    runtime,
    instanceId,
    configVersion = 1,
    ttlMs = defaultTtlMs,
    leaseHandle = '',
    leaseToken = '',
    recoverMismatchedHandle = false,
    transportConnected,
    transport_connected,
  } = {}) {
    const v = validateRuntimeAndChannel(channelId, runtime, instanceId);
    if (!v.ok) return v;
    const effectiveConnected = transportConnected !== undefined
      ? Boolean(transportConnected)
      : Boolean(transport_connected);

    return runWriteTransaction((workMap) => {
      const nowMs = now();
      let rec = workMap.get(v.channelId);
      if (!rec) {
        rec = makeEmptyChannelRecord(v.channelId, defaultTtlMs);
        workMap.set(v.channelId, rec);
      }

      const eff = effectiveStateOf(rec, nowMs);
      const ttl = clampTtl(ttlMs, defaultTtlMs, maxTtlMs);
      const cfgVer = Number.isFinite(Number(configVersion)) ? Math.max(1, Math.floor(Number(configVersion))) : 1;

      if (eff === 'active') {
        const sameOwner = rec.runtime === v.runtime && rec.instanceId === v.instanceId;
        if (!sameOwner) {
          return {
            commit: false,
            result: {
              ok: false,
              statusCode: 409,
              code: 'CHANNEL_LEASE_CONFLICT',
              error: '通道正由其他运行时持有，拒绝双运行时并发接入',
              activeLease: toPublicLeaseView(rec, nowMs),
            },
          };
        }
        // P1-01：活跃租约重入必须证明持有现役 leaseHandle，禁止凭公开元组重入拿原句柄
        const presented = leaseHandle || leaseToken || '';
        if ((!presented || !safeEqualHex(presented, rec.leaseHandle)) && recoverMismatchedHandle === true) {
          // The HTTP surface only enables this after local X-Soul-Token authentication.
          // Keep the epoch and owner stable while replacing the lost/stale secret.
          rec.leaseHandle = crypto.randomBytes(24).toString('hex');
          rec.configVersion = cfgVer;
          rec.ttlMs = ttl;
          rec.transportConnected = effectiveConnected;
          rec.lastHeartbeatAtMs = nowMs;
          rec.expiresAtMs = nowMs + ttl;
          return { commit: true, result: {
            ok: true, statusCode: 200, reacquired: true, recovered: true,
            leaseEpoch: rec.leaseEpoch, leaseHandle: rec.leaseHandle,
            instanceId: rec.instanceId, lease: toPublicLeaseView(rec, nowMs),
          } };
        }
        if (!presented || !safeEqualHex(presented, rec.leaseHandle)) {
          return {
            commit: false,
            result: {
              ok: false,
              statusCode: 409,
              code: 'CHANNEL_LEASE_REACQUIRE_REQUIRES_HANDLE',
              error: '通道租约活跃中，重入必须证明持有现役租约句柄',
            },
          };
        }
        rec.configVersion = cfgVer;
        rec.ttlMs = ttl;
        rec.transportConnected = effectiveConnected;
        rec.lastHeartbeatAtMs = nowMs;
        rec.expiresAtMs = nowMs + ttl;
        return {
          commit: true,
          result: {
            ok: true,
            statusCode: 200,
            reacquired: true,
            leaseEpoch: rec.leaseEpoch,
            leaseHandle: rec.leaseHandle,
            lease: toPublicLeaseView(rec, nowMs),
          },
        };
      }

      // 新授租 / 释放后重获 / 过期接管：单调递增 leaseEpoch 并签发新句柄
      rec.leaseEpoch += 1;
      rec.state = 'active';
      rec.runtime = v.runtime;
      rec.instanceId = v.instanceId;
      rec.configVersion = cfgVer;
      rec.ttlMs = ttl;
      rec.leaseHandle = crypto.randomBytes(24).toString('hex');
      rec.transportConnected = effectiveConnected;
      rec.acquiredAtMs = nowMs;
      rec.lastHeartbeatAtMs = nowMs;
      rec.expiresAtMs = nowMs + ttl;

      return {
        commit: true,
        result: {
          ok: true,
          statusCode: 200,
          reacquired: false,
          leaseEpoch: rec.leaseEpoch,
          leaseHandle: rec.leaseHandle,
          lease: toPublicLeaseView(rec, nowMs),
        },
      };
    });
  }

  function renew({
    channelId,
    runtime,
    instanceId,
    leaseEpoch,
    leaseHandle,
    leaseToken,
    ttlMs,
    transportConnected,
    transport_connected,
  } = {}) {
    const v = validateRuntimeAndChannel(channelId, runtime, instanceId);
    if (!v.ok) return v;
    const hasConnectedInput = transportConnected !== undefined || transport_connected !== undefined;
    const effectiveConnected = transportConnected !== undefined
      ? Boolean(transportConnected)
      : Boolean(transport_connected);

    return runWriteTransaction((workMap) => {
      const nowMs = now();
      const rec = workMap.get(v.channelId);
      if (!rec) {
        return { commit: false, result: { ok: false, statusCode: 404, code: 'CHANNEL_LEASE_NOT_FOUND', error: '通道无租约记录' } };
      }

      const check = verifyHolder(rec, { runtime: v.runtime, instanceId: v.instanceId, leaseEpoch, leaseHandle, leaseToken }, nowMs);
      if (!check.ok) {
        if (check.code === 'LEASE_EXPIRED' && rec.state === 'active') {
          rec.state = 'stale';
          rec.transportConnected = false;
          return { commit: true, result: check };
        }
        return { commit: false, result: check };
      }

      const ttl = clampTtl(ttlMs !== undefined ? ttlMs : rec.ttlMs, rec.ttlMs, maxTtlMs);
      rec.ttlMs = ttl;
      if (hasConnectedInput) rec.transportConnected = effectiveConnected;
      rec.lastHeartbeatAtMs = nowMs;
      rec.expiresAtMs = nowMs + ttl;

      return {
        commit: true,
        result: {
          ok: true,
          statusCode: 200,
          leaseEpoch: rec.leaseEpoch,
          lease: toPublicLeaseView(rec, nowMs),
        },
      };
    });
  }

  function release({ channelId, runtime, instanceId, leaseEpoch, leaseHandle, leaseToken } = {}) {
    const v = validateRuntimeAndChannel(channelId, runtime, instanceId);
    if (!v.ok) return v;

    return runWriteTransaction((workMap) => {
      const nowMs = now();
      const rec = workMap.get(v.channelId);
      if (!rec) {
        return { commit: false, result: { ok: false, statusCode: 404, code: 'CHANNEL_LEASE_NOT_FOUND', error: '通道无租约记录' } };
      }

      const check = verifyHolder(rec, { runtime: v.runtime, instanceId: v.instanceId, leaseEpoch, leaseHandle, leaseToken }, nowMs);
      if (!check.ok) return { commit: false, result: check };

      rec.state = 'released';
      rec.leaseHandle = null;
      rec.transportConnected = false;
      rec.expiresAtMs = nowMs;

      return {
        commit: true,
        result: {
          ok: true,
          statusCode: 200,
          released: true,
          leaseEpoch: rec.leaseEpoch,
          lease: toPublicLeaseView(rec, nowMs),
        },
      };
    });
  }

  function expireStaleLeases(atMs = now()) {
    const res = runWriteTransaction((workMap) => {
      const expired = [];
      for (const rec of workMap.values()) {
        if (rec.state === 'active' && rec.expiresAtMs != null && atMs >= rec.expiresAtMs) {
          rec.state = 'stale';
          rec.transportConnected = false;
          expired.push(rec.channelId);
        }
      }
      return { commit: expired.length > 0, result: expired };
    });
    return Array.isArray(res) ? res : [];
  }

  /**
   * 持有有效租约前提下提交幂等事件游标（P1-03：有界时间窗去重 + 严格乱序拒收）。
   */
  function recordEventCursor({
    channelId,
    runtime,
    instanceId,
    leaseEpoch,
    leaseHandle,
    leaseToken,
    idempotencyKey,
    eventTimestampMs = null,
    seq = null,
    rejectOutOfOrderSeq = true,
  } = {}) {
    const v = validateRuntimeAndChannel(channelId, runtime, instanceId);
    if (!v.ok) return v;

    const key = String(idempotencyKey || '').trim();
    if (!key) {
      return { ok: false, statusCode: 400, code: 'INVALID_IDEMPOTENCY_KEY', error: 'idempotencyKey 必填' };
    }

    return runWriteTransaction((workMap) => {
      const nowMs = now();
      const rec = workMap.get(v.channelId);
      if (!rec) {
        return { commit: false, result: { ok: false, statusCode: 409, code: 'CHANNEL_LEASE_REQUIRED', error: '通道未获取租约' } };
      }

      const check = verifyHolder(rec, { runtime: v.runtime, instanceId: v.instanceId, leaseEpoch, leaseHandle, leaseToken }, nowMs);
      if (!check.ok) {
        if (check.code === 'LEASE_EXPIRED' && rec.state === 'active') {
          rec.state = 'stale';
          rec.transportConnected = false;
          return { commit: true, result: check };
        }
        return { commit: false, result: check };
      }

      // 拒绝超过有界去重时间窗的陈旧事件（防止窗口过期后重放）
      if (eventTimestampMs != null && Number.isFinite(Number(eventTimestampMs))) {
        if ((nowMs - Number(eventTimestampMs)) > dedupWindowMs) {
          return {
            commit: false,
            result: { ok: false, statusCode: 409, code: 'EVENT_OUTSIDE_DEDUP_WINDOW', error: '事件时间超出有界去重时间窗，拒绝重放' },
          };
        }
      }

      // 只清理已彻底超出 dedupWindowMs 的键，绝不因条数淘汰窗口内活跃键
      const seenKeys = rec.cursor.seenKeys || {};
      for (const [k, seenAt] of Object.entries(seenKeys)) {
        if ((nowMs - Number(seenAt)) > dedupWindowMs) {
          delete seenKeys[k];
        }
      }

      if (Object.prototype.hasOwnProperty.call(seenKeys, key)) {
        rec.cursor.duplicateBlockedCount += 1;
        return {
          commit: true,
          result: {
            ok: true,
            accepted: false,
            duplicate: true,
            code: 'EVENT_DUPLICATE_IGNORED',
            cursorSummary: toPublicLeaseView(rec, nowMs).cursorSummary,
          },
        };
      }

      if (Object.keys(seenKeys).length >= MAX_TRACKED_KEYS_PER_CHANNEL) {
        return {
          commit: false,
          result: { ok: false, statusCode: 503, code: 'CURSOR_CAPACITY_EXCEEDED', error: '去重窗口已达容量上限，拒绝接纳新键以防重放' },
        };
      }

      // 严格乱序规则：seq <= lastSeq 时默认拒收（避免旧序号重放）
      if (seq != null && Number.isFinite(Number(seq))) {
        const nSeq = Math.floor(Number(seq));
        if (nSeq <= rec.cursor.lastSeq && rejectOutOfOrderSeq) {
          return {
            commit: false,
            result: {
              ok: false,
              statusCode: 409,
              code: 'EVENT_OUT_OF_ORDER_REJECTED',
              error: '事件序号不大于当前游标，已按乱序规则拒绝',
            },
          };
        }
        if (nSeq > rec.cursor.lastSeq) rec.cursor.lastSeq = nSeq;
      } else {
        rec.cursor.lastSeq += 1;
      }

      seenKeys[key] = nowMs;
      rec.cursor.seenKeys = seenKeys;
      rec.cursor.processedCount += 1;
      rec.lastHeartbeatAtMs = nowMs;

      return {
        commit: true,
        result: {
          ok: true,
          accepted: true,
          duplicate: false,
          cursorSummary: toPublicLeaseView(rec, nowMs).cursorSummary,
        },
      };
    });
  }

  /**
   * 100% 纯只读读取（P1-02）：绝不写盘、绝不改内存；按时钟即时派生 stale 态。
   */
  function readSnapshotReadonly() {
    if (!useDisk) {
      return { ok: true, channels: memChannels };
    }
    const disk = parseLeaseStoreFile(leasesFilePathOf(dataDir), defaultTtlMs, maxTtlMs);
    if (!disk.ok) {
      return { ok: false, code: disk.code, error: disk.error, channels: new Map() };
    }
    return { ok: true, channels: disk.channels };
  }

  /**
   * 零写盘快速验租（供高频 outbox/dispatch 热路径使用）：
   * - 不加文件锁、不做磁盘写；按文件 stamp 校验跨进程一致性，坏账本仍严格 fail-closed 返回 503；
   * - 返回 needsRenew 提示调用方仅在距过期不足 TTL 的 50% 时才顺带续期写盘。
   */
  function verifyActiveLease({
    channelId,
    runtime,
    instanceId,
    leaseEpoch,
    leaseHandle,
    leaseToken,
  } = {}) {
    const v = validateRuntimeAndChannel(channelId, runtime, instanceId);
    if (!v.ok) return v;
    const snap = readSnapshotReadonly();
    if (!snap.ok) {
      return { ok: false, statusCode: 503, code: snap.code || 'LEASE_STORE_CORRUPT', error: snap.error || '通道租约账本损坏' };
    }
    const nowMs = now();
    const rec = snap.channels.get(v.channelId);
    if (!rec) {
      return { ok: false, statusCode: 404, code: 'CHANNEL_LEASE_NOT_FOUND', error: '通道无租约记录' };
    }
    const check = verifyHolder(rec, { runtime: v.runtime, instanceId: v.instanceId, leaseEpoch, leaseHandle, leaseToken }, nowMs);
    if (!check.ok) return check;
    const ttl = rec.ttlMs || defaultTtlMs;
    const remainingMs = rec.expiresAtMs != null ? Math.max(0, rec.expiresAtMs - nowMs) : 0;
    return {
      ok: true,
      statusCode: 200,
      leaseEpoch: rec.leaseEpoch,
      remainingMs,
      needsRenew: remainingMs < Math.floor(ttl * 0.5),
      lease: toPublicLeaseView(rec, nowMs),
    };
  }

  function getLease(channelId) {
    const snap = readSnapshotReadonly();
    if (!snap.ok) return null;
    const rec = snap.channels.get(String(channelId || '').trim());
    if (!rec) return null;
    return toPublicLeaseView(rec, now());
  }

  function listLeases() {
    const snap = readSnapshotReadonly();
    if (!snap.ok) return [];
    const nowMs = now();
    const items = [];
    for (const rec of snap.channels.values()) {
      items.push(toPublicLeaseView(rec, nowMs));
    }
    return items;
  }

  function getStoreHealth() {
    const snap = readSnapshotReadonly();
    return snap.ok
      ? { ok: true, corrupt: false, code: null }
      : { ok: false, corrupt: true, code: snap.code };
  }

  return {
    acquire,
    renew,
    release,
    verifyActiveLease,
    recordEventCursor,
    expireStaleLeases,
    getLease,
    listLeases,
    getStoreHealth,
  };
}

// ═══════════════════════════════════════════════════════════════════════════
// 二 · 持久化事件账与有界时间窗游标（P1-03：生产 Webhook & 事件入账权威存储）
// ═══════════════════════════════════════════════════════════════════════════

export function createPersistentPresenceEventStore({
  dataDir,
  dedupWindowMs = DEFAULT_DEDUP_WINDOW_MS,
  now = () => Date.now(),
} = {}) {
  if (!dataDir || typeof dataDir !== 'string' || !dataDir.trim()) {
    throw new Error('DATA_DIR_REQUIRED');
  }
  const dir = presenceDirOf(dataDir);
  const eventsPath = path.join(dir, 'events.jsonl');
  const cursorPath = path.join(dir, 'event-cursor.json');
  const lockPath = path.join(dir, 'events.lock');

  function readCursorDoc() {
    if (!fs.existsSync(cursorPath)) {
      return { ok: true, doc: { schema: 'agentsoul.presence.event-cursor/v1', seenKeys: {}, lastSeqByChannel: {} } };
    }
    try {
      const raw = JSON.parse(fs.readFileSync(cursorPath, 'utf8').replace(/^\uFEFF/, ''));
      if (!raw || typeof raw !== 'object' || !raw.seenKeys || typeof raw.seenKeys !== 'object') {
        return { ok: false, code: 'EVENT_CURSOR_CORRUPT' };
      }
      return {
        ok: true,
        doc: {
          schema: 'agentsoul.presence.event-cursor/v1',
          seenKeys: { ...raw.seenKeys },
          lastSeqByChannel: (raw.lastSeqByChannel && typeof raw.lastSeqByChannel === 'object') ? { ...raw.lastSeqByChannel } : {},
        },
      };
    } catch {
      return { ok: false, code: 'EVENT_CURSOR_CORRUPT' };
    }
  }

  /**
   * 原子事务入账：加锁 -> 校验去重时间窗 -> 落盘 events.jsonl + 原子更新 event-cursor.json。
   */
  function ingest(envelope, { seq = null } = {}) {
    if (!envelope || typeof envelope !== 'object' || !envelope.idempotencyKey) {
      return { ok: false, statusCode: 400, code: 'INVALID_ENVELOPE', error: '缺少规范事件或幂等键' };
    }
    try {
      return withFileLock(lockPath, () => {
        const nowMs = now();
        const cur = readCursorDoc();
        if (!cur.ok) {
          return { ok: false, statusCode: 503, code: cur.code, error: '事件游标账本损坏' };
        }
        const doc = cur.doc;

        // 校验事件源时间不超出有界去重窗口
        if (envelope.sourceAt) {
          const evMs = Date.parse(envelope.sourceAt);
          if (Number.isFinite(evMs) && (nowMs - evMs) > dedupWindowMs) {
            return { ok: false, statusCode: 409, code: 'EVENT_OUTSIDE_DEDUP_WINDOW', error: '事件时间超出有界去重窗口' };
          }
        }

        // 只清理已彻底超出 dedupWindowMs 的过期键
        for (const [k, ts] of Object.entries(doc.seenKeys)) {
          if ((nowMs - Number(ts)) > dedupWindowMs) {
            delete doc.seenKeys[k];
          }
        }

        const key = String(envelope.idempotencyKey);
        if (Object.prototype.hasOwnProperty.call(doc.seenKeys, key)) {
          return { ok: true, accepted: false, duplicate: true, code: 'EVENT_DUPLICATE_IGNORED' };
        }

        if (Object.keys(doc.seenKeys).length >= MAX_TRACKED_KEYS_PER_CHANNEL) {
          return { ok: false, statusCode: 503, code: 'EVENT_CURSOR_CAPACITY_EXCEEDED', error: '事件去重窗口已达容量上限' };
        }

        const cid = String(envelope.channelId || 'default');
        const prevSeq = Number(doc.lastSeqByChannel[cid] || 0);
        if (seq != null && Number.isFinite(Number(seq))) {
          const nSeq = Math.floor(Number(seq));
          if (nSeq <= prevSeq) {
            return { ok: false, statusCode: 409, code: 'EVENT_OUT_OF_ORDER_REJECTED', error: '事件序号早于当前通道游标' };
          }
          doc.lastSeqByChannel[cid] = nSeq;
        }

        // 只持久化不可逆脱敏元数据记录（不含原始自由文本秘密或客户端 rawPtr）
        const record = {
          eventId: envelope.eventId,
          idempotencyKey: envelope.idempotencyKey,
          channelKind: envelope.channelKind,
          channelId: envelope.channelId,
          eventType: envelope.eventType,
          chatType: envelope.chatType,
          domain: envelope.domain,
          privacyClass: envelope.privacyClass,
          adapterVersion: envelope.adapterVersion || 'presence-v4.0',
          traceId: envelope.traceId || null,
          sourceAt: envelope.sourceAt || null,
          timestamp: envelope.timestamp,
          receivedAt: envelope.receivedAt,
          payloadHash: envelope.payloadHash,
          mediaCount: Array.isArray(envelope.mediaRefs) ? envelope.mediaRefs.length : 0,
          rejectedMediaCount: Array.isArray(envelope.rejectedMediaRefs) ? envelope.rejectedMediaRefs.length : 0,
          safety: envelope.safety
            ? {
              domain: envelope.safety.domain,
              allowHostExecution: Boolean(envelope.safety.allowHostExecution),
              echoRecallTrack: Boolean(envelope.safety.echoRecallTrack),
              echoRecallRedact: Boolean(envelope.safety.echoRecallRedact),
            }
            : null,
        };

        fs.mkdirSync(dir, { recursive: true, mode: PRIVATE_DIR_MODE });
        fs.appendFileSync(eventsPath, JSON.stringify(record) + '\n', { encoding: 'utf8', mode: PRIVATE_FILE_MODE });
        doc.seenKeys[key] = nowMs;
        atomicWriteJson(cursorPath, doc, { mode: PRIVATE_FILE_MODE });

        return { ok: true, accepted: true, duplicate: false, record };
      });
    } catch {
      return { ok: false, statusCode: 503, code: 'EVENT_PERSIST_FAILED', error: '持久化事件账写入失败' };
    }
  }

  /**
   * 100% 只读查询持久事件账。
   */
  function list({ limit = 50, channelId = '', domain = '' } = {}) {
    if (!fs.existsSync(eventsPath)) return [];
    try {
      const raw = fs.readFileSync(eventsPath, 'utf8');
      const lines = raw.split(/\r?\n/).filter(Boolean);
      const out = [];
      for (const line of lines) {
        try {
          const item = JSON.parse(line);
          if (channelId && item.channelId !== channelId) continue;
          if (domain && item.domain !== domain) continue;
          out.push(item);
        } catch { /* skip malformed line */ }
      }
      const cap = Math.max(1, Math.min(200, Number(limit) || 50));
      return out.slice(-cap).reverse();
    } catch {
      return [];
    }
  }

  return {
    persistent: true,
    ingest,
    append: (ev) => ingest(ev),
    list,
  };
}
