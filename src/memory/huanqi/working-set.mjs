// src/memory/huanqi/working-set.mjs —— 换气 v3.0 热/温/冷三层虚拟内存管理与 ECHO 双向契约
// ============================================================================
// 核心理念：
//   换气不是「有损遗忘」，而是「热工作集 (RAM) ⇄ 温指针骨架 (Swap/PageTable) ⇄ ECHO 冷全忆 (Disk)」的无损换页。
//   1. 三层肺活量精准拆解（供桌面端/Web 端三段色进度条 + KV Cache 护盾实时可视化）；
//   2. Cache-Aware 守门决策：严禁在净省不足或仅靠 Stage 1 遮蔽已泄压时触发整段检查点重写（护住前缀缓存）；
//   3. 换气 × ECHO 双向契约：记录被换出的门牌 pagedOutPtrs 与高惊奇度 Pinned Working State 锚点，
//      既避免 ECHO 把热窗里已有的内容重复灌入，又能把刚换出又被提起的内容精准回页。

import { FRAME } from '../../session/frame.mjs';
import {
  createPtrResolutionRecord,
  computePtrContentHash,
} from '../../vctx/corpus-ptr.mjs';
import { createTurnBudgetGeneration } from '../../vctx/budget-arbiter.mjs';

export const DEFAULT_EPOCH_GATE_CONFIG = Object.freeze({
  minNetSaveTokens: 2000,
  minNetSaveRatio: 0.12,
  minStepCooldown: 3,
  minHistoryGrowthForEarlyCompact: 8000,
  maxPagedOutPtrsPerSession: 240,
});

export const SCHMITT_STATES = Object.freeze({
  HOT: 'HOT',
  COLD: 'COLD',
  PENDING: 'PENDING',
});

export const DEFAULT_SCHMITT_CONFIG = Object.freeze({
  thetaOn: 0.65,
  thetaOff: 0.35,
  minDwellTurns: 2,
  consecutiveColdTurns: 2,
  pendingConfirmTurns: 0,
});

function toFiniteNumber(val, fallback = 0) {
  const n = Number(val);
  return Number.isFinite(n) ? n : fallback;
}

function sanitizeVector(vec, targetDim = null) {
  if (!vec || (typeof vec.length !== 'number') || vec.length === 0) return [];
  const dim = targetDim != null ? targetDim : vec.length;
  const out = new Float64Array(dim);
  const copyLen = Math.min(dim, vec.length);
  for (let i = 0; i < copyLen; i += 1) {
    const v = Number(vec[i]);
    out[i] = Number.isFinite(v) ? v : 0;
  }
  return out;
}

function vecDot(a, b) {
  let s = 0;
  for (let i = 0; i < a.length; i += 1) s += a[i] * b[i];
  return s;
}

function vecNorm(a) {
  return Math.sqrt(Math.max(0, vecDot(a, a)));
}

/**
 * 工作集主题子空间下的查询条件化新颖度（蓝图 §4）：
 *   nu(q | H) = || q_hat - Pi_{Q_H} q_hat ||_2 in [0, 1]
 *   其中 Q_H 由热话题向量组 via 带二次重正交化的 Modified Gram-Schmidt 构造；
 *   无有效热话题向量时返回 1.0，全流程输入安全校验保证零 NaN。
 */
export function computeWorkingSetNovelty(queryVec, hotTopicVecs = []) {
  const qRaw = sanitizeVector(queryVec);
  const hasHotInput = Array.isArray(hotTopicVecs) && hotTopicVecs.length > 0;
  if (qRaw.length === 0) {
    return hasHotInput ? 0 : 1.0;
  }
  const qNorm = vecNorm(qRaw);
  if (!(qNorm > 1e-12)) {
    return hasHotInput ? 0 : 1.0;
  }

  const dim = qRaw.length;
  const qUnit = new Float64Array(dim);
  for (let i = 0; i < dim; i += 1) qUnit[i] = qRaw[i] / qNorm;

  if (!hasHotInput) return 1.0;

  // Modified Gram-Schmidt（两轮重正交化，抑制近共线热话题漂移）
  const basis = [];
  for (const rawTopic of hotTopicVecs) {
    if (basis.length >= dim) break;
    const v = sanitizeVector(rawTopic, dim);
    if (v.length === 0) continue;
    const initNorm = vecNorm(v);
    if (!(initNorm > 1e-12)) continue;

    for (let pass = 0; pass < 2; pass += 1) {
      for (const u of basis) {
        const proj = vecDot(u, v);
        for (let i = 0; i < dim; i += 1) v[i] -= proj * u[i];
      }
    }
    const remNorm = vecNorm(v);
    if (remNorm > 1e-10 * initNorm && remNorm > 1e-12) {
      for (let i = 0; i < dim; i += 1) v[i] /= remNorm;
      basis.push(v);
    }
  }

  if (basis.length === 0) return 1.0;

  // 正交投影残差 r = qUnit - sum_k <u_k, qUnit> u_k
  const residual = new Float64Array(qUnit);
  for (let pass = 0; pass < 2; pass += 1) {
    for (const u of basis) {
      const proj = vecDot(u, residual);
      for (let i = 0; i < dim; i += 1) residual[i] -= proj * u[i];
    }
  }

  const rawNovelty = vecNorm(residual);
  if (!Number.isFinite(rawNovelty)) return 0;
  if (rawNovelty <= 1e-12) return 0;
  if (rawNovelty >= 1) return 1;
  return rawNovelty;
}

/**
 * 工作集条件化冷页效用函数（蓝图 §4）：
 *   U(p | q, H) = (deltaF_cov + lambda * nu(q | H) * I(p; q) + mu * surprise(p)) / max(1, c_p)
 *   显式支持 bypassPenalty: true（硬约束 / 冲突证据 / 用户显式点名门牌绕过已覆盖降权，
 *   即无视低新颖度与覆盖折扣，恢复完整主题增益）。
 */
export function computeConditionalColdPageUtility({
  deltaCoverage = 0,
  novelty = 1,
  mutualInfoProxy = 0,
  surprise = 0,
  tokenCost = 1,
  lambda = 0.35,
  mu = 0.25,
  bypassPenalty = false,
  coverageDiscount = 1,
  rawDeltaCoverage = null,
} = {}) {
  const safeCost = Math.max(1, toFiniteNumber(tokenCost, 1));
  const safeLambda = Math.max(0, toFiniteNumber(lambda, 0.35));
  const safeMu = Math.max(0, toFiniteNumber(mu, 0.25));
  const safeMI = Math.max(0, toFiniteNumber(mutualInfoProxy, 0));
  const safeSurprise = Math.max(0, toFiniteNumber(surprise, 0));
  const clampedNovelty = Math.max(0, Math.min(1, toFiniteNumber(novelty, 1)));
  const safeDiscount = Math.max(0, Math.min(1, toFiniteNumber(coverageDiscount, 1)));

  let effectiveDeltaCov = toFiniteNumber(deltaCoverage, 0);
  let effectiveNovelty = clampedNovelty;

  if (bypassPenalty === true) {
    effectiveNovelty = 1.0;
    const rawCov = rawDeltaCoverage !== null && rawDeltaCoverage !== undefined
      ? toFiniteNumber(rawDeltaCoverage, effectiveDeltaCov)
      : effectiveDeltaCov;
    effectiveDeltaCov = Math.max(0, effectiveDeltaCov, rawCov);
  } else {
    effectiveDeltaCov *= safeDiscount;
  }

  const numerator = effectiveDeltaCov
    + safeLambda * effectiveNovelty * safeMI
    + safeMu * safeSurprise;
  const utility = numerator / safeCost;
  return Number.isFinite(utility) ? utility : 0;
}

