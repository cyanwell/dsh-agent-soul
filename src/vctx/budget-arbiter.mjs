// src/vctx/budget-arbiter.mjs —— VCTX-100M v1.5 两阶段预算仲裁方程与零新工具托管路由。
//
// 硬约束：
//   1. 两阶段预算仲裁（单轮严格闭合 total <= B_total，overflows === 0）：
//      - 阶段 1：remaining = B_total - C_S123 - C_S4 - C_nav - C_S6_reserve
//      - 阶段 2：当 remaining < 512 触发槽 ④ 72% 水位裁半 → 更新 C_S4' → 当轮重算 remaining'：
//          remaining' >= 1024 → B_page_in = min(6000, remaining')
//          512 <= remaining' < 1024 → B_page_in = remaining'（降级 1 页）
//          remaining' < 512 → B_page_in = 0（回退纯路标，若仍超总预算则压减导航/历史确保零溢出）
//   2. 零新增 LLM 工具声明：VCTX_ADDED_LLM_TOOLS 恒为空数组，完全复用既有 ECHO 召回与 PTC 执行入口。

import { fail, CODES } from '../db/errors.mjs';

export const DEFAULT_B_TOTAL = 20_000;
export const MIN_PAGE_IN_FLOOR = 512;
export const COMFORT_PAGE_IN_THRESHOLD = 1024;
export const MAX_PAGE_IN_CAP = 6000;
export const SLOT4_HIGH_WATERMARK = 0.72;
export const SLOT4_HALVE_RATIO = 0.5;
export const DEFAULT_PAGE_TOKENS = 512;
export const MACRO_SINGLE_BRANCH_BUDGET = 2650;
export const MACRO_DUAL_BRANCH_BUDGET = 3450;

export const BUDGET_ERROR_CODES = Object.freeze({
  FIXED_SLOTS_EXCEED_BUDGET: 'VCTX_FIXED_SLOTS_EXCEED_BUDGET',
});

/**
 * VCTX-100M 硬铁律：绝不向 LLM tools[] 新增任何工具声明。
 */
export const VCTX_ADDED_LLM_TOOLS = Object.freeze([]);

function nonNegInt(v, fallback = 0) {
  const n = Number(v);
  if (!Number.isFinite(n) || n < 0) return fallback;
  return Math.floor(n);
}

/**
 * 严格实现 v1.5 两阶段预算仲裁方程。
 *
 * @param {object} params
 * @param {number} [params.B_total=20000]        总活窗预算（tok）
 * @param {number} [params.C_S123=0]             槽 ①+②+③ 固定前缀开销（persona + 原生 tools[] + index 骨架）
 * @param {number} [params.C_S4=0]               槽 ④ 历史热尾对话开销
 * @param {number} [params.C_nav=0]              槽 ⑤ 导航脱值路标开销（微观 = 0，宏观 <= 2650 / 3450）
 * @param {number} [params.C_S6_reserve=0]       槽 ⑥ 本轮用户输入预留
 * @param {number} [params.pageCap=6000]         单轮 L0 换入上界（默认 6000 tok）
 * @param {number} [params.minPageIn=512]        单页最低门槛（默认 512 tok）
 * @param {number} [params.comfortFloor=1024]    多页舒适门槛（默认 1024 tok）
 * @param {number} [params.slot4Watermark=0.72]  槽 ④ 高水位阈值
 * @param {number} [params.slot4Floor=0]         槽 ④ 裁半下界（保留最近轮次）
 * @param {function} [params.halveHistoryFn]     自定义槽 ④ 裁半函数 (currentS4, context) => nextS4
 */
