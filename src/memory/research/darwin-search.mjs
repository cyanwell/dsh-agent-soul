// src/memory/darwin-search.mjs — Offline deterministic RSI proposer family
// ============================================================================
// Strictly OFFLINE search proposers (NO Math.random, explicit deterministic PRNG seed,
// bounded whitelist <= 8 slow variables, never touches holdout/forward/adversarial splits):
//   1. static       — frozen default baseline
//   2. random_grid  — deterministic Latin Hypercube Sampling baseline
//   3. scalar_ga    — deterministic scalar Genetic Algorithm under unified budget protocol
//   4. qutrit_qiea  — O(N) product-state qutrit QIEA with SO(3) Givens rotations,
//                     minProbFloor >= 0.02, and per-step unit-sphere normalization check
//   5. sep_cma_es   — separable diagonal-covariance CMA-ES on <= 8 bounded slow dims
//   6. map_elites   — offline 2D behavioral archive (budgetTier x queryProfile) with
//                     small-sample fallback to static baseline & hard online mutation ban

import { createHash } from 'node:crypto';
import {
  DEFAULT_ECHO_GENOME,
  GENOME_BOUNDS,
  createSeededRng,
  validateAndClampGenome,
  computeObjectiveFitness,
  serializeGenomeKey,
} from '../../db/echo-evolution.mjs';

export const MAX_SLOW_VAR_DIMENSIONS = 8;
export const MIN_QUTRIT_PROB_FLOOR = 0.02;
export const MAX_QUTRIT_PROB_FLOOR = 1 / 3 - 1e-4;
export const DEFAULT_QUTRIT_PROB_FLOOR = 0.025;
export const MIN_CMA_DIAG_C = 1e-3;
export const MAX_CMA_DIAG_C = 4.0;
export const MIN_CMA_SIGMA = 0.02;
export const MAX_CMA_SIGMA = 0.55;
export const DEFAULT_MAP_ELITES_MIN_CELL_SAMPLES = 3;

export const PROPOSER_METHODS = Object.freeze([
  'static',
  'random_grid',
  'scalar_ga',
  'qutrit_qiea',
  'sep_cma_es',
  'map_elites',
]);

// Bounded slow-variable whitelist: strictly 8 dimensions (<= MAX_SLOW_VAR_DIMENSIONS)
export const SLOW_VAR_WHITELIST = Object.freeze([
  Object.freeze({
    key: 'exactSymbolFtsRatio',
    min: 0.35,
    max: 0.75,
    defaultValue: DEFAULT_ECHO_GENOME.intentWeights.exact_symbol.fts,
    integer: false,
    description: 'FTS channel share for exact_symbol queries',
  }),
  Object.freeze({
    key: 'semanticVectorRatio',
    min: 0.35,
    max: 0.75,
    defaultValue: DEFAULT_ECHO_GENOME.intentWeights.semantic.vector,
    integer: false,
    description: 'Vector channel share for semantic queries',
  }),
  Object.freeze({
    key: 'temporalLedgerRatio',
    min: 0.15,
    max: 0.55,
    defaultValue: DEFAULT_ECHO_GENOME.intentWeights.temporal.ledger,
    integer: false,
    description: 'Ledger channel share for temporal queries',
  }),
  Object.freeze({
    key: 'cragHighConf',
    min: GENOME_BOUNDS.cragHighConf.min,
    max: GENOME_BOUNDS.cragHighConf.max,
    defaultValue: DEFAULT_ECHO_GENOME.cragHighConf,
    integer: false,
    description: 'CRAG high-confidence threshold',
  }),
  Object.freeze({
    key: 'cragAbstainConf',
    min: GENOME_BOUNDS.cragAbstainConf.min,
    max: GENOME_BOUNDS.cragAbstainConf.max,
    defaultValue: DEFAULT_ECHO_GENOME.cragAbstainConf,
    integer: false,
    description: 'CRAG abstain threshold (strictly maintains cragHighConf >= cragAbstainConf + 0.15)',
  }),
  Object.freeze({
    key: 'supersededPenalty',
    min: GENOME_BOUNDS.supersededPenalty.min,
    max: GENOME_BOUNDS.supersededPenalty.max,
    defaultValue: DEFAULT_ECHO_GENOME.supersededPenalty,
    integer: false,
    description: 'Penalty multiplier for superseded facts',
  }),
  Object.freeze({
    key: 'exactSymbolBoost',
    min: GENOME_BOUNDS.exactSymbolBoost.min,
    max: GENOME_BOUNDS.exactSymbolBoost.max,
    defaultValue: DEFAULT_ECHO_GENOME.exactSymbolBoost,
    integer: false,
    description: 'Exact symbol match boost factor',
  }),
  Object.freeze({
    key: 'rrfK',
    min: GENOME_BOUNDS.rrfK.min,
    max: GENOME_BOUNDS.rrfK.max,
    defaultValue: DEFAULT_ECHO_GENOME.rrfK,
    integer: true,
    description: 'Reciprocal Rank Fusion smoothing constant',
  }),
]);

const WHITELIST_KEY_SET = new Set(SLOW_VAR_WHITELIST.map((d) => d.key));

export const MAP_ELITES_BUDGET_TIERS = Object.freeze(['tight', 'standard', 'generous']);
export const MAP_ELITES_QUERY_PROFILES = Object.freeze(['symbol_heavy', 'semantic_heavy', 'temporal_mixed']);

function clampUnit(v) {
  const n = Number(v);
  if (!Number.isFinite(n)) return 0.5;
  return Math.max(0, Math.min(1, n));
}

function round6(n) {
  return Number(Number(n).toFixed(6));
}

function deepFreezeObj(obj) {
  if (!obj || typeof obj !== 'object' || Object.isFrozen(obj)) return obj;
  Object.freeze(obj);
  for (const val of Object.values(obj)) {
    deepFreezeObj(val);
  }
  return obj;
}