/**
 * Schmitt Trigger 双阈值滞回控制器（蓝图 §4）：
 *   - 强制不变量 thetaOn > thetaOff（非法参数立即抛 RangeError）；
 *   - 对每个门牌或原子组（groupKey）维护 HOT / COLD / PENDING 三态、
 *     驻留轮数 dwellTurns、连续低温轮数 coldStreak 与翻转次数 flipCount；
 *   - COLD -> PENDING/HOT：仅当 utility >= thetaOn 或 isHardOrConflict 时触发换入；
 *   - HOT -> COLD：仅当 !isHardOrConflict 且 dwellTurns >= minDwellTurns 且连续
 *     consecutiveColdTurns 轮 utility <= thetaOff 才允许换出；
 *   - 在临界中点叠加幅度 epsilon < (thetaOn - thetaOff) / 2 的有界噪声，翻转次数严格为 0。
 */
export function createSchmittHysteresisController({
  thetaOn = DEFAULT_SCHMITT_CONFIG.thetaOn,
  thetaOff = DEFAULT_SCHMITT_CONFIG.thetaOff,
  minDwellTurns = DEFAULT_SCHMITT_CONFIG.minDwellTurns,
  consecutiveColdTurns = DEFAULT_SCHMITT_CONFIG.consecutiveColdTurns,
  pendingConfirmTurns = DEFAULT_SCHMITT_CONFIG.pendingConfirmTurns,
} = {}) {
  const on = Number(thetaOn);
  const off = Number(thetaOff);
  if (!Number.isFinite(on) || !Number.isFinite(off)) {
    throw new RangeError('Schmitt thresholds thetaOn and thetaOff must be finite numbers');
  }
  if (!(on > off)) {
    throw new RangeError(`Schmitt invariant violated: thetaOn (${on}) must be strictly greater than thetaOff (${off})`);
  }

  const minDwell = Number(minDwellTurns);
  if (!Number.isInteger(minDwell) || minDwell < 0) {
    throw new RangeError(`minDwellTurns must be a non-negative integer, got ${minDwellTurns}`);
  }

  const coldNeeded = Number(consecutiveColdTurns);
  if (!Number.isInteger(coldNeeded) || coldNeeded < 1) {
    throw new RangeError(`consecutiveColdTurns must be a positive integer, got ${consecutiveColdTurns}`);
  }

  const pendingNeeded = Number(pendingConfirmTurns);
  if (!Number.isInteger(pendingNeeded) || pendingNeeded < 0) {
    throw new RangeError(`pendingConfirmTurns must be a non-negative integer, got ${pendingConfirmTurns}`);
  }

  const entries = new Map();

  function normalizeKey(key) {
    const k = String(key ?? '').trim();
    if (!k) throw new RangeError('Schmitt controller key must be a non-empty string');
    return k;
  }

  function ensureEntry(key, initialState = SCHMITT_STATES.COLD) {
    const k = normalizeKey(key);
    let rec = entries.get(k);
    if (!rec) {
      rec = {
        key: k,
        state: initialState,
        dwellTurns: initialState === SCHMITT_STATES.HOT ? 1 : 0,
        coldStreak: 0,
        pendingStreak: 0,
        flipCount: 0,
        lastTurnIndex: null,
        lastUtility: null,
        isHardOrConflict: false,
      };
      entries.set(k, rec);
    }
    return rec;
  }

  function seedState(key, state = SCHMITT_STATES.HOT, { dwellTurns = 1, isHardOrConflict = false } = {}) {
    if (state !== SCHMITT_STATES.HOT && state !== SCHMITT_STATES.COLD && state !== SCHMITT_STATES.PENDING) {
      throw new RangeError(`Invalid Schmitt state: ${state}`);
    }
    const k = normalizeKey(key);
    const safeDwell = state === SCHMITT_STATES.HOT
      ? Math.max(0, Math.floor(toFiniteNumber(dwellTurns, 1)))
      : 0;
    const rec = {
      key: k,
      state,
      dwellTurns: safeDwell,
      coldStreak: 0,
      pendingStreak: state === SCHMITT_STATES.PENDING ? 1 : 0,
      flipCount: 0,
      lastTurnIndex: null,
      lastUtility: null,
      isHardOrConflict: Boolean(isHardOrConflict),
    };
    entries.set(k, rec);
    return { ...rec };
  }

  function commitPending(key, { turnIndex = null } = {}) {
    const k = normalizeKey(key);
    const rec = entries.get(k);
    if (!rec || rec.state !== SCHMITT_STATES.PENDING) {
      return {
        committed: false,
        key: k,
        state: rec ? rec.state : SCHMITT_STATES.COLD,
        flipCount: rec ? rec.flipCount : 0,
      };
    }
    rec.state = SCHMITT_STATES.HOT;
    rec.dwellTurns = 1;
    rec.coldStreak = 0;
    rec.pendingStreak = 0;
    rec.flipCount += 1;
    if (turnIndex !== null && turnIndex !== undefined) rec.lastTurnIndex = turnIndex;
    return {
      committed: true,
      key: k,
      state: rec.state,
      dwellTurns: rec.dwellTurns,
      flipCount: rec.flipCount,
    };
  }

  function abortPending(key, { turnIndex = null } = {}) {
    const k = normalizeKey(key);
    const rec = entries.get(k);
    if (!rec || rec.state !== SCHMITT_STATES.PENDING) {
      return {
        aborted: false,
        key: k,
        state: rec ? rec.state : SCHMITT_STATES.COLD,
        flipCount: rec ? rec.flipCount : 0,
      };
    }
    rec.state = SCHMITT_STATES.COLD;
    rec.dwellTurns = 0;
    rec.coldStreak = 0;
    rec.pendingStreak = 0;
    if (turnIndex !== null && turnIndex !== undefined) rec.lastTurnIndex = turnIndex;
    return {
      aborted: true,
      key: k,
      state: rec.state,
      flipCount: rec.flipCount,
    };
  }

  function evaluateTransition(key, utility, {
    turnIndex = null,
    isHardOrConflict = false,
    stageOnly = false,
  } = {}) {
    const rec = ensureEntry(key, SCHMITT_STATES.COLD);
    const u = toFiniteNumber(utility, 0);
    const hard = Boolean(isHardOrConflict);
    const prevState = rec.state;
    let action = 'hold';
    let reason = 'within_hysteresis_band';
    let flipped = false;

    rec.lastUtility = u;
    rec.isHardOrConflict = hard;
    if (turnIndex !== null && turnIndex !== undefined) {
      rec.lastTurnIndex = turnIndex;
    }

    if (prevState === SCHMITT_STATES.COLD) {
      rec.coldStreak = u <= off ? rec.coldStreak + 1 : 0;
      if (hard) {
        rec.state = SCHMITT_STATES.HOT;
        rec.dwellTurns = 1;
        rec.coldStreak = 0;
        rec.pendingStreak = 0;
        rec.flipCount += 1;
        flipped = true;
        action = 'page_in';
        reason = 'hard_or_conflict_forced_page_in';
      } else if (u >= on) {
        if (stageOnly || pendingNeeded > 0) {
          rec.state = SCHMITT_STATES.PENDING;
          rec.pendingStreak = 1;
          rec.coldStreak = 0;
          action = 'stage_page_in';
          reason = stageOnly ? 'staged_pending_settlement' : 'pending_confirmation';
        } else {
          rec.state = SCHMITT_STATES.HOT;
          rec.dwellTurns = 1;
          rec.coldStreak = 0;
          rec.pendingStreak = 0;
          rec.flipCount += 1;
          flipped = true;
          action = 'page_in';
          reason = 'crossed_theta_on';
        }
      } else {
        reason = u <= off ? 'stay_cold_below_theta_off' : 'stay_cold_in_deadband';
      }
    } else if (prevState === SCHMITT_STATES.PENDING) {
      if (hard) {
        rec.state = SCHMITT_STATES.HOT;
        rec.dwellTurns = 1;
        rec.coldStreak = 0;
        rec.pendingStreak = 0;
        rec.flipCount += 1;
        flipped = true;
        action = 'page_in';
        reason = 'hard_or_conflict_promoted_from_pending';
      } else if (u <= off) {
        rec.state = SCHMITT_STATES.COLD;
        rec.dwellTurns = 0;
        rec.pendingStreak = 0;
        rec.coldStreak = 1;
        action = 'cancel_pending';
        reason = 'dropped_below_theta_off_while_pending';
      } else if (u >= on) {
        rec.pendingStreak += 1;
        if (!stageOnly && rec.pendingStreak > pendingNeeded) {
          rec.state = SCHMITT_STATES.HOT;
          rec.dwellTurns = 1;
          rec.coldStreak = 0;
          rec.pendingStreak = 0;
          rec.flipCount += 1;
          flipped = true;
          action = 'page_in';
          reason = 'pending_confirmed_page_in';
        } else {
          action = 'hold_pending';
          reason = 'pending_awaiting_confirm_or_commit';
        }
      } else {
        // 死区内保持 PENDING 不抖动
        action = 'hold_pending';
        reason = 'pending_in_deadband';
      }
    } else {
      // prevState === HOT
      if (hard) {
        rec.coldStreak = 0;
        rec.dwellTurns += 1;
        action = 'hold_hot';
        reason = 'hard_or_conflict_pinned';
      } else if (u <= off) {
        rec.coldStreak += 1;
        if (rec.dwellTurns >= minDwell && rec.coldStreak >= coldNeeded) {
          rec.state = SCHMITT_STATES.COLD;
          rec.dwellTurns = 0;
          rec.coldStreak = 0;
          rec.pendingStreak = 0;
          rec.flipCount += 1;
          flipped = true;
          action = 'page_out';
          reason = 'dwell_and_cold_streak_satisfied';
        } else {
          rec.dwellTurns += 1;
          action = 'hold_hot';
          reason = rec.dwellTurns - 1 < minDwell
            ? 'min_dwell_guard_active'
            : 'awaiting_consecutive_cold_turns';
        }
      } else {
        rec.coldStreak = 0;
        rec.dwellTurns += 1;
        action = 'hold_hot';
        reason = u >= on ? 'stay_hot_above_theta_on' : 'stay_hot_in_deadband';
      }
    }

    return {
      key: rec.key,
      prevState,
      state: rec.state,
      action,
      reason,
      flipped,
      utility: u,
      dwellTurns: rec.dwellTurns,
      coldStreak: rec.coldStreak,
      pendingStreak: rec.pendingStreak,
      flipCount: rec.flipCount,
      turnIndex: rec.lastTurnIndex,
      isHardOrConflict: rec.isHardOrConflict,
    };
  }

  function getState(key) {
    const rec = entries.get(String(key ?? '').trim());
    return rec ? { ...rec } : null;
  }

  function getSummary() {
    let hotCount = 0;
    let coldCount = 0;
    let pendingCount = 0;
    let totalFlipCount = 0;
    const flipsByKey = {};
    for (const rec of entries.values()) {
      if (rec.state === SCHMITT_STATES.HOT) hotCount += 1;
      else if (rec.state === SCHMITT_STATES.PENDING) pendingCount += 1;
      else coldCount += 1;
      totalFlipCount += rec.flipCount;
      if (rec.flipCount > 0) flipsByKey[rec.key] = rec.flipCount;
    }
    return {
      config: {
        thetaOn: on,
        thetaOff: off,
        hysteresisMargin: Number((on - off).toFixed(6)),
        minDwellTurns: minDwell,
        consecutiveColdTurns: coldNeeded,
        pendingConfirmTurns: pendingNeeded,
      },
      totalKeys: entries.size,
      hotCount,
      coldCount,
      pendingCount,
      totalFlipCount,
      flipsByKey,
    };
  }

  function reset() {
    entries.clear();
  }

  return {
    config: Object.freeze({
      thetaOn: on,
      thetaOff: off,
      minDwellTurns: minDwell,
      consecutiveColdTurns: coldNeeded,
      pendingConfirmTurns: pendingNeeded,
    }),
    seedState,
    evaluateTransition,
    commitPending,
    abortPending,
    getState,
    getSummary,
    reset,
  };
}

