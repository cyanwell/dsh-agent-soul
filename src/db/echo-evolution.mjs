// src/db/echo-evolution.mjs —— Darwin-ECHO 权重竞争进化 + 双裁判（Golden Benchmark + LLM 判官盲评）引擎
// ============================================================================
// 核心职责：
//   1. 参数基因组定义（DEFAULT_ECHO_GENOME）与严格物理边界（GENOME_BOUNDS + validateAndClampGenome）；
//   2. 确定性可复现 PRNG（Mulberry32）驱动的变异、交叉与锦标赛选择；
//   3. 第一裁判：Golden Benchmark 客观复合适应度（[0, 100]）+ 子项硬回退红线校验；
//   4. 第二裁判：LLM 判官 A/B 盲评协议 —— 正反双序置换彻底消除位置偏置、强隐私脱敏、
//      严格题目/token 预算护栏、安全 JSON 解析（畸形输出降级 tie 绝不崩溃）、默认绝不暗中联网烧钱；
//   5. 双闸门晋级铁律（客观分达标无硬回退 + 可选 LLM 判官净胜率 >= 0.55）+ <dataDir>/echo-genome.json
//      原子热落盘与最近 20 代历史回滚。

import { createHash, createHmac, randomUUID, timingSafeEqual } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { PUBLIC_VIEWER, redactForViewer } from '../security/audience-policy.mjs';

export const GENOME_SCHEMA_VERSION = 1;
export const MAX_GENOME_HISTORY = 20;
export const GENOME_FILENAME = 'echo-genome.json';

export const INTENT_KEYS = Object.freeze(['exact_symbol', 'semantic', 'temporal', 'balanced']);

export const DEFAULT_LLM_JUDGE_MAX_CASES = 8;
export const HARD_LLM_JUDGE_MAX_CASES = 20;
export const DEFAULT_LLM_JUDGE_MIN_WIN_RATE = 0.55;
export const DEFAULT_LLM_JUDGE_MAX_PROMPT_CHARS = 3200;
export const DEFAULT_LLM_JUDGE_MAX_OUTPUT_TOKENS = 256;

// 严格对齐 src/db/echo-hybrid-search.mjs 现有默认值
export const DEFAULT_ECHO_GENOME = Object.freeze({
  intentWeights: Object.freeze({
    exact_symbol: Object.freeze({ fts: 0.55, vector: 0.25, ledger: 0.20 }),
    semantic: Object.freeze({ fts: 0.25, vector: 0.55, ledger: 0.20 }),
    temporal: Object.freeze({ fts: 0.35, vector: 0.30, ledger: 0.35 }),
    balanced: Object.freeze({ fts: 0.40, vector: 0.40, ledger: 0.20 }),
  }),
  cragHighConf: 0.62,
  cragAbstainConf: 0.26,
  cragMinLexical: 0.15,
  ledgerNormFloor: 0.65,
  ledgerNormSlope: 0.45,
  supersededPenalty: 0.25,
  exactSymbolBoost: 0.65,
  negationBoost: 1.25,
  rrfK: 60,
});

// 严格物理边界与硬不变量：绝不允许变异出负权重、0 弃权阈值或倒挂 CRAG 区间
export const GENOME_BOUNDS = Object.freeze({
  intentWeight: Object.freeze({ min: 0.05, max: 0.85 }),
  cragHighConf: Object.freeze({ min: 0.45, max: 0.90 }),
  cragAbstainConf: Object.freeze({ min: 0.10, max: 0.55 }),
  cragMinGap: 0.15, // 强制不变量：cragHighConf >= cragAbstainConf + 0.15
  cragMinLexical: Object.freeze({ min: 0.05, max: 0.45 }),
  ledgerNormFloor: Object.freeze({ min: 0.20, max: 1.00 }),
  ledgerNormSlope: Object.freeze({ min: 0.10, max: 0.80 }),
  supersededPenalty: Object.freeze({ min: 0.05, max: 0.50 }),
  exactSymbolBoost: Object.freeze({ min: 0.20, max: 1.20 }),
  negationBoost: Object.freeze({ min: 1.05, max: 1.60 }),
  rrfK: Object.freeze({ min: 20, max: 100, integer: true }),
});

const SCALAR_KEYS = Object.freeze([
  'cragHighConf',
  'cragAbstainConf',
  'cragMinLexical',
  'ledgerNormFloor',
  'ledgerNormSlope',
  'supersededPenalty',
  'exactSymbolBoost',
  'negationBoost',
  'rrfK',
]);

// ============================================================================
// 1. 确定性可复现 PRNG（Mulberry32）
// ============================================================================

export function createSeededRng(seed = 42) {
  let state = (Number(seed) >>> 0) || 1;
  const initialSeed = state;

  function next() {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  }

  function gaussian() {
    // Box-Muller（带下限保护避免 log(0)）
    const u1 = Math.max(1e-12, next());
    const u2 = next();
    return Math.sqrt(-2.0 * Math.log(u1)) * Math.cos(2.0 * Math.PI * u2);
  }

  function range(min, max) {
    return min + next() * (max - min);
  }

  function int(min, maxInclusive) {
    return Math.floor(range(min, maxInclusive + 1));
  }

  function pick(arr) {
    if (!Array.isArray(arr) || arr.length === 0) return undefined;
    return arr[Math.floor(next() * arr.length)];
  }

  return {
    seed: initialSeed,
    next,
    gaussian,
    range,
    int,
    pick,
  };
}

function asRngFn(rng) {
  if (typeof rng === 'function') return rng;
  if (rng && typeof rng.next === 'function') return () => rng.next();
  return createSeededRng(42).next;
}

function gaussianFromRng(rng) {
  if (rng && typeof rng.gaussian === 'function') return rng.gaussian();
  const fn = asRngFn(rng);
  const u1 = Math.max(1e-12, fn());
  const u2 = fn();
  return Math.sqrt(-2.0 * Math.log(u1)) * Math.cos(2.0 * Math.PI * u2);
}

// ============================================================================
// 2. 基因组钳制、不变量校验、变异、交叉与锦标赛选择
// ============================================================================

function round4(n) {
  return Number(Number(n).toFixed(4));
}

function clamp(v, min, max, fallback) {
  const num = Number(v);
  if (!Number.isFinite(num)) return fallback;
  return Math.max(min, Math.min(max, num));
}

function normalizeIntentTriple(rawTriple, fallbackTriple) {
  const wMin = GENOME_BOUNDS.intentWeight.min;
  const wMax = GENOME_BOUNDS.intentWeight.max;
  const src = (rawTriple && typeof rawTriple === 'object') ? rawTriple : fallbackTriple;
  const keys = ['fts', 'vector', 'ledger'];

  // 先钳制到 [wMin, wMax] 并转为超额量 e_i = val_i - wMin ∈ [0, cap]
  // 目标：∑ e_i = targetExcess = 1 - 3 * wMin，且 0 <= e_i <= cap = wMax - wMin
  const cap = wMax - wMin;
  const targetExcess = 1 - 3 * wMin;
  const excess = {};
  for (const k of keys) {
    const v = clamp(src[k], wMin, wMax, fallbackTriple[k]);
    excess[k] = Math.max(0, v - wMin);
  }

  // Water-filling 精确盒约束单纯形投影（3 维最多 2 轮即可精确收敛）
  const locked = new Set();
  let remaining = targetExcess;
  for (let round = 0; round < 3; round += 1) {
    const freeKeys = keys.filter((k) => !locked.has(k));
    if (freeKeys.length === 0) break;
    const freeSum = freeKeys.reduce((acc, k) => acc + excess[k], 0);
    let overflowed = false;
    for (const k of freeKeys) {
      const scaled = freeSum > 1e-12 ? (excess[k] / freeSum) * remaining : (remaining / freeKeys.length);
      if (scaled > cap) {
        excess[k] = cap;
        locked.add(k);
        remaining -= cap;
        overflowed = true;
      } else {
        excess[k] = Math.max(0, scaled);
      }
    }
    if (!overflowed) break;
  }

  const norm = {
    fts: round4(Math.max(wMin, Math.min(wMax, wMin + excess.fts))),
    vector: round4(Math.max(wMin, Math.min(wMax, wMin + excess.vector))),
    ledger: round4(Math.max(wMin, Math.min(wMax, wMin + excess.ledger))),
  };

  // 将 <= 0.0002 的四舍五入尾差分配到有余量吸收的通道上，保证三项精确之和 === 1.0000
  const drift = round4(1 - (norm.fts + norm.vector + norm.ledger));
  if (drift !== 0) {
    const sorted = [...keys].sort((a, b) => (drift > 0 ? norm[a] - norm[b] : norm[b] - norm[a]));
    for (const k of sorted) {
      const candidate = round4(norm[k] + drift);
      if (candidate >= wMin - 1e-9 && candidate <= wMax + 1e-9) {
        norm[k] = candidate;
        break;
      }
    }
  }

  return norm;
}

/**
 * 校验并钳制基因组到严格物理边界内，保证所有不变量成立：
 *  - 四套 intentWeights 每项在 [0.05, 0.85] 且和精确等于 1.0；
 *  - cragHighConf >= cragAbstainConf + 0.15；
 *  - 所有标量在 GENOME_BOUNDS 范围内，rrfK 为 [20, 100] 整数。
 */