export function validateSlowVarWhitelist(whitelist = SLOW_VAR_WHITELIST) {
  if (!Array.isArray(whitelist) || whitelist.length === 0) {
    throw Object.assign(new Error('Slow-variable whitelist must be a non-empty array'), {
      code: 'WHITELIST_VIOLATION',
    });
  }
  if (whitelist.length > MAX_SLOW_VAR_DIMENSIONS) {
    throw Object.assign(
      new Error(`Slow-variable dimension count ${whitelist.length} exceeds limit ${MAX_SLOW_VAR_DIMENSIONS}`),
      { code: 'WHITELIST_VIOLATION' },
    );
  }
  const seen = new Set();
  for (const spec of whitelist) {
    if (!spec || typeof spec.key !== 'string' || !WHITELIST_KEY_SET.has(spec.key)) {
      throw Object.assign(new Error(`Variable "${spec?.key}" is not in approved slow-variable whitelist`), {
        code: 'WHITELIST_VIOLATION',
      });
    }
    if (seen.has(spec.key)) {
      throw Object.assign(new Error(`Duplicate slow variable "${spec.key}"`), {
        code: 'WHITELIST_VIOLATION',
      });
    }
    if (!Number.isFinite(spec.min) || !Number.isFinite(spec.max) || spec.max <= spec.min) {
      throw Object.assign(new Error(`Invalid bounds for slow variable "${spec.key}"`), {
        code: 'WHITELIST_VIOLATION',
      });
    }
    seen.add(spec.key);
  }
  return whitelist;
}

function rescaleIntentTriple(triple, targetChannel, targetValue) {
  const others = ['fts', 'vector', 'ledger'].filter((c) => c !== targetChannel);
  const clampedTarget = Math.max(GENOME_BOUNDS.intentWeight.min, Math.min(GENOME_BOUNDS.intentWeight.max, targetValue));
  const rem = Math.max(0.10, 1 - clampedTarget);
  const otherSum = triple[others[0]] + triple[others[1]];
  const r0 = otherSum > 1e-9 ? triple[others[0]] / otherSum : 0.5;
  return {
    ...triple,
    [targetChannel]: clampedTarget,
    [others[0]]: rem * r0,
    [others[1]]: rem * (1 - r0),
  };
}

export function genomeToSlowVector(genome, whitelist = SLOW_VAR_WHITELIST) {
  const activeList = validateSlowVarWhitelist(whitelist);
  const g = validateAndClampGenome(genome || DEFAULT_ECHO_GENOME);
  return activeList.map((spec) => {
    let raw;
    switch (spec.key) {
      case 'exactSymbolFtsRatio': raw = g.intentWeights.exact_symbol.fts; break;
      case 'semanticVectorRatio': raw = g.intentWeights.semantic.vector; break;
      case 'temporalLedgerRatio': raw = g.intentWeights.temporal.ledger; break;
      case 'cragHighConf': raw = g.cragHighConf; break;
      case 'cragAbstainConf': raw = g.cragAbstainConf; break;
      case 'supersededPenalty': raw = g.supersededPenalty; break;
      case 'exactSymbolBoost': raw = g.exactSymbolBoost; break;
      case 'rrfK': raw = g.rrfK; break;
      default: raw = spec.defaultValue;
    }
    return clampUnit((raw - spec.min) / (spec.max - spec.min));
  });
}

export function slowVectorToGenome(vector, baseGenome = DEFAULT_ECHO_GENOME, whitelist = SLOW_VAR_WHITELIST) {
  const activeList = validateSlowVarWhitelist(whitelist);
  const base = validateAndClampGenome(baseGenome || DEFAULT_ECHO_GENOME);
  const next = structuredClone(base);

  for (let i = 0; i < activeList.length; i += 1) {
    const spec = activeList[i];
    const u = clampUnit(vector[i]);
    const val = spec.min + u * (spec.max - spec.min);
    const decoded = spec.integer ? Math.round(val) : val;

    switch (spec.key) {
      case 'exactSymbolFtsRatio':
        next.intentWeights.exact_symbol = rescaleIntentTriple(next.intentWeights.exact_symbol, 'fts', decoded);
        break;
      case 'semanticVectorRatio':
        next.intentWeights.semantic = rescaleIntentTriple(next.intentWeights.semantic, 'vector', decoded);
        break;
      case 'temporalLedgerRatio':
        next.intentWeights.temporal = rescaleIntentTriple(next.intentWeights.temporal, 'ledger', decoded);
        break;
      case 'cragHighConf':
        next.cragHighConf = decoded;
        break;
      case 'cragAbstainConf':
        next.cragAbstainConf = decoded;
        break;
      case 'supersededPenalty':
        next.supersededPenalty = decoded;
        break;
      case 'exactSymbolBoost':
        next.exactSymbolBoost = decoded;
        break;
      case 'rrfK':
        next.rrfK = Math.round(decoded);
        break;
      default:
        break;
    }
  }

  return validateAndClampGenome(next);
}

// ============================================================================
// 1. Qutrit-QIEA math: O(N) product-state qutrits, SO(3) Givens rotations,
//    minProbFloor >= 0.02 enforcement, and strict unit-sphere normalization.
// ============================================================================

export function qutritNormSq(state) {
  return state[0] * state[0] + state[1] * state[1] + state[2] * state[2];
}

export function qutritProbabilities(state) {
  return [state[0] * state[0], state[1] * state[1], state[2] * state[2]];
}

export function createUniformQutrit() {
  const inv = 1 / Math.sqrt(3);
  return [inv, inv, inv];
}

/**
 * A6 numerical contract: normalize amplitudes first, then apply affine probability floor:
 *   q_i = a_i^2 / sum(a_j^2)
 *   p_i = f + (1 - 3f) * q_i,   with 0.02 <= f < 1/3
 * Guarantees exact sum(p_i) == 1 and min(p_i) >= f without renormalization drift.
 */
export function qutritApplyFloorProbabilities(state, minProbFloor = DEFAULT_QUTRIT_PROB_FLOOR) {
  if (!Array.isArray(state) || state.length !== 3 || !state.every((v) => Number.isFinite(v))) {
    throw new RangeError('Qutrit state must be a 3-element finite array');
  }
  const rawFloor = Number(minProbFloor);
  const f = Number.isFinite(rawFloor)
    ? Math.max(MIN_QUTRIT_PROB_FLOOR, Math.min(MAX_QUTRIT_PROB_FLOOR, rawFloor))
    : DEFAULT_QUTRIT_PROB_FLOOR;

  const rawNormSq = qutritNormSq(state);
  const q = rawNormSq > 1e-15
    ? [
      (state[0] * state[0]) / rawNormSq,
      (state[1] * state[1]) / rawNormSq,
      (state[2] * state[2]) / rawNormSq,
    ]
    : [1 / 3, 1 / 3, 1 / 3];

  const mix = 1 - 3 * f;
  const p = [
    f + mix * q[0],
    f + mix * q[1],
    f + mix * q[2],
  ];
  return { floor: f, rawProbabilities: q, probabilities: p };
}