export function arbitrateTurnBudget(params = {}) {
  const B_total = Math.max(1, nonNegInt(params.B_total, DEFAULT_B_TOTAL));
  const C_S123 = nonNegInt(params.C_S123, 0);
  const C_S4_before = nonNegInt(params.C_S4, 0);
  const C_nav_before = nonNegInt(params.C_nav, 0);
  const C_S6_reserve = nonNegInt(params.C_S6_reserve, 0);
  const pageCap = Math.min(MAX_PAGE_IN_CAP, Math.max(0, nonNegInt(params.pageCap, MAX_PAGE_IN_CAP)));
  const minPageIn = Math.max(1, nonNegInt(params.minPageIn, MIN_PAGE_IN_FLOOR));
  const comfortFloor = Math.max(minPageIn, nonNegInt(params.comfortFloor, COMFORT_PAGE_IN_THRESHOLD));
  const slot4Watermark = Number.isFinite(Number(params.slot4Watermark))
    ? Number(params.slot4Watermark)
    : SLOT4_HIGH_WATERMARK;
  const slot4Floor = nonNegInt(params.slot4Floor, 0);

  // P1-5：严格无溢出闭合——若固定槽（C_S123 或 C_S123 + C_S6_reserve）本身已超出总预算 B_total，
  // 绝不静默返回 ok:true + overflow:true；强制动态槽分配全为 0 并显式返回 infeasible + 错误码。
  const fixedRequiredTotal = C_S123 + C_S6_reserve;
  if (fixedRequiredTotal > B_total) {
    return {
      ok: false,
      infeasible: true,
      code: BUDGET_ERROR_CODES.FIXED_SLOTS_EXCEED_BUDGET,
      B_total,
      phase1Remaining: B_total - fixedRequiredTotal - C_S4_before - C_nav_before,
      remainingAfter: 0,
      halved: C_S4_before > 0,
      recoveredPageIn: false,
      slot4WatermarkRatio: 1,
      C_S123,
      C_S4_before,
      C_S4_after: 0,
      C_nav_before,
      C_nav_after: 0,
      C_S6_reserve,
      B_page_in: 0,
      pageSlots: 0,
      mode: 'infeasible_fixed_budget',
      total: B_total,
      allocatedTotal: B_total,
      fixedRequiredTotal,
      fixedExcessTokens: fixedRequiredTotal - B_total,
      overflow: false,
    };
  }

  // ── 阶段 1：计算初始剩余预算 ──
  const phase1Remaining = B_total - C_S123 - C_S4_before - C_nav_before - C_S6_reserve;
  const dynamicRoom = Math.max(1, B_total - C_S123 - C_S6_reserve);
  const slot4WatermarkRatio = C_S4_before / dynamicRoom;

  let C_S4_after = C_S4_before;
  let C_nav_after = C_nav_before;
  let halved = false;
  let remainingAfter = phase1Remaining;
  let B_page_in = 0;
  let mode = 'full_page_in';

  // ── 阶段 2：当 remaining < 512 触发槽 ④ 72% 水位裁半并当轮重算 ──
  if (phase1Remaining < minPageIn) {
    if (C_S4_before > 0) {
      halved = true;
      if (typeof params.halveHistoryFn === 'function') {
        const customNext = nonNegInt(
          params.halveHistoryFn(C_S4_before, {
            B_total,
            C_S123,
            C_nav: C_nav_before,
            C_S6_reserve,
            slot4Watermark,
            slot4WatermarkRatio,
          }),
          Math.floor(C_S4_before * SLOT4_HALVE_RATIO)
        );
        C_S4_after = Math.min(C_S4_before, customNext);
      } else {
        // 按 72% 水位裁半：至少裁到原值一半或动态可用区的 36%（72% 的一半）
        const halfByCurrent = Math.floor(C_S4_before * SLOT4_HALVE_RATIO);
        const halfByWatermark = Math.floor(dynamicRoom * slot4Watermark * SLOT4_HALVE_RATIO);
        const target = Math.min(halfByCurrent, halfByWatermark > 0 ? halfByWatermark : halfByCurrent);
        C_S4_after = Math.min(C_S4_before, Math.max(slot4Floor, target));
      }
    }

    remainingAfter = B_total - C_S123 - C_S4_after - C_nav_after - C_S6_reserve;

    // 极端防御：若裁半后仍小于 0，先压缩导航开销，再进一步折叠槽 ④，保证单轮绝对闭合 total <= B_total
    if (remainingAfter < 0 && C_nav_after > 0) {
      const trimNav = Math.min(C_nav_after, -remainingAfter);
      C_nav_after -= trimNav;
      remainingAfter += trimNav;
    }
    if (remainingAfter < 0 && C_S4_after > 0) {
      const trimS4 = Math.min(C_S4_after, -remainingAfter);
      C_S4_after -= trimS4;
      remainingAfter += trimS4;
      halved = true;
    }

    if (remainingAfter >= comfortFloor) {
      B_page_in = Math.min(pageCap, remainingAfter);
      mode = 'halved_recovered_multi_page';
    } else if (remainingAfter >= minPageIn) {
      B_page_in = Math.min(pageCap, remainingAfter);
      mode = 'halved_recovered_single_page';
    } else {
      B_page_in = 0;
      mode = 'waypoint_only_fallback';
    }
  } else if (phase1Remaining >= comfortFloor) {
    B_page_in = Math.min(pageCap, phase1Remaining);
    mode = 'full_page_in';
  } else {
    B_page_in = Math.min(pageCap, phase1Remaining);
    mode = 'degraded_single_page';
  }

  const fixedSum = C_S123 + C_S4_after + C_nav_after + C_S6_reserve;
  if (fixedSum + B_page_in > B_total) {
    B_page_in = Math.max(0, B_total - fixedSum);
  }
  const total = fixedSum + B_page_in;
  const overflow = total > B_total;

  return {
    ok: !overflow,
    infeasible: false,
    code: null,
    B_total,
    phase1Remaining,
    remainingAfter,
    halved,
    recoveredPageIn: halved && B_page_in >= minPageIn,
    slot4WatermarkRatio: Math.round(slot4WatermarkRatio * 10000) / 10000,
    C_S123,
    C_S4_before,
    C_S4_after,
    C_nav_before,
    C_nav_after,
    C_S6_reserve,
    B_page_in,
    pageSlots: Math.floor(B_page_in / DEFAULT_PAGE_TOKENS),
    mode,
    total,
    allocatedTotal: total,
    fixedRequiredTotal,
    fixedExcessTokens: 0,
    overflow,
  };
}