export function validateAndClampGenome(input) {
  const src = (input && typeof input === 'object') ? input : {};
  const srcIntents = (src.intentWeights && typeof src.intentWeights === 'object') ? src.intentWeights : {};

  const intentWeights = {};
  for (const key of INTENT_KEYS) {
    const fallback = DEFAULT_ECHO_GENOME.intentWeights[key];
    // 兼容调用方传 ledger_temporal 别名
    const rawTriple = srcIntents[key] || (key === 'temporal' ? srcIntents.ledger_temporal : null);
    intentWeights[key] = normalizeIntentTriple(rawTriple, fallback);
  }

  let cragHighConf = round4(clamp(
    src.cragHighConf,
    GENOME_BOUNDS.cragHighConf.min,
    GENOME_BOUNDS.cragHighConf.max,
    DEFAULT_ECHO_GENOME.cragHighConf,
  ));
  let cragAbstainConf = round4(clamp(
    src.cragAbstainConf,
    GENOME_BOUNDS.cragAbstainConf.min,
    GENOME_BOUNDS.cragAbstainConf.max,
    DEFAULT_ECHO_GENOME.cragAbstainConf,
  ));

  // 强制 CRAG 区间不变量：cragHighConf >= cragAbstainConf + 0.15
  const minGap = GENOME_BOUNDS.cragMinGap;
  if (cragHighConf < cragAbstainConf + minGap - 1e-9) {
    const raisedHigh = round4(Math.min(GENOME_BOUNDS.cragHighConf.max, cragAbstainConf + minGap));
    cragHighConf = raisedHigh;
    if (cragHighConf < cragAbstainConf + minGap - 1e-9) {
      cragAbstainConf = round4(Math.max(GENOME_BOUNDS.cragAbstainConf.min, cragHighConf - minGap));
    }
  }

  return {
    intentWeights,
    cragHighConf,
    cragAbstainConf,
    cragMinLexical: round4(clamp(
      src.cragMinLexical,
      GENOME_BOUNDS.cragMinLexical.min,
      GENOME_BOUNDS.cragMinLexical.max,
      DEFAULT_ECHO_GENOME.cragMinLexical,
    )),
    ledgerNormFloor: round4(clamp(
      src.ledgerNormFloor,
      GENOME_BOUNDS.ledgerNormFloor.min,
      GENOME_BOUNDS.ledgerNormFloor.max,
      DEFAULT_ECHO_GENOME.ledgerNormFloor,
    )),
    ledgerNormSlope: round4(clamp(
      src.ledgerNormSlope,
      GENOME_BOUNDS.ledgerNormSlope.min,
      GENOME_BOUNDS.ledgerNormSlope.max,
      DEFAULT_ECHO_GENOME.ledgerNormSlope,
    )),
    supersededPenalty: round4(clamp(
      src.supersededPenalty,
      GENOME_BOUNDS.supersededPenalty.min,
      GENOME_BOUNDS.supersededPenalty.max,
      DEFAULT_ECHO_GENOME.supersededPenalty,
    )),
    exactSymbolBoost: round4(clamp(
      src.exactSymbolBoost,
      GENOME_BOUNDS.exactSymbolBoost.min,
      GENOME_BOUNDS.exactSymbolBoost.max,
      DEFAULT_ECHO_GENOME.exactSymbolBoost,
    )),
    negationBoost: round4(clamp(
      src.negationBoost,
      GENOME_BOUNDS.negationBoost.min,
      GENOME_BOUNDS.negationBoost.max,
      DEFAULT_ECHO_GENOME.negationBoost,
    )),
    rrfK: Math.round(clamp(
      src.rrfK,
      GENOME_BOUNDS.rrfK.min,
      GENOME_BOUNDS.rrfK.max,
      DEFAULT_ECHO_GENOME.rrfK,
    )),
  };
}

export function serializeGenomeKey(genome) {
  return JSON.stringify(validateAndClampGenome(genome));
}

/**
 * 确定性高斯变异：对父代基因组的权重与标量施加有界扰动，必经 validateAndClampGenome 钳制。
 */
export function mutateGenome(parent, rng = createSeededRng(42), scale = 0.18) {
  const base = validateAndClampGenome(parent);
  const rand = asRngFn(rng);
  const sigma = Math.max(0.01, Math.min(1.0, Number(scale) || 0.18));
  const next = structuredClone(base);
  let mutatedCount = 0;

  // 1. 变异各意图三路权重
  for (const key of INTENT_KEYS) {
    if (rand() < 0.55) {
      const triple = next.intentWeights[key];
      const span = GENOME_BOUNDS.intentWeight.max - GENOME_BOUNDS.intentWeight.min;
      triple.fts += gaussianFromRng(rng) * span * sigma * 0.45;
      triple.vector += gaussianFromRng(rng) * span * sigma * 0.45;
      triple.ledger += gaussianFromRng(rng) * span * sigma * 0.45;
      mutatedCount += 1;
    }
  }

  // 2. 变异标量基因
  for (const key of SCALAR_KEYS) {
    if (rand() < 0.45) {
      const b = GENOME_BOUNDS[key];
      const span = b.max - b.min;
      const delta = gaussianFromRng(rng) * span * sigma * 0.50;
      next[key] = b.integer ? Math.round(next[key] + delta) : (next[key] + delta);
      mutatedCount += 1;
    }
  }

  // 若全部概率未命中，强制扰动一个随机标量维度以防退化为无变化拷贝
  if (mutatedCount === 0) {
    const pickIdx = Math.floor(rand() * SCALAR_KEYS.length);
    const key = SCALAR_KEYS[pickIdx];
    const b = GENOME_BOUNDS[key];
    const span = b.max - b.min;
    const step = (rand() < 0.5 ? -1 : 1) * Math.max(b.integer ? 2 : 0.02, span * sigma * 0.35);
    next[key] = b.integer ? Math.round(next[key] + step) : (next[key] + step);
  }

  return validateAndClampGenome(next);
}

/**
 * 确定性双亲交叉（混合算术交叉 + 均匀选择），输出必经 validateAndClampGenome 校验。
 */
export function crossoverGenome(parentA, parentB, rng = createSeededRng(42)) {
  const a = validateAndClampGenome(parentA);
  const b = validateAndClampGenome(parentB);
  const rand = asRngFn(rng);
  const child = { intentWeights: {} };

  for (const key of INTENT_KEYS) {
    const wa = a.intentWeights[key];
    const wb = b.intentWeights[key];
    const mode = rand();
    if (mode < 0.30) {
      child.intentWeights[key] = { ...wa };
    } else if (mode < 0.60) {
      child.intentWeights[key] = { ...wb };
    } else {
      const alpha = 0.2 + rand() * 0.6;
      child.intentWeights[key] = {
        fts: wa.fts * alpha + wb.fts * (1 - alpha),
        vector: wa.vector * alpha + wb.vector * (1 - alpha),
        ledger: wa.ledger * alpha + wb.ledger * (1 - alpha),
      };
    }
  }

  for (const key of SCALAR_KEYS) {
    const mode = rand();
    if (mode < 0.35) {
      child[key] = a[key];
    } else if (mode < 0.70) {
      child[key] = b[key];
    } else {
      const alpha = 0.2 + rand() * 0.6;
      const blended = a[key] * alpha + b[key] * (1 - alpha);
      child[key] = GENOME_BOUNDS[key].integer ? Math.round(blended) : blended;
    }
  }

  return validateAndClampGenome(child);
}

/**
 * 锦标赛选择：随机抽 k 个个体返回客观适应度最高者。
 */
export function tournamentSelect(evaluatedPopulation, rng = createSeededRng(42), tournamentSize = 3) {
  if (!Array.isArray(evaluatedPopulation) || evaluatedPopulation.length === 0) {
    throw new Error('tournamentSelect requires a non-empty population');
  }
  const rand = asRngFn(rng);
  const k = Math.max(1, Math.min(evaluatedPopulation.length, Math.trunc(Number(tournamentSize) || 3)));
  let best = null;
  for (let i = 0; i < k; i += 1) {
    const idx = Math.floor(rand() * evaluatedPopulation.length);
    const cand = evaluatedPopulation[idx];
    if (!best || cand.objectiveScore > best.objectiveScore) {
      best = cand;
    }
  }
  return best;
}

/**
 * 计算两个基因组之间的清晰差异列表（用于审计与 CLI 汇报）。
 */
export function diffGenomes(before, after) {
  const a = validateAndClampGenome(before);
  const b = validateAndClampGenome(after);
  const diffs = [];

  for (const intentKey of INTENT_KEYS) {
    for (const ch of ['fts', 'vector', 'ledger']) {
      const va = a.intentWeights[intentKey][ch];
      const vb = b.intentWeights[intentKey][ch];
      if (Math.abs(vb - va) >= 1e-4) {
        diffs.push({
          field: `intentWeights.${intentKey}.${ch}`,
          before: va,
          after: vb,
          delta: round4(vb - va),
        });
      }
    }
  }

  for (const key of SCALAR_KEYS) {
    const va = a[key];
    const vb = b[key];
    if (Math.abs(vb - va) >= 1e-4) {
      diffs.push({
        field: key,
        before: va,
        after: vb,
        delta: GENOME_BOUNDS[key].integer ? Math.round(vb - va) : round4(vb - va),
      });
    }
  }

  return diffs;
}

// ============================================================================
// 3. 第一裁判：Golden Benchmark 客观复合适应度（[0, 100]）+ 硬回退检查
// ============================================================================

export const OBJECTIVE_WEIGHTS = Object.freeze({
  RecallAt5: 28,
  MRRAt10: 24,
  StaleFactSuppressionRate: 18,
  NegationTop1Acc: 12,
  AbstainPrecision: 18,
  FalseAbstainPenaltyRate: 60, // 每 1% 误弃权扣 0.6 分，上限 35 分
  FalseAbstainPenaltyCap: 35,
  LatencyBudgetMs: 30,
  LatencyPenaltyPerMs: 0.5,
  LatencyPenaltyCap: 20,
});

function extractBenchMetrics(benchInput, diagnosticsArg = null) {
  const metrics = (benchInput && benchInput.metrics && typeof benchInput.metrics === 'object')
    ? benchInput.metrics
    : (benchInput || {});
  const diagnostics = diagnosticsArg
    || (benchInput && benchInput.diagnostics && typeof benchInput.diagnostics === 'object' ? benchInput.diagnostics : {});

  const falseAbstainRate = Number.isFinite(Number(diagnostics.FalseAbstainRate))
    ? Number(diagnostics.FalseAbstainRate)
    : (Number.isFinite(Number(metrics.FalseAbstainRate)) ? Number(metrics.FalseAbstainRate) : 0);

  return {
    RecallAt5: Math.max(0, Math.min(1, Number(metrics.RecallAt5) || 0)),
    MRRAt10: Math.max(0, Math.min(1, Number(metrics.MRRAt10) || 0)),
    StaleFactSuppressionRate: Math.max(0, Math.min(1, Number(metrics.StaleFactSuppressionRate) || 0)),
    NegationTop1Acc: Math.max(0, Math.min(1, Number(metrics.NegationTop1Acc) || 0)),
    AbstainPrecision: Math.max(0, Math.min(1, Number(metrics.AbstainPrecision) || 0)),
    P95LatencyMs: Math.max(0, Number(metrics.P95LatencyMs) || 0),
    FalseAbstainRate: Math.max(0, Math.min(1, falseAbstainRate)),
  };
}

/**
 * 第一裁判：综合 80 题 Golden Benchmark 全部 6 项硬指标 + FalseAbstainRate 惩罚 + P95 > 30ms 延迟惩罚，
 * 输出 [0, 100] 精确客观复合适应度。
 */