/**
 * 批量评估候选门牌 / 原子组的 Schmitt 滞回换页决策，并与工作集追踪指标平滑衔接。
 */
export function evaluateSchmittPaging(controller, candidates = [], {
  turnIndex = null,
  stageOnly = false,
  novelty = null,
  queryVec = null,
  hotTopicVecs = null,
  utilityOptions = {},
  registry = null,
  sessionId = null,
} = {}) {
  if (!controller || typeof controller.evaluateTransition !== 'function') {
    throw new TypeError('evaluateSchmittPaging requires a valid Schmitt hysteresis controller');
  }

  const resolvedNovelty = novelty !== null && novelty !== undefined
    ? Math.max(0, Math.min(1, toFiniteNumber(novelty, 1)))
    : (queryVec ? computeWorkingSetNovelty(queryVec, hotTopicVecs || []) : 1.0);

  const decisions = [];
  const pageIn = [];
  const pending = [];
  const pageOut = [];
  const retainedHot = [];
  const retainedCold = [];

  for (const item of Array.isArray(candidates) ? candidates : []) {
    if (!item || typeof item !== 'object') continue;
    const key = String(item.groupKey ?? item.key ?? item.ptr ?? '').trim();
    if (!key) continue;

    const isHardOrConflict = Boolean(
      item.isHardOrConflict || item.isHardConstraint || item.isConflict || item.bypassPenalty,
    );
    const utility = item.utility !== undefined && item.utility !== null
      ? toFiniteNumber(item.utility, 0)
      : computeConditionalColdPageUtility({
        ...utilityOptions,
        deltaCoverage: item.deltaCoverage ?? 0,
        novelty: item.novelty ?? resolvedNovelty,
        mutualInfoProxy: item.mutualInfoProxy ?? 0,
        surprise: item.surprise ?? 0,
        tokenCost: item.tokenCost ?? item.tokens ?? 1,
        bypassPenalty: Boolean(item.bypassPenalty || isHardOrConflict),
        coverageDiscount: item.coverageDiscount ?? 1,
        rawDeltaCoverage: item.rawDeltaCoverage ?? null,
      });

    const decision = controller.evaluateTransition(key, utility, {
      turnIndex,
      isHardOrConflict,
      stageOnly: Boolean(item.stageOnly ?? stageOnly),
    });
    const enriched = {
      ...decision,
      ptrs: Array.isArray(item.ptrs) ? item.ptrs.slice() : (item.ptr ? [item.ptr] : [key]),
      groupKey: key,
    };
    decisions.push(enriched);

    if (decision.action === 'page_in') pageIn.push(enriched);
    else if (decision.state === SCHMITT_STATES.PENDING) pending.push(enriched);
    else if (decision.action === 'page_out') pageOut.push(enriched);
    else if (decision.state === SCHMITT_STATES.HOT) retainedHot.push(enriched);
    else retainedCold.push(enriched);
  }

  const hysteresisSummary = controller.getSummary();
  const thrashDiagnostics = (registry && typeof registry.getThrashDiagnostics === 'function' && sessionId)
    ? registry.getThrashDiagnostics(sessionId)
    : null;

  return {
    novelty: resolvedNovelty,
    decisions,
    pageIn,
    pending,
    pageOut,
    retainedHot,
    retainedCold,
    summary: {
      ...hysteresisSummary,
      pageInCount: pageIn.length,
      pageOutCount: pageOut.length,
      pendingTransitionCount: pending.length,
    },
    metrics: thrashDiagnostics
      ? {
        r_cold: thrashDiagnostics.r_cold,
        r_repage: thrashDiagnostics.r_repage,
        ptrFlipCount: thrashDiagnostics.ptrFlipCount,
        hysteresisFlipCount: hysteresisSummary.totalFlipCount,
      }
      : {
        r_cold: 0,
        r_repage: 0,
        ptrFlipCount: 0,
        hysteresisFlipCount: hysteresisSummary.totalFlipCount,
      },
  };
}

