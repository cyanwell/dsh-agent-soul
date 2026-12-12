// src/db/echo-fitness.mjs —— AgentSoul 微观记忆适应度自然选择引擎（v2.6.2）
// ============================================================================
// 核心哲学红线：「全忆永不删」
//   1. 本引擎绝不物理删除、修改或截断任何原始全忆数据；
//   2. 仅演化每条记忆/触发器/信念卡的「主动唤起权（生态位 tier）」与「适应度分 fitness ∈ [0.0, 1.0]」：
//        - L0_reflex  ：脊髓反射常驻（高价值、反复验证有效，直入零延迟内存倒排表）
//        - L1_active  ：直觉活跃层（默认 fitness = 0.50，参与常规三路 RRF + CRAG 唤起）
//        - L2_dormant ：沉降冷全忆层（不再主动跳出吵人，但原话 100% 保留在全忆库供 L2 深潜回溯）
//   3. 正向选择（adopted / cited / llm_judge_win）指数平滑升分；fitness >= 0.82 && wins >= 3 自动晋升 L0_reflex；
//   4. 负向淘汰（ignored / dismissed / superseded / llm_judge_noise）衰减并累记 missStreak；
//      superseded 或 fitness < 0.25 或 missStreak >= 3 自动沉降 L2_dormant（若原在 L0 立即降级移出）；
//   5. 周期性温和时间衰减（applyIdleDecay）让长期未被命中的非硬红线旧卡温和回落向基线，防止陈旧卡霸占 L0；
//   6. 支持 JSON 原子落盘（.tmp -> rename）与纯内存模式，内存查询全 O(1) Map。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

export const FITNESS_TIERS = Object.freeze({
  L0: 'L0_reflex',
  L1: 'L1_active',
  L2: 'L2_dormant',
});

export const VALID_TIERS = Object.freeze([
  FITNESS_TIERS.L0,
  FITNESS_TIERS.L1,
  FITNESS_TIERS.L2,
]);

export const REWARD_SOURCES = Object.freeze({
  adopted: 0.30,       // 从 0.50 起步：1 次 0.65 -> 2 次 0.755 -> 3 次 0.8285 >= 0.82（自动晋升 L0）
  cited: 0.22,         // 温和引用信号
  llm_judge_win: 0.26, // 离线裁判胜出信号
});

export const PENALTY_SOURCES = Object.freeze({
  ignored: 0.25,         // 连续 3 次无视：0.50 -> 0.375 -> 0.281 -> 0.211 < 0.25 且 missStreak=3
  dismissed: 0.45,       // 显式驳回/嫌吵
  llm_judge_noise: 0.35, // 离线裁判判为噪声
  superseded: 0.85,      // 已被新结论推翻：强制立即沉降 L2_dormant
});

export const DEFAULT_FITNESS_CONFIG = Object.freeze({
  defaultFitness: 0.50,
  baselineFitness: 0.50,
  promoteThreshold: 0.82,
  promoteMinWins: 3,
  l0KeepThreshold: 0.68,
  demoteThreshold: 0.25,
  demoteMissStreak: 3,
  idleGraceMs: 7 * 24 * 60 * 60 * 1000,   // 7 天宽限期内不衰减
  idleHalfLifeMs: 30 * 24 * 60 * 60 * 1000, // 宽限期后按 30 天半衰期温和回落向基线
  dormantMultiplier: 0.20,
});

const SCHEMA_VERSION = 1;

function clamp01(v) {
  const n = Number(v);
  if (!Number.isFinite(n)) return DEFAULT_FITNESS_CONFIG.defaultFitness;
  if (n <= 0) return 0;
  if (n >= 1) return 1;
  return Number(n.toFixed(6));
}

function clampRange(v, min, max, fallback) {
  const n = Number(v);
  if (!Number.isFinite(n)) return fallback;
  if (n < min) return min;
  if (n > max) return max;
  return n;
}