export function computeObjectiveFitness(benchMetrics, diagnostics = null) {
  const m = extractBenchMetrics(benchMetrics, diagnostics);

  const recallPart = m.RecallAt5 * OBJECTIVE_WEIGHTS.RecallAt5;
  const mrrPart = m.MRRAt10 * OBJECTIVE_WEIGHTS.MRRAt10;
  const stalePart = m.StaleFactSuppressionRate * OBJECTIVE_WEIGHTS.StaleFactSuppressionRate;
  const negPart = m.NegationTop1Acc * OBJECTIVE_WEIGHTS.NegationTop1Acc;
  const abstainPart = m.AbstainPrecision * OBJECTIVE_WEIGHTS.AbstainPrecision;

  const positiveRaw = recallPart + mrrPart + stalePart + negPart + abstainPart;
  const falseAbstainPenalty = Math.min(
    OBJECTIVE_WEIGHTS.FalseAbstainPenaltyCap,
    m.FalseAbstainRate * OBJECTIVE_WEIGHTS.FalseAbstainPenaltyRate,
  );
  const latencyExcessMs = Math.max(0, m.P95LatencyMs - OBJECTIVE_WEIGHTS.LatencyBudgetMs);
  const latencyPenalty = Math.min(
    OBJECTIVE_WEIGHTS.LatencyPenaltyCap,
    latencyExcessMs * OBJECTIVE_WEIGHTS.LatencyPenaltyPerMs,
  );

  const score = round4(Math.max(0, Math.min(100, positiveRaw - falseAbstainPenalty - latencyPenalty)));

  return {
    score,
    breakdown: {
      recallAt5: round4(recallPart),
      mrrAt10: round4(mrrPart),
      staleFactSuppression: round4(stalePart),
      negationTop1: round4(negPart),
      abstainPrecision: round4(abstainPart),
      positiveSubtotal: round4(positiveRaw),
      falseAbstainPenalty: round4(falseAbstainPenalty),
      latencyPenalty: round4(latencyPenalty),
    },
    rawMetrics: m,
  };
}

/**
 * 硬回退红线检验：防止候选基因组靠牺牲某项关键子指标换取表面总分提升。
 */
export function checkHardRegression(baselineBench, candidateBench, policy = {}) {
  const base = extractBenchMetrics(baselineBench);
  const cand = extractBenchMetrics(candidateBench);

  const tolerance = (value) => value != null && Number.isFinite(Number(value)) ? Math.max(0, Number(value)) : 0;
  const maxDrop = tolerance(policy.maxSubMetricDrop);
  const maxFalseAbstainRise = tolerance(policy.maxFalseAbstainRise);
  const maxP95LatencyMs = Number.isFinite(Number(policy.maxP95LatencyMs)) ? Number(policy.maxP95LatencyMs) : 30;
  const latencySlackMs = Number.isFinite(Number(policy.latencySlackMs)) ? Number(policy.latencySlackMs) : 10;

  const violations = [];
  const guardedKeys = [
    'RecallAt5',
    'MRRAt10',
    'StaleFactSuppressionRate',
    'NegationTop1Acc',
    'AbstainPrecision',
  ];

  for (const key of guardedKeys) {
    const drop = round4(base[key] - cand[key]);
    if (drop > maxDrop + 1e-9) {
      violations.push({
        metric: key,
        baseline: base[key],
        candidate: cand[key],
        drop,
        limit: maxDrop,
        reason: `${key} dropped by ${(drop * 100).toFixed(2)}pp (limit ${(maxDrop * 100).toFixed(2)}pp)`,
      });
    }
  }

  const falseAbstainRise = round4(cand.FalseAbstainRate - base.FalseAbstainRate);
  if (falseAbstainRise > maxFalseAbstainRise + 1e-9) {
    violations.push({
      metric: 'FalseAbstainRate',
      baseline: base.FalseAbstainRate,
      candidate: cand.FalseAbstainRate,
      rise: falseAbstainRise,
      limit: maxFalseAbstainRise,
      reason: `FalseAbstainRate rose by ${(falseAbstainRise * 100).toFixed(2)}pp (limit ${(maxFalseAbstainRise * 100).toFixed(2)}pp)`,
    });
  }

  const effectiveLatencyCap = Math.max(maxP95LatencyMs, base.P95LatencyMs + latencySlackMs);
  if (cand.P95LatencyMs > effectiveLatencyCap) {
    violations.push({
      metric: 'P95LatencyMs',
      baseline: base.P95LatencyMs,
      candidate: cand.P95LatencyMs,
      limit: effectiveLatencyCap,
      reason: `P95LatencyMs=${cand.P95LatencyMs}ms exceeded hard cap ${effectiveLatencyCap}ms`,
    });
  }

  return {
    passed: violations.length === 0,
    violations,
  };
}

// ============================================================================
// 4. 第二裁判：LLM 判官 A/B 盲评协议（防位置偏置 + 强脱敏 + 预算上限）
// ============================================================================

/**
 * 强脱敏：送往外部/本地 LLM 判官前清除所有 API key、Token、私钥、用户目录、邮箱、手机号、证件号并截断长度。
 */
export function sanitizeForLlmJudge(text, maxChars = 240) {
  if (text === null || text === undefined) return '';
  const cleaned = redactForViewer(String(text), PUBLIC_VIEWER)
    .replace(/\r\n/g, '\n')
    .replace(/\s+/g, ' ')
    .trim();
  const cap = Math.max(32, Math.trunc(Number(maxChars) || 240));
  return cleaned.length > cap ? cleaned.slice(0, cap) + '…' : cleaned;
}

function formatBlindCandidateList(resObj, maxItems = 5) {
  const abstained = Boolean(resObj && resObj.abstained);
  const list = Array.isArray(resObj)
    ? resObj
    : (resObj && Array.isArray(resObj.results) ? resObj.results : []);

  if (abstained || list.length === 0) {
    const reason = resObj && resObj.abstainReason ? sanitizeForLlmJudge(resObj.abstainReason, 120) : 'abstained';
    return `[ABSTAINED / NO RESULTS: ${reason}]`;
  }

  return list.slice(0, maxItems).map((item, idx) => {
    const snippet = sanitizeForLlmJudge(item.snippet || item.text || item.docId || '(empty)', 180);
    const flags = [];
    if (item.superseded) flags.push('SUPERSEDED');
    if (item.authority) flags.push(String(item.authority));
    const flagStr = flags.length ? ` (${flags.join(', ')})` : '';
    return `  ${idx + 1}.${flagStr} ${snippet}`;
  }).join('\n');
}

/**
 * 构造盲评 Prompt：彻底隐藏基线/候选身份，只展示匿名的 Candidate A 与 Candidate B。
 */
export function buildBlindJudgePrompt({
  query,
  category = '',
  shouldAbstain = false,
  expectedHint = '',
  slotA,
  slotB,
  maxPromptChars = DEFAULT_LLM_JUDGE_MAX_PROMPT_CHARS,
}) {
  const safeQuery = sanitizeForLlmJudge(query, 200);
  const safeCat = sanitizeForLlmJudge(category, 60);
  const safeHint = expectedHint ? sanitizeForLlmJudge(expectedHint, 200) : '';

  const lines = [
    'You are an impartial retrieval-quality judge. Compare two anonymized memory retrieval outputs (Candidate A vs Candidate B) for the query below.',
    'Judge strictly on: (1) relevance to the query, (2) factual accuracy & preferring current non-superseded facts, (3) respecting negation/abstention (if no evidence exists, abstaining is better than returning noise), and (4) low noise.',
    'Do NOT favor Candidate A or B based on display order.',
    '',
    `Query: ${safeQuery}`,
  ];
  if (safeCat) lines.push(`Category: ${safeCat}`);
  if (shouldAbstain) lines.push('Note: This query may have no valid answer in memory; honest abstention beats hallucinated/noisy hits.');
  if (safeHint) lines.push(`Reference Evidence Hint: ${safeHint}`);

  lines.push('');
  lines.push('--- Candidate A ---');
  lines.push(formatBlindCandidateList(slotA));
  lines.push('');
  lines.push('--- Candidate B ---');
  lines.push(formatBlindCandidateList(slotB));
  lines.push('');
  lines.push('Respond with STRICT JSON ONLY (no extra prose):');
  lines.push('{"winner":"A"|"B"|"tie","relevanceScore":{"A":0.0,"B":0.0},"factualityScore":{"A":0.0,"B":0.0},"noiseScore":{"A":0.0,"B":0.0},"rationale":"short explanation <= 120 chars"}');

  let prompt = lines.join('\n');
  const budget = Math.max(600, Math.trunc(Number(maxPromptChars) || DEFAULT_LLM_JUDGE_MAX_PROMPT_CHARS));
  if (prompt.length > budget) {
    prompt = prompt.slice(0, budget - 16) + '\n[TRUNCATED]';
  }
  return prompt;
}

function clampUnitScore(v, fallback = 0.5) {
  const n = Number(v);
  if (!Number.isFinite(n)) return fallback;
  if (n > 1 && n <= 10) return round4(Math.max(0, Math.min(1, n / 10)));
  if (n > 10 && n <= 100) return round4(Math.max(0, Math.min(1, n / 100)));
  return round4(Math.max(0, Math.min(1, n)));
}

function parseScorePair(val, winnerSlot) {
  if (val && typeof val === 'object') {
    return {
      A: clampUnitScore(val.A ?? val.a ?? val.X ?? val.x, 0.5),
      B: clampUnitScore(val.B ?? val.b ?? val.Y ?? val.y, 0.5),
    };
  }
  if (typeof val === 'number' && Number.isFinite(val)) {
    const s = clampUnitScore(val, 0.5);
    if (winnerSlot === 'A') return { A: s, B: round4(Math.max(0, 1 - s)) };
    if (winnerSlot === 'B') return { A: round4(Math.max(0, 1 - s)), B: s };
    return { A: s, B: s };
  }
  return { A: 0.5, B: 0.5 };
}

/**
 * 严格且防御性地解析 LLM 判官 JSON 输出；任何畸形输出安全退回 'tie'，绝不抛异常崩溃。
 */