/**
 * 将 prepareHarnessContext 产出的槽位与折卷指标统一计算为 v3.0 三层虚拟内存水位对象。
 */
export function computeWorkingSetBreakdown({
  slotTokens = {},
  totalTokens = 0,
  budgetTokens = 0,
  foldedTools = {},
  stepMasked = {},
  cacheHitRatio = null,
} = {}) {
  const prefixLockedTokens = Math.max(
    0,
    (Number(slotTokens.persona) || 0)
      + (Number(slotTokens.manual) || 0)
      + (Number(slotTokens.index) || 0),
  );
  const rawHistoryTokens = Math.max(0, (Number(slotTokens.history) || 0) + (Number(slotTokens.input) || 0));
  const materialTokens = Math.max(0, Number(slotTokens.material) || 0);

  // 温指针骨架占用的真实 token（估算：每条折卷/步级遮蔽胶囊平均 ~65 tokens）
  const turnFoldedCount = Number(foldedTools.count) || 0;
  const stepMaskedCount = Number(stepMasked.count) || 0;
  const totalPointerBlocks = Math.max(turnFoldedCount, stepMaskedCount);
  const warmPointerTokens = Math.min(rawHistoryTokens, totalPointerBlocks * 65);
  const hotWorkingTokens = Math.max(0, rawHistoryTokens - warmPointerTokens + materialTokens);

  const savedByTurnFoldTokens = Number(foldedTools.savedTokens) || 0;
  const savedByStepMaskTokens = Number(stepMasked.savedTokens) || 0;
  const savedByPointersTokens = Math.max(savedByTurnFoldTokens, savedByStepMaskTokens);

  const safeBudget = Math.max(1, Number(budgetTokens) || 1);
  const safeTotal = Math.max(0, Number(totalTokens) || (prefixLockedTokens + hotWorkingTokens + warmPointerTokens));

  return {
    version: 'huanqi-vm/3.0',
    budgetTokens: safeBudget,
    totalTokens: safeTotal,
    utilizationRatio: Number(Math.min(1.5, safeTotal / safeBudget).toFixed(4)),
    layers: {
      prefixLockedTokens,
      hotWorkingTokens,
      warmPointerTokens,
      prefixRatio: Number(Math.min(1, prefixLockedTokens / safeBudget).toFixed(4)),
      hotRatio: Number(Math.min(1, hotWorkingTokens / safeBudget).toFixed(4)),
      warmRatio: Number(Math.min(1, warmPointerTokens / safeBudget).toFixed(4)),
    },
    pointers: {
      totalFoldedCount: turnFoldedCount,
      stepMaskedCount,
      savedTokens: savedByPointersTokens,
      stepMaskedSavedTokens: savedByStepMaskTokens,
    },
    cacheShield: {
      hitRatio: cacheHitRatio !== null && Number.isFinite(Number(cacheHitRatio))
        ? Number(Number(cacheHitRatio).toFixed(4))
        : null,
      status: cacheHitRatio === null
        ? 'warming'
        : (cacheHitRatio >= 0.80 ? 'strong' : (cacheHitRatio >= 0.55 ? 'fair' : 'broken')),
    },
  };
}

export const AUTO_COMPACT_STATES = Object.freeze({
  NOT_INVOKED: 'not_invoked',
  GATE_REJECTED: 'gate_rejected',
  CANDIDATE_FAILED: 'candidate_failed',
  COMMIT_FAILED: 'commit_failed',
  COMMITTED: 'committed',
});

const VALID_AUTO_COMPACT_STATES = new Set(Object.values(AUTO_COMPACT_STATES));

/**
 * 构建每轮自动换气五态结构化遥测（匿名枚举与数值，零原文/路径/标识符值）。
 */