export function enforceQutritProbFloor(state, minProbFloor = DEFAULT_QUTRIT_PROB_FLOOR) {
  const { floor, probabilities } = qutritApplyFloorProbabilities(state, minProbFloor);
  // Deterministic sign writeback: negative stays -1, >=0 stays +1
  const out = [
    (state[0] < 0 ? -1 : 1) * Math.sqrt(probabilities[0]),
    (state[1] < 0 ? -1 : 1) * Math.sqrt(probabilities[1]),
    (state[2] < 0 ? -1 : 1) * Math.sqrt(probabilities[2]),
  ];

  if (!out.every((v) => Number.isFinite(v))) {
    throw new Error('Qutrit state became non-finite after floor enforcement');
  }
  const err = Math.abs(qutritNormSq(out) - 1);
  if (err >= 1e-5) {
    throw new Error(`Qutrit normalization invariant violated: |norm^2 - 1| = ${err}`);
  }
  const minP = Math.min(out[0] * out[0], out[1] * out[1], out[2] * out[2]);
  if (minP < floor - 1e-12) {
    throw new Error(`Qutrit probability floor violated: min(p)=${minP} < floor=${floor}`);
  }
  return out;
}

/**
 * Apply an exact SO(3) Givens plane-rotation sequence rotating qutrit state (alpha, beta, gamma)
 * toward basis axis targetIdx in {0, 1, 2} by angle theta > 0, sign-safe for negative amplitudes,
 * followed by minProbFloor >= 0.02 enforcement and unit-sphere normalization verification.
 */
export function applyQutritGivensRotationSO3(state, targetIdx, theta = 0.14, minProbFloor = DEFAULT_QUTRIT_PROB_FLOOR) {
  if (![0, 1, 2].includes(targetIdx)) {
    throw new RangeError(`targetIdx must be 0, 1, or 2; got ${targetIdx}`);
  }
  const q = [...state];
  const stepAngle = Math.max(0, Math.min(Math.PI / 4, Number(theta) || 0));
  const otherAxes = [0, 1, 2].filter((idx) => idx !== targetIdx);

  // Normalize input amplitudes before SO(3) Givens plane rotations
  const initNorm = Math.sqrt(qutritNormSq(q));
  if (!Number.isFinite(initNorm) || initNorm <= 1e-15) {
    q[0] = 1 / Math.sqrt(3);
    q[1] = 1 / Math.sqrt(3);
    q[2] = 1 / Math.sqrt(3);
  } else {
    q[0] /= initNorm;
    q[1] /= initNorm;
    q[2] /= initNorm;
  }

  // Compose two exact 2D SO(3) Givens plane rotations in planes (targetIdx, j)
  for (const j of otherAxes) {
    const qk = q[targetIdx];
    const qj = q[j];
    if (Math.abs(qj) < 1e-15) continue;

    // Max angle to align with axis k without overshooting past zero on qj
    const maxAngle = Math.atan2(Math.abs(qj), Math.abs(qk));
    const mag = Math.min(stepAngle, maxAngle);
    if (mag <= 1e-15) continue;

    // d/dphi (q'_k)^2 |_{phi=0} = -2 * qk * qj
    // Choose sign of phi so (q'_k)^2 strictly increases even when qk or qj is negative
    let phi;
    if (Math.abs(qk) < 1e-15) {
      phi = qj > 0 ? -mag : mag;
    } else {
      phi = (qk * qj > 0) ? -mag : mag;
    }

    const c = Math.cos(phi);
    const s = Math.sin(phi);
    const nextK = c * qk - s * qj;
    const nextJ = s * qk + c * qj;
    q[targetIdx] = nextK;
    q[j] = nextJ;
  }

  // Verify pre-floor SO(3) norm preservation
  const preFloorErr = Math.abs(qutritNormSq(q) - 1);
  if (preFloorErr >= 1e-5) {
    throw new Error(`SO(3) Givens rotation norm error exceeded tolerance: ${preFloorErr}`);
  }

  return enforceQutritProbFloor(q, minProbFloor);
}

export function sampleQutritAction(state, rng) {
  const [p0, p1] = qutritProbabilities(state);
  const u = rng.next();
  if (u < p0) return { index: 0, delta: -1 };
  if (u < p0 + p1) return { index: 1, delta: 0 };
  return { index: 2, delta: 1 };
}

// ============================================================================
// 2. Offline MAP-Elites 2D Behavioral Archive (budgetTier x queryProfile)
// ============================================================================

export class MapElitesArchive {
  #cells = new Map();

