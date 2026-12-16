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

import crypto from 'node:crypto';
import { fail, CODES } from '../db/errors.mjs';
import { estimateSegmentedTokens } from '../llm/token-estimate.mjs';

export const TOKENIZER_SPECS = Object.freeze({
  'estimate-tokens-v1': Object.freeze({ id: 'estimate-tokens-v1', scale: 1.0, mode: 'segmented', charsPerToken: 2.2 }),
  'cl100k_base': Object.freeze({ id: 'cl100k_base', scale: 1.06, mode: 'segmented', charsPerToken: 2.05 }),
  'o200k_base': Object.freeze({ id: 'o200k_base', scale: 0.94, mode: 'segmented', charsPerToken: 2.35 }),
  'claude-v3': Object.freeze({ id: 'claude-v3', scale: 1.12, mode: 'segmented', charsPerToken: 1.95 }),
  'deepseek-v3': Object.freeze({ id: 'deepseek-v3', scale: 0.92, mode: 'segmented', charsPerToken: 2.4 }),
  'conservative-char-v1': Object.freeze({ id: 'conservative-char-v1', scale: 1.35, mode: 'char_conservative', charsPerToken: 1.6 }),
  'char-div-2': Object.freeze({ id: 'char-div-2', scale: 1.25, mode: 'char_conservative', charsPerToken: 2.0 }),
});

/**
 * 解析 tokenizerId 到真实计费器规格（P0-06）：不同 tokenizerId 绑定差异化系数与模式，并记录真实计费器。
 */
export function resolveTokenizerSpec(tokenizerId = 'estimate-tokens-v1') {
  const raw = String(tokenizerId || 'estimate-tokens-v1').trim() || 'estimate-tokens-v1';
  if (TOKENIZER_SPECS[raw]) return TOKENIZER_SPECS[raw];
  const low = raw.toLowerCase();
  if (TOKENIZER_SPECS[low]) return TOKENIZER_SPECS[low];
  const scaleMatch = /^scale:(\d+(?:\.\d+)?)$/i.exec(raw);
  if (scaleMatch) {
    const scale = Math.max(0.25, Math.min(4.0, Number(scaleMatch[1])));
    return Object.freeze({
      id: raw,
      scale,
      mode: 'segmented',
      charsPerToken: Number((2.2 / scale).toFixed(4)),
    });
  }
  return Object.freeze({ id: raw, scale: 1.0, mode: 'segmented', charsPerToken: 2.2 });
}

/**
 * 按指定 tokenizerId 估算文本 token 数。
 */
export function estimateTokensForTokenizer(text, tokenizerId = 'estimate-tokens-v1') {
  const s = String(text == null ? '' : text);
  if (!s) return 0;
  const spec = resolveTokenizerSpec(tokenizerId);
  if (spec.mode === 'char_conservative') {
    return Math.max(1, Math.ceil(s.length / spec.charsPerToken));
  }
  return estimateSegmentedTokens(s, { calibrationFactor: spec.scale });
}

/**
 * 按指定 tokenizerId 估算单条消息（含角色与工具调用信封）token 数。
 */
export function estimateMessageTokensForTokenizer(msg, tokenizerId = 'estimate-tokens-v1') {
  if (!msg || typeof msg !== 'object') return 0;
  const spec = resolveTokenizerSpec(tokenizerId);
  let chars = 0;
  if (typeof msg.content === 'string') {
    chars += msg.content.length;
  } else if (Array.isArray(msg.content)) {
    for (const part of msg.content) {
      if (!part) continue;
      if (part.type === 'text' && part.text != null) chars += String(part.text).length;
      else if (part.type === 'image' || part.type === 'image_url') chars += 512;
    }
  }
  if (Array.isArray(msg.tool_calls)) {
    for (const tc of msg.tool_calls) {
      if (!tc) continue;
      chars += String((tc.function && tc.function.name) || '').length;
      chars += String((tc.function && tc.function.arguments) || '').length;
    }
  }
  return Math.ceil(chars / spec.charsPerToken) + 4;
}

/**
 * 按指定 tokenizerId 估算消息数组总 token 数。
 */