export function buildAutoCompactTelemetry({
  state = AUTO_COMPACT_STATES.NOT_INVOKED,
  reasonCode = 'not_needed',
  threshold = null,
  calibratedWatermark = null,
  budgetTokens = null,
  historySlotTokens = null,
  backoffActive = false,
  backoffCount = 0,
  fallbackAttempts = 0,
  estimatedNetSave = 0,
  actualNetSave = 0,
  fidelityBlocked = false,
  errorCode = null,
} = {}) {
  const safeState = VALID_AUTO_COMPACT_STATES.has(state) ? state : AUTO_COMPACT_STATES.NOT_INVOKED;
  const toNum = (v) => (v !== null && v !== undefined && Number.isFinite(Number(v)) ? Number(v) : null);
  const toInt = (v) => (v !== null && v !== undefined && Number.isFinite(Number(v)) ? Math.max(0, Math.round(Number(v))) : 0);
  const normReason = String(reasonCode || 'unspecified').replace(/[^A-Za-z0-9._:-]/g, '_').slice(0, 64) || 'unspecified';
  const normErr = errorCode ? (String(errorCode).replace(/[^A-Za-z0-9._:-]/g, '_').slice(0, 64) || null) : null;
  const normThreshold = toNum(threshold);
  const normCalWm = toNum(calibratedWatermark);
  return {
    state: safeState,
    reasonCode: normReason,
    threshold: normThreshold === null ? null : Number(normThreshold.toFixed(4)),
    calibratedWatermark: normCalWm === null ? null : Number(normCalWm.toFixed(4)),
    budgetTokens: toNum(budgetTokens) === null ? null : Math.max(0, Math.round(Number(budgetTokens))),
    historySlotTokens: toNum(historySlotTokens) === null ? null : Math.max(0, Math.round(Number(historySlotTokens))),
    backoffActive: Boolean(backoffActive),
    backoffCount: toInt(backoffCount),
    fallbackAttempts: toInt(fallbackAttempts),
    estimatedNetSave: toInt(estimatedNetSave),
    actualNetSave: toInt(actualNetSave),
    fidelityBlocked: Boolean(fidelityBlocked),
    ...(normErr ? { errorCode: normErr } : {}),
  };
}

/**
 * Cache-Aware 换气 Stage 2（整段检查点纪元切换）守门函数：
 * 只有在 Stage 1 步级无损遮蔽后仍超水位、且历史体量充足、且预计净省值得击穿一次 KV Cache 时才放行。
 */
export function shouldTriggerEpochCompaction({
  calibratedWatermark = 0,
  watermarkThreshold = 0.72,
  shrunkByModelSwitch = false,
  historySlotTokens = 0,
  budgetTokens = 100000,
  stepsSinceLastCompact = 999,
  historyGrowthSinceCompact = 0,
  compactRatio = 0.5,
  config = DEFAULT_EPOCH_GATE_CONFIG,
} = {}) {
  const cfg = Object.assign({}, DEFAULT_EPOCH_GATE_CONFIG, config || {});

  if (shrunkByModelSwitch) {
    return { allow: true, reason: 'model_window_shrunk' };
  }

  if (calibratedWatermark < watermarkThreshold) {
    return { allow: false, reason: 'below_watermark_after_step_mask' };
  }

  const minHistory = Math.min(
    Math.floor(budgetTokens * 0.45),
    Math.max(4000, Math.floor(budgetTokens * 0.15)),
  );
  if (historySlotTokens < minHistory) {
    return { allow: false, reason: 'history_too_small_avoid_zero_save' };
  }

  // A cooldown of N protects the next N steps. Material growth can still
  // force an early pass, and a model switch is handled above.
  const cooldownOk = stepsSinceLastCompact > cfg.minStepCooldown
    || historyGrowthSinceCompact >= cfg.minHistoryGrowthForEarlyCompact;
  if (!cooldownOk) {
    return { allow: false, reason: 'cooldown_protect_kv_cache' };
  }

  // 预计净省估算（压掉 compactRatio 比例的历史，减去摘要本身成本）
  const estSummaryCost = Math.min(2000, Math.max(120, Math.floor(historySlotTokens * 0.12)));
  const estGrossSave = Math.floor(historySlotTokens * Math.max(0.2, Math.min(0.8, compactRatio)));
  const estNetSave = Math.max(0, estGrossSave - estSummaryCost);
  const estNetRatio = historySlotTokens > 0 ? estNetSave / historySlotTokens : 0;
  const effectiveMinSaveTokens = Math.min(cfg.minNetSaveTokens, Math.max(250, Math.floor(budgetTokens * 0.10)));

  if (estNetSave < effectiveMinSaveTokens || estNetRatio < cfg.minNetSaveRatio) {
    return {
      allow: false,
      reason: 'net_savings_below_cache_break_threshold',
      estNetSave,
      estNetRatio: Number(estNetRatio.toFixed(4)),
    };
  }

  return {
    allow: true,
    reason: 'watermark_and_cache_roi_passed',
    estNetSave,
    estNetRatio: Number(estNetRatio.toFixed(4)),
  };
}

/**
 * 从准备换出到冷全忆的旧帧中提取：
 *   1. pagedOutPtrs：全部被换出的门牌（供 ECHO 双向契约精准回页）；
 *   2. pinnedAnchors：高惊奇度锚点（硬约束/报错/决断/关键文件路径），防止换气丢核心线索。
 */
const HIGH_SURPRISE_RE = /(?:禁止|严禁|绝不|红线|决定|定案|根因|修复|Error|FAILED|PASS|SHA-?256|v\d+\.\d+\.\d+)/i;

export function extractPagedOutContract(frames, sessionId, opts = {}) {
  const pagedOutPtrs = [];
  const pagedOutBindings = [];
  const pinnedAnchors = [];
  const seenPtr = new Set();
  const contentEpoch = Number.isSafeInteger(Number(opts.contentEpoch)) && Number(opts.contentEpoch) >= 0
    ? Number(opts.contentEpoch)
    : 1;
  const sourceId = opts.sourceId ?? opts.echoSourceId ?? null;
  const aclScope = opts.aclScope != null && String(opts.aclScope).trim() !== ''
    ? String(opts.aclScope).trim()
    : 'default';

  const defaultNamespace = opts.namespace != null && String(opts.namespace).trim() !== ''
    ? String(opts.namespace).trim().toLowerCase()
    : 'v4log';

  for (const f of Array.isArray(frames) ? frames : []) {
    if (!f) continue;
    const frameNs = f.namespace != null && String(f.namespace).trim() !== ''
      ? String(f.namespace).trim().toLowerCase()
      : defaultNamespace;
    const ptr = f.toolPtr
      || f.ptr
      || (f.seq != null ? `${frameNs}:${sessionId || 'unknown'}#seq=${f.seq}` : null);
    const txt = String(f.text || f.content || f.digestSummary || '').trim();
    if (ptr && !seenPtr.has(ptr)) {
      seenPtr.add(ptr);
      pagedOutPtrs.push(ptr);
      const inferredNs = ptr.startsWith('v4log:')
        ? 'v4log'
        : (ptr.startsWith('log:') ? 'log' : (ptr.startsWith('corpus:') ? 'corpus' : (ptr.startsWith('mo:') ? 'mo' : frameNs)));
      pagedOutBindings.push(createPtrResolutionRecord({
        ptr,
        sourceId: f.echoSourceId ?? f.sourceId ?? sourceId,
        contentEpoch: f.contentEpoch ?? contentEpoch,
        namespace: f.namespace ?? inferredNs,
        sessionId: sessionId || 'unknown',
        seqStart: f.seqStart ?? f.seq ?? null,
        seqEnd: f.seqEnd ?? f.seq ?? null,
        byteStart: f.byteStart ?? null,
        byteEnd: f.byteEnd ?? null,
        aclScope: f.aclScope ?? aclScope,
        contentHash: f.contentHash ?? (txt ? computePtrContentHash(txt) : null),
      }));
    }

    if (!txt || txt.length < 12) continue;
    if ((f.type === FRAME.USER || f.type === FRAME.ASSISTANT || f.ok === false) && HIGH_SURPRISE_RE.test(txt)) {
      pinnedAnchors.push({
        ptr,
        type: f.type,
        snippet: txt.replace(/\s+/g, ' ').slice(0, 140),
      });
    }
  }

  return {
    contentEpoch,
    pagedOutPtrs,
    pagedOutBindings,
    pinnedAnchors: pinnedAnchors.slice(-8),
  };
}