  constructor({
    budgetTiers = MAP_ELITES_BUDGET_TIERS,
    queryProfiles = MAP_ELITES_QUERY_PROFILES,
    minCellSamples = DEFAULT_MAP_ELITES_MIN_CELL_SAMPLES,
    staticBaselineGenome = DEFAULT_ECHO_GENOME,
  } = {}) {
    this.budgetTiers = Object.freeze([...budgetTiers]);
    this.queryProfiles = Object.freeze([...queryProfiles]);
    this.minCellSamples = Math.max(1, Math.trunc(Number(minCellSamples) || DEFAULT_MAP_ELITES_MIN_CELL_SAMPLES));
    this.staticBaselineGenome = deepFreezeObj(structuredClone(validateAndClampGenome(staticBaselineGenome)));
    this.onlineSealed = false;

    for (const tier of this.budgetTiers) {
      for (const profile of this.queryProfiles) {
        const key = `${tier}::${profile}`;
        this.#cells.set(key, {
          cellKey: key,
          budgetTier: tier,
          queryProfile: profile,
          sampleCount: 0,
          bestScore: -Infinity,
          eliteGenome: null,
          eliteVector: null,
        });
      }
    }
  }

  /**
   * P1-04: Expose cells solely as deep-cloned frozen snapshots; internal #cells is truly private.
   */
  get cells() {
    const view = new Map();
    for (const [k, cell] of this.#cells.entries()) {
      view.set(k, deepFreezeObj(structuredClone(cell)));
    }
    return view;
  }

  getPopulatedEliteVectors() {
    const out = [];
    for (const cell of this.#cells.values()) {
      if (cell.eliteVector !== null) out.push([...cell.eliteVector]);
    }
    return out;
  }

  _assertOfflineMutable() {
    if (this.onlineSealed) {
      throw Object.assign(
        new Error('MAP-Elites archive is sealed for online serving; online elite refresh is forbidden'),
        { code: 'MAP_ELITES_ONLINE_MUTATION_FORBIDDEN' },
      );
    }
  }

  classifyDescriptor(descriptor = {}) {
    const tier = this.budgetTiers.includes(descriptor.budgetTier)
      ? descriptor.budgetTier
      : this.budgetTiers[Math.min(this.budgetTiers.length - 1, Math.max(0, Math.trunc(Number(descriptor.budgetTierIndex) || 0)))];
    const profile = this.queryProfiles.includes(descriptor.queryProfile)
      ? descriptor.queryProfile
      : this.queryProfiles[Math.min(this.queryProfiles.length - 1, Math.max(0, Math.trunc(Number(descriptor.queryProfileIndex) || 0)))];
    return { budgetTier: tier, queryProfile: profile, cellKey: `${tier}::${profile}` };
  }

  recordOfflineEvaluation({ descriptor, genome, vector = null, score }) {
    this._assertOfflineMutable();
    const { cellKey } = this.classifyDescriptor(descriptor);
    const cell = this.#cells.get(cellKey);
    if (!cell) return { updated: false, cellKey };

    cell.sampleCount += 1;
    let updated = false;
    if (Number.isFinite(score) && score > cell.bestScore) {
      cell.bestScore = score;
      cell.eliteGenome = deepFreezeObj(structuredClone(validateAndClampGenome(genome)));
      cell.eliteVector = Array.isArray(vector) ? Object.freeze([...vector]) : null;
      updated = true;
    }
    return { updated, cellKey, sampleCount: cell.sampleCount, bestScore: cell.bestScore };
  }

  refreshOnline() {
    throw Object.assign(
      new Error('Online MAP-Elites refresh is strictly forbidden by RSI policy'),
      { code: 'MAP_ELITES_ONLINE_MUTATION_FORBIDDEN' },
    );
  }

  freeze() {
    if (this.onlineSealed) return this;
    this.onlineSealed = true;
    for (const cell of this.#cells.values()) {
      deepFreezeObj(cell);
    }
    Object.freeze(this);
    return this;
  }

  route(descriptor = {}) {
    const { budgetTier, queryProfile, cellKey } = this.classifyDescriptor(descriptor);
    const cell = this.#cells.get(cellKey);
    const qualified = Boolean(cell && cell.eliteGenome && cell.sampleCount >= this.minCellSamples);
    const genomeCopy = qualified
      ? structuredClone(validateAndClampGenome(cell.eliteGenome))
      : structuredClone(validateAndClampGenome(this.staticBaselineGenome));
    return deepFreezeObj({
      cellKey,
      budgetTier,
      queryProfile,
      usedFallbackStatic: !qualified,
      sampleCount: cell ? cell.sampleCount : 0,
      minCellSamples: this.minCellSamples,
      score: qualified ? cell.bestScore : null,
      genome: genomeCopy,
    });
  }

  summary() {
    let populatedCells = 0;
    let qualifiedCells = 0;
    let fallbackCells = 0;
    const grid = [];
    for (const cell of this.#cells.values()) {
      const qualified = Boolean(cell.eliteGenome && cell.sampleCount >= this.minCellSamples);
      if (cell.sampleCount > 0) populatedCells += 1;
      if (qualified) qualifiedCells += 1;
      else fallbackCells += 1;
      grid.push({
        cellKey: cell.cellKey,
        budgetTier: cell.budgetTier,
        queryProfile: cell.queryProfile,
        sampleCount: cell.sampleCount,
        qualified,
        bestScore: Number.isFinite(cell.bestScore) ? round6(cell.bestScore) : null,
      });
    }
    return deepFreezeObj({
      totalCells: this.#cells.size,
      populatedCells,
      qualifiedCells,
      fallbackCells,
      minCellSamples: this.minCellSamples,
      onlineSealed: this.onlineSealed,
      grid,
    });
  }
}

/**
 * P1-04: Derive MAP-Elites task descriptor strictly from external task/query features
 * (NEVER from the candidate genome vector!).
 */
export function selectExternalTaskDescriptor(taskContext = null, stepIndex = 0) {
  if (taskContext && typeof taskContext === 'object') {
    if (MAP_ELITES_BUDGET_TIERS.includes(taskContext.budgetTier)
      && MAP_ELITES_QUERY_PROFILES.includes(taskContext.queryProfile)) {
      return { budgetTier: taskContext.budgetTier, queryProfile: taskContext.queryProfile };
    }
    const maxTokens = Number(taskContext.tokenBudget ?? taskContext.maxTokens);
    const budgetTier = Number.isFinite(maxTokens)
      ? (maxTokens <= 2048 ? 'tight' : (maxTokens <= 8192 ? 'standard' : 'generous'))
      : MAP_ELITES_BUDGET_TIERS[Math.abs(Math.trunc(stepIndex)) % MAP_ELITES_BUDGET_TIERS.length];
    const queryKind = String(taskContext.queryKind || taskContext.dominantIntent || '').toLowerCase();
    const queryProfile = queryKind.includes('symbol') || queryKind.includes('exact')
      ? 'symbol_heavy'
      : (queryKind.includes('semantic') ? 'semantic_heavy' : 'temporal_mixed');
    return { budgetTier, queryProfile };
  }
  // Deterministic round-robin over pre-registered external task cells (strictly independent of genome)
  const totalTiers = MAP_ELITES_BUDGET_TIERS.length;
  const totalProfiles = MAP_ELITES_QUERY_PROFILES.length;
  const cellIdx = Math.abs(Math.trunc(stepIndex)) % (totalTiers * totalProfiles);
  return {
    budgetTier: MAP_ELITES_BUDGET_TIERS[Math.floor(cellIdx / totalProfiles)],
    queryProfile: MAP_ELITES_QUERY_PROFILES[cellIdx % totalProfiles],
  };
}