export function parseLlmJudgeResponse(raw) {
  const fallback = {
    valid: false,
    winner: 'tie',
    relevanceScore: { A: 0.5, B: 0.5 },
    factualityScore: { A: 0.5, B: 0.5 },
    noiseScore: { A: 0.5, B: 0.5 },
    rationale: 'parse_fallback_tie',
  };

  try {
    let obj = null;
    if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
      obj = raw;
    } else if (typeof raw === 'string') {
      const trimmed = raw.trim();
      if (!trimmed) return fallback;
      // 优先提取 ```json ... ``` 或首尾大括号段
      const fenced = trimmed.match(/```(?:json)?\s*([\s\S]*?)```/i);
      const candidateText = fenced ? fenced[1].trim() : trimmed;
      try {
        obj = JSON.parse(candidateText);
      } catch {
        const firstBrace = candidateText.indexOf('{');
        const lastBrace = candidateText.lastIndexOf('}');
        if (firstBrace >= 0 && lastBrace > firstBrace) {
          obj = JSON.parse(candidateText.slice(firstBrace, lastBrace + 1));
        }
      }
    }

    if (!obj || typeof obj !== 'object' || Array.isArray(obj)) {
      return fallback;
    }

    const rawWinner = String(obj.winner ?? '').trim().toUpperCase();
    let winner = 'tie';
    if (rawWinner === 'A' || rawWinner === 'X' || rawWinner === 'CANDIDATE_A' || rawWinner === 'CANDIDATE A') {
      winner = 'A';
    } else if (rawWinner === 'B' || rawWinner === 'Y' || rawWinner === 'CANDIDATE_B' || rawWinner === 'CANDIDATE B') {
      winner = 'B';
    } else if (rawWinner === 'TIE' || rawWinner === 'DRAW' || rawWinner === 'EQUAL') {
      winner = 'tie';
    } else {
      return fallback;
    }

    const relevanceScore = parseScorePair(obj.relevanceScore, winner);
    const factualityScore = parseScorePair(obj.factualityScore, winner);
    const noiseScore = parseScorePair(obj.noiseScore, winner);
    const rationale = sanitizeForLlmJudge(obj.rationale || '', 160);

    return {
      valid: true,
      winner,
      relevanceScore,
      factualityScore,
      noiseScore,
      rationale,
    };
  } catch {
    return fallback;
  }
}

function slotCompositeScore(parsed, slot) {
  // relevance(0.45) + factuality(0.40) + low-noise(0.15)
  // noiseScore 约定越小越好或由判官按质量分打分：若 noiseScore 明显随 winner 偏高则视为“无噪度”，否则取 1 - noise
  const rel = parsed.relevanceScore[slot];
  const fac = parsed.factualityScore[slot];
  const noi = parsed.noiseScore[slot];
  return 0.45 * rel + 0.40 * fac + 0.15 * (1 - noi);
}

function mapSlotWinnerToEntity(slotWinner, order) {
  if (slotWinner === 'tie') return 'tie';
  if (order === 'AB') {
    return slotWinner === 'A' ? 'A' : 'B';
  }
  // order === 'BA': 槽位 A 放的是实体 B，槽位 B 放的是实体 A
  return slotWinner === 'A' ? 'B' : 'A';
}

/**
 * 第二裁判：LLM 判官 A/B 盲评（genomeA = 基线，genomeB = 候选）。
 * 对每道抽样题执行正反双序置换评估（AB vs BA），彻底消除位置偏置！
 */
export async function runLlmJudgePairwise({
  llmJudgeFn,
  cases = [],
  genomeA = null,
  genomeB = null,
  evaluateCaseFn = null,
  maxCases = DEFAULT_LLM_JUDGE_MAX_CASES,
  maxPromptChars = DEFAULT_LLM_JUDGE_MAX_PROMPT_CHARS,
  maxOutputTokens = DEFAULT_LLM_JUDGE_MAX_OUTPUT_TOKENS,
  minWinRate = DEFAULT_LLM_JUDGE_MIN_WIN_RATE,
  minScoreMargin = 0.15,
} = {}) {
  if (typeof llmJudgeFn !== 'function') {
    throw Object.assign(new Error('llmJudgeFn must be provided explicitly to runLlmJudgePairwise'), {
      code: 'LLM_JUDGE_REQUIRED',
    });
  }

  const cappedMaxCases = Math.max(1, Math.min(HARD_LLM_JUDGE_MAX_CASES, Math.trunc(Number(maxCases) || DEFAULT_LLM_JUDGE_MAX_CASES)));
  const selectedCases = Array.isArray(cases) ? cases.slice(0, cappedMaxCases) : [];

  if (selectedCases.length === 0) {
    return {
      enabled: true,
      evaluatedCases: 0,
      winsA: 0,
      winsB: 0,
      ties: 0,
      positionBiasCount: 0,
      parseFailures: 0,
      winRate: 0,
      strictWinRate: 0,
      decisiveWinRate: 0,
      minWinRate,
      passed: false,
      summary: 'No cases supplied to LLM judge',
      caseVerdicts: [],
    };
  }

  let winsA = 0;
  let winsB = 0;
  let ties = 0;
  let positionBiasCount = 0;
  let parseFailures = 0;
  const caseVerdicts = [];

  for (let i = 0; i < selectedCases.length; i += 1) {
    const c = selectedCases[i];
    const caseId = String(c.id || `case-${i + 1}`);

    let resA = c.resultsA !== undefined ? c.resultsA : null;
    let resB = c.resultsB !== undefined ? c.resultsB : null;
    if (resA === null && typeof evaluateCaseFn === 'function') {
      resA = await evaluateCaseFn(genomeA, c);
    }
    if (resB === null && typeof evaluateCaseFn === 'function') {
      resB = await evaluateCaseFn(genomeB, c);
    }
    if (resA && Array.isArray(resA)) {
      resA = { abstained: Boolean(c.abstainedA), abstainReason: c.abstainReasonA || null, results: resA };
    }
    if (resB && Array.isArray(resB)) {
      resB = { abstained: Boolean(c.abstainedB), abstainReason: c.abstainReasonB || null, results: resB };
    }

    // 正向：Slot A = entity A (baseline), Slot B = entity B (candidate)
    const promptForward = buildBlindJudgePrompt({
      query: c.query,
      category: c.category || '',
      shouldAbstain: Boolean(c.shouldAbstain),
      expectedHint: c.expectedHint || '',
      slotA: resA,
      slotB: resB,
      maxPromptChars,
    });

    // 反向：Slot A = entity B (candidate), Slot B = entity A (baseline)
    const promptReverse = buildBlindJudgePrompt({
      query: c.query,
      category: c.category || '',
      shouldAbstain: Boolean(c.shouldAbstain),
      expectedHint: c.expectedHint || '',
      slotA: resB,
      slotB: resA,
      maxPromptChars,
    });

    let rawFwd = null;
    let rawRev = null;
    try {
      rawFwd = await llmJudgeFn({
        caseId,
        order: 'AB',
        prompt: promptForward,
        maxOutputTokens,
        slotA: sanitizeForLlmJudge(formatBlindCandidateList(resA), 900),
        slotB: sanitizeForLlmJudge(formatBlindCandidateList(resB), 900),
      });
    } catch {
      rawFwd = null;
    }

    try {
      rawRev = await llmJudgeFn({
        caseId,
        order: 'BA',
        prompt: promptReverse,
        maxOutputTokens,
        slotA: sanitizeForLlmJudge(formatBlindCandidateList(resB), 900),
        slotB: sanitizeForLlmJudge(formatBlindCandidateList(resA), 900),
      });
    } catch {
      rawRev = null;
    }

    const parsedFwd = parseLlmJudgeResponse(rawFwd);
    const parsedRev = parseLlmJudgeResponse(rawRev);
    if (!parsedFwd.valid) parseFailures += 1;
    if (!parsedRev.valid) parseFailures += 1;

    const voteFwd = mapSlotWinnerToEntity(parsedFwd.winner, 'AB');
    const voteRev = mapSlotWinnerToEntity(parsedRev.winner, 'BA');

    // 计算合并后实体 A 与实体 B 的平均质量分
    const scoreA = round4((slotCompositeScore(parsedFwd, 'A') + slotCompositeScore(parsedRev, 'B')) / 2);
    const scoreB = round4((slotCompositeScore(parsedFwd, 'B') + slotCompositeScore(parsedRev, 'A')) / 2);
    const netMarginB = round4(scoreB - scoreA);

    let verdict = 'tie';
    let positionBiasDetected = false;

    if (voteFwd === voteRev) {
      // 双向完全一致：A/A -> A，B/B -> B，tie/tie -> tie
      verdict = voteFwd;
    } else if (voteFwd !== 'tie' && voteRev !== 'tie' && voteFwd !== voteRev) {
      // 正向和反向选了不同的实体（等价于永远选了同一显示位置 A 或 B）=> 典型位置偏置，强制判 tie！
      positionBiasDetected = true;
      positionBiasCount += 1;
      verdict = 'tie';
    } else {
      // 一边判胜、另一边判 tie：仅当该方净分差显著超过 minScoreMargin 才判胜，否则保守判 tie
      const nonTieVote = voteFwd !== 'tie' ? voteFwd : voteRev;
      if (nonTieVote === 'B' && netMarginB >= minScoreMargin) {
        verdict = 'B';
      } else if (nonTieVote === 'A' && -netMarginB >= minScoreMargin) {
        verdict = 'A';
      } else {
        verdict = 'tie';
      }
    }

    if (verdict === 'A') winsA += 1;
    else if (verdict === 'B') winsB += 1;
    else ties += 1;

    caseVerdicts.push({
      caseId,
      category: c.category || null,
      verdict,
      positionBiasDetected,
      forwardRawSlot: parsedFwd.winner,
      reverseRawSlot: parsedRev.winner,
      voteForward: voteFwd,
      voteReverse: voteRev,
      scoreA,
      scoreB,
      netMarginB,
      rationale: sanitizeForLlmJudge(
        positionBiasDetected
          ? 'position_bias_detected_forced_tie'
          : (parsedFwd.rationale || parsedRev.rationale || ''),
        160,
      ),
    });
  }

  const evaluatedCases = selectedCases.length;
  // 加权胜率：(winsB + 0.5 * ties) / N；全 tie 时恒为 0.50 < 0.55，绝不会误过闸门
  const winRate = round4((winsB + 0.5 * ties) / evaluatedCases);
  const strictWinRate = round4(winsB / evaluatedCases);
  const decisiveTotal = winsA + winsB;
  const decisiveWinRate = decisiveTotal > 0 ? round4(winsB / decisiveTotal) : 0;
  const passed = winsB > winsA && winRate >= minWinRate;

  const sampleRationales = caseVerdicts
    .filter((v) => v.rationale && v.rationale !== 'parse_fallback_tie')
    .slice(0, 3)
    .map((v) => `${v.caseId}(${v.verdict}): ${v.rationale}`);

  const summary = `LLM judge (${evaluatedCases} cases, swap-checked): B=${winsB}, A=${winsA}, tie=${ties}, posBias=${positionBiasCount}, winRate=${(winRate * 100).toFixed(1)}% (${passed ? 'PASS' : 'REJECT'})`
    + (sampleRationales.length ? ` | ${sampleRationales.join(' ; ')}` : '');

  return {
    enabled: true,
    evaluatedCases,
    winsA,
    winsB,
    ties,
    positionBiasCount,
    parseFailures,
    winRate,
    strictWinRate,
    decisiveWinRate,
    minWinRate,
    passed,
    summary: sanitizeForLlmJudge(summary, 400),
    caseVerdicts,
  };
}