/**
 * 连续多轮对话预算仿真器（支持验证 30 轮连续增长 overflows === 0）。
 */
export function simulateBudgetTurns({
  turns = 30,
  B_total = DEFAULT_B_TOTAL,
  C_S123 = 3200,
  initialS4 = 1200,
  s4GrowthPerTurn = 950,
  C_S6_reserve = 900,
  macroEvery = 5,
  dualBranchEvery = 10,
} = {}) {
  let currentS4 = nonNegInt(initialS4, 0);
  let maxTotal = 0;
  let overflows = 0;
  let halveCount = 0;
  let halveRecoveries = 0;
  const history = [];

  for (let turn = 1; turn <= turns; turn++) {
    const isDual = dualBranchEvery > 0 && turn % dualBranchEvery === 0;
    const isMacro = macroEvery > 0 && turn % macroEvery === 0;
    const C_nav = isDual
      ? MACRO_DUAL_BRANCH_BUDGET
      : (isMacro ? MACRO_SINGLE_BRANCH_BUDGET : 0);

    const res = arbitrateTurnBudget({
      B_total,
      C_S123,
      C_S4: currentS4,
      C_nav,
      C_S6_reserve,
    });

    if (res.total > maxTotal) maxTotal = res.total;
    if (res.overflow) overflows += 1;
    if (res.halved) {
      halveCount += 1;
      if (res.recoveredPageIn) halveRecoveries += 1;
    }

    history.push({ turn, ...res });
    // 下一轮历史 = 本轮裁半后（或原值）+ 本轮对话增长
    currentS4 = res.C_S4_after + nonNegInt(s4GrowthPerTurn, 0);
  }

  return {
    turns,
    B_total,
    maxTotal,
    overflows,
    halveCount,
    halveRecoveries,
    history,
  };
}