// ============================================================================
// 3. Evaluation normalization helper
// ============================================================================

async function evaluateCandidateVector({
  vector,
  baseGenome,
  whitelist,
  evaluateDevFn,
  cache,
  state,
  taskDescriptor = null,
}) {
  const clampedVec = vector.map(clampUnit);
  const genome = slowVectorToGenome(clampedVec, baseGenome, whitelist);
  const key = serializeGenomeKey(genome);

  // P1-05: Distinguish attemptedProposals vs uniqueEvaluations (actual evaluator calls) vs cacheHits
  state.attemptedProposals += 1;
  let score;
  let metrics = null;
  let raw = null;
  let cacheHit = false;
  let returnedTaskDescriptor = taskDescriptor;

  if (cache.has(key)) {
    const hit = cache.get(key);
    score = hit.score;
    metrics = hit.metrics;
    raw = hit.raw;
    if (!returnedTaskDescriptor && hit.taskDescriptor) returnedTaskDescriptor = hit.taskDescriptor;
    state.cacheHits += 1;
    cacheHit = true;
  } else {
    state.uniqueEvaluations += 1;
    raw = await evaluateDevFn(genome, {
      vector: clampedVec,
      evalIndex: state.uniqueEvaluations,
      attemptIndex: state.attemptedProposals,
      taskDescriptor,
    });
    if (typeof raw === 'number' && Number.isFinite(raw)) {
      score = raw;
    } else if (raw && typeof raw === 'object') {
      if (raw.taskDescriptor && typeof raw.taskDescriptor === 'object') {
        returnedTaskDescriptor = raw.taskDescriptor;
      }
      if (Number.isFinite(Number(raw.score))) {
        score = Number(raw.score);
        metrics = raw.metrics || null;
      } else if (Number.isFinite(Number(raw.objectiveScore))) {
        score = Number(raw.objectiveScore);
        metrics = raw.metrics || null;
      } else if (raw.metrics) {
        const fit = computeObjectiveFitness(raw);
        score = fit.score;
        metrics = fit.rawMetrics;
      } else {
        throw new Error('evaluateDevFn returned an object without score, objectiveScore, or metrics');
      }
    } else {
      throw new Error('evaluateDevFn must return a finite score or benchmark result object');
    }
    cache.set(key, { score, metrics, raw, taskDescriptor: returnedTaskDescriptor });
  }

  const record = {
    evalIndex: state.uniqueEvaluations,
    attemptIndex: state.attemptedProposals,
    cacheHit,
    vector: clampedVec,
    genome,
    devScore: round6(score),
    metrics,
    taskDescriptor: returnedTaskDescriptor,
  };
  state.history.push({
    attemptIndex: record.attemptIndex,
    evalIndex: record.evalIndex,
    cacheHit,
    devScore: record.devScore,
  });

  if (!state.best || record.devScore > state.best.devScore) {
    state.best = record;
  }
  return record;
}

function hasBudgetLeft(state, budget) {
  return state.uniqueEvaluations < budget && state.attemptedProposals < state.maxAttempts;
}

// ============================================================================
// 4. Unified Offline Proposer Runners
// ============================================================================

async function runStatic({ baseVector, ctx }) {
  const baseRec = await evaluateCandidateVector({ vector: baseVector, ...ctx });
  return {
    diagnostics: {
      note: 'frozen_static_baseline',
    },
    baselineScore: baseRec.devScore,
  };
}

async function runRandomGrid({ baseVector, budget, rng, dims, ctx }) {
  const baseRec = await evaluateCandidateVector({ vector: baseVector, ...ctx });
  const remaining = Math.max(0, budget - 1);
  if (remaining === 0) {
    return { diagnostics: { strategy: 'latin_hypercube', strata: 0 }, baselineScore: baseRec.devScore };
  }

  // Deterministic Latin Hypercube Sampling across all dims
  const perms = [];
  for (let d = 0; d < dims; d += 1) {
    const arr = Array.from({ length: remaining }, (_, i) => i);
    for (let i = arr.length - 1; i > 0; i -= 1) {
      const j = Math.floor(rng.next() * (i + 1));
      const tmp = arr[i];
      arr[i] = arr[j];
      arr[j] = tmp;
    }
    perms.push(arr);
  }

  for (let i = 0; i < remaining && hasBudgetLeft(ctx.state, budget); i += 1) {
    const vec = new Array(dims);
    for (let d = 0; d < dims; d += 1) {
      vec[d] = clampUnit((perms[d][i] + rng.next()) / remaining);
    }
    await evaluateCandidateVector({ vector: vec, ...ctx });
  }

  // If duplicate clamping caused cache hits, draw fresh deterministic samples until budget spent (up to maxAttempts)
  while (hasBudgetLeft(ctx.state, budget)) {
    const vec = Array.from({ length: dims }, () => clampUnit(rng.next()));
    await evaluateCandidateVector({ vector: vec, ...ctx });
  }

  return {
    diagnostics: { strategy: 'latin_hypercube', strata: remaining },
    baselineScore: baseRec.devScore,
  };
}