/**
 * 显式开启 --with-llm-judge 时的标准 OpenAI-compatible Chat Completions 判官适配器。
 * 默认永不自动调用，严格限制 max_tokens 与超时。
 */
export function createOpenAiCompatibleLlmJudge({
  baseUrl,
  apiKey,
  model,
  timeoutMs = 25000,
  maxOutputTokens = DEFAULT_LLM_JUDGE_MAX_OUTPUT_TOKENS,
  temperature = 0,
} = {}) {
  if (!baseUrl || !apiKey || !model) {
    throw Object.assign(
      new Error('createOpenAiCompatibleLlmJudge requires baseUrl, apiKey, and model'),
      { code: 'LLM_JUDGE_CONFIG_MISSING' },
    );
  }
  const endpoint = String(baseUrl).replace(/\/+$/, '') + '/chat/completions';

  return async function openaiCompatibleJudge({ prompt, maxOutputTokens: callMaxTokens }) {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), Math.max(3000, Number(timeoutMs) || 25000));
    try {
      const res = await fetch(endpoint, {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          authorization: `Bearer ${apiKey}`,
        },
        body: JSON.stringify({
          model,
          temperature,
          max_tokens: Math.min(512, Math.max(64, Number(callMaxTokens) || maxOutputTokens)),
          messages: [
            { role: 'system', content: 'You are a strict, position-unbiased retrieval evaluator. Output valid JSON only.' },
            { role: 'user', content: prompt },
          ],
        }),
        signal: controller.signal,
      });
      if (!res.ok) {
        return JSON.stringify({ winner: 'tie', rationale: `http_${res.status}` });
      }
      const data = await res.json();
      const content = data?.choices?.[0]?.message?.content;
      return typeof content === 'string' ? content : '';
    } finally {
      clearTimeout(timer);
    }
  };
}

// ============================================================================
// 5. 原子热落盘与最近 20 代回滚（<dataDir>/echo-genome.json）
// ============================================================================

export function getGenomeFilePath(dataDir) {
  if (!dataDir || typeof dataDir !== 'string') {
    throw new TypeError('dataDir must be a non-empty directory path');
  }
  return path.join(path.resolve(dataDir), GENOME_FILENAME);
}

function writeFileAtomic(filePath, content) {
  const dir = path.dirname(filePath);
  fs.mkdirSync(dir, { recursive: true });
  const tmpPath = `${filePath}.tmp.${process.pid}.${Date.now()}.${Math.random().toString(16).slice(2, 8)}`;
  const fd = fs.openSync(tmpPath, 'w', 0o600);
  try {
    fs.writeSync(fd, content, 0, 'utf8');
    try { fs.fsyncSync(fd); } catch { /* ignore on filesystems without fsync */ }
  } finally {
    fs.closeSync(fd);
  }

  // Windows 下偶发防病毒/句柄短暂占用时做最多 3 次短暂重试
  let lastErr = null;
  for (let attempt = 0; attempt < 3; attempt += 1) {
    try {
      fs.renameSync(tmpPath, filePath);
      return;
    } catch (err) {
      lastErr = err;
      if (attempt === 2) break;
    }
  }
  try { fs.unlinkSync(tmpPath); } catch {}
  throw lastErr;
}

/**
 * 加载生效中的基因组；若不存在返回默认基因组与空历史。
 */
export function loadActiveGenome(dataDir) {
  const filePath = getGenomeFilePath(dataDir);
  if (!fs.existsSync(filePath)) {
    return {
      exists: false,
      path: filePath,
      schemaVersion: GENOME_SCHEMA_VERSION,
      generation: 0,
      updatedAt: null,
      genome: validateAndClampGenome(DEFAULT_ECHO_GENOME),
      objectiveScore: null,
      metrics: null,
      llmJudgeSummary: null,
      history: [],
    };
  }

  const raw = fs.readFileSync(filePath, 'utf8').replace(/^\uFEFF/, '');
  const parsed = JSON.parse(raw);
  const clampedGenome = validateAndClampGenome(parsed.genome || DEFAULT_ECHO_GENOME);
  const history = Array.isArray(parsed.history)
    ? parsed.history.slice(-MAX_GENOME_HISTORY).map((h) => ({
      ...h,
      genome: validateAndClampGenome(h.genome || DEFAULT_ECHO_GENOME),
    }))
    : [];

  return {
    exists: true,
    path: filePath,
    schemaVersion: Number(parsed.schemaVersion) || GENOME_SCHEMA_VERSION,
    generation: Number.isInteger(parsed.activeGeneration) ? parsed.activeGeneration : history.length,
    updatedAt: parsed.updatedAt || null,
    genome: clampedGenome,
    objectiveScore: Number.isFinite(Number(parsed.objectiveScore)) ? Number(parsed.objectiveScore) : null,
    metrics: parsed.metrics || null,
    llmJudgeSummary: parsed.llmJudgeSummary || null,
    history,
  };
}

const SYNTHETIC_SOURCE = /synthetic|deterministic|hash[-_/ ]?(?:embed|vector)|builtin-mini|golden-benchmark|fixture-mini|mock|diagnostic/i;

export function isSyntheticEvolutionSource(value) {
  return SYNTHETIC_SOURCE.test(String(value || ''));
}

const APPROVAL_SCHEMA = 'echo-darwin-release/1';
const KNOWN_SYNTHETIC_QUERIES = new Set([
  'd9d8a762ced1f62ed1ce9f84ca27b079006763896bef0993c1e43f9af2cb18a7',
  '1198ed1fbd8f6d68aec3a53c879505e6e455323dd08feb3ae3e3e0daadc74988',
]);
const KNOWN_SYNTHETIC_CORPORA = new Set([
  'bf4efdef87570c41413150d19b94ca54bb98c7b2c9dbc597adfcc463fb66963f',
  '13fead31a9d95553433475717fb6cfcc1ddde2eeb825e74294ea1460f96bf6af',
]);
const verifiedEmbedders = new WeakMap();
const sha256 = (value) => createHash('sha256').update(value).digest('hex');
const isDigest = (value) => typeof value === 'string' && /^[a-f0-9]{64}$/u.test(value) && !/^0+$/u.test(value);

function canonicalJson(value) {
  if (value === null || typeof value !== 'object') return JSON.stringify(value);
  if (Array.isArray(value)) return '[' + value.map(canonicalJson).join(',') + ']';
  return '{' + Object.keys(value).sort().map((key) => JSON.stringify(key) + ':' + canonicalJson(value[key])).join(',') + '}';
}

function normalizeCanonicalText(text) {
  return String(text)
    .normalize('NFKC')
    .replace(/\p{Cf}+/gu, '')
    .replace(/\s+/gu, ' ')
    .trim();
}

function textSetFingerprint(values) {
  return sha256(JSON.stringify(values.filter((text) => typeof text === 'string')
    .map(normalizeCanonicalText).sort()));
}

let cachedBuiltinSyntheticSets = null;
function loadBuiltinSyntheticSets() {
  if (cachedBuiltinSyntheticSets) return cachedBuiltinSyntheticSets;
  const sets = [];
  const candidates = [
    new URL('../../test/fixtures/echo-golden-benchmark.json', import.meta.url),
    new URL('../../test/fixtures/echo-golden-mini.json', import.meta.url),
  ];
  for (const url of candidates) {
    try {
      const raw = JSON.parse(fs.readFileSync(url, 'utf8'));
      const qSet = new Set((raw?.queries || [])
        .map((q) => (typeof q?.query === 'string' ? normalizeCanonicalText(q.query) : ''))
        .filter(Boolean));
      const cSet = new Set([...(raw?.corpus?.words || []), ...(raw?.corpus?.moLedger || [])]
        .map((r) => (typeof r?.text === 'string' ? normalizeCanonicalText(r.text) : ''))
        .filter(Boolean));
      if (qSet.size > 0 || cSet.size > 0) sets.push({ qSet, cSet });
    } catch { /* optional fixture */ }
  }
  cachedBuiltinSyntheticSets = sets;
  return sets;
}

function hasHighOverlapWithBuiltinSynthetic(fixture) {
  const queries = (fixture?.queries || [])
    .map((q) => (typeof q?.query === 'string' ? normalizeCanonicalText(q.query) : ''))
    .filter(Boolean);
  const corpus = [...(fixture?.corpus?.words || []), ...(fixture?.corpus?.moLedger || [])]
    .map((r) => (typeof r?.text === 'string' ? normalizeCanonicalText(r.text) : ''))
    .filter(Boolean);
  for (const { qSet, cSet } of loadBuiltinSyntheticSets()) {
    if (queries.length > 0 && qSet.size > 0) {
      let qHits = 0;
      for (const q of queries) if (qSet.has(q)) qHits += 1;
      if (qHits / queries.length >= 0.5 || qHits / qSet.size >= 0.5) return true;
    }
    if (corpus.length > 0 && cSet.size > 0) {
      let cHits = 0;
      for (const c of corpus) if (cSet.has(c)) cHits += 1;
      if (cHits / corpus.length >= 0.5 || cHits / cSet.size >= 0.5) return true;
    }
  }
  return false;
}

/**
 * Shared Wave 1 + Wave 4 synthetic fixture / fingerprint detector (NFKC + zero-width strip).
 */