function normalizeId(id) {
  const s = String(id == null ? '' : id).trim();
  if (!s) {
    throw Object.assign(new TypeError('memory id must be a non-empty string'), { code: 'INVALID_INPUT' });
  }
  return s;
}

function normalizeNowMs(nowMs) {
  if (nowMs === undefined || nowMs === null) return Date.now();
  const n = Number(nowMs);
  if (!Number.isFinite(n) || n < 0) return Date.now();
  return Math.trunc(n);
}

function sanitizeMeta(meta) {
  if (!meta || typeof meta !== 'object' || Array.isArray(meta)) return {};
  const out = {};
  for (const [k, v] of Object.entries(meta)) {
    if (v === undefined) continue;
    if (Array.isArray(v)) {
      out[k] = v.map((x) => (typeof x === 'string' ? x : x));
    } else if (v && typeof v === 'object') {
      out[k] = { ...v };
    } else {
      out[k] = v;
    }
  }
  return out;
}

function cloneRecord(rec) {
  return {
    id: rec.id,
    tier: rec.tier,
    fitness: rec.fitness,
    wins: rec.wins,
    penalties: rec.penalties,
    missStreak: rec.missStreak,
    superseded: Boolean(rec.superseded),
    pinnedHardRule: Boolean(rec.pinnedHardRule),
    createdAt: rec.createdAt,
    updatedAt: rec.updatedAt,
    lastRewardAt: rec.lastRewardAt,
    lastPenaltyAt: rec.lastPenaltyAt,
    lastDecayedAt: rec.lastDecayedAt,
    lastSource: rec.lastSource,
    supersedeReason: rec.supersedeReason || null,
    meta: sanitizeMeta(rec.meta),
  };
}

function atomicWriteJsonSync(filePath, payload) {
  const resolved = path.resolve(String(filePath));
  fs.mkdirSync(path.dirname(resolved), { recursive: true });
  const tmpPath = `${resolved}.tmp-${process.pid}-${crypto.randomBytes(4).toString('hex')}`;
  const serialized = JSON.stringify(payload, null, 2) + '\n';
  try {
    fs.writeFileSync(tmpPath, serialized, 'utf8');
    fs.renameSync(tmpPath, resolved);
  } catch (err) {
    try {
      if (fs.existsSync(tmpPath)) fs.unlinkSync(tmpPath);
    } catch { /* ignore cleanup errors */ }
    throw err;
  }
}

// Legacy scores mix human and implicit feedback. Keep explicit governance, neutralize scores.
export function createFitnessRecallView(store, { useLegacyImplicitFitness = false } = {}) {
  if (useLegacyImplicitFitness === true) return store;
  function get(id) {
    const rec = store.get?.(id);
    if (!rec) return null;
    const tier = rec.superseded || (rec.meta?.manualDormant === true && rec.tier === FITNESS_TIERS.L2)
      ? FITNESS_TIERS.L2
      : rec.pinnedHardRule && rec.tier === FITNESS_TIERS.L0 ? FITNESS_TIERS.L0 : FITNESS_TIERS.L1;
    return { ...rec, tier, fitness: 0.5, wins: 0 };
  }
  return {
    get,
    has: (id) => store.has?.(id) ?? get(id) !== null,
    isDormant: (id) => get(id)?.tier === FITNESS_TIERS.L2,
    isL0: (id) => get(id)?.tier === FITNESS_TIERS.L0,
    getFitnessMultiplier: () => 1,
    listL0Promoted: () => (store.listL0Promoted?.() || [])
      .filter((rec) => rec.pinnedHardRule)
      .map((rec) => get(rec.id))
      .sort((a, b) => a.id.localeCompare(b.id)),
  };
}