async function runScalarGa({ baseVector, budget, rng, dims, ctx }) {
  const baseRec = await evaluateCandidateVector({ vector: baseVector, ...ctx });
  const popSize = Math.max(4, Math.min(12, Math.floor(Math.sqrt(budget) + 2)));
  const eliteCount = Math.max(1, Math.min(2, Math.floor(popSize / 3)));

  let population = [baseRec];
  while (population.length < popSize && hasBudgetLeft(ctx.state, budget)) {
    const vec = baseVector.map((v) => clampUnit(v + rng.gaussian() * 0.22));
    population.push(await evaluateCandidateVector({ vector: vec, ...ctx }));
  }

  let generations = 0;
  while (hasBudgetLeft(ctx.state, budget)) {
    generations += 1;
    population.sort((a, b) => b.devScore - a.devScore);
    const nextPop = population.slice(0, eliteCount);
    const sigma = Math.max(0.04, 0.20 * Math.pow(0.88, generations));

    while (nextPop.length < popSize && hasBudgetLeft(ctx.state, budget)) {
      // Tournament selection (k = 3)
      const pickParent = () => {
        let best = null;
        const k = Math.min(3, population.length);
        for (let t = 0; t < k; t += 1) {
          const cand = population[Math.floor(rng.next() * population.length)];
          if (!best || cand.devScore > best.devScore) best = cand;
        }
        return best;
      };
      const pA = pickParent();
      const pB = pickParent();
      const child = new Array(dims);
      for (let d = 0; d < dims; d += 1) {
        const mode = rng.next();
        let val;
        if (mode < 0.35) val = pA.vector[d];
        else if (mode < 0.70) val = pB.vector[d];
        else {
          const alpha = 0.2 + rng.next() * 0.6;
          val = pA.vector[d] * alpha + pB.vector[d] * (1 - alpha);
        }
        if (rng.next() < 0.50) {
          val += rng.gaussian() * sigma;
        }
        child[d] = clampUnit(val);
      }
      nextPop.push(await evaluateCandidateVector({ vector: child, ...ctx }));
    }
    population = nextPop;
  }

  return {
    diagnostics: { popSize, eliteCount, generations },
    baselineScore: baseRec.devScore,
  };
}

async function runQutritQiea({
  baseVector,
  budget,
  rng,
  dims,
  ctx,
  minProbFloor = DEFAULT_QUTRIT_PROB_FLOOR,
  rotationAngle = 0.16,
}) {
  const effectiveFloor = Math.max(MIN_QUTRIT_PROB_FLOOR, Number(minProbFloor) || DEFAULT_QUTRIT_PROB_FLOOR);
  const baseRec = await evaluateCandidateVector({ vector: baseVector, ...ctx });

  // Strict O(N) product-state qutrit register: dims independent 3-level states on S^2
  const register = Array.from({ length: dims }, () => enforceQutritProbFloor(createUniformQutrit(), effectiveFloor));
  let anchor = [...baseVector];
  let anchorScore = baseRec.devScore;
  let maxNormError = 0;
  let minProbObserved = 1;
  let rotationCount = 0;
  let stepSize = 0.18;

  const inspectRegister = () => {
    for (const q of register) {
      const err = Math.abs(qutritNormSq(q) - 1);
      if (err > maxNormError) maxNormError = err;
      const probs = qutritProbabilities(q);
      for (const p of probs) {
        if (p < minProbObserved) minProbObserved = p;
      }
    }
  };
  inspectRegister();

  let staleSteps = 0;
  while (hasBudgetLeft(ctx.state, budget)) {
    const candidateVec = new Array(dims);
    const sampledActions = new Array(dims);

    for (let d = 0; d < dims; d += 1) {
      const action = sampleQutritAction(register[d], rng);
      sampledActions[d] = action;
      const jitter = action.delta === 0 ? 0 : (0.7 + 0.6 * rng.next());
      candidateVec[d] = clampUnit(anchor[d] + action.delta * stepSize * jitter);
    }

    const rec = await evaluateCandidateVector({ vector: candidateVec, ...ctx });

    if (rec.devScore > anchorScore) {
      // Rotate each qutrit toward its winning action index via SO(3) Givens gate
      for (let d = 0; d < dims; d += 1) {
        register[d] = applyQutritGivensRotationSO3(register[d], sampledActions[d].index, rotationAngle, effectiveFloor);
        rotationCount += 1;
      }
      anchor = [...rec.vector];
      anchorScore = rec.devScore;
      staleSteps = 0;
      stepSize = Math.max(0.035, stepSize * 0.94);
    } else {
      staleSteps += 1;
      // Mild rotation toward neutral state (index 1) or inverse action when stuck
      if (staleSteps % 3 === 0) {
        for (let d = 0; d < dims; d += 1) {
          const fallbackAxis = sampledActions[d].index === 1 ? (rng.next() < 0.5 ? 0 : 2) : 1;
          register[d] = applyQutritGivensRotationSO3(register[d], fallbackAxis, rotationAngle * 0.45, effectiveFloor);
          rotationCount += 1;
        }
        stepSize = Math.min(0.24, Math.max(0.04, stepSize * 0.96));
      }
    }

    inspectRegister();
  }

  return {
    diagnostics: {
      registerSize: dims,
      minProbFloor: effectiveFloor,
      minProbObserved: round6(minProbObserved),
      maxNormError,
      rotationCount,
      finalStepSize: round6(stepSize),
      finalQutrits: register.map((q) => q.map(round6)),
    },
    baselineScore: baseRec.devScore,
  };
}