export function detectKnownSyntheticData({ provenance = null, splitData = null, splitFingerprints = null } = {}) {
  const prov = (provenance && typeof provenance === 'object') ? provenance : {};
  if (prov.isSyntheticFixture === true || prov.isSyntheticEmbedder === true || prov.synthetic === true) {
    return 'provenance_marked_synthetic';
  }
  if (prov.querySetSha256 && KNOWN_SYNTHETIC_QUERIES.has(prov.querySetSha256)) {
    return 'known_synthetic_query_set_sha256';
  }
  if (prov.corpusTextSha256 && KNOWN_SYNTHETIC_CORPORA.has(prov.corpusTextSha256)) {
    return 'known_synthetic_corpus_sha256';
  }
  if (splitFingerprints && typeof splitFingerprints === 'object') {
    for (const [k, v] of Object.entries(splitFingerprints)) {
      if (typeof v === 'string' && (KNOWN_SYNTHETIC_QUERIES.has(v) || KNOWN_SYNTHETIC_CORPORA.has(v))) {
        return `known_synthetic_split_fingerprint:${k}`;
      }
    }
  }
  if (splitData && typeof splitData === 'object') {
    if (splitData.isSyntheticFixture === true || splitData.synthetic === true) {
      return 'split_data_marked_synthetic';
    }
    if (splitData.benchmarkMode && isSyntheticEvolutionSource(splitData.benchmarkMode)) {
      return `synthetic_benchmark_mode:${splitData.benchmarkMode}`;
    }
    const dataset = splitData.splits || splitData;
    const allQueries = [];
    const allTexts = [];
    for (const splitName of ['dev', 'holdout', 'forward', 'adversarial']) {
      const rows = Array.isArray(dataset?.[splitName]) ? dataset[splitName] : [];
      for (const row of rows) {
        if (!row || typeof row !== 'object') continue;
        if (row.synthetic === true || row.isSynthetic === true) return `synthetic_row:${splitName}`;
        const qText = typeof row.query === 'string' ? normalizeCanonicalText(row.query) : '';
        if (qText) {
          if (/^Offline ablation probe /i.test(qText)) return 'offline_ablation_simulation_probe';
          allQueries.push(qText);
        }
        const bodyText = typeof row.text === 'string' ? normalizeCanonicalText(row.text) : '';
        if (bodyText) allTexts.push(bodyText);
        if (Array.isArray(row.evidence)) {
          for (const ev of row.evidence) {
            const evText = typeof ev?.text === 'string' ? normalizeCanonicalText(ev.text) : '';
            if (evText) allTexts.push(evText);
          }
        }
      }
    }
    if (allQueries.length > 0) {
      const qDigest = textSetFingerprint(allQueries);
      if (KNOWN_SYNTHETIC_QUERIES.has(qDigest)) return 'known_synthetic_queries_match';
      if (hasHighOverlapWithBuiltinSynthetic({ queries: allQueries.map((q) => ({ query: q })), corpus: { words: [], moLedger: [] } })) {
        return 'builtin_synthetic_query_overlap';
      }
    }
    if (allTexts.length > 0) {
      const cDigest = textSetFingerprint(allTexts);
      if (KNOWN_SYNTHETIC_CORPORA.has(cDigest)) return 'known_synthetic_corpus_match';
      if (hasHighOverlapWithBuiltinSynthetic({ queries: [], corpus: { words: allTexts.map((t) => ({ text: t })), moLedger: [] } })) {
        return 'builtin_synthetic_corpus_overlap';
      }
    }
  }
  return null;
}

export function fingerprintDarwinDataset(fixture) {
  const { corpus, queries } = fixture || {};
  if (!corpus || !Array.isArray(queries) || queries.length === 0
    || queries.some((q) => typeof q?.query !== 'string' || !q.query.trim())) {
    throw new TypeError('Darwin evaluation requires a corpus and nonempty queries');
  }
  return {
    datasetSha256: sha256(canonicalJson({ corpus, queries })),
    querySetSha256: textSetFingerprint(queries.map((q) => q.query)),
    corpusTextSha256: textSetFingerprint([...(corpus.words || []), ...(corpus.moLedger || [])].map((row) => row?.text)),
  };
}

// This loader attests to the exact object backed by locally instantiated ONNX.
export async function loadDarwinOnnxEmbedder({ tier, modelDir } = {}) {
  const { createEchoEmbedder } = await import('../../tools/echo-embed.mjs');
  const model = await createEchoEmbedder({ tier, modelDir, useFingerprintCache: false });
  const digest = model.fingerprint?.modelSha256;
  if (!isDigest(digest) || digest !== model.modelSpec?.modelSha256) throw new Error('ONNX model fingerprint is unavailable');
  const embedder = Object.freeze({
    ...model, kind: 'onnx', modelId: model.modelSpec.modelId,
    modelSpec: Object.freeze({ ...model.modelSpec }),
    fingerprint: Object.freeze({ ...model.fingerprint }),
    async embedQuery(text) {
      const [row] = await model.embedQueries([text]);
      return row.vector || row;
    },
    async embedDocument(text) {
      const [row] = await model.embedDocuments([text]);
      return row.vector || row;
    },
  });
  verifiedEmbedders.set(embedder, Object.freeze({ embedderBackend: 'onnx', embedderSha256: digest }));
  return embedder;
}

export function inspectDarwinEmbedder(embedder) {
  if (!embedder || embedder.kind === 'deterministic' || embedder.isSynthetic === true
    || embedder.isSyntheticEmbedder === true) return null;
  return verifiedEmbedders.get(embedder) || null;
}

export function describeDarwinEvaluation(fixture, embedder) {
  const fingerprints = fingerprintDarwinDataset(fixture);
  const backend = inspectDarwinEmbedder(embedder);
  return {
    ...fingerprints,
    isSyntheticFixture: fixture.synthetic === true || KNOWN_SYNTHETIC_QUERIES.has(fingerprints.querySetSha256)
      || KNOWN_SYNTHETIC_CORPORA.has(fingerprints.corpusTextSha256)
      || hasHighOverlapWithBuiltinSynthetic(fixture),
    isSyntheticEmbedder: !backend,
    ...backend,
    embedderModelId: embedder?.modelId || embedder?.modelSpec?.modelId || null,
  };
}

export function getDarwinApprovalBinding(genome, provenance = {}) {
  return {
    genomeSha256: sha256(serializeGenomeKey(genome)),
    datasetSha256: provenance.datasetSha256,
    querySetSha256: provenance.querySetSha256,
    corpusTextSha256: provenance.corpusTextSha256,
    embedderBackend: provenance.embedderBackend,
    embedderSha256: provenance.embedderSha256,
  };
}

export function darwinApprovalPayload(approver, binding) {
  return canonicalJson({ ...binding, schema: APPROVAL_SCHEMA, approver });
}

function verifyHmacTicket(ticket, binding) {
  const key = process.env.ECHO_DARWIN_APPROVAL_KEY;
  if (!isDigest(key)) return false;
  const expected = createHmac('sha256', Buffer.from(key, 'hex'))
    .update(darwinApprovalPayload(ticket.approver, binding)).digest();
  return timingSafeEqual(Buffer.from(ticket.signature, 'hex'), expected);
}

function checkPromotion({ genome, promoteApproved, approvalTicket, verifyApprovalTicket, evaluationProvenance, dryRun }) {
  const provenance = evaluationProvenance || {};
  if (provenance.isSyntheticFixture === true || provenance.isSyntheticEmbedder === true
    || KNOWN_SYNTHETIC_QUERIES.has(provenance.querySetSha256)
    || KNOWN_SYNTHETIC_CORPORA.has(provenance.corpusTextSha256)
    || isSyntheticEvolutionSource(provenance.embedderModelId)) {
    return { reason: 'SYNTHETIC_EVALUATOR_BLOCKED_FROM_PRODUCTION' };
  }
  if (dryRun) return { reason: 'DRY_RUN' };
  if (promoteApproved !== true || !approvalTicket) return { reason: 'PROMOTION_APPROVAL_REQUIRED' };
  const approvedGenome = validateAndClampGenome(genome);
  const binding = Object.freeze(getDarwinApprovalBinding(approvedGenome, provenance));
  if (binding.embedderBackend !== 'onnx'
    || !['datasetSha256', 'querySetSha256', 'corpusTextSha256', 'embedderSha256'].every((k) => isDigest(binding[k]))) {
    return { reason: 'UNVERIFIED_EVALUATOR_PROVENANCE' };
  }
  if (typeof approvalTicket !== 'object' || approvalTicket.schema !== APPROVAL_SCHEMA
    || typeof approvalTicket.approver !== 'string' || !/^[a-zA-Z0-9][a-zA-Z0-9_.@:-]{0,127}$/u.test(approvalTicket.approver)
    || !isDigest(approvalTicket.signature)
    || Object.entries(binding).some(([key, value]) => approvalTicket[key] !== value)) {
    return { reason: 'INVALID_APPROVAL_TICKET' };
  }
  const ticket = Object.freeze({ schema: APPROVAL_SCHEMA, approver: approvalTicket.approver, ...binding, signature: approvalTicket.signature });
  try {
    const verifier = typeof verifyApprovalTicket === 'function' ? verifyApprovalTicket : verifyHmacTicket;
    if (verifier(ticket, binding) === true) return { ticket, genome: approvedGenome };
  } catch { /* a failed verifier cannot approve */ }
  return { reason: 'UNVERIFIED_APPROVAL_TICKET' };
}

export function saveActiveGenome(dataDir, record = {}) {
  const approval = checkPromotion(record);
  if (!approval.ticket) return { ok: false, reason: approval.reason };
  return persistApprovedGenome(dataDir, { ...record, genome: approval.genome }, approval.ticket);
}

function persistApprovedGenome(dataDir, record, ticket) {
  const filePath = getGenomeFilePath(dataDir);
  let prev = null;
  if (fs.existsSync(filePath)) {
    try {
      prev = loadActiveGenome(dataDir);
    } catch {
      prev = null;
    }
  }

  const now = record.promotedAt || new Date().toISOString();
  const clampedGenome = validateAndClampGenome(record.genome || DEFAULT_ECHO_GENOME);
  const prevHistory = prev && Array.isArray(prev.history) ? [...prev.history] : [];

  // Freeze the shipped baseline on first release. An alternate baseline needs its own approval.
  if (prevHistory.length === 0 && record.generation !== 0) {
    prevHistory.push({ generation: 0, promotedAt: now, genome: validateAndClampGenome(DEFAULT_ECHO_GENOME),
      objectiveScore: null, metrics: null, llmJudgeSummary: null, note: 'frozen-baseline' });
  }

  const nextGeneration = Number.isInteger(record.generation)
    ? record.generation
    : (prevHistory.length > 0 ? (Number(prevHistory[prevHistory.length - 1].generation) || 0) + 1 : 1);

  const safeJudgeSummary = record.llmJudgeSummary
    ? (typeof record.llmJudgeSummary === 'string'
      ? sanitizeForLlmJudge(record.llmJudgeSummary, 400)
      : {
        ...record.llmJudgeSummary,
        summary: record.llmJudgeSummary.summary ? sanitizeForLlmJudge(record.llmJudgeSummary.summary, 400) : null,
      })
    : null;

  const entry = {
    generation: nextGeneration,
    promotedAt: now,
    approvalTicket: ticket,
    evaluationProvenance: {
      datasetSha256: ticket.datasetSha256, querySetSha256: ticket.querySetSha256,
      corpusTextSha256: ticket.corpusTextSha256, embedderBackend: ticket.embedderBackend, embedderSha256: ticket.embedderSha256,
    },
    genome: clampedGenome,
    objectiveScore: Number.isFinite(Number(record.objectiveScore)) ? Number(record.objectiveScore) : null,
    metrics: record.metrics || null,
    llmJudgeSummary: safeJudgeSummary,
    note: record.note ? sanitizeForLlmJudge(record.note, 200) : null,
  };

  const trimmedHistory = [...prevHistory, entry].slice(-MAX_GENOME_HISTORY);

  const payload = {
    schemaVersion: GENOME_SCHEMA_VERSION,
    activeGeneration: nextGeneration,
    updatedAt: now,
    genome: clampedGenome,
    objectiveScore: entry.objectiveScore,
    metrics: entry.metrics,
    llmJudgeSummary: safeJudgeSummary,
    history: trimmedHistory,
  };

  writeFileAtomic(filePath, JSON.stringify(payload, null, 2) + '\n');

  return {
    ok: true,
    path: filePath,
    generation: nextGeneration,
    updatedAt: now,
    genome: clampedGenome,
    objectiveScore: entry.objectiveScore,
    historyLength: trimmedHistory.length,
  };
}