/**
 * 保留完整命名空间的精确工作集门牌规范化（P0-07）：
 * 绝不把 `v4log:` 与 `log:` 混为一谈！
 */
function canonicalWorkingPtr(ptr) {
  const s = String(ptr || '').trim();
  if (!s) return '';
  const colonIdx = s.indexOf(':');
  if (colonIdx > 0) {
    return s.slice(0, colonIdx).toLowerCase() + s.slice(colonIdx);
  }
  return s;
}

function percentile(values, p) {
  if (!Array.isArray(values) || values.length === 0) return 0;
  const sorted = values.slice().sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil(sorted.length * p) - 1));
  return sorted[idx];
}

/**
 * 会话级已换出门牌与热集 Round-Trip 注册表（RFC v4.3 §1.3）。
 *   - Step 1 (page-out)：`record()` 写入 `pagedOutPtrs` 与 `contentEpoch`/`aclScope`/`contentHash` 绑定；
 *   - Step 2 (snapshot)：`snapshotGeneration()` 产出同一 `generationId` 的不可变 `activePtrSnapshot` 与 `pagedOutPtrSnapshot`；
 *   - Step 4 (commit)：`commitActivePtrs()` 仅在结算 `settlement.ok === true` 后才将保留的回页提交进 `activePtrs`；
 *   - Diagnostics：`getThrashDiagnostics()` 计算 `r_cold`、`r_repage`、`ptrFlipCount`、`duplicateInjectionCount` 及 token P50/P95。
 */