async function runSepCmaEs({ baseVector, budget, rng, dims, ctx }) {
  const baseRec = await evaluateCandidateVector({ vector: baseVector, ...ctx });

  const lambda = Math.max(4, 4 + Math.floor(3 * Math.log(Math.max(2, dims))));
  const mu = Math.max(2, Math.floor(lambda / 2));

  // Log-linear recombination weights
  const rawWeights = Array.from({ length: mu }, (_, i) => Math.log(mu + 0.5) - Math.log(i + 1));
  const wSum = rawWeights.reduce((a, b) => a + b, 0);
  const weights = rawWeights.map((w) => w / wSum);
  const muEff = 1 / weights.reduce((acc, w) => acc + w * w, 0);

  // Separable CMA-ES adaptation constants (Ros & Hansen 2008)
  const cc = (4 + muEff / dims) / (dims + 4 + (2 * muEff) / dims);
  const cs = (muEff + 2) / (dims + muEff + 5);
  const c1 = Math.min(1, ((dims + 1.5) / 3) * (2 / (Math.pow(dims + 1.3, 2) + muEff)));
  const cmu = Math.min(1 - c1, ((dims + 1.5) / 3) * (2 * (muEff - 2 + 1 / muEff) / (Math.pow(dims + 2, 2) + muEff)));
  const damps = 1 + 2 * Math.max(0, Math.sqrt((muEff - 1) / (dims + 1)) - 1) + cs;
  const chiN = Math.sqrt(dims) * (1 - 1 / (4 * dims) + 1 / (21 * dims * dims));

  let mean = [...baseVector];
  let sigma = 0.22;
  const diagC = new Array(dims).fill(1.0);
  const diagD = new Array(dims).fill(1.0);
  const pc = new Array(dims).fill(0.0);
  const ps = new Array(dims).fill(0.0);
  let generations = 0;

  while (hasBudgetLeft(ctx.state, budget)) {
    generations += 1;
    const offspring = [];
    const batchCount = Math.min(lambda, budget - ctx.state.uniqueEvaluations);
    if (batchCount <= 0) break;

    for (let k = 0; k < batchCount && hasBudgetLeft(ctx.state, budget); k += 1) {
      const z = new Array(dims);
      const y = new Array(dims);
      const x = new Array(dims);
      for (let d = 0; d < dims; d += 1) {
        z[d] = rng.gaussian();
        y[d] = diagD[d] * z[d];
        x[d] = clampUnit(mean[d] + sigma * y[d]);
      }
      const rec = await evaluateCandidateVector({ vector: x, ...ctx });
      offspring.push({ rec, z, y, x });
    }

    if (offspring.length < 2) break;
    offspring.sort((a, b) => b.rec.devScore - a.rec.devScore);

    const effMu = Math.min(mu, offspring.length);
    const effWeights = weights.slice(0, effMu);
    const effWSum = effWeights.reduce((a, b) => a + b, 0);
    const normW = effWeights.map((w) => w / effWSum);

    const oldMean = [...mean];
    mean = new Array(dims).fill(0);
    for (let i = 0; i < effMu; i += 1) {
      for (let d = 0; d < dims; d += 1) {
        mean[d] += normW[i] * offspring[i].x[d];
      }
    }
    for (let d = 0; d < dims; d += 1) mean[d] = clampUnit(mean[d]);

    // Evolution path updates
    let psNormSq = 0;
    for (let d = 0; d < dims; d += 1) {
      const stepY = (mean[d] - oldMean[d]) / Math.max(1e-9, sigma);
      const invD = 1 / Math.max(1e-6, diagD[d]);
      ps[d] = (1 - cs) * ps[d] + Math.sqrt(cs * (2 - cs) * muEff) * invD * stepY;
      psNormSq += ps[d] * ps[d];
    }
    const psNorm = Math.sqrt(psNormSq);
    const hsig = psNorm / Math.sqrt(Math.max(1e-12, 1 - Math.pow(1 - cs, 2 * generations))) / chiN < (1.4 + 2 / (dims + 1)) ? 1 : 0;

    for (let d = 0; d < dims; d += 1) {
      const stepY = (mean[d] - oldMean[d]) / Math.max(1e-9, sigma);
      pc[d] = (1 - cc) * pc[d] + hsig * Math.sqrt(cc * (2 - cc) * muEff) * stepY;

      let rankMuTerm = 0;
      for (let i = 0; i < effMu; i += 1) {
        const yi = (offspring[i].x[d] - oldMean[d]) / Math.max(1e-9, sigma);
        rankMuTerm += normW[i] * yi * yi;
      }

      const nextC = (1 - c1 - cmu) * diagC[d]
        + c1 * (pc[d] * pc[d] + (1 - hsig) * cc * (2 - cc) * diagC[d])
        + cmu * rankMuTerm;
      // A6: enforce strict positive diagonal variance lower/upper bounds to prevent zero-variance absorbing state
      diagC[d] = Number.isFinite(nextC)
        ? Math.max(MIN_CMA_DIAG_C, Math.min(MAX_CMA_DIAG_C, nextC))
        : MIN_CMA_DIAG_C;
      diagD[d] = Math.sqrt(diagC[d]);
    }

    const nextSigma = sigma * Math.exp((cs / damps) * (psNorm / chiN - 1));
    sigma = Number.isFinite(nextSigma)
      ? Math.max(MIN_CMA_SIGMA, Math.min(MAX_CMA_SIGMA, nextSigma))
      : MIN_CMA_SIGMA;
  }

  return {
    diagnostics: {
      lambda,
      mu,
      generations,
      finalSigma: round6(sigma),
      minDiagStd: round6(Math.min(...diagD)),
      maxDiagStd: round6(Math.max(...diagD)),
    },
    baselineScore: baseRec.devScore,
  };
}

async function runMapElites({
  baseVector,
  budget,
  rng,
  dims,
  ctx,
  baseGenome,
  minCellSamples = DEFAULT_MAP_ELITES_MIN_CELL_SAMPLES,
  descriptorFn = null,
  taskDescriptors = null,
}) {
  const archive = new MapElitesArchive({
    minCellSamples,
    staticBaselineGenome: baseGenome,
  });

  const externalList = Array.isArray(taskDescriptors) && taskDescriptors.length > 0 ? taskDescriptors : null;
  let taskStep = 0;
  const nextTaskDescriptor = () => {
    const idx = taskStep;
    taskStep += 1;
    if (externalList) return selectExternalTaskDescriptor(externalList[idx % externalList.length], idx);
    return selectExternalTaskDescriptor(null, idx);
  };

  const resolveDescriptor = (rec, assignedTask) => {
    if (typeof descriptorFn === 'function') return descriptorFn({ taskDescriptor: assignedTask, metrics: rec.metrics, evalIndex: rec.evalIndex });
    if (rec.taskDescriptor) return selectExternalTaskDescriptor(rec.taskDescriptor, rec.evalIndex);
    return assignedTask;
  };

  const baseTask = nextTaskDescriptor();
  const baseRec = await evaluateCandidateVector({ vector: baseVector, taskDescriptor: baseTask, ...ctx });
  archive.recordOfflineEvaluation({
    descriptor: resolveDescriptor(baseRec, baseTask),
    genome: baseRec.genome,
    vector: baseRec.vector,
    score: baseRec.devScore,
  });

  // Phase 1: Deterministic exploration bootstrap (~35% of budget)
  const initCount = Math.min(Math.max(4, Math.floor(budget * 0.35)), Math.max(0, budget - 1));
  for (let i = 0; i < initCount && hasBudgetLeft(ctx.state, budget); i += 1) {
    const taskDesc = nextTaskDescriptor();
    const vec = Array.from({ length: dims }, () => clampUnit(rng.next()));
    const rec = await evaluateCandidateVector({ vector: vec, taskDescriptor: taskDesc, ...ctx });
    archive.recordOfflineEvaluation({
      descriptor: resolveDescriptor(rec, taskDesc),
      genome: rec.genome,
      vector: rec.vector,
      score: rec.devScore,
    });
  }

  // Phase 2: Offline archive illumination by mutating existing elites
  while (hasBudgetLeft(ctx.state, budget)) {
    const populatedVectors = archive.getPopulatedEliteVectors();
    const parentVec = populatedVectors.length > 0
      ? populatedVectors[Math.floor(rng.next() * populatedVectors.length)]
      : baseVector;
    const childVec = parentVec.map((v) => clampUnit(v + rng.gaussian() * 0.14));
    const taskDesc = nextTaskDescriptor();
    const rec = await evaluateCandidateVector({ vector: childVec, taskDescriptor: taskDesc, ...ctx });
    archive.recordOfflineEvaluation({
      descriptor: resolveDescriptor(rec, taskDesc),
      genome: rec.genome,
      vector: rec.vector,
      score: rec.devScore,
    });
  }

  // Deep-freeze & seal archive before returning so online paths can never mutate it
  archive.freeze();

  return {
    diagnostics: {
      archiveSummary: archive.summary(),
      archive,
    },
    baselineScore: baseRec.devScore,
  };
}