/**
 * 一键代际回滚：默认回滚至上一代（也可指定 targetGeneration），原子写回 echo-genome.json。
 */
export function rollbackGenome(dataDir, options = {}) {
  const current = loadActiveGenome(dataDir);
  if (!current.exists || current.history.length < 2) {
    return {
      ok: false,
      reason: 'NO_PREVIOUS_GENERATION',
      path: current.path,
      generation: current.generation,
      genome: current.genome,
    };
  }

  let targetIdx = -1;
  if (Number.isInteger(options.targetGeneration)) {
    for (let i = current.history.length - 1; i >= 0; i -= 1) {
      if (current.history[i].generation === options.targetGeneration) {
        targetIdx = i;
        break;
      }
    }
    if (targetIdx === -1) {
      return {
        ok: false,
        reason: 'TARGET_GENERATION_NOT_FOUND',
        path: current.path,
        generation: current.generation,
        genome: current.genome,
      };
    }
  } else {
    // 找到倒数第一个不同于当前生效代的条目（通常是 history.length - 2）
    targetIdx = current.history.length - 2;
  }

  const target = current.history[targetIdx];
  const isFrozenBaseline = target.generation === 0
    && serializeGenomeKey(target.genome) === serializeGenomeKey(DEFAULT_ECHO_GENOME);
  const approval = isFrozenBaseline ? null : checkPromotion({
    genome: target.genome, promoteApproved: true, approvalTicket: target.approvalTicket,
    evaluationProvenance: target.evaluationProvenance, verifyApprovalTicket: options.verifyApprovalTicket,
  });
  if (!isFrozenBaseline && !approval?.ticket) {
    return { ok: false, reason: 'ROLLBACK_TARGET_UNAPPROVED', generation: current.generation };
  }
  const remainingHistory = current.history.slice(0, targetIdx + 1);
  const now = new Date().toISOString();

  const payload = {
    schemaVersion: GENOME_SCHEMA_VERSION,
    activeGeneration: target.generation,
    updatedAt: now,
    rolledBackFrom: current.generation,
    genome: validateAndClampGenome(target.genome),
    objectiveScore: target.objectiveScore ?? null,
    metrics: target.metrics ?? null,
    llmJudgeSummary: target.llmJudgeSummary ?? null,
    history: remainingHistory,
  };

  writeFileAtomic(current.path, JSON.stringify(payload, null, 2) + '\n');

  return {
    ok: true,
    path: current.path,
    rolledBackFrom: current.generation,
    generation: target.generation,
    updatedAt: now,
    genome: payload.genome,
    objectiveScore: payload.objectiveScore,
    historyLength: remainingHistory.length,
  };
}

// ============================================================================
// 6. 双闸门权重竞争进化主闭环（runEvolutionCycle）
// ============================================================================

/**
 * Search and evaluate candidate genomes. A run writes a proposal by default.
 * Active persistence also requires approval and verified non-synthetic provenance.
 */