export function estimateContextTokensForTokenizer(messages, tokenizerId = 'estimate-tokens-v1') {
  if (!Array.isArray(messages)) return 0;
  let total = 0;
  for (const m of messages) total += estimateMessageTokensForTokenizer(m, tokenizerId);
  return total;
}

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
  INFEASIBLE_HARD_BUDGET: 'INFEASIBLE_HARD_BUDGET',
  SINGLE_PAGE_EXCEEDS_CAP: 'VCTX_SINGLE_PAGE_EXCEEDS_CAP',
  PAGE_IN_EXCEEDS_CAP: 'VCTX_PAGE_IN_EXCEEDS_CAP',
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
  const hasExplicitSinglePage = params.singlePageTokens !== undefined && params.singlePageTokens !== null
    || params.singlePageCap !== undefined && params.singlePageCap !== null;
  const rawSinglePage = params.singlePageTokens ?? params.singlePageCap;
  const singlePageTokens = hasExplicitSinglePage
    ? Math.min(pageCap, Math.max(0, nonNegInt(rawSinglePage, pageCap)))
    : pageCap;
  const generationId = params.generationId != null && String(params.generationId).trim() !== ''
    ? String(params.generationId).trim()
    : null;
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
      generationId,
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
      pageCap,
      singlePageTokens,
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
      // 单页恢复分支同样严守 singlePageTokens 上界（修复剩余 800 vs pageCap=100 脱节）
      B_page_in = Math.min(pageCap, singlePageTokens, remainingAfter);
      mode = 'halved_recovered_single_page';
    } else {
      B_page_in = 0;
      mode = 'waypoint_only_fallback';
    }
  } else if (phase1Remaining >= comfortFloor) {
    B_page_in = Math.min(pageCap, phase1Remaining);
    mode = 'full_page_in';
  } else {
    // 单页降级分支严守 singlePageTokens 上界（修复剩余 800 vs pageCap=100 脱节）
    B_page_in = Math.min(pageCap, singlePageTokens, phase1Remaining);
    mode = 'degraded_single_page';
  }

  const fixedSum = C_S123 + C_S4_after + C_nav_after + C_S6_reserve;
  if (fixedSum + B_page_in > B_total) {
    B_page_in = Math.max(0, B_total - fixedSum);
  }
  const total = fixedSum + B_page_in;
  const overflow = total > B_total;
  const effectiveSlotUnit = singlePageTokens > 0 ? Math.min(DEFAULT_PAGE_TOKENS, singlePageTokens) : DEFAULT_PAGE_TOKENS;

  return {
    ok: !overflow,
    infeasible: false,
    code: null,
    generationId,
    B_total,
    phase1Remaining,
    remainingAfter,
    halved,
    recoveredPageIn: halved && B_page_in >= Math.min(minPageIn, singlePageTokens > 0 ? singlePageTokens : minPageIn),
    slot4WatermarkRatio: Math.round(slot4WatermarkRatio * 10000) / 10000,
    C_S123,
    C_S4_before,
    C_S4_after,
    C_nav_before,
    C_nav_after,
    C_S6_reserve,
    B_page_in,
    pageCap,
    singlePageTokens,
    pageSlots: effectiveSlotUnit > 0 ? Math.floor(B_page_in / effectiveSlotUnit) : 0,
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

// ── RFC v4.3 §1.3 单一代际预算账户（ECHO × 换气共享不可变代际与终态结算） ──────────

function generateBudgetGenerationId(sessionId = 'default') {
  const safeSess = String(sessionId || 'default').replace(/[^A-Za-z0-9._-]/g, '_').slice(0, 24) || 'default';
  return `tbg_${safeSess}_${Date.now().toString(36)}_${crypto.randomBytes(4).toString('hex')}`;
}

function normalizeFixedCosts(fixedCosts) {
  if (typeof fixedCosts === 'number') {
    const total = nonNegInt(fixedCosts, 0);
    return Object.freeze({ s123: total, history: 0, nav: 0, inputReserve: 0, total });
  }
  const fc = fixedCosts && typeof fixedCosts === 'object' ? fixedCosts : {};
  const s123 = nonNegInt(fc.s123 ?? fc.C_S123, 0);
  const history = nonNegInt(fc.history ?? fc.C_S4, 0);
  const nav = nonNegInt(fc.nav ?? fc.C_nav, 0);
  const inputReserve = nonNegInt(fc.inputReserve ?? fc.C_S6_reserve, 0);
  const explicitTotal = fc.total !== undefined && fc.total !== null ? nonNegInt(fc.total, -1) : -1;
  const total = explicitTotal >= 0 ? explicitTotal : (s123 + history + nav + inputReserve);
  return Object.freeze({ s123, history, nav, inputReserve, total });
}

function freezeListItems(list) {
  if (!Array.isArray(list) || list.length === 0) return Object.freeze([]);
  return Object.freeze(list.map((item) => (item && typeof item === 'object' ? Object.freeze({ ...item }) : item)));
}

/**
 * 创建单轮不可变预算代际对象（RFC v4.3 §1.3）。
 * 同一回合内的 ECHO 召回、冷回页预留、dSB 打包与换气结算必须共享同一 `generationId`。
 */
export function createTurnBudgetGeneration({
  generationId = null,
  sessionId = 'default',
  budgetTokens = DEFAULT_B_TOTAL,
  tokenizerId = 'estimate-tokens-v1',
  fixedCosts = 0,
  caps = {},
  activePtrSnapshot = [],
  pagedOutPtrSnapshot = [],
  reservations = [],
  stagedPageIns = [],
} = {}) {
  const sid = String(sessionId || 'default');
  const genId = generationId != null && String(generationId).trim() !== ''
    ? String(generationId).trim()
    : generateBudgetGenerationId(sid);
  const totalBudget = Math.max(1, nonNegInt(budgetTokens, DEFAULT_B_TOTAL));
  const rawCaps = caps && typeof caps === 'object' ? caps : {};
  const pageInTokens = Math.min(
    MAX_PAGE_IN_CAP,
    Math.min(totalBudget, nonNegInt(rawCaps.pageInTokens ?? rawCaps.pageCap, Math.min(MAX_PAGE_IN_CAP, totalBudget))),
  );
  const singlePageTokens = rawCaps.singlePageTokens !== undefined && rawCaps.singlePageTokens !== null
    ? Math.min(pageInTokens, nonNegInt(rawCaps.singlePageTokens, pageInTokens))
    : pageInTokens;
  const echoTokens = rawCaps.echoTokens !== undefined && rawCaps.echoTokens !== null
    ? Math.min(totalBudget, nonNegInt(rawCaps.echoTokens, totalBudget))
    : totalBudget;
  const memoryTokens = rawCaps.memoryTokens !== undefined && rawCaps.memoryTokens !== null
    ? Math.min(totalBudget, nonNegInt(rawCaps.memoryTokens, totalBudget))
    : totalBudget;

  const tokSpec = resolveTokenizerSpec(tokenizerId);

  return Object.freeze({
    generationId: genId,
    sessionId: sid,
    budgetTokens: totalBudget,
    tokenizerId: tokSpec.id,
    tokenizerSpec: tokSpec,
    fixedCosts: normalizeFixedCosts(fixedCosts),
    caps: Object.freeze({
      echoTokens,
      pageInTokens,
      singlePageTokens,
      memoryTokens,
    }),
    activePtrSnapshot: freezeListItems(activePtrSnapshot),
    pagedOutPtrSnapshot: freezeListItems(pagedOutPtrSnapshot),
    reservations: freezeListItems(reservations),
    stagedPageIns: freezeListItems(stagedPageIns),
  });
}

function normalizeCostItem(item, idx, fallbackKind) {
  if (!item || typeof item !== 'object') return null;
  const tokens = nonNegInt(item.tokens ?? item.tokenCost ?? item.tokenReservation, 0);
  return {
    ...item,
    id: item.id != null ? String(item.id) : `${fallbackKind}-${idx}`,
    ptr: item.ptr != null ? String(item.ptr).trim() : null,
    tokens,
    priority: Number.isFinite(Number(item.priority)) ? Number(item.priority) : 50,
    required: Boolean(item.required === true || item.isHardConstraint === true || item.pinnedHardConstraint === true),
    order: idx,
  };
}

/**
 * 全材料序列化后对同一预算代际执行最终硬约束校验与复算结算（RFC v4.3 §1.3）。
 *
 * 强制校验三条硬方程：
 *   1. C_fixed + C_echo + C_page + C_memory + C_tail <= budgetTokens
 *   2. C_page <= caps.pageInTokens
 *   3. forall p in pageIns, C_p <= caps.singlePageTokens
 *
 * 超限时按优先级撤销可选暂存回页与可选记忆注入并复算；
 * 若硬约束仍不可行，返回结构化 `{ ok: false, infeasible: true, code: 'INFEASIBLE_HARD_BUDGET', committedPageIns: [], certificate }`。
 */
export function settleTurnBudgetGeneration(generation, serialized = {}) {
  const gen = (generation && typeof generation === 'object' && generation.caps && generation.generationId)
    ? generation
    : createTurnBudgetGeneration(generation || {});
  const s = serialized && typeof serialized === 'object' ? serialized : {};

  const budgetTokens = gen.budgetTokens;
  const caps = gen.caps;
  const tokSpec = resolveTokenizerSpec(s.tokenizerId || gen.tokenizerId || 'estimate-tokens-v1');
  const tokenizerId = tokSpec.id;

  const fixedTokens = s.fixedTokens !== undefined && s.fixedTokens !== null
    ? nonNegInt(s.fixedTokens, gen.fixedCosts.total)
    : gen.fixedCosts.total;
  const tailTokens = nonNegInt(s.tailTokens, 0);

  // ECHO 费用：支持直接传标量或条目列表（可按优先级撤销可选 ECHO 注入）
  let echoItems = [];
  let fixedEchoTokens = 0;
  if (Array.isArray(s.echoItems)) {
    echoItems = s.echoItems.map((it, i) => normalizeCostItem(it, i, 'echo')).filter(Boolean);
  } else if (s.echoTokens !== undefined && s.echoTokens !== null) {
    fixedEchoTokens = nonNegInt(s.echoTokens, 0);
  } else {
    for (const r of gen.reservations) {
      if (r && r.kind === 'echo') fixedEchoTokens += nonNegInt(r.tokens, 0);
    }
  }

  // 暂存冷回页条目
  const rawPages = Array.isArray(s.pageInItems)
    ? s.pageInItems
    : (Array.isArray(s.stagedPageIns) ? s.stagedPageIns : gen.stagedPageIns);
  let activePages = rawPages.map((p, i) => normalizeCostItem(p, i, 'page')).filter(Boolean);

  // 记忆候选条目（或标量 memoryTokens）
  let activeMemory = [];
  let fixedMemoryTokens = 0;
  if (Array.isArray(s.memoryItems)) {
    activeMemory = s.memoryItems.map((m, i) => normalizeCostItem(m, i, 'mem')).filter(Boolean);
  } else if (s.memoryTokens !== undefined && s.memoryTokens !== null) {
    fixedMemoryTokens = nonNegInt(s.memoryTokens, 0);
  } else {
    for (const r of gen.reservations) {
      if (r && r.kind === 'memory') fixedMemoryTokens += nonNegInt(r.tokens, 0);
    }
  }

  const revokedPageIns = [];
  const revokedMemoryItems = [];
  const revokedEchoItems = [];
  const violations = [];

  // ── 方程 3：forall p, C_p <= caps.singlePageTokens ──
  const nextPages = [];
  for (const p of activePages) {
    if (p.tokens > caps.singlePageTokens) {
      if (p.required) {
        violations.push({
          constraint: 'SINGLE_PAGE_CAP',
          code: BUDGET_ERROR_CODES.SINGLE_PAGE_EXCEEDS_CAP,
          ptr: p.ptr,
          id: p.id,
          tokens: p.tokens,
          cap: caps.singlePageTokens,
          excessTokens: p.tokens - caps.singlePageTokens,
        });
        nextPages.push(p);
      } else {
        revokedPageIns.push({
          ...p,
          revokedReason: BUDGET_ERROR_CODES.SINGLE_PAGE_EXCEEDS_CAP,
          cap: caps.singlePageTokens,
        });
      }
    } else {
      nextPages.push(p);
    }
  }
  activePages = nextPages;

  const pickDropIndex = (arr) => {
    let dropIdx = -1;
    for (let i = 0; i < arr.length; i += 1) {
      const a = arr[i];
      if (a.required) continue;
      if (dropIdx < 0) {
        dropIdx = i;
        continue;
      }
      const b = arr[dropIdx];
      if (a.priority > b.priority || (a.priority === b.priority && a.order > b.order)) {
        dropIdx = i;
      }
    }
    return dropIdx;
  };

  const sumTokens = (arr) => arr.reduce((acc, x) => acc + x.tokens, 0);

  // ── 方程 2：C_page <= caps.pageInTokens ──
  while (sumTokens(activePages) > caps.pageInTokens) {
    const dropIdx = pickDropIndex(activePages);
    if (dropIdx < 0) break;
    const [removed] = activePages.splice(dropIdx, 1);
    revokedPageIns.push({
      ...removed,
      revokedReason: BUDGET_ERROR_CODES.PAGE_IN_EXCEEDS_CAP,
      cap: caps.pageInTokens,
    });
  }

  // 分项上限裁剪：C_echo <= caps.echoTokens、C_memory <= caps.memoryTokens
  while (fixedEchoTokens + sumTokens(echoItems) > caps.echoTokens) {
    const dropIdx = pickDropIndex(echoItems);
    if (dropIdx < 0) break;
    const [removed] = echoItems.splice(dropIdx, 1);
    revokedEchoItems.push({ ...removed, revokedReason: 'ECHO_CAP_EXCEEDED', cap: caps.echoTokens });
  }
  while (fixedMemoryTokens + sumTokens(activeMemory) > caps.memoryTokens) {
    const dropIdx = pickDropIndex(activeMemory);
    if (dropIdx < 0) break;
    const [removed] = activeMemory.splice(dropIdx, 1);
    revokedMemoryItems.push({ ...removed, revokedReason: 'MEMORY_CAP_EXCEEDED', cap: caps.memoryTokens });
  }

  // ── 方程 1：C_fixed + C_echo + C_page + C_memory + C_tail <= budgetTokens ──
  const computeTotal = () => fixedTokens
    + fixedEchoTokens + sumTokens(echoItems)
    + sumTokens(activePages)
    + fixedMemoryTokens + sumTokens(activeMemory)
    + tailTokens;

  while (computeTotal() > budgetTokens) {
    // 先撤销可选暂存回页，再撤销可选记忆条目，再撤销可选 ECHO 条目
    const pageDrop = pickDropIndex(activePages);
    if (pageDrop >= 0) {
      const [removed] = activePages.splice(pageDrop, 1);
      revokedPageIns.push({ ...removed, revokedReason: 'TOTAL_BUDGET_EXCEEDED', budgetTokens });
      continue;
    }
    const memDrop = pickDropIndex(activeMemory);
    if (memDrop >= 0) {
      const [removed] = activeMemory.splice(memDrop, 1);
      revokedMemoryItems.push({ ...removed, revokedReason: 'TOTAL_BUDGET_EXCEEDED', budgetTokens });
      continue;
    }
    const echoDrop = pickDropIndex(echoItems);
    if (echoDrop >= 0) {
      const [removed] = echoItems.splice(echoDrop, 1);
      revokedEchoItems.push({ ...removed, revokedReason: 'TOTAL_BUDGET_EXCEEDED', budgetTokens });
      continue;
    }
    break;
  }

  const finalEchoTokens = fixedEchoTokens + sumTokens(echoItems);
  const finalPageInTokens = sumTokens(activePages);
  const finalMemoryTokens = fixedMemoryTokens + sumTokens(activeMemory);
  const finalTotalTokens = fixedTokens + finalEchoTokens + finalPageInTokens + finalMemoryTokens + tailTokens;

  if (finalPageInTokens > caps.pageInTokens) {
    violations.push({
      constraint: 'PAGE_IN_CAP',
      code: BUDGET_ERROR_CODES.PAGE_IN_EXCEEDS_CAP,
      tokens: finalPageInTokens,
      cap: caps.pageInTokens,
      excessTokens: finalPageInTokens - caps.pageInTokens,
    });
  }
  if (finalEchoTokens > caps.echoTokens) {
    violations.push({
      constraint: 'ECHO_CAP',
      code: BUDGET_ERROR_CODES.INFEASIBLE_HARD_BUDGET,
      tokens: finalEchoTokens,
      cap: caps.echoTokens,
      excessTokens: finalEchoTokens - caps.echoTokens,
    });
  }
  if (finalMemoryTokens > caps.memoryTokens) {
    violations.push({
      constraint: 'MEMORY_CAP',
      code: BUDGET_ERROR_CODES.INFEASIBLE_HARD_BUDGET,
      tokens: finalMemoryTokens,
      cap: caps.memoryTokens,
      excessTokens: finalMemoryTokens - caps.memoryTokens,
    });
  }
  if (finalTotalTokens > budgetTokens) {
    violations.push({
      constraint: 'TOTAL_BUDGET',
      code: BUDGET_ERROR_CODES.INFEASIBLE_HARD_BUDGET,
      tokens: finalTotalTokens,
      cap: budgetTokens,
      excessTokens: finalTotalTokens - budgetTokens,
    });
  }

  const costs = Object.freeze({
    fixed: fixedTokens,
    echo: finalEchoTokens,
    pageIn: finalPageInTokens,
    memory: finalMemoryTokens,
    tail: tailTokens,
    total: finalTotalTokens,
  });

  if (violations.length > 0) {
    // 硬不可行：回滚全部暂存回页，绝不污染热集 activePtrs，返回逐项费用证书！
    const allRevokedPages = [
      ...revokedPageIns,
      ...activePages.map((p) => ({ ...p, revokedReason: BUDGET_ERROR_CODES.INFEASIBLE_HARD_BUDGET })),
    ];
    const certificate = Object.freeze({
      code: BUDGET_ERROR_CODES.INFEASIBLE_HARD_BUDGET,
      generationId: gen.generationId,
      sessionId: gen.sessionId,
      tokenizerId,
      tokenizerSpec: tokSpec,
      budgetTokens,
      caps: { ...caps },
      costs,
      excessTokens: Math.max(
        0,
        finalTotalTokens - budgetTokens,
        finalPageInTokens - caps.pageInTokens,
        ...violations.map((v) => Number(v.excessTokens) || 0),
      ),
      violations,
    });
    return {
      ok: false,
      infeasible: true,
      code: BUDGET_ERROR_CODES.INFEASIBLE_HARD_BUDGET,
      generationId: gen.generationId,
      sessionId: gen.sessionId,
      tokenizerId,
      tokenizerSpec: tokSpec,
      budgetTokens,
      caps: { ...caps },
      costs,
      committedPageIns: [],
      revokedPageIns: allRevokedPages,
      acceptedMemoryItems: [],
      revokedMemoryItems: [...revokedMemoryItems, ...activeMemory],
      acceptedEchoItems: [],
      revokedEchoItems: [...revokedEchoItems, ...echoItems],
      certificate,
    };
  }

  return {
    ok: true,
    infeasible: false,
    code: null,
    generationId: gen.generationId,
    sessionId: gen.sessionId,
    tokenizerId,
    tokenizerSpec: tokSpec,
    budgetTokens,
    caps: { ...caps },
    costs,
    committedPageIns: activePages,
    revokedPageIns,
    acceptedMemoryItems: activeMemory,
    revokedMemoryItems,
    acceptedEchoItems: echoItems,
    revokedEchoItems,
    certificate: null,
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
  TOKENIZER_SPECS,
  resolveTokenizerSpec,
  estimateTokensForTokenizer,
  estimateMessageTokensForTokenizer,
  estimateContextTokensForTokenizer,
  arbitrateTurnBudget,
  createTurnBudgetGeneration,
  settleTurnBudgetGeneration,
  simulateBudgetTurns,
  assertZeroAddedTools,
  routeCorpusQuery,
};