/**
 * Unified offline proposer entrypoint.
 * Only ever receives evaluateDevFn (strictly isolated from holdout/forward/adversarial)
 * and outputs exactly ONE frozen bestCandidate selected on dev.
 */
export async function runOfflineProposer({
  method = 'static',
  evaluateDevFn,
  baselineGenome = DEFAULT_ECHO_GENOME,
  budget = 40,
  seed = 42,
  whitelist = SLOW_VAR_WHITELIST,
  qutritMinProbFloor = DEFAULT_QUTRIT_PROB_FLOOR,
  qutritRotationAngle = 0.16,
  mapElitesMinCellSamples = DEFAULT_MAP_ELITES_MIN_CELL_SAMPLES,
  descriptorFn = null,
  taskDescriptors = null,
} = {}) {
  if (!PROPOSER_METHODS.includes(method)) {
    throw new TypeError(`Unknown proposer method "${method}". Supported: ${PROPOSER_METHODS.join(', ')}`);
  }
  if (typeof evaluateDevFn !== 'function') {
    throw new TypeError('runOfflineProposer requires evaluateDevFn(genome)');
  }
  const activeWhitelist = validateSlowVarWhitelist(whitelist);
  const clampedBudget = Math.max(1, Math.min(2000, Math.trunc(Number(budget) || 40)));
  const rng = createSeededRng(seed);
  const baseGenome = validateAndClampGenome(baselineGenome || DEFAULT_ECHO_GENOME);
  const baseVector = genomeToSlowVector(baseGenome, activeWhitelist);
  const dims = activeWhitelist.length;

  const cache = new Map();
  const state = {
    uniqueEvaluations: 0,
    attemptedProposals: 0,
    cacheHits: 0,
    maxAttempts: Math.max(clampedBudget * 3, clampedBudget + 32),
    best: null,
    history: [],
  };
  const ctx = { baseGenome, whitelist: activeWhitelist, evaluateDevFn, cache, state };

  let runOut;
  switch (method) {
    case 'static':
      runOut = await runStatic({ baseVector, ctx });
      break;
    case 'random_grid':
      runOut = await runRandomGrid({ baseVector, budget: clampedBudget, rng, dims, ctx });
      break;
    case 'scalar_ga':
      runOut = await runScalarGa({ baseVector, budget: clampedBudget, rng, dims, ctx });
      break;
    case 'qutrit_qiea':
      runOut = await runQutritQiea({
        baseVector,
        budget: clampedBudget,
        rng,
        dims,
        ctx,
        minProbFloor: qutritMinProbFloor,
        rotationAngle: qutritRotationAngle,
      });
      break;
    case 'sep_cma_es':
      runOut = await runSepCmaEs({ baseVector, budget: clampedBudget, rng, dims, ctx });
      break;
    case 'map_elites':
      runOut = await runMapElites({
        baseVector,
        budget: clampedBudget,
        rng,
        dims,
        ctx,
        baseGenome,
        minCellSamples: mapElitesMinCellSamples,
        descriptorFn,
        taskDescriptors,
      });
      break;
    default:
      throw new Error(`Unhandled proposer method: ${method}`);
  }

  return {
    schema: 'echo-darwin-search/1',
    method,
    seed: rng.seed,
    budget: clampedBudget,
    dimensions: dims,
    whitelistKeys: activeWhitelist.map((s) => s.key),
    uniqueEvaluations: state.uniqueEvaluations,
    attemptedProposals: state.attemptedProposals,
    evaluationsUsed: state.uniqueEvaluations,
    cacheHits: state.cacheHits,
    baselineScore: runOut.baselineScore,
    bestCandidate: Object.freeze({
      genome: state.best.genome,
      genomeSha256: createHash('sha256').update(serializeGenomeKey(state.best.genome), 'utf8').digest('hex'),
      vector: [...state.best.vector],
      devScore: state.best.devScore,
      metrics: state.best.metrics,
      evalIndex: state.best.evalIndex,
    }),
    history: state.history,
    diagnostics: runOut.diagnostics,
  };
}

export default {
  MAX_SLOW_VAR_DIMENSIONS,
  MIN_QUTRIT_PROB_FLOOR,
  MAX_QUTRIT_PROB_FLOOR,
  DEFAULT_QUTRIT_PROB_FLOOR,
  MIN_CMA_DIAG_C,
  MAX_CMA_DIAG_C,
  MIN_CMA_SIGMA,
  MAX_CMA_SIGMA,
  PROPOSER_METHODS,
  SLOW_VAR_WHITELIST,
  MAP_ELITES_BUDGET_TIERS,
  MAP_ELITES_QUERY_PROFILES,
  MapElitesArchive,
  validateSlowVarWhitelist,
  genomeToSlowVector,
  slowVectorToGenome,
  qutritNormSq,
  qutritProbabilities,
  qutritApplyFloorProbabilities,
  createUniformQutrit,
  enforceQutritProbFloor,
  applyQutritGivensRotationSO3,
  sampleQutritAction,
  runOfflineProposer,
};