export async function runEvolutionCycle({
  evaluateGenomeFn,
  evaluateHoldoutFn = null,
  maxHoldoutDrop = 0.05,
  baselineGenome = null,
  generations = 8,
  populationSize = 8,
  eliteCount = 2,
  tournamentSize = 3,
  mutationScale = 0.22,
  seed = 42,
  minGain = 0.25,
  regressionPolicy = {},
  llmJudgeFn = null,
  llmJudgeCases = null,
  selectJudgeCasesFn = null,
  evaluateCaseFn = null,
  llmJudgeMaxCases = DEFAULT_LLM_JUDGE_MAX_CASES,
  llmJudgeMinWinRate = DEFAULT_LLM_JUDGE_MIN_WIN_RATE,
  dataDir = null,
  dryRun = false,
  promoteApproved = false,
  approvalTicket = null,
  verifyApprovalTicket = null,
  evaluationProvenance = null,
  note = '',
} = {}) {
  if (typeof evaluateGenomeFn !== 'function') {
    throw new TypeError('runEvolutionCycle requires evaluateGenomeFn(genome)');
  }

  const rng = createSeededRng(seed);
  const gens = Math.max(1, Math.min(100, Math.trunc(Number(generations) || 8)));
  const popSize = Math.max(2, Math.min(64, Math.trunc(Number(populationSize) || 8)));
  const elites = Math.max(1, Math.min(popSize - 1, Math.trunc(Number(eliteCount) || 2)));
  const tSize = Math.max(2, Math.min(popSize, Math.trunc(Number(tournamentSize) || 3)));
  const baseScale = Math.max(0.02, Math.min(0.8, Number(mutationScale) || 0.22));
  const requiredGain = Math.max(0, Number(minGain) || 0);

  // 加载基线基因组（优先显式参数，其次 dataDir 现有生效基因组，否则默认）
  let initialGenome;
  let loadedRecord = null;
  if (baselineGenome) {
    initialGenome = validateAndClampGenome(baselineGenome);
  } else if (dataDir) {
    loadedRecord = loadActiveGenome(dataDir);
    initialGenome = loadedRecord.genome;
  } else {
    initialGenome = validateAndClampGenome(DEFAULT_ECHO_GENOME);
  }

  const evalCache = new Map();
  let totalEvaluations = 0;
  let cacheHits = 0;

  async function evalCached(genome) {
    const clamped = validateAndClampGenome(genome);
    const key = serializeGenomeKey(clamped);
    if (evalCache.has(key)) {
      cacheHits += 1;
      return evalCache.get(key);
    }
    totalEvaluations += 1;
    const rawEval = await evaluateGenomeFn(clamped);
    const fitness = computeObjectiveFitness(rawEval);
    const record = {
      genome: clamped,
      objectiveScore: fitness.score,
      fitness,
      metrics: fitness.rawMetrics,
      rawEval,
    };
    evalCache.set(key, record);
    return record;
  }

  // 1. 评估基线
  const baseline = await evalCached(initialGenome);

  // A ticket may carry the exact proposal genome. Re-evaluate it without reselecting a winner
  // from time-sensitive benchmark scores. Its canonical hash is checked before activation.
  const ticketCandidate = promoteApproved === true && approvalTicket?.candidateGenome
    && typeof approvalTicket.candidateGenome === 'object' && !Array.isArray(approvalTicket.candidateGenome)
    ? validateAndClampGenome(approvalTicket.candidateGenome) : null;
  const trace = [];
  let champion;
  if (ticketCandidate) {
    champion = await evalCached(ticketCandidate);
  } else {
    let population = [initialGenome];
    for (let i = 1; i < popSize; i += 1) {
      const initScale = i <= Math.ceil(popSize / 2) ? baseScale : Math.min(0.65, baseScale * 1.6);
      population.push(mutateGenome(initialGenome, rng, initScale));
    }

    let bestSafeChampion = baseline;

    // 3. 进化主循环
    for (let gen = 1; gen <= gens; gen += 1) {
      const evaluated = [];
      for (const g of population) {
        const rec = await evalCached(g);
        const reg = checkHardRegression(baseline.metrics, rec.metrics, regressionPolicy);
        evaluated.push({ ...rec, regressionCheck: reg });
      }

      // 排序：优先无硬回退红线违规者，其次客观适应度降序
      evaluated.sort((a, b) => {
        if (a.regressionCheck.passed !== b.regressionCheck.passed) {
          return a.regressionCheck.passed ? -1 : 1;
        }
        return b.objectiveScore - a.objectiveScore;
      });

      const genBest = evaluated[0];
      const genAvg = round4(evaluated.reduce((acc, x) => acc + x.objectiveScore, 0) / evaluated.length);

      if (genBest.regressionCheck.passed && genBest.objectiveScore > bestSafeChampion.objectiveScore) {
        bestSafeChampion = genBest;
      }

      trace.push({
        generation: gen,
        bestScore: genBest.objectiveScore,
        avgScore: genAvg,
        safeBestScore: bestSafeChampion.objectiveScore,
        safeCount: evaluated.filter((x) => x.regressionCheck.passed).length,
      });

      if (gen === gens) break;

      // 温和退火变异尺度
      const annealScale = Math.max(0.05, baseScale * (1 - 0.55 * ((gen - 1) / gens)));

      // 精英保留 + 锦标赛选择 + 交叉 + 变异构造下一代
      const nextPop = [];
      for (let e = 0; e < elites; e += 1) {
        nextPop.push(evaluated[e].genome);
      }
      while (nextPop.length < popSize) {
        const p1 = tournamentSelect(evaluated, rng, tSize);
        const p2 = tournamentSelect(evaluated, rng, tSize);
        let child = rng.next() < 0.70 ? crossoverGenome(p1.genome, p2.genome, rng) : p1.genome;
        child = mutateGenome(child, rng, annealScale);
        nextPop.push(child);
      }
      population = nextPop;
    }

    champion = bestSafeChampion;
  }

  // 4. 闸门 1：Dev/客观分严格提升 + 零硬回退违规
  const objectiveDelta = round4(champion.objectiveScore - baseline.objectiveScore);
  const regressionCheck = checkHardRegression(baseline.metrics, champion.metrics, regressionPolicy);
  const objectiveGatePassed = regressionCheck.passed && objectiveDelta >= requiredGain - 1e-9;

  // 4b. 闸门 1b（v3.2.0 双榜验收门禁）：若注入 evaluateHoldoutFn，仅 Dev 涨且 Holdout 不跌才放行
  let holdoutGate = {
    enabled: false,
    passed: true,
    baselineScore: null,
    championScore: null,
    delta: 0,
    regressionCheck: null,
  };
  if (typeof evaluateHoldoutFn === 'function') {
    holdoutGate.enabled = true;
    if (!objectiveGatePassed) {
      holdoutGate.passed = false;
      holdoutGate.skippedReason = 'objective_gate_failed';
    } else {
      const baseHoldRaw = await evaluateHoldoutFn(baseline.genome);
      const champHoldRaw = await evaluateHoldoutFn(champion.genome);
      const baseHoldFit = computeObjectiveFitness(baseHoldRaw);
      const champHoldFit = computeObjectiveFitness(champHoldRaw);
      const holdDelta = round4(champHoldFit.score - baseHoldFit.score);
      const holdReg = checkHardRegression(baseHoldFit.rawMetrics, champHoldFit.rawMetrics, regressionPolicy);
      const holdDropCap = Number.isFinite(Number(maxHoldoutDrop)) ? Math.max(0, Number(maxHoldoutDrop)) : 0.05;
      holdoutGate = {
        enabled: true,
        passed: holdReg.passed && holdDelta >= -holdDropCap - 1e-9,
        baselineScore: baseHoldFit.score,
        championScore: champHoldFit.score,
        delta: holdDelta,
        regressionCheck: holdReg,
      };
    }
  }

  // 5. 闸门 2：可选 LLM 判官 A/B 双序置换盲评
  let llmJudgeResult = {
    enabled: false,
    passed: true,
    skippedReason: 'llmJudgeFn_not_configured',
    summary: null,
  };

  if (typeof llmJudgeFn === 'function') {
    // 仅当客观闸门与 Holdout 双榜闸门均通过时运行 LLM 判官，节省 token 预算
    if (!objectiveGatePassed || !holdoutGate.passed) {
      llmJudgeResult = {
        enabled: true,
        evaluatedCases: 0,
        passed: false,
        skippedReason: !objectiveGatePassed ? 'objective_gate_failed' : 'holdout_gate_failed',
        summary: 'Skipped LLM judge because objective/holdout gate did not pass',
      };
    } else {
      let judgeCases = Array.isArray(llmJudgeCases) ? llmJudgeCases : null;
      if (!judgeCases && typeof selectJudgeCasesFn === 'function') {
        judgeCases = await selectJudgeCasesFn({
          baseline,
          champion,
          maxCases: llmJudgeMaxCases,
        });
      }
      llmJudgeResult = await runLlmJudgePairwise({
        llmJudgeFn,
        cases: judgeCases || [],
        genomeA: baseline.genome,
        genomeB: champion.genome,
        evaluateCaseFn,
        maxCases: llmJudgeMaxCases,
        minWinRate: llmJudgeMinWinRate,
      });
    }
  }

  // 6. 双榜 + 双闸门晋级决策 + 原子持久化
  const qualifiesForPromotion = objectiveGatePassed && holdoutGate.passed && llmJudgeResult.passed;
  const approval = checkPromotion({ genome: champion.genome, promoteApproved, approvalTicket,
    verifyApprovalTicket, evaluationProvenance, dryRun });
  const promotionBlockedReason = approval.reason || null;
  const approvalBinding = getDarwinApprovalBinding(champion.genome, evaluationProvenance || {});
  let promoted = false;
  let rejectReason = null;
  if (!regressionCheck.passed) {
    rejectReason = 'HARD_REGRESSION_VIOLATION';
  } else if (objectiveDelta < requiredGain - 1e-9) {
    rejectReason = 'INSUFFICIENT_OBJECTIVE_GAIN';
  } else if (holdoutGate.enabled && !holdoutGate.passed) {
    rejectReason = 'HOLDOUT_REGRESSION_REJECTED';
  } else if (llmJudgeResult.enabled && !llmJudgeResult.passed) {
    rejectReason = 'LLM_JUDGE_REJECTED';
  }

  let persisted = null;
  let proposal = null;
  if (qualifiesForPromotion && !promotionBlockedReason && dataDir) {
    persisted = persistApprovedGenome(dataDir, {
      genome: approval.genome,
      objectiveScore: champion.objectiveScore,
      metrics: champion.metrics,
      llmJudgeSummary: llmJudgeResult.enabled
        ? {
          evaluatedCases: llmJudgeResult.evaluatedCases,
          winsA: llmJudgeResult.winsA,
          winsB: llmJudgeResult.winsB,
          ties: llmJudgeResult.ties,
          positionBiasCount: llmJudgeResult.positionBiasCount,
          winRate: llmJudgeResult.winRate,
          passed: llmJudgeResult.passed,
          summary: llmJudgeResult.summary,
        }
        : null,
      note: note || `darwin-echo seed=${seed} gens=${gens} pop=${popSize} delta=+${objectiveDelta}`,
    }, approval.ticket);
  }

  if (persisted?.ok) promoted = true;
  if (!promoted && !dryRun && dataDir) {
    const proposalPath = path.join(dataDir, 'echo-genome-proposals', `proposal-${randomUUID()}.json`);
    writeFileAtomic(proposalPath, JSON.stringify({
      schemaVersion: GENOME_SCHEMA_VERSION,
      seed,
      baseline: { genome: baseline.genome, objectiveScore: baseline.objectiveScore, metrics: baseline.metrics },
      champion: { genome: champion.genome, objectiveScore: champion.objectiveScore, metrics: champion.metrics },
      qualifiesForPromotion,
      rejectReason,
      promotionBlockedReason,
      approvalBinding,
      candidateSelection: ticketCandidate ? 'ticket' : 'search',
      evaluationProvenance,
      search: { generations: gens, populationSize: popSize, minGain: requiredGain, objectiveDelta },
      gates: {
        objective: { passed: objectiveGatePassed, regressionCheck },
        holdout: { enabled: holdoutGate.enabled, passed: holdoutGate.passed },
        llmJudge: { enabled: llmJudgeResult.enabled, passed: llmJudgeResult.passed },
      },
    }, null, 2) + '\n');
    proposal = { path: proposalPath };
  }
  if (!promoted && !rejectReason) rejectReason = promotionBlockedReason || 'NO_GENOME_DIR';

  return {
    ok: true,
    seed,
    generations: gens,
    populationSize: popSize,
    dryRun: Boolean(dryRun),
    totalEvaluations,
    cacheHits,
    baseline: {
      genome: baseline.genome,
      objectiveScore: baseline.objectiveScore,
      metrics: baseline.metrics,
      breakdown: baseline.fitness.breakdown,
    },
    champion: {
      genome: champion.genome,
      objectiveScore: champion.objectiveScore,
      metrics: champion.metrics,
      breakdown: champion.fitness.breakdown,
    },
    objectiveDelta,
    minGain: requiredGain,
    gates: {
      objective: {
        passed: objectiveGatePassed,
        delta: objectiveDelta,
        minGain: requiredGain,
        regressionCheck,
      },
      holdout: holdoutGate,
      llmJudge: llmJudgeResult,
    },
    promoted,
    qualifiesForPromotion,
    promotionBlockedReason,
    approvalBinding,
    candidateSelection: ticketCandidate ? 'ticket' : 'search',
    rejectReason,
    persisted,
    proposal,
    diffs: diffGenomes(baseline.genome, champion.genome),
    trace,
  };
}

// ============================================================================
// 7. Wave 4 GeneVault 事务化版本仓对接（只追加不可变版本 + 单次发布票 + CAS 回滚）
// ============================================================================

/**
 * 延迟加载 GeneVault（避免与 echo-gene-vault.mjs 产生 ESM 循环依赖 TDZ）。
 */
export async function openEvolutionGeneVault(dataDir, options = {}) {
  const { openGeneVault } = await import('../memory/echo-gene-vault.mjs');
  return openGeneVault({ dataDir, ...options });
}

/**
 * 通过 GeneVault 以事务化 PREPARE -> fsync -> 原子指针替换 -> COMMIT 方式晋级候选基因：
 *   - 严禁合成 Embedder / 合成夹具；
 *   - 强制单次消费 SHA-256 绑定 releaseTicket + 主体 approvalRecord；
 *   - 支持 expectedActiveEpoch CAS 防并发重放。
 */
export async function promoteGenomeWithVault(dataDir, {
  vault = null,
  versionId = null,
  genome = null,
  releaseTicket,
  approvalRecord,
  expectedActiveEpoch,
  provenance = null,
  geometryFrameId = null,
  frameContentHash = null,
  modelKey = null,
  corpusCompatEpoch = 1,
  indexEpoch = 1,
  verifyTicketFn = null,
  ticketSecret = null,
  actor = null,
  reason = 'evolution_vault_promotion',
} = {}) {
  const activeVault = vault || await openEvolutionGeneVault(dataDir, { corpusCompatEpoch, indexEpoch, ticketSecret, verifyTicketFn });
  let targetVersionId = versionId;

  if (!targetVersionId || !activeVault.getVersion(targetVersionId)) {
    if (!genome || typeof genome !== 'object') {
      return { ok: false, reason: 'GENOME_OR_EXISTING_VERSION_REQUIRED' };
    }
    const reg = activeVault.registerCandidate({
      versionId: targetVersionId || null,
      genomeParams: validateAndClampGenome(genome),
      geometryFrameId,
      frameContentHash,
      modelKey: modelKey || releaseTicket?.modelKey || provenance?.embedderModelId || null,
      corpusCompatEpoch: activeVault.corpusCompatEpoch,
      indexEpoch: activeVault.indexEpoch,
      provenance: provenance || {
        embedderMode: releaseTicket?.embedderMode,
        fixtureType: releaseTicket?.fixtureType,
        embedderModelId: releaseTicket?.embedderModelId || releaseTicket?.modelKey,
      },
      approvalRecord,
      actor: actor || approvalRecord?.approver || 'offline-evolution',
      reason: 'evolution_candidate_registered',
    });
    if (!reg.ok) return reg;
    targetVersionId = reg.version.versionId;
  }

  return activeVault.promote({
    versionId: targetVersionId,
    releaseTicket,
    approvalRecord,
    expectedActiveEpoch,
    actor,
    reason,
    verifyTicketFn,
    ticketSecret,
  });
}

/**
 * 通过 GeneVault 执行只追加回滚（永不截断历史、强制 expectedActiveEpoch CAS）。
 */
export async function rollbackGenomeWithVault(dataDir, {
  vault = null,
  targetVersionId = null,
  expectedActiveEpoch,
  revokeCurrent = true,
  corpusCompatEpoch = 1,
  actor = 'operator',
  reason = 'evolution_vault_rollback',
} = {}) {
  const activeVault = vault || await openEvolutionGeneVault(dataDir, { corpusCompatEpoch });
  return activeVault.rollback({
    targetVersionId,
    expectedActiveEpoch,
    revokeCurrent,
    actor,
    reason,
  });
}

