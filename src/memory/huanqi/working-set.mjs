// src/memory/huanqi/working-set.mjs —— 换气 v3.0 热/温/冷三层虚拟内存管理与 ECHO 双向契约
// ============================================================================
// 核心理念：
//   换气不是「有损遗忘」，而是「热工作集 (RAM) ⇄ 温指针骨架 (Swap/PageTable) ⇄ ECHO 冷全忆 (Disk)」的无损换页。
//   1. 三层肺活量精准拆解（供桌面端/Web 端三段色进度条 + KV Cache 护盾实时可视化）；
//   2. Cache-Aware 守门决策：严禁在净省不足或仅靠 Stage 1 遮蔽已泄压时触发整段检查点重写（护住前缀缓存）；
//   3. 换气 × ECHO 双向契约：记录被换出的门牌 pagedOutPtrs 与高惊奇度 Pinned Working State 锚点，
//      既避免 ECHO 把热窗里已有的内容重复灌入，又能把刚换出又被提起的内容精准回页。

import { FRAME } from '../../session/frame.mjs';

export const DEFAULT_EPOCH_GATE_CONFIG = Object.freeze({
  minNetSaveTokens: 2000,
  minNetSaveRatio: 0.12,
  minStepCooldown: 3,
  minHistoryGrowthForEarlyCompact: 8000,
  maxPagedOutPtrsPerSession: 240,
});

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

  const cooldownOk = stepsSinceLastCompact >= cfg.minStepCooldown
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

export function extractPagedOutContract(frames, sessionId) {
  const pagedOutPtrs = [];
  const pinnedAnchors = [];
  const seenPtr = new Set();

  for (const f of Array.isArray(frames) ? frames : []) {
    if (!f) continue;
    const ptr = f.toolPtr || (f.seq != null ? `v4log:${sessionId || 'unknown'}#seq=${f.seq}` : null);
    if (ptr && !seenPtr.has(ptr)) {
      seenPtr.add(ptr);
      pagedOutPtrs.push(ptr);
    }

    const txt = String(f.text || f.content || f.digestSummary || '').trim();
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
    pagedOutPtrs,
    pinnedAnchors: pinnedAnchors.slice(-8),
  };
}

/**
 * 会话级已换出门牌注册表（供 AgentLoop 与 EchoMemoryKernel 实时共享冷库换出清单）。
 */
export function createPagedOutRegistry(maxPerSession = DEFAULT_EPOCH_GATE_CONFIG.maxPagedOutPtrsPerSession) {
  const bySession = new Map();

  function record(sessionId, ptrs = []) {
    const sid = String(sessionId || '');
    if (!sid || !Array.isArray(ptrs) || ptrs.length === 0) return 0;
    let set = bySession.get(sid);
    if (!set) {
      set = new Set();
      bySession.set(sid, set);
    }
    let added = 0;
    for (const p of ptrs) {
      const s = String(p || '').trim();
      if (!s || set.has(s)) continue;
      set.add(s);
      added += 1;
    }
    while (set.size > maxPerSession) {
      const oldest = set.values().next().value;
      if (oldest === undefined) break;
      set.delete(oldest);
    }
    return added;
  }

  function list(sessionId) {
    const set = bySession.get(String(sessionId || ''));
    return set ? Array.from(set) : [];
  }

  function clear(sessionId) {
    bySession.delete(String(sessionId || ''));
  }

  return { record, list, clear };
}

export default {
  DEFAULT_EPOCH_GATE_CONFIG,
  computeWorkingSetBreakdown,
  shouldTriggerEpochCompaction,
  extractPagedOutContract,
  createPagedOutRegistry,
};