/**
 * 创建微观记忆适应度自然选择存储引擎。
 *
 * @param {object} [options]
 * @param {string|null} [options.filePath=null] JSON 持久化路径；为空时运行在纯内存模式
 * @param {boolean} [options.autoPersist=true] 每次演化变更后自动原子落盘（仅当 filePath 有效）
 * @param {number} [options.defaultFitness=0.50]
 * @param {number} [options.baselineFitness=0.50]
 * @param {number} [options.promoteThreshold=0.82]
 * @param {number} [options.promoteMinWins=3]
 * @param {number} [options.l0KeepThreshold=0.68]
 * @param {number} [options.demoteThreshold=0.25]
 * @param {number} [options.demoteMissStreak=3]
 * @param {number} [options.idleGraceMs]
 * @param {number} [options.idleHalfLifeMs]
 * @param {number} [options.dormantMultiplier=0.20]
 */
export function createMemoryFitnessStore(options = {}) {
  const cfg = {
    defaultFitness: clamp01(options.defaultFitness ?? DEFAULT_FITNESS_CONFIG.defaultFitness),
    baselineFitness: clamp01(options.baselineFitness ?? DEFAULT_FITNESS_CONFIG.baselineFitness),
    promoteThreshold: clamp01(options.promoteThreshold ?? DEFAULT_FITNESS_CONFIG.promoteThreshold),
    promoteMinWins: Math.max(1, Math.trunc(Number(options.promoteMinWins ?? DEFAULT_FITNESS_CONFIG.promoteMinWins))),
    l0KeepThreshold: clamp01(options.l0KeepThreshold ?? DEFAULT_FITNESS_CONFIG.l0KeepThreshold),
    demoteThreshold: clamp01(options.demoteThreshold ?? DEFAULT_FITNESS_CONFIG.demoteThreshold),
    demoteMissStreak: Math.max(1, Math.trunc(Number(options.demoteMissStreak ?? DEFAULT_FITNESS_CONFIG.demoteMissStreak))),
    idleGraceMs: Math.max(0, Number(options.idleGraceMs ?? DEFAULT_FITNESS_CONFIG.idleGraceMs)),
    idleHalfLifeMs: Math.max(1000, Number(options.idleHalfLifeMs ?? DEFAULT_FITNESS_CONFIG.idleHalfLifeMs)),
    dormantMultiplier: clampRange(options.dormantMultiplier, 0.05, 0.80, DEFAULT_FITNESS_CONFIG.dormantMultiplier),
  };

  const filePath = (typeof options.filePath === 'string' && options.filePath.trim() && options.inMemory !== true)
    ? path.resolve(options.filePath.trim())
    : null;
  const autoPersist = options.autoPersist !== false;

  /** @type {Map<string, object>} */
  const records = new Map();
  /** @type {Set<string>} */
  const l0Ids = new Set();
  /** @type {Set<Function>} */
  const listeners = new Set();
  const outcomeDiagnostics = [];
  function recordOutcomeDiagnostic(id, source, opts) {
    const entry = { id, source, at: normalizeNowMs(opts.nowMs), diagnosticOnly: true };
    outcomeDiagnostics.push(entry);
    if (outcomeDiagnostics.length > 256) outcomeDiagnostics.shift();
    return { ...entry };
  }

  let batchDepth = 0;
  let batchDirty = false;

  function emitChange(event) {
    for (const fn of listeners) {
      try {
        fn(event);
      } catch {
        // 监听器异常不得阻断主状态演化
      }
    }
  }

  function syncL0Membership(rec) {
    if (rec.tier === FITNESS_TIERS.L0 && !rec.superseded) {
      l0Ids.add(rec.id);
    } else {
      l0Ids.delete(rec.id);
    }
  }

  function createFreshRecord(id, nowMs, meta = null, pinnedHardRule = false) {
    return {
      id,
      tier: FITNESS_TIERS.L1,
      fitness: cfg.defaultFitness,
      wins: 0,
      penalties: 0,
      missStreak: 0,
      superseded: false,
      pinnedHardRule: Boolean(pinnedHardRule),
      createdAt: nowMs,
      updatedAt: nowMs,
      lastRewardAt: null,
      lastPenaltyAt: null,
      lastDecayedAt: null,
      lastSource: null,
      supersedeReason: null,
      meta: sanitizeMeta(meta),
    };
  }

  function hydrateRecord(raw) {
    if (!raw || typeof raw !== 'object' || !raw.id) return null;
    const id = String(raw.id).trim();
    if (!id) return null;
    const superseded = Boolean(raw.superseded);
    let tier = VALID_TIERS.includes(raw.tier) ? raw.tier : FITNESS_TIERS.L1;
    if (superseded) tier = FITNESS_TIERS.L2;
    const now = Date.now();
    return {
      id,
      tier,
      fitness: clamp01(raw.fitness ?? cfg.defaultFitness),
      wins: Math.max(0, Math.trunc(Number(raw.wins) || 0)),
      penalties: Math.max(0, Math.trunc(Number(raw.penalties) || 0)),
      missStreak: Math.max(0, Math.trunc(Number(raw.missStreak) || 0)),
      superseded,
      pinnedHardRule: Boolean(raw.pinnedHardRule),
      createdAt: raw.createdAt !== null && raw.createdAt !== undefined && Number.isFinite(Number(raw.createdAt)) ? Math.trunc(Number(raw.createdAt)) : now,
      updatedAt: raw.updatedAt !== null && raw.updatedAt !== undefined && Number.isFinite(Number(raw.updatedAt)) ? Math.trunc(Number(raw.updatedAt)) : now,
      lastRewardAt: raw.lastRewardAt !== null && raw.lastRewardAt !== undefined && Number.isFinite(Number(raw.lastRewardAt)) ? Math.trunc(Number(raw.lastRewardAt)) : null,
      lastPenaltyAt: raw.lastPenaltyAt !== null && raw.lastPenaltyAt !== undefined && Number.isFinite(Number(raw.lastPenaltyAt)) ? Math.trunc(Number(raw.lastPenaltyAt)) : null,
      lastDecayedAt: raw.lastDecayedAt !== null && raw.lastDecayedAt !== undefined && Number.isFinite(Number(raw.lastDecayedAt)) ? Math.trunc(Number(raw.lastDecayedAt)) : null,
      lastSource: raw.lastSource ? String(raw.lastSource) : null,
      supersedeReason: raw.supersedeReason ? String(raw.supersedeReason) : null,
      meta: sanitizeMeta(raw.meta),
    };
  }

  function serializeState() {
    const items = {};
    for (const [id, rec] of records.entries()) {
      items[id] = cloneRecord(rec);
    }
    return {
      schemaVersion: SCHEMA_VERSION,
      updatedAt: new Date().toISOString(),
      config: { ...cfg },
      records: items,
    };
  }

  function flush() {
    if (!filePath) return { persisted: false, reason: 'in-memory' };
    atomicWriteJsonSync(filePath, serializeState());
    return { persisted: true, filePath, count: records.size };
  }

  function reload() {
    records.clear();
    l0Ids.clear();
    if (!filePath || !fs.existsSync(filePath)) {
      return { loaded: false, count: 0 };
    }
    const rawText = fs.readFileSync(filePath, 'utf8');
    if (!rawText.trim()) return { loaded: true, count: 0 };
    const parsed = JSON.parse(rawText);
    const mapObj = parsed && parsed.records && typeof parsed.records === 'object' ? parsed.records : {};
    for (const recRaw of Object.values(mapObj)) {
      const rec = hydrateRecord(recRaw);
      if (!rec) continue;
      records.set(rec.id, rec);
      syncL0Membership(rec);
    }
    return { loaded: true, count: records.size };
  }

  // 启动时若磁盘文件存在，自动加载恢复
  if (filePath && fs.existsSync(filePath)) {
    reload();
  }

  function maybePersist() {
    if (!autoPersist || !filePath) return;
    if (batchDepth > 0) {
      batchDirty = true;
      return;
    }
    flush();
  }

  /**
   * 批量写入事务：期间所有 recordReward / recordPenalty / upsertMeta 仅内存更新，
   * 退出最外层 batch 时若存在改动仅原子落盘 1 次（消灭 2,000 次全量 JSON 重写）。
   */
  function batch(fn) {
    if (typeof fn !== 'function') return undefined;
    batchDepth += 1;
    try {
      return fn();
    } finally {
      batchDepth -= 1;
      if (batchDepth === 0 && batchDirty) {
        batchDirty = false;
        if (autoPersist && filePath) flush();
      }
    }
  }

  /**
   * 附加或更新记忆卡元数据（例如文本、门牌、触发词、是否硬红线），不改变适应度分。
   */
  function upsertMeta(id, meta = {}, opts = {}) {
    const key = normalizeId(id);
    const nowMs = normalizeNowMs(opts.nowMs);
    let rec = records.get(key);
    if (!rec) {
      rec = createFreshRecord(key, nowMs, meta, Boolean(opts.pinnedHardRule));
      records.set(key, rec);
    } else {
      rec.meta = { ...rec.meta, ...sanitizeMeta(meta) };
      if (opts.pinnedHardRule !== undefined) {
        rec.pinnedHardRule = Boolean(opts.pinnedHardRule);
      }
      rec.updatedAt = nowMs;
    }
    syncL0Membership(rec);
    maybePersist();
    emitChange({ type: 'meta', id: key, tier: rec.tier, record: cloneRecord(rec) });
    return cloneRecord(rec);
  }

  /**
   * 正向选择：按指数平滑提升 fitness、累加 wins、清零 missStreak。
   * 当 fitness >= 0.82 && wins >= 3 且未废止时自动晋升至 L0_reflex。
   */
  function recordReward(id, opts = {}) {
    const key = normalizeId(id);
    const source = typeof opts.source === 'string' && opts.source.trim()
      ? opts.source.trim()
      : 'adopted';
    if (opts.diagnosticOnly === true
      || (source === 'cited' && (opts.diagnosticOnly !== false || opts.verifiedHumanAction !== true))) {
      return recordOutcomeDiagnostic(key, source, opts);
    }
    const baseAlpha = Object.prototype.hasOwnProperty.call(REWARD_SOURCES, source)
      ? REWARD_SOURCES[source]
      : 0.20;
    const weight = clampRange(opts.weight, 0.05, 4.0, 1.0);
    const alpha = clampRange(baseAlpha * weight, 0.01, 0.95, baseAlpha);
    const nowMs = normalizeNowMs(opts.nowMs);

    let rec = records.get(key);
    if (!rec) {
      rec = createFreshRecord(key, nowMs, opts.meta, Boolean(opts.pinnedHardRule));
      records.set(key, rec);
    } else {
      if (opts.meta) rec.meta = { ...rec.meta, ...sanitizeMeta(opts.meta) };
      if (opts.pinnedHardRule !== undefined) rec.pinnedHardRule = Boolean(opts.pinnedHardRule);
    }

    const prevTier = rec.tier;
    const prevFitness = rec.fitness;

    // 已被废止的旧事实绝不可借正向奖励回升进 L0_reflex（除非调用方显式传 allowResurrectSuperseded）
    if (rec.superseded && opts.allowResurrectSuperseded !== true) {
      rec.updatedAt = nowMs;
      rec.lastSource = source;
      syncL0Membership(rec);
      maybePersist();
      const snap = cloneRecord(rec);
      return {
        ...snap,
        prevTier,
        prevFitness,
        promoted: false,
        resurrected: false,
        blockedBySuperseded: true,
      };
    }

    if (rec.superseded && opts.allowResurrectSuperseded === true) {
      rec.superseded = false;
      rec.supersedeReason = null;
    }

    // 指数平滑提升：f' = f + alpha * (1 - f)
    rec.fitness = clamp01(rec.fitness + alpha * (1 - rec.fitness));
    rec.wins += 1;
    rec.missStreak = 0;
    rec.lastRewardAt = nowMs;
    rec.updatedAt = nowMs;
    rec.lastSource = source;

    let promoted = false;
    let resurrected = false;

    // 若原在 L2_dormant 且非废止，分数回到安全线之上先复苏至 L1_active
    if (rec.tier === FITNESS_TIERS.L2 && rec.fitness >= cfg.demoteThreshold) {
      rec.tier = FITNESS_TIERS.L1;
      resurrected = true;
    }

    // 晋升至 L0_reflex 条件：仅当显式人工置顶（pinnedHardRule）或显式允许自动晋升（allowAutoPromoteL0 === true）
    const canAutoPromote = Boolean(rec.pinnedHardRule || opts.allowAutoPromoteL0 === true || options.allowAutoPromoteL0 === true);
    if (!rec.superseded && canAutoPromote && rec.fitness >= cfg.promoteThreshold && rec.wins >= cfg.promoteMinWins) {
      if (rec.tier !== FITNESS_TIERS.L0) promoted = true;
      rec.tier = FITNESS_TIERS.L0;
    }

    syncL0Membership(rec);
    maybePersist();

    const snap = cloneRecord(rec);
    emitChange({
      type: 'reward',
      id: key,
      source,
      prevTier,
      tier: rec.tier,
      promoted,
      resurrected,
      record: snap,
    });

    return {
      ...snap,
      prevTier,
      prevFitness,
      promoted,
      resurrected,
      blockedBySuperseded: false,
    };
  }

  /**
   * 负向淘汰：按惩罚系数衰减 fitness、累加 missStreak。
   * 当 source === 'superseded' 或 fitness < 0.25 或 missStreak >= 3 时自动沉降回 L2_dormant
   * （若原在 L0_reflex 立即降级移出脊髓反射表；绝不物理删除原始记忆）。
   */
  function recordPenalty(id, opts = {}) {
    const key = normalizeId(id);
    const source = typeof opts.source === 'string' && opts.source.trim()
      ? opts.source.trim()
      : 'ignored';
    if (opts.diagnosticOnly === true
      || (source === 'ignored' && (opts.diagnosticOnly !== false || opts.verifiedHumanAction !== true))) {
      return recordOutcomeDiagnostic(key, source, opts);
    }
    const baseBeta = Object.prototype.hasOwnProperty.call(PENALTY_SOURCES, source)
      ? PENALTY_SOURCES[source]
      : 0.25;
    const weight = clampRange(opts.weight, 0.05, 4.0, 1.0);
    const beta = clampRange(baseBeta * weight, 0.01, 0.98, baseBeta);
    const nowMs = normalizeNowMs(opts.nowMs);

    let rec = records.get(key);
    if (!rec) {
      rec = createFreshRecord(key, nowMs, opts.meta, Boolean(opts.pinnedHardRule));
      records.set(key, rec);
    } else if (opts.meta) {
      rec.meta = { ...rec.meta, ...sanitizeMeta(opts.meta) };
    }

    const prevTier = rec.tier;
    const prevFitness = rec.fitness;

    rec.penalties += 1;
    rec.missStreak += 1;
    rec.lastPenaltyAt = nowMs;
    rec.updatedAt = nowMs;
    rec.lastSource = source;

    let demoted = false;
    let removedFromL0 = false;

    if (source === 'superseded') {
      rec.superseded = true;
      rec.supersedeReason = opts.reason ? String(opts.reason) : rec.supersedeReason;
      rec.fitness = clamp01(Math.min(rec.fitness * (1 - beta), 0.10));
      if (rec.tier === FITNESS_TIERS.L0) removedFromL0 = true;
      if (rec.tier !== FITNESS_TIERS.L2) demoted = true;
      rec.tier = FITNESS_TIERS.L2;
    } else {
      rec.fitness = clamp01(rec.fitness * (1 - beta));
      // v3.2.0 校准：在线 'ignored'（未引用）仅温和调权，不再 3 次未引用即封杀沉降 L2_dormant；
      // 仅人工显式 dismissed / 离线裁判噪声 / force=true / allowAutoDormantOnIgnored=true 可沉降 L2_dormant。
      const allowDormantForSource = source !== 'ignored'
        || opts.force === true
        || opts.allowAutoDormantOnIgnored === true
        || options.allowAutoDormantOnIgnored === true;
      const shouldDormant = allowDormantForSource
        && (rec.fitness < cfg.demoteThreshold || rec.missStreak >= cfg.demoteMissStreak);
      if (shouldDormant && (!rec.pinnedHardRule || opts.force === true)) {
        if (rec.tier === FITNESS_TIERS.L0) removedFromL0 = true;
        if (rec.tier !== FITNESS_TIERS.L2) demoted = true;
        rec.tier = FITNESS_TIERS.L2;
      } else if (rec.tier === FITNESS_TIERS.L0 && rec.fitness < cfg.l0KeepThreshold && (!rec.pinnedHardRule || opts.force === true)) {
        rec.tier = FITNESS_TIERS.L1;
        removedFromL0 = true;
        demoted = true;
      }
    }

    syncL0Membership(rec);
    maybePersist();

    const snap = cloneRecord(rec);
    emitChange({
      type: 'penalty',
      id: key,
      source,
      prevTier,
      tier: rec.tier,
      demoted,
      removedFromL0,
      record: snap,
    });

    return {
      ...snap,
      prevTier,
      prevFitness,
      demoted,
      removedFromL0,
    };
  }

  /**
   * 周期性温和时间衰减：长期未被命中且非硬红线的条目温和回落向基线（0.50），
   * 防止远古陈旧卡永远霸占 L0_reflex。已沉降 L2_dormant 条目保持安静不自动吵人。
   */
  function applyIdleDecay(nowMsInput = Date.now(), opts = {}) {
    const nowMs = normalizeNowMs(nowMsInput);
    const graceMs = Math.max(0, Number(opts.idleGraceMs ?? cfg.idleGraceMs));
    const halfLifeMs = Math.max(1000, Number(opts.idleHalfLifeMs ?? cfg.idleHalfLifeMs));
    const baseline = clamp01(opts.baselineFitness ?? cfg.baselineFitness);

    let scanned = 0;
    let decayed = 0;
    let demotedFromL0 = 0;
    let changed = false;

    for (const rec of records.values()) {
      scanned += 1;
      if (rec.pinnedHardRule || rec.superseded) continue;
      if (rec.tier === FITNESS_TIERS.L2) continue;

      const lastActive = Math.max(
        rec.lastRewardAt || 0,
        rec.createdAt || 0,
      );
      const idleMs = nowMs - lastActive;
      if (idleMs <= graceMs) continue;

      // 只让高于基线的适应度温和回落向基线，避免误伤正常基线活跃卡
      if (rec.fitness <= baseline + 1e-6) continue;

      const decayWindowStart = rec.lastDecayedAt
        ? Math.max(rec.lastDecayedAt, lastActive + graceMs)
        : (lastActive + graceMs);
      const effectiveDelta = Math.max(0, nowMs - decayWindowStart);
      if (effectiveDelta <= 0) continue;

      const factor = Math.pow(0.5, effectiveDelta / halfLifeMs);
      const nextFitness = clamp01(baseline + (rec.fitness - baseline) * factor);
      if (Math.abs(nextFitness - rec.fitness) < 1e-6) continue;

      const prevTier = rec.tier;
      rec.fitness = nextFitness;
      rec.lastDecayedAt = nowMs;
      rec.updatedAt = nowMs;
      decayed += 1;
      changed = true;

      if (rec.tier === FITNESS_TIERS.L0 && rec.fitness < cfg.l0KeepThreshold) {
        rec.tier = FITNESS_TIERS.L1;
        demotedFromL0 += 1;
        syncL0Membership(rec);
        emitChange({
          type: 'decay_demote',
          id: rec.id,
          prevTier,
          tier: rec.tier,
          record: cloneRecord(rec),
        });
      }
    }

    if (changed) {
      maybePersist();
    }

    return {
      ok: true,
      nowMs,
      scanned,
      decayed,
      demotedFromL0,
    };
  }

  function get(id) {
    const key = String(id == null ? '' : id).trim();
    if (!key) return null;
    const rec = records.get(key);
    return rec ? cloneRecord(rec) : null;
  }

  function has(id) {
    const key = String(id == null ? '' : id).trim();
    return Boolean(key && records.has(key));
  }

  function isDormant(id) {
    const key = String(id == null ? '' : id).trim();
    if (!key) return false;
    const rec = records.get(key);
    return Boolean(rec && rec.tier === FITNESS_TIERS.L2);
  }

  function isL0(id) {
    const key = String(id == null ? '' : id).trim();
    return Boolean(key && l0Ids.has(key));
  }

  /**
   * 获取温和适应度乘数（v3.2.0 校准）：
   *   - 未记录条目：1.0
   *   - L2_dormant：cfg.dormantMultiplier（默认 0.20；L1 会直接过滤，L2 深潜可回捞）
   *   - L1_active / L0_reflex：1.0 + (fitness - 0.5) * 0.24 ∈ [0.88, 1.12]
   */
  function getFitnessMultiplier(id) {
    const key = String(id == null ? '' : id).trim();
    if (!key) return 1.0;
    const rec = records.get(key);
    if (!rec) return 1.0;
    if (rec.tier === FITNESS_TIERS.L2 || rec.superseded) {
      return cfg.dormantMultiplier;
    }
    const base = 1.0 + (rec.fitness - 0.5) * 0.24;
    return Number(Math.max(0.88, Math.min(1.12, base)).toFixed(4));
  }

  function listL0Promoted() {
    const out = [];
    for (const id of l0Ids) {
      const rec = records.get(id);
      if (!rec || rec.tier !== FITNESS_TIERS.L0 || rec.superseded) continue;
      out.push(cloneRecord(rec));
    }
    out.sort((a, b) => {
      if (b.fitness !== a.fitness) return b.fitness - a.fitness;
      if (b.wins !== a.wins) return b.wins - a.wins;
      return a.id.localeCompare(b.id);
    });
    return out;
  }

  function listByTier(tier) {
    const out = [];
    for (const rec of records.values()) {
      if (rec.tier === tier) out.push(cloneRecord(rec));
    }
    out.sort((a, b) => b.fitness - a.fitness || a.id.localeCompare(b.id));
    return out;
  }

  function getTierStats() {
    let l0 = 0;
    let l1 = 0;
    let l2 = 0;
    let superseded = 0;
    let pinnedHardRules = 0;
    let fitnessSum = 0;

    for (const rec of records.values()) {
      if (rec.tier === FITNESS_TIERS.L0) l0 += 1;
      else if (rec.tier === FITNESS_TIERS.L2) l2 += 1;
      else l1 += 1;
      if (rec.superseded) superseded += 1;
      if (rec.pinnedHardRule) pinnedHardRules += 1;
      fitnessSum += rec.fitness;
    }

    const total = records.size;
    return {
      total,
      L0_reflex: l0,
      L1_active: l1,
      L2_dormant: l2,
      superseded,
      pinnedHardRules,
      avgFitness: total > 0 ? Number((fitnessSum / total).toFixed(4)) : cfg.defaultFitness,
    };
  }

  function onChange(listener) {
    if (typeof listener !== 'function') return () => {};
    listeners.add(listener);
    return () => listeners.delete(listener);
  }

  return {
    config: Object.freeze({ ...cfg }),
    filePath,
    get,
    has,
    upsertMeta,
    recordReward,
    recordPenalty,
    applyIdleDecay,
    getTierStats,
    listL0Promoted,
    listByTier,
    isDormant,
    isL0,
    getFitnessMultiplier,
    flush,
    save: flush,
    batch,
    reload,
    onChange,
    getOutcomeDiagnostics: () => outcomeDiagnostics.map((entry) => ({ ...entry })),
    snapshot: serializeState,
  };
}

export default {
  FITNESS_TIERS,
  VALID_TIERS,
  REWARD_SOURCES,
  PENALTY_SOURCES,
  DEFAULT_FITNESS_CONFIG,
  createMemoryFitnessStore,
};
