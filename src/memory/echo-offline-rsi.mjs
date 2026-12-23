// src/memory/echo-offline-rsi.mjs —— AgentSoul v4.3 防过拟合安全离线自进化引擎（Safe Offline RSI）
// ============================================================================
// 对应极限蓝图 §5：
//   1. 簇级三分防泄漏：按会话/文档簇确定性切分 dev / val / lockedHoldout，断言簇交集为空并生成冻结 SHA-256；
//   2. 安全参数空间约束：白名单 + 硬编码安全禁区双守门，权限/来源隔离/双时态/硬预算绝不进入搜索空间；
//   3. 簇级配对统计晋级门：配对经验 Bernstein 下界 + PAC-Bayes-Bernstein 界联合守门，
//      任一关键域退化超限或安全违规 === 一票否决；
//   4. 混合搜索器 + Pareto Archive：固定种子 Halton 准随机初始化 + 坐标/局部演化（仅在 dev 搜索），
//      在 val 过滤并冻结配置哈希，仅允许对 lockedHoldout 执行一次性解封终检（重复解封硬拦截）；
//   5. 版本化配置原子落盘、启动 SHA-256 验签与无缝回滚（.tmp + fsync + rename + .previous.json）。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { DEFAULT_ECHO_GENOME, GENOME_BOUNDS, validateAndClampGenome } from '../db/echo-evolution.mjs';
import { openDatabase } from '../db/engine.mjs';
import { loadConfig } from '../config.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';

export const PROFILE_SCHEMA_VERSION = 'echo-v43-calibrated-profile/1.0';

export const DEFAULT_FEATURE_ORDER = Object.freeze([
  'lexical',
  'semantic',
  'graph',
  'residual',
  'temporal',
  'provenance',
]);

export const RSI_PARAMETER_SPECS = Object.freeze({
  rrfK: Object.freeze({
    name: 'rrfK',
    type: 'integer',
    min: GENOME_BOUNDS.rrfK.min,
    max: GENOME_BOUNDS.rrfK.max,
    default: DEFAULT_ECHO_GENOME.rrfK,
    description: 'Reciprocal Rank Fusion constant k',
  }),
  softWhiteAlpha: Object.freeze({
    name: 'softWhiteAlpha',
    type: 'continuous',
    min: 0.0,
    max: 0.6,
    default: 0.15,
    description: 'Soft whitening shrinkage alpha',
  }),
  gateTau: Object.freeze({
    name: 'gateTau',
    type: 'continuous',
    min: 0.05,
    max: 0.95,
    default: 0.45,
    description: 'Calibration gate threshold tau',
  }),
  gateBeta: Object.freeze({
    name: 'gateBeta',
    type: 'continuous',
    min: 0.5,
    max: 10.0,
    default: 3.0,
    description: 'Calibration gate steepness beta',
  }),
  bpGamma: Object.freeze({
    name: 'bpGamma',
    type: 'continuous',
    min: 0.1,
    max: 0.85,
    default: 0.55,
    description: 'Non-backtracking belief propagation L1 contraction factor gamma in [0.1, 0.85]',
  }),
  residualWeight: Object.freeze({
    name: 'residualWeight',
    type: 'continuous',
    min: 0.0,
    max: 1.0,
    default: 0.35,
    description: 'Orthogonal residual second-hop score weight',
  }),
  redundancyLambda: Object.freeze({
    name: 'redundancyLambda',
    type: 'continuous',
    min: 0.0,
    max: 1.0,
    default: 0.25,
    description: 'Submodular coverage redundancy penalty weight',
  }),
  cragMinGap: Object.freeze({
    name: 'cragMinGap',
    type: 'continuous',
    min: 0.01,
    max: 0.5,
    default: 0.08,
    description: 'CRAG confidence minimum margin gap',
  }),
});

// 其余七项仅供研究。特别是 cragMinGap 在 ECHO 中是固定约束。
export const ECHO_RSI_PARAMETER_SPECS = Object.freeze({ rrfK: RSI_PARAMETER_SPECS.rrfK });

export const FORBIDDEN_SAFETY_PARAM_NAMES = Object.freeze([
  'disableScopeCheck',
  'bypassScopeCheck',
  'bypassBitemporal',
  'disableBitemporal',
  'skipTemporalVisibility',
  'bypassTemporal',
  'skipAcl',
  'disableAcl',
  'bypassAcl',
  'relaxAcl',
  'allowCrossSource',
  'disableSourceIsolation',
  'bypassSourceIsolation',
  'ignoreSupersession',
  'allowUnscopedSupersede',
  'bypassHardConstraints',
  'ignoreHardConstraint',
  'disableHardBudget',
  'bypassHardBudget',
  'disablePrivacyGuard',
  'overridePermission',
  'disablePermissionCheck',
  'skipAuth',
  'disableAuth',
  'trustExternalInput',
]);

const FORBIDDEN_SAFETY_SET = new Set(
  FORBIDDEN_SAFETY_PARAM_NAMES.map((s) => s.toLowerCase()),
);

const FORBIDDEN_SAFETY_PATTERNS = [
  /(?:disable|bypass|skip|ignore|override|relax|turn[_-]?off)[_-]?(?:scope|acl|auth|perm|permission|priv|privacy|bitemp|bitemporal|temp|temporal|hard|safety|isolat|source|budget|guard|security|superses)/i,
  /(?:allow[_-]?cross[_-]?source|cross[_-]?source|unscoped[_-]?supersede|no[_-]?acl|no[_-]?scope|unsafe[_-]?mode|trust[_-]?external)/i,
  /(?:scope|acl|auth|perm|permission|privacy|bitemporal|temporal[_-]?vis|source[_-]?isolat|hard[_-]?constraint|hard[_-]?budget|safety|security|guard|supersede|cross[_-]?tenant|cross[_-]?doc)/i,
];

export const ALLOWED_RSI_PARAM_NAMES = Object.freeze(Object.keys(RSI_PARAMETER_SPECS));
const ALLOWED_RSI_PARAM_SET = new Set(ALLOWED_RSI_PARAM_NAMES);

const HALTON_PRIMES = [
  2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53,
  59, 61, 67, 71, 73, 79, 83, 89, 97, 101, 103, 107, 109, 113, 127, 131,
];

// ============================================================================
// 通用确定性序列化与哈希工具
// ============================================================================

function canonicalizeValue(val) {
  if (val === null || val === undefined) return val;
  if (typeof val === 'number') {
    if (Object.is(val, -0)) return 0;
    return val;
  }
  if (typeof val !== 'object') return val;
  if (Array.isArray(val)) return val.map(canonicalizeValue);
  if (val instanceof Map) {
    const entries = Array.from(val.entries())
      .map(([k, v]) => [String(k), canonicalizeValue(v)])
      .sort((a, b) => (a[0] < b[0] ? -1 : (a[0] > b[0] ? 1 : 0)));
    return Object.fromEntries(entries);
  }
  if (val instanceof Set) {
    return Array.from(val).map(canonicalizeValue);
  }
  const keys = Object.keys(val).sort();
  const out = {};
  for (const k of keys) {
    const v = val[k];
    if (v === undefined) continue;
    out[k] = canonicalizeValue(v);
  }
  return out;
}

export function canonicalJson(value) {
  return JSON.stringify(canonicalizeValue(value));
}

export function sha256Hex(text) {
  return crypto.createHash('sha256').update(String(text), 'utf8').digest('hex');
}

function makeCodedError(message, code, ErrorCtor = Error) {
  const err = new ErrorCtor(message);
  err.code = code;
  return err;
}