export function createPagedOutRegistry(maxPerSession = DEFAULT_EPOCH_GATE_CONFIG.maxPagedOutPtrsPerSession, opts = {}) {
  const bySession = new Map();
  const bindingsBySession = new Map();
  const activeBySession = new Map();
  const metricsBySession = new Map();
  const generationSeqBySession = new Map();
  const generationIndex = new Map(); // generationId -> { generationId, sessionId, seq, committed }
  const schmittBySession = new Map();
  const defaultSchmittOpts = opts.schmittConfig && typeof opts.schmittConfig === 'object'
    ? opts.schmittConfig
    : null;
  const defaultWindowMs = Number.isFinite(Number(opts.thrashWindowMs)) && Number(opts.thrashWindowMs) > 0
    ? Number(opts.thrashWindowMs)
    : 5 * 60 * 1000;
  const nowFn = typeof opts.nowFn === 'function' ? opts.nowFn : () => Date.now();

  function getSchmittController(sessionId, configOverride = null) {
    const sid = String(sessionId || '');
    if (!sid) throw new RangeError('sessionId must be a non-empty string');
    let ctrl = schmittBySession.get(sid);
    if (!ctrl || configOverride) {
      ctrl = createSchmittHysteresisController(configOverride || defaultSchmittOpts || {});
      const activeSet = activeBySession.get(sid);
      if (activeSet) {
        for (const ptr of activeSet) {
          ctrl.seedState(canonicalWorkingPtr(ptr), SCHMITT_STATES.HOT, { dwellTurns: 1 });
        }
      }
      schmittBySession.set(sid, ctrl);
    }
    return ctrl;
  }

  function evaluateSessionSchmittPaging(sessionId, candidates = [], evalOpts = {}) {
    const sid = String(sessionId || '');
    const ctrl = getSchmittController(sid, evalOpts.schmittConfig || null);
    const activeSet = activeBySession.get(sid);
    if (activeSet) {
      for (const ptr of activeSet) {
        const canon = canonicalWorkingPtr(ptr);
        if (canon && !ctrl.getState(canon)) {
          ctrl.seedState(canon, SCHMITT_STATES.HOT, { dwellTurns: 1 });
        }
      }
    }
    const normalizedCandidates = (Array.isArray(candidates) ? candidates : []).map((c) => {
      if (!c || typeof c !== 'object') return c;
      if (c.groupKey || c.key) return c;
      if (c.ptr) return { ...c, key: canonicalWorkingPtr(c.ptr) };
      return c;
    });
    const res = evaluateSchmittPaging(ctrl, normalizedCandidates, {
      ...evalOpts,
      registry: { getThrashDiagnostics },
      sessionId: sid,
    });
    if (evalOpts.applyPageOut === true && res.pageOut.length > 0) {
      const outPtrs = res.pageOut.flatMap((d) => d.ptrs);
      if (outPtrs.length > 0) {
        record(sid, outPtrs, evalOpts.pageOutMeta || {});
      }
      const updated = getThrashDiagnostics(sid);
      res.metrics = {
        r_cold: updated.r_cold,
        r_repage: updated.r_repage,
        ptrFlipCount: updated.ptrFlipCount,
        hysteresisFlipCount: res.summary.totalFlipCount,
      };
    }
    return res;
  }

  function ensureMetrics(sid) {
    let m = metricsBySession.get(sid);
    if (!m) {
      m = {
        turnSeq: 0,
        acceptedEchoItems: 0,
        pagedInFromCold: 0,
        pageInCount: 0,
        pageOutCount: 0,
        ptrFlipCount: 0,
        duplicateInjectionCount: 0,
        flipsByPtr: new Map(),
        events: [], // { kind: 'pageOut' | 'pageIn', ptr, canon, at, turn }
        lastEventByPtr: new Map(), // canon -> 'pageOut' | 'pageIn'
        tokenCostSamples: [],
      };
      metricsBySession.set(sid, m);
    }
    return m;
  }

  function recordEvent(m, kind, ptr) {
    const canon = canonicalWorkingPtr(ptr);
    if (!canon) return;
    const at = nowFn();
    const prevKind = m.lastEventByPtr.get(canon);
    if (prevKind && prevKind !== kind) {
      m.ptrFlipCount += 1;
      m.flipsByPtr.set(canon, (m.flipsByPtr.get(canon) || 0) + 1);
    }
    m.lastEventByPtr.set(canon, kind);
    m.events.push({ kind, ptr, canon, at, turn: m.turnSeq });
    if (m.events.length > 2000) m.events.splice(0, m.events.length - 2000);
  }

  function record(sessionId, ptrs = [], meta = {}) {
    const sid = String(sessionId || '');
    if (!sid || !Array.isArray(ptrs) || ptrs.length === 0) return 0;
    let set = bySession.get(sid);
    if (!set) {
      set = new Set();
      bySession.set(sid, set);
    }
    let bindMap = bindingsBySession.get(sid);
    if (!bindMap) {
      bindMap = new Map();
      bindingsBySession.set(sid, bindMap);
    }
    const activeSet = activeBySession.get(sid);
    const m = ensureMetrics(sid);
    m.turnSeq += 1;

    let added = 0;
    for (const item of ptrs) {
      const isObj = item && typeof item === 'object';
      const s = String(isObj ? (item.ptr ?? '') : (item || '')).trim();
      if (!s) continue;
      const binding = createPtrResolutionRecord(
        isObj
          ? { sessionId: sid, ...meta, ...item, ptr: s }
          : { sessionId: sid, ...meta, ptr: s },
      );
      bindMap.set(canonicalWorkingPtr(s), binding);
      if (activeSet) {
        activeSet.delete(s);
        activeSet.delete(canonicalWorkingPtr(s));
      }
      recordEvent(m, 'pageOut', s);
      m.pageOutCount += 1;
      if (set.has(s)) continue;
      set.add(s);
      added += 1;
    }
    while (set.size > maxPerSession) {
      const oldest = set.values().next().value;
      if (oldest === undefined) break;
      set.delete(oldest);
      bindMap.delete(canonicalWorkingPtr(oldest));
    }
    return added;
  }

  function list(sessionId) {
    const set = bySession.get(String(sessionId || ''));
    return set ? Array.from(set) : [];
  }

  function listBindings(sessionId) {
    const map = bindingsBySession.get(String(sessionId || ''));
    return map ? Array.from(map.values()) : [];
  }

  function getActivePtrs(sessionId) {
    const set = activeBySession.get(String(sessionId || ''));
    return set ? Array.from(set) : [];
  }

  function setActivePtrs(sessionId, ptrs = []) {
    const sid = String(sessionId || '');
    if (!sid) return [];
    const next = new Set();
    for (const p of Array.isArray(ptrs) ? ptrs : []) {
      const s = String(typeof p === 'object' && p !== null ? (p.ptr ?? '') : (p || '')).trim();
      if (s) next.add(s);
    }
    activeBySession.set(sid, next);
    return Array.from(next);
  }

  /**
   * Step 4 Round-Trip 原子提交（P1-05 强校验）：
   *   - 拒绝裸数组直接激活（必须传结构化预算结算对象且 `settlement.ok === true`）；
   *   - 严格校验 `sessionId` 与 `generationId`，拒绝其他 session、旧 generation、重复提交或未签发代际；
   *   - 结算失败绝不污染热集！
   */
  function commitActivePtrs(sessionId, settlementOrPageIns, optsCommit = {}) {
    const sid = String(sessionId || '');
    if (!sid) return { committed: false, code: 'MISSING_SESSION_ID', committedPtrs: [], duplicateInjectionCount: 0 };

    const isSettlement = settlementOrPageIns
      && typeof settlementOrPageIns === 'object'
      && !Array.isArray(settlementOrPageIns)
      && 'ok' in settlementOrPageIns;
    if (!isSettlement) {
      return {
        committed: false,
        code: 'INVALID_SETTLEMENT_PAYLOAD',
        generationId: optsCommit.generationId || null,
        committedPtrs: [],
        duplicateInjectionCount: 0,
      };
    }
    if (settlementOrPageIns.ok !== true) {
      return {
        committed: false,
        code: settlementOrPageIns.code || 'INFEASIBLE_HARD_BUDGET',
        generationId: settlementOrPageIns.generationId || optsCommit.generationId || null,
        committedPtrs: [],
        duplicateInjectionCount: 0,
      };
    }

    if (settlementOrPageIns.sessionId != null && String(settlementOrPageIns.sessionId) !== ''
      && String(settlementOrPageIns.sessionId) !== sid) {
      return {
        committed: false,
        code: 'SESSION_MISMATCH',
        generationId: settlementOrPageIns.generationId || optsCommit.generationId || null,
        committedPtrs: [],
        duplicateInjectionCount: 0,
      };
    }

    const settlementGenId = settlementOrPageIns.generationId != null && String(settlementOrPageIns.generationId).trim() !== ''
      ? String(settlementOrPageIns.generationId).trim()
      : null;
    const optsGenId = optsCommit.generationId != null && String(optsCommit.generationId).trim() !== ''
      ? String(optsCommit.generationId).trim()
      : null;
    if (settlementGenId && optsGenId && settlementGenId !== optsGenId) {
      return {
        committed: false,
        code: 'GENERATION_MISMATCH',
        generationId: settlementGenId,
        committedPtrs: [],
        duplicateInjectionCount: 0,
      };
    }
    const genId = settlementGenId || optsGenId;
    if (!genId) {
      return {
        committed: false,
        code: 'MISSING_GENERATION_ID',
        generationId: null,
        committedPtrs: [],
        duplicateInjectionCount: 0,
      };
    }

    const regGen = generationIndex.get(genId) || null;
    if (regGen) {
      if (regGen.sessionId !== sid) {
        return {
          committed: false,
          code: 'SESSION_MISMATCH',
          generationId: genId,
          committedPtrs: [],
          duplicateInjectionCount: 0,
        };
      }
      if (regGen.committed) {
        return {
          committed: false,
          code: 'GENERATION_ALREADY_COMMITTED',
          generationId: genId,
          committedPtrs: [],
          duplicateInjectionCount: 0,
        };
      }
      const latestSeq = generationSeqBySession.get(sid) || 0;
      if (regGen.seq < latestSeq) {
        return {
          committed: false,
          code: 'STALE_GENERATION',
          generationId: genId,
          committedPtrs: [],
          duplicateInjectionCount: 0,
        };
      }
    } else if (generationSeqBySession.has(sid)) {
      return {
        committed: false,
        code: 'UNKNOWN_GENERATION',
        generationId: genId,
        committedPtrs: [],
        duplicateInjectionCount: 0,
      };
    }

    const pages = Array.isArray(settlementOrPageIns.committedPageIns) ? settlementOrPageIns.committedPageIns : [];

    let activeSet = activeBySession.get(sid);
    if (!activeSet) {
      activeSet = new Set();
      activeBySession.set(sid, activeSet);
    }
    const activeCanon = new Set(Array.from(activeSet).map(canonicalWorkingPtr));
    const pagedOutSet = bySession.get(sid);
    const pagedOutCanon = pagedOutSet ? new Set(Array.from(pagedOutSet).map(canonicalWorkingPtr)) : new Set();

    const m = ensureMetrics(sid);
    m.turnSeq += 1;
    const acceptedCount = Number.isFinite(Number(optsCommit.acceptedEchoItems))
      ? Math.max(0, Math.floor(Number(optsCommit.acceptedEchoItems)))
      : pages.length;
    m.acceptedEchoItems += acceptedCount;

    const committedPtrs = [];
    let dupCount = 0;
    let totalCost = 0;
    for (const p of pages) {
      const ptr = String(typeof p === 'object' && p !== null ? (p.ptr ?? '') : (p || '')).trim();
      if (!ptr) continue;
      const canon = canonicalWorkingPtr(ptr);
      if (activeCanon.has(canon)) {
        dupCount += 1;
        m.duplicateInjectionCount += 1;
        continue;
      }
      activeSet.add(ptr);
      activeCanon.add(canon);
      committedPtrs.push(ptr);
      const sessionCtrl = schmittBySession.get(sid);
      if (sessionCtrl) {
        const st = sessionCtrl.getState(canon);
        if (st && st.state === SCHMITT_STATES.PENDING) {
          sessionCtrl.commitPending(canon, { turnIndex: m.turnSeq });
        }
      }
      m.pageInCount += 1;
      if (pagedOutCanon.has(canon) || (typeof p === 'object' && p.pagedInFromCold === true)) {
        m.pagedInFromCold += 1;
      }
      recordEvent(m, 'pageIn', ptr);
      if (typeof p === 'object' && Number.isFinite(Number(p.tokens ?? p.tokenCost))) {
        totalCost += Math.max(0, Number(p.tokens ?? p.tokenCost));
      }
    }
    if (Number.isFinite(Number(settlementOrPageIns.costs?.total))) {
      m.tokenCostSamples.push(Number(settlementOrPageIns.costs.total));
    } else if (totalCost > 0) {
      m.tokenCostSamples.push(totalCost);
    }
    if (m.tokenCostSamples.length > 500) m.tokenCostSamples.shift();
    if (regGen) regGen.committed = true;

    return {
      committed: true,
      code: null,
      generationId: genId,
      committedPtrs,
      duplicateInjectionCount: dupCount,
    };
  }

  /**
   * Step 2 Round-Trip 快照：产出同一 `generationId` 下的不可变热/冷门牌快照与预算代际对象，
   * 并登记代际序号供 Step 4 校验拒绝旧代际与跨会话提交。
   */
  function snapshotGeneration(sessionId, genOpts = {}) {
    const sid = String(sessionId || 'default');
    const activePtrSnapshot = getActivePtrs(sid);
    const pagedOutPtrSnapshot = list(sid);
    const pagedOutBindings = listBindings(sid);
    const budgetGeneration = createTurnBudgetGeneration({
      ...genOpts,
      sessionId: sid,
      activePtrSnapshot,
      pagedOutPtrSnapshot,
    });
    const nextSeq = (generationSeqBySession.get(sid) || 0) + 1;
    generationSeqBySession.set(sid, nextSeq);
    generationIndex.set(budgetGeneration.generationId, {
      generationId: budgetGeneration.generationId,
      sessionId: sid,
      seq: nextSeq,
      committed: false,
    });
    if (generationIndex.size > 1024) {
      const oldestGen = generationIndex.keys().next().value;
      if (oldestGen !== undefined) generationIndex.delete(oldestGen);
    }
    return Object.freeze({
      generationId: budgetGeneration.generationId,
      sessionId: sid,
      activePtrSnapshot: budgetGeneration.activePtrSnapshot,
      pagedOutPtrSnapshot: budgetGeneration.pagedOutPtrSnapshot,
      pagedOutBindings: Object.freeze(pagedOutBindings),
      budgetGeneration,
    });
  }

  /**
   * 计算 RFC v4.3 §1.3 抖动诊断指标：
   *   - r_cold = pagedInFromCold / max(1, acceptedEchoItems)
   *   - r_repage = #{p : pageIn(p) && pageOut(p) within W} / max(1, #pageIn)
   *   - ptrFlipCount / flipsByPtr / duplicateInjectionCount / sessionPageInCount / tokenCosts(p50, p95)
   */
  function getThrashDiagnostics(sessionId, { windowMs = defaultWindowMs } = {}) {
    const sid = String(sessionId || '');
    const m = metricsBySession.get(sid);
    if (!m) {
      return {
        sessionId: sid,
        r_cold: 0,
        r_repage: 0,
        pagedInFromCold: 0,
        acceptedEchoItems: 0,
        pageInCount: 0,
        pageOutCount: 0,
        repagedPtrCount: 0,
        ptrFlipCount: 0,
        flipsByPtr: {},
        duplicateInjectionCount: 0,
        tokenCosts: { p50: 0, p95: 0, samples: 0 },
      };
    }
    const cutoff = nowFn() - Math.max(1, Number(windowMs) || defaultWindowMs);
    const recentIn = new Set();
    const recentOut = new Set();
    let windowPageIns = 0;
    for (const ev of m.events) {
      if (ev.at < cutoff) continue;
      if (ev.kind === 'pageIn') {
        recentIn.add(ev.canon);
        windowPageIns += 1;
      } else if (ev.kind === 'pageOut') {
        recentOut.add(ev.canon);
      }
    }
    let repagedPtrCount = 0;
    for (const p of recentIn) {
      if (recentOut.has(p)) repagedPtrCount += 1;
    }
    const r_cold = m.pagedInFromCold / Math.max(1, m.acceptedEchoItems);
    const r_repage = repagedPtrCount / Math.max(1, windowPageIns || m.pageInCount);
    return {
      sessionId: sid,
      r_cold: Number(r_cold.toFixed(6)),
      r_repage: Number(r_repage.toFixed(6)),
      pagedInFromCold: m.pagedInFromCold,
      acceptedEchoItems: m.acceptedEchoItems,
      pageInCount: m.pageInCount,
      pageOutCount: m.pageOutCount,
      repagedPtrCount,
      ptrFlipCount: m.ptrFlipCount,
      flipsByPtr: Object.fromEntries(m.flipsByPtr.entries()),
      duplicateInjectionCount: m.duplicateInjectionCount,
      tokenCosts: {
        p50: percentile(m.tokenCostSamples, 0.50),
        p95: percentile(m.tokenCostSamples, 0.95),
        samples: m.tokenCostSamples.length,
      },
    };
  }

  function clear(sessionId) {
    const sid = String(sessionId || '');
    bySession.delete(sid);
    bindingsBySession.delete(sid);
    activeBySession.delete(sid);
    metricsBySession.delete(sid);
    generationSeqBySession.delete(sid);
    schmittBySession.delete(sid);
    for (const [gid, rec] of Array.from(generationIndex.entries())) {
      if (rec && rec.sessionId === sid) generationIndex.delete(gid);
    }
  }

  return {
    record,
    list,
    listBindings,
    getActivePtrs,
    setActivePtrs,
    commitActivePtrs,
    snapshotGeneration,
    getThrashDiagnostics,
    getSchmittController,
    evaluateSchmittPaging: evaluateSessionSchmittPaging,
    clear,
  };
}

export default {
  DEFAULT_EPOCH_GATE_CONFIG,
  SCHMITT_STATES,
  DEFAULT_SCHMITT_CONFIG,
  computeWorkingSetBreakdown,
  AUTO_COMPACT_STATES,
  buildAutoCompactTelemetry,
  shouldTriggerEpochCompaction,
  extractPagedOutContract,
  computeWorkingSetNovelty,
  computeConditionalColdPageUtility,
  createSchmittHysteresisController,
  evaluateSchmittPaging,
  createPagedOutRegistry,
};