// ── 零新增 LLM 工具声明守卫 & 托管意图路由 ───────────────────────────────────────

function extractToolNames(toolSpecs) {
  const list = Array.isArray(toolSpecs) ? toolSpecs : [];
  return list
    .map((spec) => {
      if (typeof spec === 'string') return spec;
      if (spec && spec.function && typeof spec.function.name === 'string') return spec.function.name;
      if (spec && typeof spec.name === 'string') return spec.name;
      return '';
    })
    .filter(Boolean);
}

/**
 * 断言接入 VCTX-100M 前后 LLM tools[] 严格零增容（addedTools === 0）。
 */
export function assertZeroAddedTools(beforeSpecs, afterSpecs) {
  const before = extractToolNames(beforeSpecs);
  const after = extractToolNames(afterSpecs);
  const beforeSet = new Set(before);
  const added = after.filter((name) => !beforeSet.has(name));
  if (added.length > 0 || after.length > before.length) {
    fail(
      CODES.INVALID_INPUT,
      `VCTX-100M forbids adding new LLM tools, found added tools: ${added.join(', ')}`,
      { beforeCount: before.length, afterCount: after.length, added }
    );
  }
  return {
    ok: true,
    beforeCount: before.length,
    afterCount: after.length,
    addedTools: [],
  };
}

const STREAM_SCAN_INTENT_RE = /(?:统计|计数|全量|正则|匹配多少|总共有多少|出现次数|聚合|过滤所有|count\b|regex|grep|scan all|aggregate|frequency|histogram)/i;
const MACRO_INTENT_RE = /(?:总览|全局|宏观|架构|整体结构|目录结构|梳理一遍|概述|全景|对比.*模块|overview|architecture|summarize the whole|compare .* modules|high[- ]level)/i;
const DUAL_BRANCH_RE = /(?:对比|比较|差异|联系|联动|跨模块|vs\.?|compare|between .* and)/i;

/**
 * 零 LLM 本地意图托管路由器（不新增任何 LLM 工具，将查询自动分流至既有 ECHO / 结构树 / PTC 通道）。
 */
export function routeCorpusQuery(query) {
  const q = String(query || '').trim();
  if (STREAM_SCAN_INTENT_RE.test(q)) {
    return {
      route: 'stream_scan',
      entrypoint: 'soul_ptc_exec',
      addedTools: VCTX_ADDED_LLM_TOOLS,
      extraRounds: 0,
      estimatedNavTokens: 0,
    };
  }
  if (MACRO_INTENT_RE.test(q)) {
    const branches = DUAL_BRANCH_RE.test(q) ? 2 : 1;
    return {
      route: 'macro',
      entrypoint: 'echo_recall_hosted',
      addedTools: VCTX_ADDED_LLM_TOOLS,
      extraRounds: 0,
      branches,
      estimatedNavTokens: branches === 2 ? MACRO_DUAL_BRANCH_BUDGET : MACRO_SINGLE_BRANCH_BUDGET,
    };
  }
  return {
    route: 'micro',
    entrypoint: 'echo_recall_hosted',
    addedTools: VCTX_ADDED_LLM_TOOLS,
    extraRounds: 0,
    estimatedNavTokens: 0,
  };
}

export default {
  DEFAULT_B_TOTAL,
  MIN_PAGE_IN_FLOOR,
  COMFORT_PAGE_IN_THRESHOLD,
  MAX_PAGE_IN_CAP,
  SLOT4_HIGH_WATERMARK,
  SLOT4_HALVE_RATIO,
  DEFAULT_PAGE_TOKENS,
  MACRO_SINGLE_BRANCH_BUDGET,
  MACRO_DUAL_BRANCH_BUDGET,
  BUDGET_ERROR_CODES,
  VCTX_ADDED_LLM_TOOLS,
  arbitrateTurnBudget,
  simulateBudgetTurns,
  assertZeroAddedTools,
  routeCorpusQuery,
};