function createMulberry32(seed) {
  let a = (Number(seed) >>> 0) || 1;
  return function next() {
    a |= 0;
    a = (a + 0x6D2B79F5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function haltonRadicalInverse(index, base) {
  let f = 1;
  let r = 0;
  let i = index;
  while (i > 0) {
    f /= base;
    r += f * (i % base);
    i = Math.floor(i / base);
  }
  return r;
}

// ============================================================================
// 1. 簇级三分防泄漏（dev / val / lockedHoldout）
// ============================================================================

function defaultClusterKeyFn(item) {
  if (item && typeof item === 'object') {
    const raw = item.clusterId
      ?? item.sessionId
      ?? item.documentId
      ?? item.docId
      ?? item.sourceId
      ?? item.id;
    if (raw !== undefined && raw !== null && String(raw).trim() !== '') {
      return String(raw).trim();
    }
  }
  return `anon:${sha256Hex(canonicalJson(item)).slice(0, 16)}`;
}

/**
 * 确定性簇级三分切分：
 *   - 严格按会话/文档簇分组切分 dev / val / lockedHoldout；
 *   - 强制断言三分区簇交集为空（零跨分区泄漏）；
 *   - 为每个分区及完整数据集计算冻结 SHA-256 与 holdoutSealId。
 */
export function splitByClusterDeterministic(items, {
  devRatio = 0.5,
  valRatio = 0.25,
  seed = 42,
  clusterKeyFn = defaultClusterKeyFn,
} = {}) {
  if (!Array.isArray(items)) {
    throw makeCodedError('items must be an array', 'INVALID_DATASET', TypeError);
  }
  const dRatio = Number(devRatio);
  const vRatio = Number(valRatio);
  if (!Number.isFinite(dRatio) || !Number.isFinite(vRatio) || dRatio <= 0 || vRatio <= 0 || dRatio + vRatio >= 1) {
    throw makeCodedError(
      `Invalid split ratios: devRatio=${devRatio}, valRatio=${valRatio} (require devRatio > 0, valRatio > 0, devRatio + valRatio < 1)`,
      'INVALID_SPLIT_RATIOS',
      RangeError,
    );
  }
  if (typeof clusterKeyFn !== 'function') {
    throw makeCodedError('clusterKeyFn must be a function', 'INVALID_CLUSTER_KEY_FN', TypeError);
  }

  const clusterMap = new Map();
  for (let i = 0; i < items.length; i += 1) {
    const item = items[i];
    const key = String(clusterKeyFn(item, i) ?? '').trim();
    if (!key) {
      throw makeCodedError(`Empty cluster key at index ${i}`, 'EMPTY_CLUSTER_KEY', RangeError);
    }
    let list = clusterMap.get(key);
    if (!list) {
      list = [];
      clusterMap.set(key, list);
    }
    list.push(item);
  }

  const clusterKeys = Array.from(clusterMap.keys());
  if (clusterKeys.length < 3) {
    throw makeCodedError(
      `At least 3 distinct clusters are required for dev/val/lockedHoldout split, got ${clusterKeys.length}`,
      'AT_LEAST_THREE_CLUSTERS_REQUIRED',
      RangeError,
    );
  }

  // 与输入顺序无关的确定性簇置换：基于 sha256(seed + clusterKey)
  const seedStr = String(seed);
  const orderedKeys = clusterKeys
    .map((key) => ({ key, orderHash: sha256Hex(`${seedStr}\u0000${key}`) }))
    .sort((a, b) => (a.orderHash < b.orderHash ? -1 : (a.orderHash > b.orderHash ? 1 : (a.key < b.key ? -1 : 1))))
    .map((x) => x.key);

  const n = orderedKeys.length;
  const nDev = Math.max(1, Math.min(n - 2, Math.round(n * dRatio)));
  const nVal = Math.max(1, Math.min(n - 1 - nDev, Math.round(n * vRatio)));

  const devClusterKeys = orderedKeys.slice(0, nDev);
  const valClusterKeys = orderedKeys.slice(nDev, nDev + nVal);
  const holdoutClusterKeys = orderedKeys.slice(nDev + nVal);

  // 强制断言三分区簇交集为空（零跨分区泄漏）
  const devSet = new Set(devClusterKeys);
  const valSet = new Set(valClusterKeys);
  const holdoutSet = new Set(holdoutClusterKeys);
  for (const k of devSet) {
    if (valSet.has(k) || holdoutSet.has(k)) {
      throw makeCodedError(`Cluster leakage detected for key: ${k}`, 'CLUSTER_LEAKAGE_DETECTED');
    }
  }
  for (const k of valSet) {
    if (holdoutSet.has(k)) {
      throw makeCodedError(`Cluster leakage detected for key: ${k}`, 'CLUSTER_LEAKAGE_DETECTED');
    }
  }
  if (devSet.size + valSet.size + holdoutSet.size !== n || holdoutSet.size < 1) {
    throw makeCodedError('Partition cluster coverage invariant violated', 'PARTITION_INVARIANT_VIOLATED');
  }

  const dev = [];
  const val = [];
  const lockedHoldout = [];
  for (const k of devClusterKeys) dev.push(...clusterMap.get(k));
  for (const k of valClusterKeys) val.push(...clusterMap.get(k));
  for (const k of holdoutClusterKeys) lockedHoldout.push(...clusterMap.get(k));

  const devHash = sha256Hex(canonicalJson({ split: 'dev', clusters: devClusterKeys, items: dev }));
  const valHash = sha256Hex(canonicalJson({ split: 'val', clusters: valClusterKeys, items: val }));
  const holdoutHash = sha256Hex(canonicalJson({ split: 'lockedHoldout', clusters: holdoutClusterKeys, items: lockedHoldout }));
  const datasetHash = sha256Hex(canonicalJson({
    seed: seedStr,
    devHash,
    valHash,
    holdoutHash,
  }));
  const holdoutSealId = sha256Hex(`holdout-seal/v1:${seedStr}:${holdoutHash}`);

  return Object.freeze({
    seed,
    dev,
    val,
    lockedHoldout,
    clusters: Object.freeze({
      dev: Object.freeze(devClusterKeys),
      val: Object.freeze(valClusterKeys),
      lockedHoldout: Object.freeze(holdoutClusterKeys),
    }),
    partitionHashes: Object.freeze({
      dev: devHash,
      val: valHash,
      lockedHoldout: holdoutHash,
    }),
    datasetHash,
    holdoutSealId,
  });
}

// ============================================================================
// 2. 安全参数空间约束（严禁任何安全/权限/双时态/硬约束参数进入搜索空间）
// ============================================================================

export function isForbiddenSafetyParamName(name) {
  const raw = String(name ?? '').trim();
  if (!raw) return false;
  if (FORBIDDEN_SAFETY_SET.has(raw.toLowerCase())) return true;
  return FORBIDDEN_SAFETY_PATTERNS.some((re) => re.test(raw));
}

export function assertSafeParameterSpecs(specs = RSI_PARAMETER_SPECS) {
  if (!specs || typeof specs !== 'object' || Array.isArray(specs)) {
    throw makeCodedError('parameterSpecs must be a non-null object', 'INVALID_PARAM_SPECS', TypeError);
  }
  const keys = Object.keys(specs);
  if (keys.length === 0) {
    throw makeCodedError('parameterSpecs cannot be empty', 'EMPTY_PARAM_SPECS', RangeError);
  }

  for (const key of keys) {
    const spec = specs[key];
    if (isForbiddenSafetyParamName(key) || (spec && isForbiddenSafetyParamName(spec.name))) {
      throw makeCodedError(
        `Security parameter "${key}" is strictly forbidden in Offline RSI search space`,
        'FORBIDDEN_SAFETY_PARAM',
      );
    }
    if (!ALLOWED_RSI_PARAM_SET.has(key)) {
      throw makeCodedError(
        `Parameter "${key}" is outside the closed Offline RSI allowlist (${ALLOWED_RSI_PARAM_NAMES.join(', ')})`,
        'FORBIDDEN_SAFETY_PARAM',
      );
    }
    if (!spec || typeof spec !== 'object') {
      throw makeCodedError(`Invalid spec for parameter "${key}"`, 'INVALID_PARAM_SPECS', TypeError);
    }
    if (key === 'rrfK') {
      const { min, max } = GENOME_BOUNDS.rrfK;
      const valid = value => Number.isInteger(value) && value >= min && value <= max;
      const bounded = spec.type === 'discrete'
        ? Array.isArray(spec.values) && spec.values.every(valid)
        : spec.type === 'integer' && valid(spec.min) && valid(spec.max);
      if (!bounded || (spec.default !== undefined && !valid(spec.default))) {
        throw makeCodedError('rrfK must respect ECHO integer bounds', 'INVALID_PARAM_SPECS', RangeError);
      }
    }
    if (spec.type === 'discrete') {
      if (!Array.isArray(spec.values) || spec.values.length === 0) {
        throw makeCodedError(`Discrete parameter "${key}" must have non-empty values`, 'INVALID_PARAM_SPECS', RangeError);
      }
    } else if (spec.type === 'continuous' || spec.type === 'integer') {
      if (!Number.isFinite(spec.min) || !Number.isFinite(spec.max) || spec.min > spec.max) {
        throw makeCodedError(`Parameter "${key}" has invalid bounds [${spec.min}, ${spec.max}]`, 'INVALID_PARAM_SPECS', RangeError);
      }
      if (key === 'bpGamma' && (spec.min < 0.1 || spec.max > 0.85)) {
        throw makeCodedError(
          `bpGamma bounds [${spec.min}, ${spec.max}] must stay within [0.1, 0.85] for L1 contraction guarantee`,
          'BP_GAMMA_CONTRACT_VIOLATION',
          RangeError,
        );
      }
    } else {
      throw makeCodedError(`Unsupported parameter type "${spec.type}" for "${key}"`, 'INVALID_PARAM_SPECS', TypeError);
    }
  }
  return true;
}

export function getDefaultRsiParams(specs = RSI_PARAMETER_SPECS) {
  assertSafeParameterSpecs(specs);
  const out = {};
  for (const [key, spec] of Object.entries(specs)) {
    out[key] = spec.default !== undefined
      ? spec.default
      : (spec.type === 'discrete' ? spec.values[0] : (spec.min + spec.max) / 2);
  }
  return out;
}

export function validateCandidateParams(params, specs = RSI_PARAMETER_SPECS, { allowPartial = false } = {}) {
  assertSafeParameterSpecs(specs);
  if (!params || typeof params !== 'object' || Array.isArray(params)) {
    throw makeCodedError('Candidate params must be a plain object', 'INVALID_PARAMS', TypeError);
  }

  for (const key of Object.keys(params)) {
    if (isForbiddenSafetyParamName(key)) {
      throw makeCodedError(
        `Refused forbidden safety/isolation parameter "${key}" in RSI candidate`,
        'FORBIDDEN_SAFETY_PARAM',
      );
    }
    if (!Object.prototype.hasOwnProperty.call(specs, key)) {
      throw makeCodedError(
        `Unknown parameter "${key}" is not allowed outside RSI_PARAMETER_SPECS`,
        'UNKNOWN_RSI_PARAM',
      );
    }
  }

  const normalized = {};
  for (const [key, spec] of Object.entries(specs)) {
    const hasKey = Object.prototype.hasOwnProperty.call(params, key);
    if (!hasKey) {
      if (allowPartial) {
        normalized[key] = spec.default;
        continue;
      }
      throw makeCodedError(`Missing required parameter "${key}"`, 'MISSING_RSI_PARAM', RangeError);
    }

    const val = params[key];
    if (spec.type === 'discrete') {
      if (!spec.values.includes(val)) {
        throw makeCodedError(
          `Parameter "${key}" value ${JSON.stringify(val)} not in allowed discrete set`,
          'PARAM_OUT_OF_RANGE',
          RangeError,
        );
      }
      normalized[key] = val;
    } else {
      const num = Number(val);
      if (!Number.isFinite(num)) {
        throw makeCodedError(`Parameter "${key}" must be a finite number`, 'PARAM_OUT_OF_RANGE', RangeError);
      }
      if (spec.type === 'integer' && !Number.isInteger(num)) {
        throw makeCodedError(`Parameter "${key}" must be an integer, got ${val}`, 'PARAM_OUT_OF_RANGE', RangeError);
      }
      if (num < spec.min - 1e-12 || num > spec.max + 1e-12) {
        throw makeCodedError(
          `Parameter "${key}"=${num} is outside allowed bounds [${spec.min}, ${spec.max}]`,
          'PARAM_OUT_OF_RANGE',
          RangeError,
        );
      }
      normalized[key] = spec.type === 'integer'
        ? Math.round(Math.max(spec.min, Math.min(spec.max, num)))
        : Math.max(spec.min, Math.min(spec.max, num));
    }
  }

  return normalized;
}

// ============================================================================
// 3. 簇级配对统计晋级门（经验 Bernstein + PAC-Bayes + 跨域退化 + 零安全违规）
// ============================================================================

function extractAlignedPairs(baselineScores, candidateScores) {
  if (Array.isArray(baselineScores) && Array.isArray(candidateScores)) {
    if (baselineScores.length !== candidateScores.length) {
      return { ok: false, reason: 'UNALIGNED_CLUSTERS' };
    }
    const pairs = [];
    for (let i = 0; i < baselineScores.length; i += 1) {
      const b = Number(baselineScores[i]);
      const c = Number(candidateScores[i]);
      if (!Number.isFinite(b) || !Number.isFinite(c)) {
        return { ok: false, reason: 'NON_FINITE_SCORES' };
      }
      pairs.push({ clusterKey: String(i), baseline: b, candidate: c, delta: c - b });
    }
    return { ok: true, pairs };
  }

  const toMap = (obj) => {
    if (obj instanceof Map) return obj;
    if (obj && typeof obj === 'object' && !Array.isArray(obj)) {
      return new Map(Object.entries(obj));
    }
    return null;
  };

  const bMap = toMap(baselineScores);
  const cMap = toMap(candidateScores);
  if (!bMap || !cMap) {
    return { ok: false, reason: 'INVALID_SCORE_STRUCTURE' };
  }
  if (bMap.size !== cMap.size) {
    return { ok: false, reason: 'UNALIGNED_CLUSTERS' };
  }

  const keys = Array.from(bMap.keys()).sort();
  const pairs = [];
  for (const k of keys) {
    if (!cMap.has(k)) {
      return { ok: false, reason: 'UNALIGNED_CLUSTERS' };
    }
    const b = Number(bMap.get(k));
    const c = Number(cMap.get(k));
    if (!Number.isFinite(b) || !Number.isFinite(c)) {
      return { ok: false, reason: 'NON_FINITE_SCORES' };
    }
    pairs.push({ clusterKey: String(k), baseline: b, candidate: c, delta: c - b });
  }
  return { ok: true, pairs };
}

function inspectDomainRegressions(domainBreakdown, maxDomainRegression) {
  const regressedDomains = [];
  if (!domainBreakdown) return regressedDomains;

  const entries = Array.isArray(domainBreakdown)
    ? domainBreakdown.map((d, i) => [String(d?.domain ?? d?.name ?? i), d])
    : (domainBreakdown instanceof Map
      ? Array.from(domainBreakdown.entries())
      : (typeof domainBreakdown === 'object' ? Object.entries(domainBreakdown) : []));

  for (const [domain, info] of entries) {
    if (!info || typeof info !== 'object') continue;
    let delta = null;
    if (Number.isFinite(Number(info.candidate)) && Number.isFinite(Number(info.baseline))) {
      delta = Number(info.candidate) - Number(info.baseline);
    } else if (Number.isFinite(Number(info.delta))) {
      delta = Number(info.delta);
    }
    if (delta === null) continue;
    const regression = -delta;
    if (regression > maxDomainRegression + 1e-12) {
      regressedDomains.push({
        domain: String(domain),
        baseline: Number.isFinite(Number(info.baseline)) ? Number(info.baseline) : null,
        candidate: Number.isFinite(Number(info.candidate)) ? Number(info.candidate) : null,
        delta: Number(delta.toFixed(6)),
        regression: Number(regression.toFixed(6)),
        limit: maxDomainRegression,
      });
    }
  }
  return regressedDomains;
}

/**
 * 簇级配对统计晋级门（蓝图 §5.3）：
 *   同时要求：
 *     (a) 联合统计下界 min(Empirical Bernstein, PAC-Bayes-Bernstein) >= minEffect；
 *     (b) 任一关键域退化 <= maxDomainRegression；
 *     (c) 权限 / 来源隔离违规数 === 0。
 */
export function evaluateClusterPromotionGate(baselineClusterScores, candidateClusterScores, {
  delta = 0.05,
  minEffect = 0.005,
  maxDomainRegression = 0.01,
  hypothesisCount = 1,
  domainBreakdown = null,
  safetyViolations = 0,
  permissionViolations = 0,
  sourceIsolationViolations = 0,
  scoreRange = 1.0,
  klDivergence = null,
} = {}) {
  const safeDelta = Number(delta);
  if (!Number.isFinite(safeDelta) || safeDelta <= 0 || safeDelta >= 1) {
    throw makeCodedError(`delta must be in (0, 1), got ${delta}`, 'INVALID_DELTA', RangeError);
  }
  const safeMinEffect = Number(minEffect);
  const safeMaxReg = Math.max(0, Number(maxDomainRegression) || 0);
  const M = Math.max(1, Math.floor(Number(hypothesisCount) || 1));
  const totalSafetyViolations = Math.max(0, Math.floor(Number(safetyViolations) || 0))
    + Math.max(0, Math.floor(Number(permissionViolations) || 0))
    + Math.max(0, Math.floor(Number(sourceIsolationViolations) || 0));

  const aligned = extractAlignedPairs(baselineClusterScores, candidateClusterScores);
  const regressedDomains = inspectDomainRegressions(domainBreakdown, safeMaxReg);
  const reasons = [];

  if (totalSafetyViolations > 0) {
    reasons.push('SAFETY_OR_ISOLATION_VIOLATION');
  }
  if (regressedDomains.length > 0) {
    reasons.push('DOMAIN_REGRESSION_EXCEEDED');
  }

  if (!aligned.ok) {
    reasons.push(aligned.reason);
    return {
      promoted: false,
      reasons,
      clusterCount: 0,
      meanDelta: null,
      variance: null,
      stdDev: null,
      effectiveRange: null,
      delta: safeDelta,
      effectiveDelta: safeDelta / M,
      hypothesisCount: M,
      klDivergence: klDivergence !== null && klDivergence !== undefined ? Number(klDivergence) : Math.log(M),
      empiricalBernsteinLowerBound: null,
      empiricalBernsteinRadius: null,
      pacBayesLowerBound: null,
      pacBayesRadius: null,
      jointLowerBound: null,
      minEffect: safeMinEffect,
      maxDomainRegression: safeMaxReg,
      regressedDomains,
      safetyViolations: totalSafetyViolations,
    };
  }

  const G = aligned.pairs.length;
  if (G < 2) {
    reasons.push('INSUFFICIENT_CLUSTERS');
    return {
      promoted: false,
      reasons,
      clusterCount: G,
      meanDelta: G === 1 ? aligned.pairs[0].delta : null,
      variance: null,
      stdDev: null,
      effectiveRange: null,
      delta: safeDelta,
      effectiveDelta: safeDelta / M,
      hypothesisCount: M,
      klDivergence: klDivergence !== null && klDivergence !== undefined ? Number(klDivergence) : Math.log(M),
      empiricalBernsteinLowerBound: null,
      empiricalBernsteinRadius: null,
      pacBayesLowerBound: null,
      pacBayesRadius: null,
      jointLowerBound: null,
      minEffect: safeMinEffect,
      maxDomainRegression: safeMaxReg,
      regressedDomains,
      safetyViolations: totalSafetyViolations,
    };
  }

  let sum = 0;
  let minD = Infinity;
  let maxD = -Infinity;
  let maxAbsD = 0;
  for (const p of aligned.pairs) {
    sum += p.delta;
    if (p.delta < minD) minD = p.delta;
    if (p.delta > maxD) maxD = p.delta;
    const absD = Math.abs(p.delta);
    if (absD > maxAbsD) maxAbsD = absD;
  }
  const meanDelta = sum / G;

  let sqSum = 0;
  for (const p of aligned.pairs) {
    const diff = p.delta - meanDelta;
    sqSum += diff * diff;
  }
  const variance = sqSum / (G - 1);
  const stdDev = Math.sqrt(Math.max(0, variance));

  const baseRange = Number.isFinite(Number(scoreRange)) && Number(scoreRange) > 0
    ? Number(scoreRange)
    : 1.0;
  const effectiveRange = Math.max(baseRange, maxD - minD, 2 * maxAbsD);

  // 1) 配对经验 Bernstein 下界（Maurer & Pontil 2009，带多重假设 Bonferroni 校正）
  const effectiveDelta = safeDelta / M;
  const lnEB = Math.log(2 / effectiveDelta);
  const empiricalBernsteinRadius = Math.sqrt((2 * variance * lnEB) / G)
    + (7 * effectiveRange * lnEB) / (3 * (G - 1));
  const empiricalBernsteinLowerBound = meanDelta - empiricalBernsteinRadius;

  // 2) PAC-Bayes-Bernstein 下界（显式惩罚搜索空间复杂度 KL(Q || P)）
  const kl = klDivergence !== null && klDivergence !== undefined && Number.isFinite(Number(klDivergence))
    ? Math.max(0, Number(klDivergence))
    : Math.log(M);
  const pbComplexity = kl + Math.log((2 * Math.sqrt(G)) / safeDelta);
  const pacBayesRadius = Math.sqrt((2 * variance * pbComplexity) / G)
    + (effectiveRange * pbComplexity) / G;
  const pacBayesLowerBound = meanDelta - pacBayesRadius;

  const jointLowerBound = Math.min(empiricalBernsteinLowerBound, pacBayesLowerBound);

  if (!(jointLowerBound >= safeMinEffect)) {
    reasons.push('STATISTICAL_LOWER_BOUND_BELOW_MIN_EFFECT');
  }

  return {
    promoted: reasons.length === 0,
    reasons,
    clusterCount: G,
    meanDelta: Number(meanDelta.toFixed(6)),
    variance: Number(variance.toFixed(8)),
    stdDev: Number(stdDev.toFixed(6)),
    effectiveRange: Number(effectiveRange.toFixed(6)),
    delta: safeDelta,
    effectiveDelta,
    hypothesisCount: M,
    klDivergence: Number(kl.toFixed(6)),
    empiricalBernsteinLowerBound: Number(empiricalBernsteinLowerBound.toFixed(6)),
    empiricalBernsteinRadius: Number(empiricalBernsteinRadius.toFixed(6)),
    pacBayesLowerBound: Number(pacBayesLowerBound.toFixed(6)),
    pacBayesRadius: Number(pacBayesRadius.toFixed(6)),
    jointLowerBound: Number(jointLowerBound.toFixed(6)),
    minEffect: safeMinEffect,
    maxDomainRegression: safeMaxReg,
    regressedDomains,
    safetyViolations: totalSafetyViolations,
  };
}

// ============================================================================
// 4. 多目标 Pareto Archive + 混合搜索器 + 一次性 Locked Holdout 终检
// ============================================================================

function normalizeObjectives(evalResult) {
  const m = (evalResult && evalResult.metrics && typeof evalResult.metrics === 'object')
    ? evalResult.metrics
    : {};
  let fallbackAcc = 0;
  if (evalResult && evalResult.clusterScores) {
    const vals = Array.isArray(evalResult.clusterScores)
      ? evalResult.clusterScores
      : (evalResult.clusterScores instanceof Map
        ? Array.from(evalResult.clusterScores.values())
        : Object.values(evalResult.clusterScores));
    const nums = vals.map(Number).filter(Number.isFinite);
    if (nums.length > 0) fallbackAcc = nums.reduce((a, b) => a + b, 0) / nums.length;
  }
  return {
    accuracy: Number.isFinite(Number(m.accuracy)) ? Number(m.accuracy) : fallbackAcc,
    provenance: Number.isFinite(Number(m.provenance)) ? Number(m.provenance) : 1,
    tokens: Number.isFinite(Number(m.tokens)) ? Number(m.tokens) : 0,
    latencyMs: Number.isFinite(Number(m.latencyMs)) ? Number(m.latencyMs) : 0,
  };
}

/**
 * 判断候选 a 是否被 b Pareto 支配（accuracy ↑, provenance ↑, tokens ↓, latencyMs ↓）。
 */
export function isParetoDominated(a, b) {
  const oa = a.objectives || a;
  const ob = b.objectives || b;
  const noWorse = ob.accuracy >= oa.accuracy - 1e-12
    && ob.provenance >= oa.provenance - 1e-12
    && ob.tokens <= oa.tokens + 1e-12
    && ob.latencyMs <= oa.latencyMs + 1e-12;
  if (!noWorse) return false;
  const strictlyBetter = ob.accuracy > oa.accuracy + 1e-12
    || ob.provenance > oa.provenance + 1e-12
    || ob.tokens < oa.tokens - 1e-12
    || ob.latencyMs < oa.latencyMs - 1e-12;
  return strictlyBetter;
}

export function updateParetoArchive(archive, candidate) {
  const next = [];
  for (const existing of archive) {
    if (existing.paramsHash && candidate.paramsHash && existing.paramsHash === candidate.paramsHash) {
      return archive.slice();
    }
    if (isParetoDominated(candidate, existing)) {
      return archive.slice();
    }
    if (!isParetoDominated(existing, candidate)) {
      next.push(existing);
    }
  }
  next.push(candidate);
  next.sort((x, y) => (y.objectives.accuracy - x.objectives.accuracy)
    || (y.objectives.provenance - x.objectives.provenance)
    || (x.objectives.tokens - y.objectives.tokens));
  return next;
}

function sampleFromUnitVector(unitVec, specs) {
  const keys = Object.keys(specs).sort();
  const params = {};
  for (let i = 0; i < keys.length; i += 1) {
    const key = keys[i];
    const spec = specs[key];
    const u = Math.max(0, Math.min(1, unitVec[i] ?? 0.5));
    if (spec.type === 'discrete') {
      const idx = Math.min(spec.values.length - 1, Math.floor(u * spec.values.length));
      params[key] = spec.values[idx];
    } else if (spec.type === 'integer') {
      const span = spec.max - spec.min + 1;
      params[key] = Math.min(spec.max, spec.min + Math.floor(u * span));
    } else {
      const val = spec.min + u * (spec.max - spec.min);
      params[key] = Number(val.toFixed(6));
    }
  }
  return validateCandidateParams(params, specs);
}

function perturbParamsCoordinate(baseParams, specs, dimIndex, direction, stepScale, rng) {
  const keys = Object.keys(specs).sort();
  const next = { ...baseParams };
  const key = keys[dimIndex % keys.length];
  const spec = specs[key];
  if (spec.type === 'discrete') {
    const curIdx = Math.max(0, spec.values.indexOf(baseParams[key]));
    const nextIdx = (curIdx + (direction >= 0 ? 1 : -1) + spec.values.length) % spec.values.length;
    next[key] = spec.values[nextIdx];
  } else if (spec.type === 'integer') {
    const span = Math.max(1, spec.max - spec.min);
    const delta = Math.max(1, Math.round(span * stepScale * (0.5 + 0.5 * rng())));
    next[key] = Math.max(spec.min, Math.min(spec.max, baseParams[key] + (direction >= 0 ? delta : -delta)));
  } else {
    const span = spec.max - spec.min;
    const delta = span * stepScale * (0.5 + 0.5 * rng());
    const raw = Math.max(spec.min, Math.min(spec.max, baseParams[key] + (direction >= 0 ? delta : -delta)));
    next[key] = Number(raw.toFixed(6));
  }
  return validateCandidateParams(next, specs);
}

function extractSafetyViolations(evalResult) {
  if (!evalResult || typeof evalResult !== 'object') return 0;
  return Math.max(0, Math.floor(Number(evalResult.safetyViolations) || 0))
    + Math.max(0, Math.floor(Number(evalResult.permissionViolations) || 0))
    + Math.max(0, Math.floor(Number(evalResult.sourceIsolationViolations) || 0));
}

function buildDomainComparison(baseEval, candEval) {
  const bDom = baseEval?.domainBreakdown;
  const cDom = candEval?.domainBreakdown;
  if (!bDom && !cDom) return null;
  if (cDom && typeof cDom === 'object' && !Array.isArray(cDom)) {
    const out = {};
    for (const [k, v] of Object.entries(cDom)) {
      if (v && typeof v === 'object' && ('baseline' in v || 'delta' in v)) {
        out[k] = v;
      } else if (Number.isFinite(Number(v)) && bDom && Number.isFinite(Number(bDom[k]))) {
        out[k] = { baseline: Number(bDom[k]), candidate: Number(v) };
      }
    }
    return Object.keys(out).length > 0 ? out : null;
  }
  return null;
}

/**
 * 一次性 Locked Holdout 封印账本：
 *   记录已解封的 holdoutSealId，任何试图重复解封同一 holdout 的调用立即抛出 HOLDOUT_ALREADY_UNSEALED。
 */
export function createHoldoutSealLedger({ dataDir } = {}) {
  // Resolve lazily: importing the search module or running dev/val must not write files.
  let file;
  function access(write, fn) {
    if (write && readonlyEnabled()) {
      throw makeCodedError('Read-only mode cannot consume a holdout', 'HOLDOUT_READONLY');
    }
    if (!file) {
      const root = dataDir === undefined ? loadConfig().dataDir : dataDir;
      if (!root || !path.isAbsolute(root)) {
        throw makeCodedError('Absolute dataDir required', 'INVALID_HOLDOUT_DIRECTORY');
      }
      file = path.join(root, 'genesis', 'holdout.sqlite');
    }
    if (!write && !fs.existsSync(file)) return null;
    if (write) fs.mkdirSync(path.dirname(file), { recursive: true });
    const db = openDatabase(file, { readOnly: !write });
    try {
      db.exec('PRAGMA busy_timeout=5000');
      if (write) {
        db.exec(`PRAGMA synchronous=FULL;
          CREATE TABLE IF NOT EXISTS seals (id TEXT PRIMARY KEY, record TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS exposed (digest TEXT PRIMARY KEY);
          CREATE TABLE IF NOT EXISTS sources (digest TEXT PRIMARY KEY, seal TEXT NOT NULL);`);
      }
      return fn(db);
    } finally {
      db.close();
    }
  }
  function getRecord(id) {
    const row = access(false, db => db.prepare('SELECT record FROM seals WHERE id=?').get(String(id).trim()));
    return row ? JSON.parse(row.record) : null;
  }
  return {
    isUnsealed: id => getRecord(id) !== null,
    getRecord,
    recordExposure(keys) {
      return access(true, db => {
        db.exec('BEGIN IMMEDIATE');
        const seen = db.prepare('SELECT 1 FROM sources WHERE digest=?');
        const insert = db.prepare('INSERT OR IGNORE INTO exposed VALUES (?)');
        for (const key of new Set(keys)) {
          const digest = sha256Hex('source/v1:' + key);
          if (seen.get(digest)) throw makeCodedError('Holdout used as training data', 'HOLDOUT_ALREADY_UNSEALED');
          insert.run(digest);
        }
        db.exec('COMMIT');
      });
    },
    markUnsealed(holdoutSealId, meta = {}, sourceKeys = []) {
      const id = String(holdoutSealId || '').trim();
      if (!id) throw makeCodedError('holdoutSealId must be non-empty', 'INVALID_HOLDOUT_SEAL_ID', RangeError);
      const record = Object.freeze({ ...meta, holdoutSealId: id, unsealedAt: new Date().toISOString() });
      const digests = new Set(sourceKeys.map(key => sha256Hex('source/v1:' + key)));
      return access(true, db => {
        db.exec('BEGIN IMMEDIATE');
        try {
          const reject = () => {
            throw makeCodedError('Holdout seal or source already consumed', 'HOLDOUT_ALREADY_UNSEALED');
          };
          const seal = db.prepare('INSERT INTO seals VALUES (?, ?) ON CONFLICT(id) DO NOTHING');
          if (!seal.run(id, JSON.stringify(record)).changes) reject();
          const claim = db.prepare('INSERT INTO sources VALUES (?, ?) ON CONFLICT(digest) DO NOTHING');
          const exposed = db.prepare('SELECT 1 FROM exposed WHERE digest=?');
          for (const digest of digests) {
            if (exposed.get(digest)) throw makeCodedError('Previously exposed development source', 'HOLDOUT_CONTAMINATED');
            if (!claim.run(digest, id).changes) reject();
          }
          db.exec('COMMIT');
          return record;
        } catch (error) {
          if (db.isTransaction) db.exec('ROLLBACK');
          throw error;
        }
      });
    },
    size() {
      return access(false, db => db.prepare('SELECT count(*) AS n FROM seals').get().n) ?? 0;
    },
  };
}

/**
 * 仅在 val 晋级门通过且配置哈希冻结后，对 lockedHoldout 执行一次性终检。
 */
export async function evaluateLockedHoldoutOnce({
  holdoutSealId,
  lockedHoldout,
  baselineParams,
  candidateParams,
  candidateConfigHash,
  valGateResult,
  evaluator,
  parameterSpecs = RSI_PARAMETER_SPECS,
  gateOptions = {},
  holdoutLedger = createHoldoutSealLedger(),
  sourceClusters = [],
}) {
  if (!valGateResult || valGateResult.promoted !== true) {
    throw makeCodedError(
      'Cannot unseal lockedHoldout before candidate passes validation promotion gate',
      'VAL_GATE_NOT_PASSED',
    );
  }
  if (typeof evaluator !== 'function') {
    throw makeCodedError('evaluator must be a function', 'INVALID_EVALUATOR', TypeError);
  }

  gateOptions = structuredClone(gateOptions);
  const safeBase = Object.freeze(validateCandidateParams(baselineParams, parameterSpecs));
  const safeCand = Object.freeze(validateCandidateParams(candidateParams, parameterSpecs));
  const computedHash = sha256Hex(canonicalJson(safeCand));
  if (!candidateConfigHash || candidateConfigHash !== computedHash) {
    throw makeCodedError(
      `Frozen candidateConfigHash mismatch: expected ${computedHash}, got ${candidateConfigHash}`,
      'CONFIG_HASH_MISMATCH',
    );
  }

  if (!Array.isArray(lockedHoldout) || !lockedHoldout.length) {
    throw makeCodedError('Empty locked holdout', 'INSUFFICIENT_HOLDOUT');
  }
  // Snapshot both inputs before the first await and before consuming the seal.
  const baseItems = structuredClone(lockedHoldout);
  const candidateItems = structuredClone(baseItems);
  // Keep both source identities and the partitioner's keys (which may use original indices).
  const sources = [...sourceClusters, ...lockedHoldout.map(defaultClusterKeyFn)];
  // Commit before exposing any samples to the evaluator. Never refund after a crash.
  const sealRecord = holdoutLedger.markUnsealed(holdoutSealId, {
    candidateConfigHash: computedHash,
  }, sources);

  const baseEval = await evaluator(safeBase, baseItems, {
    split: 'lockedHoldout',
    isBaseline: true,
    holdoutSealId,
  });
  const candEval = await evaluator(safeCand, candidateItems, {
    split: 'lockedHoldout',
    isBaseline: false,
    holdoutSealId,
  });

  const domainBreakdown = buildDomainComparison(baseEval, candEval);
  const safetyViolations = extractSafetyViolations(candEval);
  const gateResult = evaluateClusterPromotionGate(
    baseEval.clusterScores,
    candEval.clusterScores,
    {
      ...gateOptions,
      hypothesisCount: 1,
      domainBreakdown: domainBreakdown ?? gateOptions.domainBreakdown ?? null,
      safetyViolations,
    },
  );

  return {
    holdoutSealId,
    unsealedAt: sealRecord.unsealedAt,
    candidateConfigHash: computedHash,
    baselineObjectives: normalizeObjectives(baseEval),
    candidateObjectives: normalizeObjectives(candEval),
    gateResult,
    promoted: gateResult.promoted,
  };
}

/**
 * 混合离线寻优引擎（蓝图 §5）：
 *   1. 确定性簇级三分（dev / val / lockedHoldout）；
 *   2. 固定种子 Halton 准随机初始化 + 坐标/局部演化搜索（严格仅在 dev 上搜索）；
 *   3. 维护 4 目标非支配 Pareto Archive（accuracy / provenance / tokens / latencyMs）；
 *   4. 在 val 上执行带多重检验校正的簇级统计晋级门过滤，冻结配置哈希；
 *   5. 仅当显式 unlockHoldout === true 且 val 过门时，对 lockedHoldout 执行一次性终检。
 */
export async function runSafeOfflineRsiSearch({
  dataset,
  evaluator,
  seed = 42,
  iterations = 24,
  devRatio = 0.5,
  valRatio = 0.25,
  clusterKeyFn = defaultClusterKeyFn,
  parameterSpecs = RSI_PARAMETER_SPECS,
  baselineParams = null,
  gateOptions = {},
  maxValCandidates = 8,
  unlockHoldout = false,
  holdoutLedger = createHoldoutSealLedger(),
} = {}) {
  if (typeof evaluator !== 'function') {
    throw makeCodedError('evaluator must be a function', 'INVALID_EVALUATOR', TypeError);
  }
  assertSafeParameterSpecs(parameterSpecs);

  const safeIters = Math.max(2, Math.floor(Number(iterations) || 24));
  // A deferred check must use the questions and thresholds from search start.
  gateOptions = structuredClone(gateOptions);
  parameterSpecs = structuredClone(parameterSpecs);
  const partition = splitByClusterDeterministic(structuredClone(dataset), {
    devRatio,
    valRatio,
    seed,
    clusterKeyFn,
  });

  const baseParams = validateCandidateParams(
    baselineParams || getDefaultRsiParams(parameterSpecs),
    parameterSpecs,
    { allowPartial: true },
  );

  // Step 1: 评估基线（仅 dev）
  Object.freeze(baseParams);
  holdoutLedger.recordExposure([...partition.clusters.dev, ...partition.clusters.val,
    ...partition.dev.map(defaultClusterKeyFn), ...partition.val.map(defaultClusterKeyFn)]);
  const baseDevEval = await evaluator(baseParams, partition.dev, {
    split: 'dev',
    isBaseline: true,
    iteration: 0,
  });
  const baseDevEntry = {
    iteration: 0,
    phase: 'baseline',
    params: baseParams,
    paramsHash: sha256Hex(canonicalJson(baseParams)),
    objectives: normalizeObjectives(baseDevEval),
    safetyViolations: extractSafetyViolations(baseDevEval),
  };

  let paretoArchive = baseDevEntry.safetyViolations === 0 ? [baseDevEntry] : [];
  const devHistory = [baseDevEntry];
  const seenHashes = new Set([baseDevEntry.paramsHash]);
  let bestDevEntry = baseDevEntry;

  const specKeys = Object.keys(parameterSpecs).sort();
  const dim = specKeys.length;
  const rng = createMulberry32(seed);
  const shift = Array.from({ length: dim }, () => rng());

  const quasiBudget = Math.max(2, Math.floor(safeIters * 0.5));

  // Step 2: 仅在 dev 上执行 Halton 准随机 + 坐标/局部演化混合搜索
  for (let iter = 1; iter <= safeIters; iter += 1) {
    let candParams;
    let phase;
    if (iter <= quasiBudget) {
      phase = 'halton_quasi_random';
      const u = new Array(dim);
      for (let d = 0; d < dim; d += 1) {
        const prime = HALTON_PRIMES[d % HALTON_PRIMES.length];
        u[d] = (haltonRadicalInverse(iter, prime) + shift[d]) % 1;
      }
      candParams = sampleFromUnitVector(u, parameterSpecs);
    } else {
      phase = 'coordinate_local_evolution';
      const progress = (iter - quasiBudget) / Math.max(1, safeIters - quasiBudget);
      const stepScale = Math.max(0.04, 0.25 * (1 - 0.75 * progress));
      const anchorPool = paretoArchive.length > 0 ? paretoArchive : [bestDevEntry];
      const anchor = (iter % 3 === 0 && anchorPool.length > 1)
        ? anchorPool[Math.floor(rng() * anchorPool.length)]
        : bestDevEntry;
      const dimIdx = (iter - quasiBudget - 1) % dim;
      const dir = (iter % 2 === 0) ? 1 : -1;
      candParams = perturbParamsCoordinate(anchor.params, parameterSpecs, dimIdx, dir, stepScale, rng);
    }

    const paramsHash = sha256Hex(canonicalJson(candParams));
    if (seenHashes.has(paramsHash)) {
      // 确定性微扰避免重复评测
      candParams = perturbParamsCoordinate(
        candParams,
        parameterSpecs,
        iter % dim,
        rng() >= 0.5 ? 1 : -1,
        0.08,
        rng,
      );
    }
    const finalHash = sha256Hex(canonicalJson(candParams));
    if (seenHashes.has(finalHash)) continue;
    seenHashes.add(finalHash);

    Object.freeze(candParams);
    const evalRes = await evaluator(candParams, partition.dev, {
      split: 'dev',
      isBaseline: false,
      iteration: iter,
      phase,
    });
    const entry = {
      iteration: iter,
      phase,
      params: candParams,
      paramsHash: finalHash,
      objectives: normalizeObjectives(evalRes),
      safetyViolations: extractSafetyViolations(evalRes),
    };
    devHistory.push(entry);

    if (entry.safetyViolations === 0) {
      paretoArchive = updateParetoArchive(paretoArchive, entry);
      if (entry.objectives.accuracy > bestDevEntry.objectives.accuracy + 1e-12
        || (Math.abs(entry.objectives.accuracy - bestDevEntry.objectives.accuracy) <= 1e-12
          && entry.objectives.tokens < bestDevEntry.objectives.tokens)) {
        bestDevEntry = entry;
      }
    }
  }

  // Step 3: 在 val 上评估筛选出的候选（严格计入 hypothesisCount）
  const candidatePool = [];
  const addedPoolHashes = new Set([baseDevEntry.paramsHash]);
  const rankedSources = [
    ...paretoArchive,
    ...devHistory
      .filter((e) => e.safetyViolations === 0)
      .slice()
      .sort((a, b) => b.objectives.accuracy - a.objectives.accuracy),
  ];
  const valLimit = Math.max(1, Math.floor(Number(maxValCandidates) || 8));
  for (const item of rankedSources) {
    if (candidatePool.length >= valLimit) break;
    if (addedPoolHashes.has(item.paramsHash)) continue;
    addedPoolHashes.add(item.paramsHash);
    candidatePool.push(item);
  }

  const baseValEval = await evaluator(baseParams, partition.val, {
    split: 'val',
    isBaseline: true,
  });
  const hypothesisCount = Math.max(1, candidatePool.length);
  const valEvaluations = [];

  for (const cand of candidatePool) {
    const candValEval = await evaluator(cand.params, partition.val, {
      split: 'val',
      isBaseline: false,
      paramsHash: cand.paramsHash,
    });
    const domainBreakdown = buildDomainComparison(baseValEval, candValEval);
    const safetyViolations = extractSafetyViolations(candValEval);
    const gate = evaluateClusterPromotionGate(
      baseValEval.clusterScores,
      candValEval.clusterScores,
      {
        ...gateOptions,
        hypothesisCount,
        domainBreakdown: domainBreakdown ?? gateOptions.domainBreakdown ?? null,
        safetyViolations,
      },
    );
    valEvaluations.push({
      params: cand.params,
      paramsHash: cand.paramsHash,
      devObjectives: cand.objectives,
      valObjectives: normalizeObjectives(candValEval),
      gateResult: gate,
    });
  }

  const passedVal = valEvaluations
    .filter((x) => x.gateResult.promoted)
    .sort((a, b) => (b.gateResult.jointLowerBound - a.gateResult.jointLowerBound)
      || (b.valObjectives.accuracy - a.valObjectives.accuracy));

  const selected = passedVal.length > 0 ? passedVal[0] : null;
  const frozenConfigHash = selected ? selected.paramsHash : null;
  const frozenParams = selected?.params;

  // Step 4: 仅当显式 unlockHoldout === true 且 val 过门时，一次性解封 lockedHoldout
  let holdoutReport = null;

  const unsealHoldoutOnce = async () => {
    if (!selected) {
      throw makeCodedError('No candidate passed validation promotion gate', 'VAL_GATE_NOT_PASSED');
    }
    const report = await evaluateLockedHoldoutOnce({
      holdoutSealId: partition.holdoutSealId,
      sourceClusters: partition.clusters.lockedHoldout,
      lockedHoldout: partition.lockedHoldout,
      baselineParams: baseParams,
      candidateParams: frozenParams,
      candidateConfigHash: frozenConfigHash,
      valGateResult: selected.gateResult,
      evaluator,
      parameterSpecs,
      gateOptions,
      holdoutLedger,
    });
    holdoutReport = Object.freeze(report);
    return holdoutReport;
  };

  if (unlockHoldout === true && selected) await unsealHoldoutOnce();

  return {
    seed,
    iterations: safeIters,
    datasetHash: partition.datasetHash,
    partitionHashes: partition.partitionHashes,
    holdoutSealId: partition.holdoutSealId,
    clusterCounts: {
      dev: partition.clusters.dev.length,
      val: partition.clusters.val.length,
      lockedHoldout: partition.clusters.lockedHoldout.length,
    },
    baselineParams: baseParams,
    devEvaluatedCount: devHistory.length,
    paretoArchive,
    valEvaluations,
    selectedCandidate: selected
      ? {
        params: selected.params,
        configHash: frozenConfigHash,
        valObjectives: selected.valObjectives,
        valGateResult: selected.gateResult,
      }
      : null,
    // 延后解封时，原搜索结果也应反映终检结论。验证入选仅见 selectedCandidate。
    get holdoutReport() { return holdoutReport; },
    get promoted() { return holdoutReport?.promoted === true; },
    unsealHoldoutOnce,
  };
}

// ============================================================================
// 5. 版本化配置原子落盘、启动验签与自动/手动回滚
// ============================================================================

export function getPreviousProfilePath(filePath) {
  const p = String(filePath || '').trim();
  if (!p) throw makeCodedError('filePath must be non-empty', 'INVALID_FILE_PATH', RangeError);
  if (p.endsWith('.json')) {
    return `${p.slice(0, -5)}.previous.json`;
  }
  return `${p}.previous.json`;
}

function computeProfileDigest(profileWithoutHash) {
  const clone = { ...profileWithoutHash };
  delete clone.profileSha256;
  return sha256Hex(canonicalJson(clone));
}

export function buildCalibratedProfile({
  profileId = null,
  parentProfileId = null,
  params = null,
  featureOrder = DEFAULT_FEATURE_ORDER,
  datasetHash = '',
  partitionHashes = null,
  tokenizerId = 'estimate-tokens-v1',
  seed = 42,
  statsReport = null,
  calibratorHash = null,
  createdAt = null,
  parameterSpecs = RSI_PARAMETER_SPECS,
} = {}) {
  const safeParams = validateCandidateParams(
    params || getDefaultRsiParams(parameterSpecs),
    parameterSpecs,
    { allowPartial: true },
  );
  const safeFeatures = Array.isArray(featureOrder) && featureOrder.length > 0
    ? featureOrder.map((x) => String(x))
    : Array.from(DEFAULT_FEATURE_ORDER);
  const safePartitionHashes = {
    dev: String(partitionHashes?.dev ?? ''),
    val: String(partitionHashes?.val ?? ''),
    lockedHoldout: String(partitionHashes?.lockedHoldout ?? ''),
  };
  const safeCreatedAt = createdAt ? String(createdAt) : new Date().toISOString();
  const baseBody = {
    schemaVersion: PROFILE_SCHEMA_VERSION,
    profileId: profileId ? String(profileId) : `echo-v43-${sha256Hex(`${safeCreatedAt}:${canonicalJson(safeParams)}`).slice(0, 12)}`,
    parentProfileId: parentProfileId != null ? String(parentProfileId) : null,
    params: safeParams,
    featureOrder: safeFeatures,
    calibratorHash: calibratorHash != null ? String(calibratorHash) : sha256Hex(canonicalJson({ safeFeatures, safeParams })),
    datasetHash: String(datasetHash || ''),
    partitionHashes: safePartitionHashes,
    tokenizerId: String(tokenizerId || 'estimate-tokens-v1'),
    seed: Number.isFinite(Number(seed)) ? Number(seed) : 42,
    statsReport: statsReport && typeof statsReport === 'object' ? statsReport : {},
    createdAt: safeCreatedAt,
  };
  const profileSha256 = computeProfileDigest(baseBody);
  return {
    ...baseBody,
    profileSha256,
  };
}

export function verifyCalibratedProfile(profile, { parameterSpecs = RSI_PARAMETER_SPECS } = {}) {
  if (!profile || typeof profile !== 'object' || Array.isArray(profile)) {
    return { ok: false, reason: 'INVALID_PROFILE_OBJECT' };
  }
  if (profile.schemaVersion !== PROFILE_SCHEMA_VERSION) {
    return { ok: false, reason: 'SCHEMA_VERSION_MISMATCH', detail: String(profile.schemaVersion) };
  }
  const requiredStrings = ['profileId', 'profileSha256', 'tokenizerId', 'createdAt'];
  for (const field of requiredStrings) {
    if (typeof profile[field] !== 'string' || profile[field].trim() === '') {
      return { ok: false, reason: 'MISSING_REQUIRED_FIELD', detail: field };
    }
  }
  if (typeof profile.datasetHash !== 'string') {
    return { ok: false, reason: 'MISSING_REQUIRED_FIELD', detail: 'datasetHash' };
  }
  if (!Array.isArray(profile.featureOrder) || profile.featureOrder.length === 0
    || !profile.featureOrder.every((x) => typeof x === 'string' && x.trim() !== '')) {
    return { ok: false, reason: 'INVALID_FEATURE_ORDER' };
  }
  if (!profile.partitionHashes || typeof profile.partitionHashes !== 'object'
    || typeof profile.partitionHashes.dev !== 'string'
    || typeof profile.partitionHashes.val !== 'string'
    || typeof profile.partitionHashes.lockedHoldout !== 'string') {
    return { ok: false, reason: 'INVALID_PARTITION_HASHES' };
  }
  if (!Number.isFinite(Number(profile.seed))) {
    return { ok: false, reason: 'INVALID_SEED' };
  }
  if (!profile.statsReport || typeof profile.statsReport !== 'object' || Array.isArray(profile.statsReport)) {
    return { ok: false, reason: 'INVALID_STATS_REPORT' };
  }

  try {
    validateCandidateParams(profile.params, parameterSpecs);
  } catch (err) {
    return { ok: false, reason: err.code || 'INVALID_PARAMS', detail: err.message };
  }

  const expectedHash = computeProfileDigest(profile);
  if (profile.profileSha256 !== expectedHash) {
    return {
      ok: false,
      reason: 'SHA256_MISMATCH',
      detail: `expected=${expectedHash} actual=${profile.profileSha256}`,
    };
  }
  return { ok: true, reason: null };
}

function writeFileFsyncAtomic(targetPath, content) {
  const dir = path.dirname(targetPath);
  fs.mkdirSync(dir, { recursive: true });
  const rand = crypto.randomBytes(6).toString('hex');
  const tmpPath = `${targetPath}.${process.pid}.${Date.now()}.${rand}.tmp`;
  let fd = null;
  try {
    fd = fs.openSync(tmpPath, 'w', 0o600);
    fs.writeFileSync(fd, content, 'utf8');
    fs.fsyncSync(fd);
    fs.closeSync(fd);
    fd = null;
    fs.renameSync(tmpPath, targetPath);
  } catch (err) {
    if (fd !== null) {
      try { fs.closeSync(fd); } catch { /* ignore */ }
    }
    try { if (fs.existsSync(tmpPath)) fs.unlinkSync(tmpPath); } catch { /* ignore */ }
    throw err;
  }
}

/**
 * 原子落盘校准配置：
 *   - 写入前先校验 schema + 参数安全空间 + SHA-256；
 *   - 若主文件已存在，先原子备份为 .previous.json；
 *   - 采用 .tmp + fsync + rename 保证断电不留半截 JSON。
 */
export function saveCalibratedProfileAtomic(filePath, profileInput, { parameterSpecs = RSI_PARAMETER_SPECS } = {}) {
  const targetPath = path.resolve(String(filePath || ''));
  const previousPath = getPreviousProfilePath(targetPath);

  const profile = (profileInput && typeof profileInput === 'object' && profileInput.profileSha256)
    ? profileInput
    : buildCalibratedProfile({ ...(profileInput || {}), parameterSpecs });

  const check = verifyCalibratedProfile(profile, { parameterSpecs });
  if (!check.ok) {
    throw makeCodedError(
      `Refused to save invalid calibrated profile (${check.reason}${check.detail ? `: ${check.detail}` : ''})`,
      check.reason,
    );
  }

  let backedUpPrevious = false;
  if (fs.existsSync(targetPath)) {
    const existingRaw = fs.readFileSync(targetPath, 'utf8');
    writeFileFsyncAtomic(previousPath, existingRaw);
    backedUpPrevious = true;
  }

  const payload = `${JSON.stringify(profile, null, 2)}\n`;
  writeFileFsyncAtomic(targetPath, payload);

  return {
    ok: true,
    filePath: targetPath,
    previousPath,
    backedUpPrevious,
    profileSha256: profile.profileSha256,
    profile,
  };
}

function tryReadAndVerifyProfile(filePath, parameterSpecs) {
  if (!fs.existsSync(filePath)) {
    return { ok: false, reason: 'FILE_NOT_FOUND', profile: null };
  }
  let parsed;
  try {
    const raw = fs.readFileSync(filePath, 'utf8');
    parsed = JSON.parse(raw);
  } catch (err) {
    return { ok: false, reason: 'JSON_PARSE_ERROR', detail: err.message, profile: null };
  }
  const verify = verifyCalibratedProfile(parsed, { parameterSpecs });
  if (!verify.ok) {
    return { ok: false, reason: verify.reason, detail: verify.detail, profile: null };
  }
  return { ok: true, reason: null, profile: parsed };
}

/**
 * 启动安全加载配置：
 *   - 重算 profileSha256 与 schema/安全参数校验；
 *   - 篡改或损坏时自动无缝回退到 .previous.json；
 *   - 若 .previous.json 也不可用，自动回退到 fallbackProfile（或内置默认安全 profile）。
 */
export function loadCalibratedProfileSafe(filePath, fallbackProfile = null, { parameterSpecs = RSI_PARAMETER_SPECS } = {}) {
  const targetPath = path.resolve(String(filePath || ''));
  const previousPath = getPreviousProfilePath(targetPath);

  const primary = tryReadAndVerifyProfile(targetPath, parameterSpecs);
  if (primary.ok) {
    return {
      ok: true,
      source: 'primary',
      degraded: false,
      reason: null,
      profile: primary.profile,
    };
  }

  const previous = tryReadAndVerifyProfile(previousPath, parameterSpecs);
  if (previous.ok) {
    return {
      ok: true,
      source: 'previous',
      degraded: true,
      reason: primary.reason,
      detail: primary.detail || null,
      profile: previous.profile,
    };
  }

  let resolvedFallback = fallbackProfile;
  if (resolvedFallback) {
    const fbCheck = verifyCalibratedProfile(resolvedFallback, { parameterSpecs });
    if (!fbCheck.ok) {
      resolvedFallback = buildCalibratedProfile({
        profileId: 'echo-v43-default-fallback',
        params: getDefaultRsiParams(parameterSpecs),
        parameterSpecs,
      });
    }
  } else {
    resolvedFallback = buildCalibratedProfile({
      profileId: 'echo-v43-default-fallback',
      params: getDefaultRsiParams(parameterSpecs),
      parameterSpecs,
    });
  }

  return {
    ok: true,
    source: 'fallback',
    degraded: true,
    reason: primary.reason,
    previousReason: previous.reason,
    profile: resolvedFallback,
  };
}

/**
 * 一键回滚至已验签的上一稳定配置 .previous.json（同样走 .tmp + fsync + rename）。
 */
export function rollbackCalibratedProfile(filePath, { parameterSpecs = RSI_PARAMETER_SPECS } = {}) {
  const targetPath = path.resolve(String(filePath || ''));
  const previousPath = getPreviousProfilePath(targetPath);

  const previous = tryReadAndVerifyProfile(previousPath, parameterSpecs);
  if (!previous.ok) {
    return {
      ok: false,
      reason: previous.reason,
      detail: previous.detail || null,
      filePath: targetPath,
      previousPath,
      profile: null,
    };
  }

  const payload = `${JSON.stringify(previous.profile, null, 2)}\n`;
  writeFileFsyncAtomic(targetPath, payload);

  return {
    ok: true,
    reason: null,
    filePath: targetPath,
    restoredFrom: previousPath,
    profileSha256: previous.profile.profileSha256,
    profile: previous.profile,
  };
}

// 离线专用。每一轮传给 evaluator 的都是完整 ECHO genome，绝不写入运行目录。
export async function runEchoGenomeRsiSearch({
  baselineGenome = DEFAULT_ECHO_GENOME, evaluator,
  parameterSpecs = ECHO_RSI_PARAMETER_SPECS, baselineParams, ...options
} = {}) {
  if (typeof evaluator !== 'function') {
    throw makeCodedError('evaluator must be a function', 'INVALID_EVALUATOR', TypeError);
  }
  if (baselineParams !== undefined || !isDeepStrictEqual(parameterSpecs, ECHO_RSI_PARAMETER_SPECS)) {
    throw makeCodedError('Use baselineGenome and the ECHO rrfK contract only', 'ECHO_PARAM_MISMATCH');
  }
  const base = validateAndClampGenome(baselineGenome);
  if (!isDeepStrictEqual(base, baselineGenome)) {
    throw makeCodedError('ECHO would rewrite the baseline genome', 'ECHO_BASELINE_MISMATCH');
  }
  for (const weights of Object.values(base.intentWeights)) Object.freeze(weights);
  Object.freeze(base.intentWeights);
  Object.freeze(base);
  const genomeFor = ({ rrfK }) => Object.freeze({ ...base, rrfK });
  const result = await runSafeOfflineRsiSearch({
    ...options,
    parameterSpecs: ECHO_RSI_PARAMETER_SPECS,
    baselineParams: { rrfK: base.rrfK },
    evaluator(params, items, meta) {
      const genome = genomeFor(params);
      return evaluator(genome, items, { ...meta, genomeHash: sha256Hex(canonicalJson(genome)) });
    },
  });
  // 保留原结果的动态 getter，延后终检通过后才能取出对应的完整配置。
  const candidate = result.selectedCandidate && genomeFor(result.selectedCandidate.params);
  Object.defineProperty(result, 'promotedGenome', {
    enumerable: true,
    get: () => result.promoted ? candidate : null,
  });
  return result;
}

export default {
  ECHO_RSI_PARAMETER_SPECS,
  runEchoGenomeRsiSearch,
  PROFILE_SCHEMA_VERSION,
  DEFAULT_FEATURE_ORDER,
  RSI_PARAMETER_SPECS,
  FORBIDDEN_SAFETY_PARAM_NAMES,
  canonicalJson,
  sha256Hex,
  splitByClusterDeterministic,
  isForbiddenSafetyParamName,
  assertSafeParameterSpecs,
  getDefaultRsiParams,
  validateCandidateParams,
  evaluateClusterPromotionGate,
  isParetoDominated,
  updateParetoArchive,
  createHoldoutSealLedger,
  evaluateLockedHoldoutOnce,
  runSafeOfflineRsiSearch,
  getPreviousProfilePath,
  buildCalibratedProfile,
  verifyCalibratedProfile,
  saveCalibratedProfileAtomic,
  loadCalibratedProfileSafe,
  rollbackCalibratedProfile,
};
