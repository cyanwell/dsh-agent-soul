// src/memory/huanqi/dsb-packer.mjs — Blume-Capel dSB Tri-State Context Packer (Wave 3 W3-C + A4)
// ===============================================================================================
// Unified Cost Model (A4):
//   C(s) = C_envelope + sum_i C_i(s_i), where:
//     s_i = +1 : full injection (C_i^{full})
//     s_i =  0 : lossless folded pointer (C_i^{ptr}, explicitly accounted in budget; or omitted if overflow)
//     s_i = -1 : single-line counterfactual conflict warning (C_i^{warning}; ONLY for verified conflict/supersede)
//
// Invariants (W3-C + A4):
//   1. Hard constraints are locked first. If C_envelope + sum_{hard} C_i^{full} > budget, returns
//      `{ ok: false, code: 'INFEASIBLE_HARD_BUDGET' }` and NEVER silently drops hard constraints.
//   2. For every feasible problem, strictly guarantees `usedTokens <= budget` (including envelope +
//      full + counterfactual warnings + all retained 0-state folded pointers).
//   3. Non-conflict nodes NEVER receive state -1 (redundant negative coupling alone does NOT qualify).
//   4. 100% deterministic (zero Math.random; fixed deterministic init & tie-breaking; 36-step symplectic
//      Euler with inelastic walls [-1, 1] clamping position and zeroing outward momentum).
//   5. Unified A/B interface: `mode: 'dsb' | 'greedy' | 'knapsack-density'`, plus transparent raw-dSB vs
//      optional greedy-feasible fallback accounting (`rawDsbObjectiveValue`, `usedGreedyFallback`).

import { estimateSegmentedTokens } from '../../llm/token-estimate.mjs';
import { verifyDerivationLineage } from './lineage-epoch-guard.mjs';

export const INFEASIBLE_HARD_BUDGET = 'INFEASIBLE_HARD_BUDGET';

export const DEFAULT_DSB_PACKER_OPTS = Object.freeze({
  mode: 'dsb',
  budget: 1200,
  envelopeTokens: 0,
  includePointerCost: true,
  defaultPointerTokens: 8,
  minPointerTokens: 4,
  steps: 36,
  dt: 0.45,
  a0: 1.0,
  c0: 0.55,
  damping: 0.06,
  deadzoneTau: 0.24,
  warningValueRatio: 0.35,
  warningMinValue: 0.12,
  defaultWarningTokens: 18,
  minWarningTokens: 8,
  maxRefineRounds: 8,
  greedyFallback: true,
});

/**
 * Determine whether a candidate carries verified conflict/supersede evidence
 * that permits assigning state -1 (counterfactual warning line).
 */
export function hasConflictEvidence(cand) {
  if (!cand || typeof cand !== 'object') return false;
  if (cand.isSuperseded === true || cand.superseded === true) return true;
  if (Array.isArray(cand.conflictWithIds) && cand.conflictWithIds.length > 0) return true;
  if (typeof cand.notApplicableWhen === 'string' && cand.notApplicableWhen.trim().length > 0) return true;
  if (Array.isArray(cand.notApplicableWhen) && cand.notApplicableWhen.length > 0) return true;
  return false;
}

function approximateTextTokens(text) {
  const s = String(text || '');
  if (!s) return 0;
  let cjk = 0;
  let other = 0;
  for (let i = 0; i < s.length; i++) {
    const code = s.charCodeAt(i);
    if (code >= 0x4e00 && code <= 0x9fff) cjk += 1;
    else other += 1;
  }
  return Math.ceil(cjk * 0.65 + other * 0.28);
}

/**
 * Format a lossless pointer reference for state 0.
 */
export function formatFoldedPointer(cand) {
  if (!cand || typeof cand !== 'object') return 'log:unknown#0';
  if (typeof cand.ptr === 'string' && cand.ptr.trim()) return cand.ptr.trim();
  if (cand.id !== undefined) return `mem:${String(cand.id)}`;
  return 'log:unknown#0';
}

/**
 * Format a compact single-line counterfactual warning for state -1.
 */
export function formatCounterfactualWarning(cand) {
  if (!cand || typeof cand !== 'object') return '[WARN] superseded memory';
  if (typeof cand.supersededWarning === 'string' && cand.supersededWarning.trim()) {
    return cand.supersededWarning.trim().replace(/\s+/g, ' ');
  }
  const ptr = cand.ptr ? ` (${cand.ptr})` : '';
  const id = cand.id !== undefined ? String(cand.id) : 'unknown';
  if (cand.isSuperseded || cand.superseded) {
    return `[SUPERSEDED] ${id}${ptr}: outdated conclusion; verify latest anchor before citing.`;
  }
  if (Array.isArray(cand.conflictWithIds) && cand.conflictWithIds.length > 0) {
    return `[CONFLICT] ${id}${ptr}: conflicts with ${cand.conflictWithIds.slice(0, 3).join(', ')}.`;
  }
  return `[CAUTION] ${id}${ptr}: conditional scope restriction applies.`;
}

/**
 * Estimate token cost of retaining a 0-state lossless folded pointer in the rendered tail (A4).
 * Honestly accounts for oversized pointers without silently truncating cost.
 */
export function estimatePointerTokens(cand, opts = {}) {
  if (opts && opts.includePointerCost === false) return 0;
  if (cand && Number.isFinite(Number(cand.pointerTokenCost)) && Number(cand.pointerTokenCost) >= 0) {
    return Math.round(Number(cand.pointerTokenCost));
  }
  const minPtr = Number.isFinite(Number(opts.minPointerTokens))
    ? Math.max(0, Math.round(Number(opts.minPointerTokens)))
    : DEFAULT_DSB_PACKER_OPTS.minPointerTokens;
  const ptrStr = formatFoldedPointer(cand);
  const est = approximateTextTokens(ptrStr) + 2;
  return Math.max(minPtr, est);
}

/**
 * Estimate honest token cost for a single-line counterfactual warning (-1 state).
 * Does NOT under-report when a warning text is longer than the main body (A4 adversarial safety).
 */
export function estimateWarningTokens(cand, opts = {}) {
  const minTok = Number.isFinite(Number(opts.minWarningTokens))
    ? Math.max(1, Math.round(Number(opts.minWarningTokens)))
    : DEFAULT_DSB_PACKER_OPTS.minWarningTokens;
  const defTok = Number.isFinite(Number(opts.defaultWarningTokens))
    ? Math.max(1, Math.round(Number(opts.defaultWarningTokens)))
    : DEFAULT_DSB_PACKER_OPTS.defaultWarningTokens;

  if (cand && Number.isFinite(Number(cand.warningTokenCost)) && Number(cand.warningTokenCost) > 0) {
    return Math.max(1, Math.round(Number(cand.warningTokenCost)));
  }
  const warningText = cand && typeof cand.supersededWarning === 'string' ? cand.supersededWarning.trim() : '';
  if (warningText.length > 0) {
    return Math.max(minTok, approximateTextTokens(warningText) + 4);
  }
  return Math.max(minTok, defTok);
}

function warningBaseValue(score, opts) {
  const ratio = Number.isFinite(Number(opts.warningValueRatio))
    ? Number(opts.warningValueRatio)
    : DEFAULT_DSB_PACKER_OPTS.warningValueRatio;
  const minVal = Number.isFinite(Number(opts.warningMinValue))
    ? Number(opts.warningMinValue)
    : DEFAULT_DSB_PACKER_OPTS.warningMinValue;
  return ratio * Math.max(score, minVal);
}

/**
 * Deduplicate and build symmetric CSR adjacency + undirected edge list for couplings.
 */
function buildCouplingGraph(n, couplings) {
  const list = Array.isArray(couplings) ? couplings : [];
  if (n <= 1 || list.length === 0) {
    return {
      rowPtr: new Int32Array(n + 1),
      colIdx: new Int32Array(0),
      colW: new Float32Array(0),
      edgeU: new Int32Array(0),
      edgeV: new Int32Array(0),
      edgeW: new Float32Array(0),
      edgeCount: 0,
    };
  }

  const merged = new Map();
  for (let i = 0; i < list.length; i++) {
    const e = list[i];
    if (!e || typeof e !== 'object') continue;
    const rawU = e.uIdx !== undefined ? e.uIdx : e.fromIdx;
    const rawV = e.vIdx !== undefined ? e.vIdx : e.toIdx;
    if (!Number.isInteger(rawU) || !Number.isInteger(rawV)) continue;
    if (rawU < 0 || rawU >= n || rawV < 0 || rawV >= n || rawU === rawV) continue;
    const w = Number(e.weight);
    if (!Number.isFinite(w) || w === 0) continue;
    const u = rawU < rawV ? rawU : rawV;
    const v = rawU < rawV ? rawV : rawU;
    const key = u * n + v;
    merged.set(key, (merged.get(key) || 0) + w);
  }

  const edgeCount = merged.size;
  const edgeU = new Int32Array(edgeCount);
  const edgeV = new Int32Array(edgeCount);
  const edgeW = new Float32Array(edgeCount);
  const deg = new Int32Array(n);

  const sortedKeys = Array.from(merged.keys()).sort((a, b) => a - b);
  for (let idx = 0; idx < edgeCount; idx++) {
    const key = sortedKeys[idx];
    const u = Math.floor(key / n);
    const v = key - u * n;
    const w = merged.get(key);
    edgeU[idx] = u;
    edgeV[idx] = v;
    edgeW[idx] = w;
    deg[u] += 1;
    deg[v] += 1;
  }

  const rowPtr = new Int32Array(n + 1);
  for (let i = 0; i < n; i++) {
    rowPtr[i + 1] = rowPtr[i] + deg[i];
  }
  const colIdx = new Int32Array(edgeCount * 2);
  const colW = new Float32Array(edgeCount * 2);
  const cursor = new Int32Array(rowPtr);

  for (let e = 0; e < edgeCount; e++) {
    const u = edgeU[e];
    const v = edgeV[e];
    const w = edgeW[e];
    const pu = cursor[u]++;
    colIdx[pu] = v;
    colW[pu] = w;
    const pv = cursor[v]++;
    colIdx[pv] = u;
    colW[pv] = w;
  }

  return { rowPtr, colIdx, colW, edgeU, edgeV, edgeW, edgeCount };
}

/**
 * Evaluate the unified objective function & unified cost C(s) for any tri-state assignment.
 *
 * V(s) = sum_{s_i = +1} score_i
 *      + sum_{s_i = -1, hasConflict(i)} warningValue(i)
 *      + sum_{(u,v) in E, s_u = +1, s_v = +1} w_uv
 *
 * C(s) = C_envelope + sum_{s_i = +1} C_i^{full}
 *      + sum_{s_i = -1} C_i^{warning}
 *      + sum_{s_i = 0, !omitted(i)} C_i^{ptr}
 */
export function evaluatePackingObjective(candidates, couplings, states, opts = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  const n = list.length;
  const graph = opts._graph || buildCouplingGraph(n, couplings);
  const envelopeTokens = Math.max(0, Math.round(Number(opts.envelopeTokens) || 0));
  const omittedFlags = opts._omittedFlags || null;

  let linearValue = 0;
  let warningValue = 0;
  let positiveCouplingValue = 0;
  let negativeCouplingPenalty = 0;
  let positivePairsTotal = 0;
  let positivePairsKept = 0;
  let negativePairsTotal = 0;
  let negativePairsTriggered = 0;
  let fullTokens = 0;
  let warningTokens = 0;
  let pointerTokens = 0;
  let fullCount = 0;
  let foldedCount = 0;
  let omittedCount = 0;
  let warningCount = 0;

  for (let i = 0; i < n; i++) {
    const c = list[i] || {};
    const st = states[i] | 0;
    const score = Math.max(0, Number(c.score) || 0);
    const fullCost = Math.max(1, Math.round(Number(c.tokenCost) || 1));
    if (st === 1) {
      linearValue += score;
      fullTokens += fullCost;
      fullCount += 1;
    } else if (st === -1) {
      const warnCost = estimateWarningTokens(c, opts);
      warningTokens += warnCost;
      warningCount += 1;
      if (hasConflictEvidence(c)) {
        warningValue += warningBaseValue(score, opts);
      }
    } else if (omittedFlags && omittedFlags[i]) {
      omittedCount += 1;
    } else {
      const ptrCost = estimatePointerTokens(c, opts);
      pointerTokens += ptrCost;
      foldedCount += 1;
    }
  }

  for (let e = 0; e < graph.edgeCount; e++) {
    const u = graph.edgeU[e];
    const v = graph.edgeV[e];
    const w = graph.edgeW[e];
    const bothFull = states[u] === 1 && states[v] === 1;
    if (w > 0) {
      positivePairsTotal += 1;
      if (bothFull) {
        positiveCouplingValue += w;
        positivePairsKept += 1;
      }
    } else if (w < 0) {
      negativePairsTotal += 1;
      if (bothFull) {
        negativeCouplingPenalty += -w;
        negativePairsTriggered += 1;
      }
    }
  }

  const usedTokens = envelopeTokens + fullTokens + warningTokens + pointerTokens;
  const objectiveValue = linearValue + warningValue + positiveCouplingValue - negativeCouplingPenalty;
  return {
    objectiveValue,
    linearValue,
    warningValue,
    positiveCouplingValue,
    negativeCouplingPenalty,
    usedTokens,
    envelopeTokens,
    fullTokens,
    warningTokens,
    pointerTokens,
    fullCount,
    foldedCount,
    omittedCount,
    warningCount,
    positivePairsTotal,
    positivePairsKept,
    negativePairsTotal,
    negativePairsTriggered,
  };
}

function activeCouplingSum(i, states, rowPtr, colIdx, colW) {
  let sum = 0;
  const start = rowPtr[i];
  const end = rowPtr[i + 1];
  for (let p = start; p < end; p++) {
    const nb = colIdx[p];
    if (states[nb] === 1) sum += colW[p];
  }
  return sum;
}

function marginalGainOfCurrentState(i, states, scores, warnVals, rowPtr, colIdx, colW) {
  const st = states[i];
  if (st === 1) {
    return scores[i] + activeCouplingSum(i, states, rowPtr, colIdx, colW);
  }
  if (st === -1) {
    return warnVals[i];
  }
  return 0;
}

/**
 * Compute how many tokens are currently charged to node i under unified cost model C(s).
 */
function nodeCurrentCost(i, states, omitted, fullCosts, warnCosts, ptrCosts) {
  const st = states[i];
  if (st === 1) return fullCosts[i];
  if (st === -1) return warnCosts[i];
  return omitted[i] ? 0 : ptrCosts[i];
}

/**
 * Determine the best available baseline state (0-folded or omitted) when downgrading a non-hard node.
 * Always accounts for true pointer cost C_i^{ptr}.
 */
function settlePointerBudget(n, states, omitted, locked, scores, fullCosts, warnCosts, ptrCosts, envelopeTokens, budget) {
  // First try retaining all 0-state pointers
  let used = envelopeTokens;
  for (let i = 0; i < n; i++) {
    if (states[i] === 1) {
      omitted[i] = 0;
      used += fullCosts[i];
    } else if (states[i] === -1) {
      omitted[i] = 0;
      used += warnCosts[i];
    } else {
      omitted[i] = 0;
      used += ptrCosts[i];
    }
  }
  if (used <= budget) return used;

  // If 0-state folded pointers alone push total cost over budget, omit lowest-score (then highest-ptrCost)
  // non-hard 0-state pointers until C(s) <= budget (zero silent overflow, A4).
  const foldedZero = [];
  for (let i = 0; i < n; i++) {
    if (!locked[i] && states[i] === 0 && ptrCosts[i] > 0) foldedZero.push(i);
  }
  foldedZero.sort((a, b) => {
    if (scores[a] !== scores[b]) return scores[a] - scores[b];
    if (ptrCosts[b] !== ptrCosts[a]) return ptrCosts[b] - ptrCosts[a];
    return b - a;
  });
  for (let k = 0; k < foldedZero.length && used > budget; k++) {
    const i = foldedZero[k];
    omitted[i] = 1;
    used -= ptrCosts[i];
  }
  return used;
}

/**
 * Baseline packer: 'greedy' (score desc) or 'knapsack-density' (score / tokenCost desc),
 * operating under the EXACT same unified cost model C(s) including envelope + folded pointer costs.
 */
function runBaselinePacker(mode, n, scores, fullCosts, ptrCosts, hardFlags, envelopeTokens, budget) {
  const states = new Int8Array(n);
  const omitted = new Uint8Array(n);
  const locked = new Uint8Array(n);
  let usedTokens = envelopeTokens;

  const flexOrder = [];
  for (let i = 0; i < n; i++) {
    if (hardFlags[i]) {
      states[i] = 1;
      locked[i] = 1;
      usedTokens += fullCosts[i];
    } else {
      flexOrder.push(i);
    }
  }

  if (mode === 'knapsack-density') {
    flexOrder.sort((a, b) => {
      const da = scores[a] / fullCosts[a];
      const db = scores[b] / fullCosts[b];
      if (db !== da) return db - da;
      if (scores[b] !== scores[a]) return scores[b] - scores[a];
      return a - b;
    });
  } else {
    flexOrder.sort((a, b) => (scores[b] !== scores[a] ? scores[b] - scores[a] : a - b));
  }

  for (let k = 0; k < flexOrder.length; k++) {
    const i = flexOrder[k];
    if (usedTokens + fullCosts[i] <= budget) {
      states[i] = 1;
      usedTokens += fullCosts[i];
    }
  }

  // Account for 0-state folded pointers under C(s) <= budget
  // Reserve space for pointers by omitting excess low-score 0-state pointers if residual budget is tight
  const finalUsed = settlePointerBudget(n, states, omitted, locked, scores, fullCosts, fullCosts, ptrCosts, envelopeTokens, budget);
  if (finalUsed > budget) {
    // Only possible if omitted was not enough (cannot happen because locked <= budget and non-hard full fit)
    for (let k = flexOrder.length - 1; k >= 0; k--) {
      const i = flexOrder[k];
      if (states[i] === 1) {
        states[i] = 0;
        omitted[i] = 1;
        const u = settlePointerBudget(n, states, omitted, locked, scores, fullCosts, fullCosts, ptrCosts, envelopeTokens, budget);
        if (u <= budget) break;
      }
    }
  }

  return { states, omitted };
}

// Module-level reusable TypedArray scratch buffers (synchronous single-threaded execution,
// eliminates minor-GC spikes during repeated <= 128-node packing calls; 100% deterministic).
let _scratchCap = 0;
let _sc = null;

function ensureDsbScratch(n) {
  if (_scratchCap >= n && _sc) return _sc;
  const cap = Math.max(128, n);
  _scratchCap = cap;
  _sc = {
    scores: new Float32Array(cap),
    fullCosts: new Int32Array(cap),
    warnCosts: new Int32Array(cap),
    ptrCosts: new Int32Array(cap),
    warnVals: new Float32Array(cap),
    hardFlags: new Uint8Array(cap),
    conflictFlags: new Uint8Array(cap),
    supersededFlags: new Uint8Array(cap),
    locked: new Uint8Array(cap),
    flexDensities: new Float32Array(cap),
    flexIdxByDens: new Int32Array(cap),
    x: new Float32Array(cap),
    y: new Float32Array(cap),
    activeSig: new Float32Array(cap),
    activeIdxBuf: new Int32Array(cap),
    activeMgBuf: new Float32Array(cap),
    activeDensBuf: new Float32Array(cap),
    evictIdxBuf: new Int32Array(cap),
    evictPrevBuf: new Int8Array(cap),
  };
  return _sc;
}

/**
 * Deterministic Blume-Capel dSB solver + A4 unified-cost hard-budget projection & refinement.
 */
function runDsbPacker(n, scores, fullCosts, warnCosts, ptrCosts, warnVals, hardFlags, conflictFlags, supersededFlags, graph, envelopeTokens, budget, opts) {
  const { rowPtr, colIdx, colW, edgeU, edgeV, edgeW, edgeCount } = graph;
  const states = new Int8Array(n);
  const omitted = new Uint8Array(n);
  const sc = ensureDsbScratch(n);
  const locked = sc.locked;
  locked.fill(0, 0, n);

  let usedTokens = envelopeTokens;
  let flexTotalCost = 0;
  let flexDensitySum = 0;
  let flexCount = 0;

  for (let i = 0; i < n; i++) {
    if (hardFlags[i]) {
      states[i] = 1;
      locked[i] = 1;
      usedTokens += fullCosts[i];
    } else {
      flexTotalCost += fullCosts[i];
      flexDensitySum += scores[i] / fullCosts[i];
      flexCount += 1;
    }
  }

  const remainingBudget = Math.max(0, budget - usedTokens);
  if (flexCount === 0 || remainingBudget <= 0) {
    settlePointerBudget(n, states, omitted, locked, scores, fullCosts, warnCosts, ptrCosts, envelopeTokens, budget);
    return { states, omitted, steps: 0 };
  }

  // Estimate shadow token price via sorted density cutoff at remainingBudget
  const flexDensities = sc.flexDensities;
  const flexIdxByDens = sc.flexIdxByDens;
  let fc = 0;
  for (let i = 0; i < n; i++) {
    if (locked[i]) continue;
    let posPot = 0;
    const s = rowPtr[i];
    const e = rowPtr[i + 1];
    for (let p = s; p < e; p++) {
      if (colW[p] > 0) posPot += 0.35 * colW[p];
    }
    flexDensities[fc] = (scores[i] + posPot) / fullCosts[i];
    flexIdxByDens[fc] = i;
    fc += 1;
  }

  for (let a = 1; a < flexCount; a++) {
    const dKey = flexDensities[a];
    const iKey = flexIdxByDens[a];
    let b = a - 1;
    while (b >= 0 && flexDensities[b] < dKey) {
      flexDensities[b + 1] = flexDensities[b];
      flexIdxByDens[b + 1] = flexIdxByDens[b];
      b -= 1;
    }
    flexDensities[b + 1] = dKey;
    flexIdxByDens[b + 1] = iKey;
  }

  let accCost = 0;
  let shadowPrice = 0;
  for (let k = 0; k < flexCount; k++) {
    const i = flexIdxByDens[k];
    if (accCost + fullCosts[i] <= remainingBudget) {
      accCost += fullCosts[i];
      shadowPrice = flexDensities[k];
    } else {
      shadowPrice = flexDensities[k];
      break;
    }
  }
  if (flexTotalCost <= remainingBudget) {
    shadowPrice = 0;
  } else if (shadowPrice <= 0) {
    shadowPrice = (flexDensitySum / Math.max(1, flexCount)) * 0.5;
  }

  // 36-step symplectic Euler dSB integration (deterministic, inelastic walls [-1, 1])
  const rawSteps = Math.round(Number(opts.steps));
  const steps = Number.isFinite(rawSteps) && rawSteps >= 10 && rawSteps <= 120
    ? rawSteps
    : DEFAULT_DSB_PACKER_OPTS.steps;
  const dt = Number.isFinite(Number(opts.dt)) && Number(opts.dt) > 0 ? Number(opts.dt) : DEFAULT_DSB_PACKER_OPTS.dt;
  const a0 = Number.isFinite(Number(opts.a0)) && Number(opts.a0) > 0 ? Number(opts.a0) : DEFAULT_DSB_PACKER_OPTS.a0;
  const c0 = Number.isFinite(Number(opts.c0)) && Number(opts.c0) > 0 ? Number(opts.c0) : DEFAULT_DSB_PACKER_OPTS.c0;
  const damp = 1 - Math.max(0, Math.min(0.5, Number.isFinite(Number(opts.damping)) ? Number(opts.damping) : DEFAULT_DSB_PACKER_OPTS.damping));
  const tau = Math.max(0.05, Math.min(0.6, Number.isFinite(Number(opts.deadzoneTau)) ? Number(opts.deadzoneTau) : DEFAULT_DSB_PACKER_OPTS.deadzoneTau));

  const x = sc.x;
  const y = sc.y;
  const activeSig = sc.activeSig;
  const meanDens = Math.max(1e-6, flexDensitySum / Math.max(1, flexCount));
  const meanCost = Math.max(1, flexTotalCost / Math.max(1, flexCount));

  // Fixed deterministic initialization (strictly zero Math.random)
  for (let i = 0; i < n; i++) {
    if (locked[i]) {
      x[i] = 1.0;
      y[i] = 0.0;
      continue;
    }
    const tieBias = 1.5e-3 * (1 - (2 * i) / Math.max(1, n));
    if (supersededFlags[i]) {
      x[i] = -0.35 + tieBias;
    } else {
      const rel = ((scores[i] / fullCosts[i]) / meanDens) - 1.0;
      const initX = 0.16 * rel + tieBias;
      x[i] = initX > 0.45 ? 0.45 : (initX < -0.45 ? -0.45 : initX);
    }
    y[i] = 0.0;
  }

  const annealSoftSteps = Math.floor(steps / 3);
  const invBudget = 1 / Math.max(1, remainingBudget);

  for (let step = 0; step < steps; step++) {
    const progress = (step + 1) / steps;
    const a_t = a0 * progress;
    const restoreCoeff = -(a0 - a_t);

    let curFlexTokens = 0;
    for (let i = 0; i < n; i++) {
      if (locked[i]) {
        activeSig[i] = 1.0;
        continue;
      }
      if (step < annealSoftSteps) {
        const xi = x[i];
        activeSig[i] = xi > 0 ? xi : 0;
      } else {
        activeSig[i] = x[i] > tau ? 1.0 : 0.0;
      }
      if (x[i] > tau) {
        curFlexTokens += fullCosts[i];
      }
    }

    const loadRatio = curFlexTokens * invBudget;
    let muEff = shadowPrice * 0.85;
    if (loadRatio > 1.0) {
      muEff = shadowPrice * (1.0 + 0.85 * Math.min(2.5, loadRatio - 1.0));
    } else if (loadRatio < 0.82 && flexTotalCost > remainingBudget) {
      muEff = shadowPrice * (0.65 + 0.25 * loadRatio);
    }

    for (let i = 0; i < n; i++) {
      if (locked[i]) continue;

      let coupField = 0;
      const s = rowPtr[i];
      const e = rowPtr[i + 1];
      for (let p = s; p < e; p++) {
        const nb = colIdx[p];
        const aNb = activeSig[nb];
        if (aNb !== 0) {
          coupField += colW[p] * aNb;
        }
      }

      const costPenalty = muEff * fullCosts[i];
      const rawField = (scores[i] + coupField - costPenalty) / (1 + 0.15 * (fullCosts[i] / meanCost));
      const asym = 2e-4 * (1 - (2 * i) / Math.max(1, n));

      let yi = damp * y[i] + dt * (restoreCoeff * x[i] + c0 * (rawField + asym));
      let xi = x[i] + dt * a0 * yi;

      // Inelastic walls [-1, 1]: clamp position and zero outward momentum (A4 #4)
      if (xi > 1.0) {
        xi = 1.0;
        if (yi > 0) yi = 0.0;
      } else if (xi < -1.0) {
        xi = -1.0;
        if (yi < 0) yi = 0.0;
      }
      x[i] = xi;
      y[i] = yi;
    }
  }

  // Decode raw tri-state spins; reserve budget for full (+1) and warning (-1) items first,
  // then allocate remaining budget to 0-state folded pointers (never evict positive-value +1
  // items solely to keep zero-value folded pointers).
  usedTokens = envelopeTokens;
  for (let i = 0; i < n; i++) {
    if (locked[i]) {
      states[i] = 1;
      omitted[i] = 0;
      usedTokens += fullCosts[i];
      continue;
    }
    if (x[i] > tau) {
      states[i] = 1;
      omitted[i] = 0;
      usedTokens += fullCosts[i];
    } else if (x[i] < -tau && conflictFlags[i] && warnCosts[i] <= fullCosts[i]) {
      states[i] = -1;
      omitted[i] = 0;
      usedTokens += warnCosts[i];
    } else {
      states[i] = 0;
      omitted[i] = 1; // pointers will be budgeted in settlePointerBudget after +1/-1 settle
    }
  }

  // Post-processing Step 1: Drop any non-locked +1 node with negative coupling-aware marginal contribution
  let changedNeg = true;
  while (changedNeg) {
    changedNeg = false;
    let worstIdx = -1;
    let worstGain = 0;
    for (let i = 0; i < n; i++) {
      if (locked[i] || states[i] !== 1) continue;
      const mg = marginalGainOfCurrentState(i, states, scores, warnVals, rowPtr, colIdx, colW);
      if (mg < worstGain) {
        worstGain = mg;
        worstIdx = i;
      }
    }
    if (worstIdx >= 0) {
      usedTokens -= fullCosts[worstIdx];
      states[worstIdx] = 0;
      omitted[worstIdx] = 1;
      changedNeg = true;
    }
  }

  // Post-processing Step 2: Deterministic hard-budget projection (recomputes coupling-aware
  // marginal loss and actual saved tokens at every downgrade step).
  while (usedTokens > budget) {
    let dropIdx = -1;
    let dropRatio = Infinity;
    let dropGain = Infinity;

    for (let i = 0; i < n; i++) {
      if (locked[i]) continue;
      const st = states[i];
      if (st === 0) continue;
      const savedTokens = st === 1 ? fullCosts[i] : warnCosts[i];
      if (savedTokens <= 0) continue;
      const mg = marginalGainOfCurrentState(i, states, scores, warnVals, rowPtr, colIdx, colW);
      const ratio = mg / savedTokens;
      if (ratio < dropRatio - 1e-12 || (Math.abs(ratio - dropRatio) <= 1e-12 && mg < dropGain)) {
        dropRatio = ratio;
        dropGain = mg;
        dropIdx = i;
      }
    }

    if (dropIdx < 0) break;
    const prevCost = states[dropIdx] === 1 ? fullCosts[dropIdx] : warnCosts[dropIdx];
    states[dropIdx] = 0;
    omitted[dropIdx] = 1;
    usedTokens -= prevCost;
  }

  // Post-processing Step 3: Coupling-aware deterministic refill using remaining budget
  let refilled = true;
  let refillGuard = 0;
  while (refilled && refillGuard < n) {
    refilled = false;
    refillGuard += 1;
    const rem = budget - usedTokens;
    if (rem <= 0) break;

    let bestSingleIdx = -1;
    let bestSingleDens = 0;
    let bestSingleGain = 0;

    for (let i = 0; i < n; i++) {
      if (states[i] !== 0) continue;
      if (fullCosts[i] > rem) continue;
      const mg = scores[i] + activeCouplingSum(i, states, rowPtr, colIdx, colW);
      if (mg <= 0) continue;
      const dens = mg / fullCosts[i];
      if (dens > bestSingleDens + 1e-12 || (Math.abs(dens - bestSingleDens) <= 1e-12 && mg > bestSingleGain)) {
        bestSingleDens = dens;
        bestSingleGain = mg;
        bestSingleIdx = i;
      }
    }

    let bestPairU = -1;
    let bestPairV = -1;
    let bestPairDens = 0;
    let bestPairGain = 0;

    for (let e = 0; e < edgeCount; e++) {
      const w = edgeW[e];
      if (w <= 0) continue;
      const u = edgeU[e];
      const v = edgeV[e];
      if (states[u] !== 0 || states[v] !== 0) continue;
      const pairCost = fullCosts[u] + fullCosts[v];
      if (pairCost > rem) continue;
      const pairGain = scores[u] + scores[v] + w
        + activeCouplingSum(u, states, rowPtr, colIdx, colW)
        + activeCouplingSum(v, states, rowPtr, colIdx, colW);
      if (pairGain <= 0) continue;
      const dens = pairGain / pairCost;
      if (dens > bestPairDens + 1e-12 || (Math.abs(dens - bestPairDens) <= 1e-12 && pairGain > bestPairGain)) {
        bestPairDens = dens;
        bestPairGain = pairGain;
        bestPairU = u;
        bestPairV = v;
      }
    }

    if (bestPairU >= 0 && bestPairDens >= bestSingleDens) {
      usedTokens += fullCosts[bestPairU] + fullCosts[bestPairV];
      states[bestPairU] = 1;
      states[bestPairV] = 1;
      omitted[bestPairU] = 0;
      omitted[bestPairV] = 0;
      refilled = true;
    } else if (bestSingleIdx >= 0) {
      usedTokens += fullCosts[bestSingleIdx];
      states[bestSingleIdx] = 1;
      omitted[bestSingleIdx] = 0;
      refilled = true;
    }
  }

  // Post-processing Step 4: Bounded zero-allocation local swap refinement (complementary pair promotion + 1-for-1)
  const maxRounds = Number.isFinite(Number(opts.maxRefineRounds))
    ? Math.max(0, Math.min(12, Math.round(Number(opts.maxRefineRounds))))
    : DEFAULT_DSB_PACKER_OPTS.maxRefineRounds;

  let posEdgeCount = 0;
  for (let e = 0; e < edgeCount; e++) {
    if (edgeW[e] > 0) posEdgeCount += 1;
  }
  const posEdgeOrder = new Int32Array(posEdgeCount);
  let peWrite = 0;
  for (let e = 0; e < edgeCount; e++) {
    if (edgeW[e] > 0) posEdgeOrder[peWrite++] = e;
  }
  const posEdgeCap = Math.min(16, posEdgeCount);
  for (let a = 0; a < posEdgeCap; a++) {
    let best = a;
    let bestW = edgeW[posEdgeOrder[a]];
    for (let b = a + 1; b < posEdgeCount; b++) {
      const wb = edgeW[posEdgeOrder[b]];
      if (wb > bestW) {
        bestW = wb;
        best = b;
      }
    }
    if (best !== a) {
      const tmp = posEdgeOrder[a];
      posEdgeOrder[a] = posEdgeOrder[best];
      posEdgeOrder[best] = tmp;
    }
  }

  const activeIdxBuf = sc.activeIdxBuf;
  const activeMgBuf = sc.activeMgBuf;
  const activeDensBuf = sc.activeDensBuf;
  const evictIdxBuf = sc.evictIdxBuf;
  const evictPrevBuf = sc.evictPrevBuf;

  for (let round = 0; round < maxRounds; round++) {
    let improved = false;

    let activeCount = 0;
    for (let i = 0; i < n; i++) {
      if (locked[i] || states[i] !== 1) continue;
      const mg = scores[i] + activeCouplingSum(i, states, rowPtr, colIdx, colW);
      activeIdxBuf[activeCount] = i;
      activeMgBuf[activeCount] = mg;
      activeDensBuf[activeCount] = mg / fullCosts[i];
      activeCount += 1;
    }
    for (let a = 1; a < activeCount; a++) {
      const dKey = activeDensBuf[a];
      const mKey = activeMgBuf[a];
      const iKey = activeIdxBuf[a];
      let b = a - 1;
      while (b >= 0 && (activeDensBuf[b] > dKey || (activeDensBuf[b] === dKey && activeIdxBuf[b] > iKey))) {
        activeDensBuf[b + 1] = activeDensBuf[b];
        activeMgBuf[b + 1] = activeMgBuf[b];
        activeIdxBuf[b + 1] = activeIdxBuf[b];
        b -= 1;
      }
      activeDensBuf[b + 1] = dKey;
      activeMgBuf[b + 1] = mKey;
      activeIdxBuf[b + 1] = iKey;
    }

    // 4a. Complementary pair promotion with exact incremental cost & objective delta
    for (let pe = 0; pe < posEdgeCap; pe++) {
      const e = posEdgeOrder[pe];
      const u = edgeU[e];
      const v = edgeV[e];
      const uFull = states[u] === 1;
      const vFull = states[v] === 1;
      if (uFull && vFull) continue;

      const addU = !uFull;
      const addV = !vFull;
      const addDeltaCost = (addU ? fullCosts[u] - nodeCurrentCost(u, states, omitted, fullCosts, warnCosts, ptrCosts) : 0)
        + (addV ? fullCosts[v] - nodeCurrentCost(v, states, omitted, fullCosts, warnCosts, ptrCosts) : 0);
      if (addDeltaCost > budget) continue;

      const needFree = usedTokens + addDeltaCost - budget;
      let evictLen = 0;
      let freed = 0;

      if (needFree > 0) {
        for (let k = 0; k < activeCount && freed < needFree; k++) {
          const idx = activeIdxBuf[k];
          if (idx === u || idx === v) continue;
          evictIdxBuf[evictLen] = idx;
          evictPrevBuf[evictLen] = states[idx];
          evictLen += 1;
          // Evicting to omitted (or 0-pointer if budget permits after) frees fullCosts[idx] conservatively
          freed += fullCosts[idx];
        }
        if (freed < needFree) continue;
      }

      let loss = 0;
      for (let k = 0; k < evictLen; k++) {
        const ev = evictIdxBuf[k];
        loss += scores[ev] + activeCouplingSum(ev, states, rowPtr, colIdx, colW);
        states[ev] = 0;
      }

      const prevU = states[u];
      const prevV = states[v];
      let gain = 0;
      if (addU) {
        gain += scores[u] + activeCouplingSum(u, states, rowPtr, colIdx, colW) - (prevU === -1 ? warnVals[u] : 0);
        states[u] = 1;
      }
      if (addV) {
        gain += scores[v] + activeCouplingSum(v, states, rowPtr, colIdx, colW) - (prevV === -1 ? warnVals[v] : 0);
        states[v] = 1;
      }

      if (gain - loss > 1e-9) {
        if (addU) omitted[u] = 0;
        if (addV) omitted[v] = 0;
        for (let k = 0; k < evictLen; k++) omitted[evictIdxBuf[k]] = 1;
        usedTokens = usedTokens - freed + addDeltaCost;
        improved = true;
        break;
      } else {
        if (addV) states[v] = prevV;
        if (addU) states[u] = prevU;
        for (let k = 0; k < evictLen; k++) {
          states[evictIdxBuf[k]] = evictPrevBuf[k];
        }
      }
    }
    if (improved) continue;

    // 4b. Single-node swap against top-4 weakest active +1 nodes
    let bestIn = -1;
    let bestOut = -1;
    let bestDelta = 1e-9;
    const weakCap = Math.min(4, activeCount);

    for (let k = 0; k < weakCap; k++) {
      const outIdx = activeIdxBuf[k];
      const outMg = activeMgBuf[k];
      const avail = (budget - usedTokens) + fullCosts[outIdx];

      states[outIdx] = 0;
      for (let cand = 0; cand < n; cand++) {
        if (states[cand] !== 0 || cand === outIdx) continue;
        const candDeltaCost = fullCosts[cand] - (omitted[cand] ? 0 : ptrCosts[cand]);
        if (candDeltaCost > avail) continue;
        const inGain = scores[cand] + activeCouplingSum(cand, states, rowPtr, colIdx, colW);
        const delta = inGain - outMg;
        if (delta > bestDelta) {
          bestDelta = delta;
          bestIn = cand;
          bestOut = outIdx;
        }
      }
      states[outIdx] = 1;
    }

    if (bestIn >= 0 && bestOut >= 0) {
      states[bestOut] = 0;
      omitted[bestOut] = 1;
      states[bestIn] = 1;
      omitted[bestIn] = 0;
      usedTokens = usedTokens - fullCosts[bestOut] + fullCosts[bestIn];
      improved = true;
    }

    if (!improved) break;
  }

  // Post-processing Step 5: Place compact counterfactual warnings (-1) for verified conflict/superseded items
  // that fit within remaining unified budget (never assign -1 if warning costs more than budget allows).
  const conflictCandidates = [];
  for (let i = 0; i < n; i++) {
    if (states[i] !== 0 || !conflictFlags[i]) continue;
    if (warnVals[i] <= 0) continue;
    conflictCandidates.push(i);
  }
  conflictCandidates.sort((a, b) => {
    const da = warnVals[a] / Math.max(1, warnCosts[a]);
    const db = warnVals[b] / Math.max(1, warnCosts[b]);
    if (db !== da) return db - da;
    return a - b;
  });
  for (let k = 0; k < conflictCandidates.length; k++) {
    const i = conflictCandidates[k];
    if (usedTokens + warnCosts[i] <= budget) {
      states[i] = -1;
      omitted[i] = 0;
      usedTokens += warnCosts[i];
    }
  }

  // Final A4 unified cost allocation: retain as many highest-value 0-state folded pointers as fit
  // within remaining budget (`envelope + full + warning + retained_pointers <= budget`).
  for (let i = 0; i < n; i++) {
    if (states[i] === -1 && !conflictFlags[i]) {
      states[i] = 0;
    }
  }
  usedTokens = settlePointerBudget(n, states, omitted, locked, scores, fullCosts, warnCosts, ptrCosts, envelopeTokens, budget);
  while (usedTokens > budget) {
    let dropIdx = -1;
    let dropRatio = Infinity;
    for (let i = 0; i < n; i++) {
      if (locked[i] || states[i] === 0) continue;
      const cost = states[i] === 1 ? fullCosts[i] : warnCosts[i];
      const mg = marginalGainOfCurrentState(i, states, scores, warnVals, rowPtr, colIdx, colW);
      const r = mg / Math.max(1, cost);
      if (r < dropRatio) {
        dropRatio = r;
        dropIdx = i;
      }
    }
    if (dropIdx < 0) break;
    states[dropIdx] = 0;
    omitted[dropIdx] = 1;
    usedTokens = settlePointerBudget(n, states, omitted, locked, scores, fullCosts, warnCosts, ptrCosts, envelopeTokens, budget);
  }

  return { states, omitted, steps };
}

function resolveCandidateIndexForPacker(ref, n, idToIdx) {
  if (typeof ref === 'number' && Number.isInteger(ref) && ref >= 0 && ref < n) return ref;
  if (ref !== undefined && ref !== null && idToIdx.has(String(ref))) return idToIdx.get(String(ref));
  return undefined;
}

/**
 * Normalize optional `atomicGroups` into disjoint connected components so every
 * atomic evidence group is selected or downgraded homomorphically (never split).
 */
function normalizeAtomicGroups(list, rawGroups, hardFlags) {
  const n = list.length;
  if (!Array.isArray(rawGroups) || rawGroups.length === 0 || n === 0) return [];
  const idToIdx = new Map();
  for (let i = 0; i < n; i += 1) {
    const c = list[i] || {};
    for (const k of [c.id, c.key, c.ptr]) {
      if (k !== undefined && k !== null && k !== '' && !idToIdx.has(String(k))) {
        idToIdx.set(String(k), i);
      }
    }
  }

  // Union-Find to merge overlapping atomic groups cleanly
  const parent = new Int32Array(n);
  for (let i = 0; i < n; i += 1) parent[i] = i;
  const find = (x) => {
    let r = x;
    while (parent[r] !== r) r = parent[r];
    let cur = x;
    while (parent[cur] !== r) {
      const nxt = parent[cur];
      parent[cur] = r;
      cur = nxt;
    }
    return r;
  };
  const unite = (a, b) => {
    const ra = find(a);
    const rb = find(b);
    if (ra !== rb) {
      if (ra < rb) parent[rb] = ra;
      else parent[ra] = rb;
    }
  };

  const touched = new Set();
  const hardRootHint = new Set();
  const groupIdByMember = new Map();

  for (let gIdx = 0; gIdx < rawGroups.length; gIdx += 1) {
    const g = rawGroups[gIdx];
    const rawMembers = Array.isArray(g)
      ? g
      : (Array.isArray(g?.memberIndices) ? g.memberIndices
        : (Array.isArray(g?.members) ? g.members
          : (Array.isArray(g?.memberIds) ? g.memberIds : [])));
    const resolved = [];
    const seen = new Set();
    for (const m of rawMembers) {
      const idx = resolveCandidateIndexForPacker(m, n, idToIdx);
      if (idx !== undefined && !seen.has(idx)) {
        seen.add(idx);
        resolved.push(idx);
      }
    }
    if (resolved.length < 2 && !(g && g.isHard === true && resolved.length === 1)) continue;
    resolved.sort((a, b) => a - b);
    const base = resolved[0];
    const gid = String(g?.groupId ?? `atomic-${gIdx}`);
    const isHard = Boolean(g && g.isHard === true) || resolved.some((idx) => Boolean(hardFlags[idx]));
    for (const idx of resolved) {
      touched.add(idx);
      unite(base, idx);
      if (!groupIdByMember.has(idx)) groupIdByMember.set(idx, gid);
    }
    if (isHard) hardRootHint.add(base);
  }

  const byRoot = new Map();
  for (const idx of touched) {
    const r = find(idx);
    let bucket = byRoot.get(r);
    if (!bucket) {
      bucket = { root: r, groupId: groupIdByMember.get(r) || groupIdByMember.get(idx) || `atomic-${r}`, members: [], isHard: false };
      byRoot.set(r, bucket);
    }
    bucket.members.push(idx);
  }
  for (const b of hardRootHint) {
    const r = find(b);
    if (byRoot.has(r)) byRoot.get(r).isHard = true;
  }

  const groups = [];
  for (const bucket of byRoot.values()) {
    bucket.members.sort((a, b) => a - b);
    if (bucket.members.some((idx) => Boolean(hardFlags[idx]))) bucket.isHard = true;
    groups.push({
      groupId: bucket.groupId,
      memberIndices: bucket.members,
      isHard: bucket.isHard,
    });
  }
  groups.sort((a, b) => a.memberIndices[0] - b.memberIndices[0]);
  return groups;
}

/**
 * Enforce homomorphic state assignment for every atomicGroup:
 *   - All members share identical (state, omitted) tuple:
 *       all full (+1, omitted=0), OR all folded pointer (0, omitted=0), OR all omitted (0, omitted=1).
 *   - Strictly preserves `usedTokens <= budget` and hard-locked groups.
 */
function enforceAtomicGroupsHomomorphism(
  n, states, omitted, locked, scores, fullCosts, warnCosts, ptrCosts, graph, atomicGroups, envelopeTokens, budget
) {
  if (!Array.isArray(atomicGroups) || atomicGroups.length === 0) return;
  const { rowPtr, colIdx, colW } = graph;

  const computeUsed = () => {
    let total = envelopeTokens;
    for (let i = 0; i < n; i += 1) {
      total += nodeCurrentCost(i, states, omitted, fullCosts, warnCosts, ptrCosts);
    }
    return total;
  };

  let used = computeUsed();

  // 1. Align every atomic group's primary state (+1 vs 0)
  for (const grp of atomicGroups) {
    const members = grp.memberIndices;
    if (grp.isHard) {
      for (const idx of members) {
        states[idx] = 1;
        omitted[idx] = 0;
        locked[idx] = 1;
      }
      continue;
    }

    let fullCount = 0;
    for (const idx of members) {
      if (states[idx] === 1) fullCount += 1;
    }
    if (fullCount === 0) {
      // Collapse any stray -1 inside a non-hard atomic group to uniform 0 so states remain strictly homomorphic
      for (const idx of members) {
        if (states[idx] !== 0) {
          used -= nodeCurrentCost(idx, states, omitted, fullCosts, warnCosts, ptrCosts);
          states[idx] = 0;
          omitted[idx] = 1;
        }
      }
      continue;
    }
    if (fullCount === members.length) {
      for (const idx of members) omitted[idx] = 0;
      continue;
    }

    // Split group: attempt promoting missing members to +1 if budget allows and group value is positive
    let addCost = 0;
    for (const idx of members) {
      if (states[idx] !== 1) {
        addCost += fullCosts[idx] - nodeCurrentCost(idx, states, omitted, fullCosts, warnCosts, ptrCosts);
      }
    }
    if (used + addCost <= budget) {
      let groupGain = 0;
      for (const idx of members) {
        groupGain += scores[idx];
      }
      // Include internal positive couplings
      const memberSet = new Set(members);
      for (const idx of members) {
        for (let p = rowPtr[idx]; p < rowPtr[idx + 1]; p += 1) {
          const nb = colIdx[p];
          if (memberSet.has(nb) && idx < nb) groupGain += colW[p];
          else if (!memberSet.has(nb) && states[nb] === 1) groupGain += colW[p];
        }
      }
      if (groupGain > 0) {
        for (const idx of members) {
          states[idx] = 1;
          omitted[idx] = 0;
        }
        used += addCost;
        continue;
      }
    }

    // Otherwise downgrade entire group homomorphically to 0 (omitted first, pointers settled below)
    for (const idx of members) {
      if (states[idx] !== 0 || omitted[idx] === 0) {
        used -= nodeCurrentCost(idx, states, omitted, fullCosts, warnCosts, ptrCosts);
        states[idx] = 0;
        omitted[idx] = 1;
      }
    }
  }

  // 2. If total exceeds budget (e.g. after hard-group lock), drop lowest-density non-hard units (group or singleton)
  const memberToGroup = new Map();
  for (const grp of atomicGroups) {
    for (const idx of grp.memberIndices) memberToGroup.set(idx, grp);
  }
  used = computeUsed();
  while (used > budget) {
    let bestUnit = null;
    let bestRatio = Infinity;
    const visitedGroups = new Set();

    for (let i = 0; i < n; i += 1) {
      if (locked[i] || states[i] === 0) continue;
      const grp = memberToGroup.get(i);
      if (grp) {
        if (grp.isHard || visitedGroups.has(grp.groupId)) continue;
        visitedGroups.add(grp.groupId);
        let unitCost = 0;
        let unitGain = 0;
        for (const m of grp.memberIndices) {
          unitCost += nodeCurrentCost(m, states, omitted, fullCosts, warnCosts, ptrCosts);
          unitGain += scores[m];
        }
        if (unitCost <= 0) continue;
        const ratio = unitGain / unitCost;
        if (ratio < bestRatio) {
          bestRatio = ratio;
          bestUnit = grp.memberIndices;
        }
      } else {
        const c = nodeCurrentCost(i, states, omitted, fullCosts, warnCosts, ptrCosts);
        if (c <= 0) continue;
        const mg = marginalGainOfCurrentState(i, states, scores, new Float32Array(n), rowPtr, colIdx, colW);
        const ratio = mg / c;
        if (ratio < bestRatio) {
          bestRatio = ratio;
          bestUnit = [i];
        }
      }
    }
    if (!bestUnit) break;
    for (const idx of bestUnit) {
      used -= nodeCurrentCost(idx, states, omitted, fullCosts, warnCosts, ptrCosts);
      states[idx] = 0;
      omitted[idx] = 1;
    }
  }

  // 3. Homomorphic 0-state pointer budget settlement (whole atomic group either all foldedPointers or all omittedPointers)
  for (let i = 0; i < n; i += 1) {
    if (states[i] === 0) omitted[i] = 1;
  }
  used = computeUsed();
  const pointerUnits = [];
  const seenZeroGroups = new Set();
  for (let i = 0; i < n; i += 1) {
    if (states[i] !== 0) continue;
    const grp = memberToGroup.get(i);
    if (grp) {
      if (seenZeroGroups.has(grp.groupId)) continue;
      seenZeroGroups.add(grp.groupId);
      let pCost = 0;
      let scoreSum = 0;
      for (const m of grp.memberIndices) {
        pCost += ptrCosts[m];
        scoreSum += scores[m];
      }
      pointerUnits.push({ members: grp.memberIndices, pCost, score: scoreSum / grp.memberIndices.length, key: grp.memberIndices[0] });
    } else {
      pointerUnits.push({ members: [i], pCost: ptrCosts[i], score: scores[i], key: i });
    }
  }
  pointerUnits.sort((a, b) => (b.score - a.score) || (a.pCost - b.pCost) || (a.key - b.key));
  for (const unit of pointerUnits) {
    if (used + unit.pCost <= budget) {
      for (const m of unit.members) omitted[m] = 0;
      used += unit.pCost;
    }
  }
}

function mergeCouplingsWithPairCouplings(list, couplings, pairCouplings) {
  const base = Array.isArray(couplings) ? couplings : [];
  if (!Array.isArray(pairCouplings) || pairCouplings.length === 0) return base;
  const n = list.length;
  const idToIdx = new Map();
  for (let i = 0; i < n; i += 1) {
    const c = list[i] || {};
    for (const k of [c.id, c.key, c.ptr]) {
      if (k !== undefined && k !== null && k !== '' && !idToIdx.has(String(k))) {
        idToIdx.set(String(k), i);
      }
    }
  }
  const merged = base.slice();
  for (const p of pairCouplings) {
    if (!p || typeof p !== 'object') continue;
    const uIdx = resolveCandidateIndexForPacker(p.uIdx ?? p.fromIdx ?? p.uId ?? p.u, n, idToIdx);
    const vIdx = resolveCandidateIndexForPacker(p.vIdx ?? p.toIdx ?? p.vId ?? p.v, n, idToIdx);
    const w = Number(p.weight);
    if (uIdx !== undefined && vIdx !== undefined && uIdx !== vIdx && Number.isFinite(w) && w !== 0) {
      merged.push({ uIdx, vIdx, weight: w });
    }
  }
  return merged;
}

function renderCandidateFullText(cand, idx) {
  if (typeof cand?.renderedFullText === 'string' && cand.renderedFullText.length > 0) {
    return cand.renderedFullText;
  }
  const id = cand?.id ?? `cand-${idx}`;
  const ptr = cand?.ptr ? String(cand.ptr).trim() : null;
  const text = String(cand?.text ?? cand?.snippet ?? '').trim();
  const body = text || `${id}${ptr ? ` (${ptr})` : ''}`;
  return ptr ? `[${ptr}] ${body}` : body;
}

function buildSerializedMaterialItemsFromStates(list, statesTyped, omittedTyped, hardFlags) {
  const n = list.length;
  const items = [];
  const warningLines = [];
  const warningIndices = [];
  const pointerRefs = [];
  const pointerIndices = [];

  for (let i = 0; i < n; i += 1) {
    const c = list[i] || {};
    const st = statesTyped[i] | 0;
    const id = c.id ?? `cand-${i}`;
    if (st === 1) {
      items.push({
        id: `mem-full:${id}`,
        originalIdx: i,
        candidateId: id,
        ptr: c.ptr ?? null,
        kind: 'full',
        priority: hardFlags[i] ? 0 : 20,
        pinnedHardConstraint: Boolean(hardFlags[i]),
        text: renderCandidateFullText(c, i),
      });
    } else if (st === -1) {
      warningLines.push(`- ${formatCounterfactualWarning(c)}`);
      warningIndices.push(i);
    } else if (!(omittedTyped && omittedTyped[i])) {
      pointerRefs.push(formatFoldedPointer(c));
      pointerIndices.push(i);
    }
  }

  if (warningLines.length > 0) {
    items.push({
      id: 'mem-counterfactuals',
      kind: 'counterfactuals',
      memberIndices: warningIndices,
      priority: 15,
      pinnedHardConstraint: false,
      text: warningLines.join('\n'),
    });
  }
  if (pointerRefs.length > 0) {
    items.push({
      id: 'mem-folded-pointers',
      kind: 'folded_pointers',
      memberIndices: pointerIndices,
      priority: 80,
      pinnedHardConstraint: false,
      text: `Folded memory pointers: ${pointerRefs.join(', ')}`,
    });
  }
  return items;
}

function buildAtomicGroupReport(atomicGroups, states, omittedTyped, selected, materialItems) {
  const selectedSet = new Set((selected || []).map((s) => s.originalIdx));
  const deliveredFullSet = Array.isArray(materialItems)
    ? new Set(materialItems.filter((m) => m && m.kind === 'full' && Number.isInteger(m.originalIdx)).map((m) => m.originalIdx))
    : selectedSet;

  let atomicGroupsIntact = true;
  const groups = atomicGroups.map((grp) => {
    const firstIdx = grp.memberIndices[0];
    const refSt = states[firstIdx];
    const refOm = omittedTyped ? Boolean(omittedTyped[firstIdx]) : false;
    const stateHomomorphic = grp.memberIndices.every(
      (idx) => states[idx] === refSt && Boolean(omittedTyped ? omittedTyped[idx] : false) === refOm,
    );
    const deliveryConsistent = refSt === 1
      ? grp.memberIndices.every((idx) => selectedSet.has(idx) && deliveredFullSet.has(idx))
      : grp.memberIndices.every((idx) => !selectedSet.has(idx) && !deliveredFullSet.has(idx));
    const intact = stateHomomorphic && deliveryConsistent;
    if (!intact) atomicGroupsIntact = false;
    return {
      groupId: grp.groupId,
      memberIndices: grp.memberIndices.slice(),
      isHard: grp.isHard,
      state: refSt,
      omitted: refOm,
      intact,
    };
  });

  return {
    count: groups.length,
    intact: atomicGroupsIntact,
    groups,
  };
}

function remapNumericIndexRef(ref, oldToNew) {
  if (typeof ref === 'number' && Number.isInteger(ref)) {
    return oldToNew.has(ref) ? oldToNew.get(ref) : undefined;
  }
  return ref;
}

function remapCouplingsList(rawCouplings, oldToNew) {
  if (!Array.isArray(rawCouplings) || rawCouplings.length === 0) return [];
  const out = [];
  for (let i = 0; i < rawCouplings.length; i += 1) {
    const e = rawCouplings[i];
    if (!e || typeof e !== 'object') continue;
    const rawU = e.uIdx !== undefined ? e.uIdx : e.fromIdx;
    const rawV = e.vIdx !== undefined ? e.vIdx : e.toIdx;
    if (!Number.isInteger(rawU) || !Number.isInteger(rawV)) continue;
    const newU = oldToNew.get(rawU);
    const newV = oldToNew.get(rawV);
    if (newU === undefined || newV === undefined || newU === newV) continue;
    const next = { ...e, uIdx: newU, vIdx: newV };
    if ('fromIdx' in next) next.fromIdx = newU;
    if ('toIdx' in next) next.toIdx = newV;
    out.push(next);
  }
  return out;
}

function pickFirstNonNullishKey(obj, keys) {
  for (let i = 0; i < keys.length; i += 1) {
    const k = keys[i];
    if (obj[k] !== undefined && obj[k] !== null) return k;
  }
  return null;
}

function remapPairCouplingsList(rawPairs, oldToNew) {
  if (!Array.isArray(rawPairs) || rawPairs.length === 0) return rawPairs;
  const out = [];
  for (let i = 0; i < rawPairs.length; i += 1) {
    const p = rawPairs[i];
    if (!p || typeof p !== 'object') continue;
    const uKey = pickFirstNonNullishKey(p, ['uIdx', 'fromIdx', 'uId', 'u']);
    const vKey = pickFirstNonNullishKey(p, ['vIdx', 'toIdx', 'vId', 'v']);
    if (!uKey || !vKey) continue;
    const next = { ...p };
    if (typeof p[uKey] === 'number' && Number.isInteger(p[uKey])) {
      const mapped = oldToNew.get(p[uKey]);
      if (mapped === undefined) continue;
      next[uKey] = mapped;
    }
    if (typeof p[vKey] === 'number' && Number.isInteger(p[vKey])) {
      const mapped = oldToNew.get(p[vKey]);
      if (mapped === undefined) continue;
      next[vKey] = mapped;
    }
    if (typeof next[uKey] === 'number' && typeof next[vKey] === 'number' && next[uKey] === next[vKey]) {
      continue;
    }
    out.push(next);
  }
  return out;
}

function remapAtomicGroupsList(rawGroups, oldToNew) {
  if (!Array.isArray(rawGroups) || rawGroups.length === 0) return rawGroups;
  const out = [];
  for (let i = 0; i < rawGroups.length; i += 1) {
    const g = rawGroups[i];
    if (Array.isArray(g)) {
      const remapped = [];
      for (const m of g) {
        const mapped = remapNumericIndexRef(m, oldToNew);
        if (mapped !== undefined) remapped.push(mapped);
      }
      if (remapped.length >= 2) out.push(remapped);
      continue;
    }
    if (!g || typeof g !== 'object') continue;
    const next = { ...g };
    for (const field of ['memberIndices', 'members', 'memberIds']) {
      if (Array.isArray(g[field])) {
        const remapped = [];
        for (const m of g[field]) {
          const mapped = remapNumericIndexRef(m, oldToNew);
          if (mapped !== undefined) remapped.push(mapped);
        }
        next[field] = remapped;
      }
    }
    out.push(next);
  }
  return out;
}

/**
 * Filter context packing candidates via Theorem 5 transitive derivation lineage gate.
 * When `lineageRecords` is omitted (undefined/null), all candidates pass unchanged.
 * When `lineageRecords` is provided, every candidate is checked using its `lineageKey`
 * (or string `id` if `lineageKey` is absent); any non-`ok` result is placed in `rejected`
 * and never enters the packer's candidate pool.
 */
export function filterCandidatesByLineage(candidates, { lineageRecords, lineageOpts } = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  if (lineageRecords === undefined || lineageRecords === null) {
    return {
      accepted: list.slice(),
      rejected: [],
      acceptedIndices: list.map((_, i) => i),
      oldToNew: new Map(list.map((_, i) => [i, i])),
    };
  }
  const accepted = [];
  const rejected = [];
  const acceptedIndices = [];
  const oldToNew = new Map();
  const baseOpts = (lineageOpts && typeof lineageOpts === 'object') ? lineageOpts : {};
  const effectiveOpts = { enabled: true, ...baseOpts };

  for (let i = 0; i < list.length; i += 1) {
    const cand = list[i];
    const hasExplicitKey = Boolean(
      cand
      && typeof cand === 'object'
      && Object.prototype.hasOwnProperty.call(cand, 'lineageKey')
      && cand.lineageKey !== undefined
      && cand.lineageKey !== null,
    );
    const key = hasExplicitKey
      ? cand.lineageKey
      : (cand && typeof cand === 'object' && cand.id !== undefined && cand.id !== null ? String(cand.id) : '');
    const check = verifyDerivationLineage(lineageRecords, key, effectiveOpts);
    if (check.status === 'ok') {
      oldToNew.set(i, accepted.length);
      accepted.push(cand);
      acceptedIndices.push(i);
    } else {
      rejected.push({
        originalIdx: i,
        id: cand?.id ?? `cand-${i}`,
        ptr: cand?.ptr ?? null,
        lineageKey: typeof key === 'string' ? key : String(key ?? ''),
        status: check.status,
        pending: check.pending,
        grantsPermission: check.grantsPermission,
      });
    }
  }

  return { accepted, rejected, acceptedIndices, oldToNew };
}

/**
 * Pack context candidates into tri-state memory slots {-1, 0, +1} under the A4 unified cost model.
 *
 * Supports `mode: 'dsb' | 'greedy' | 'knapsack-density'`, plus optional v4.3
 * `opts.atomicGroups` (homomorphic all-or-nothing group selection),
 * `opts.pairCouplings` (marginal pair bonuses from `buildEvidenceBundles`), and
 * optional v4.5.2 `opts.lineageRecords` / `opts.lineageOpts` (Theorem 5 pre-pack gate).
 * Returns `{ ok: false, code: 'INFEASIBLE_HARD_BUDGET' }` if `envelopeTokens + sum(hard fullCost) > budget`
 * (NEVER silently drops hard constraints or splits hard atomic groups).
 */
export function packContextWithDsb(candidates, couplings = [], opts = {}) {
  const t0 = performance.now();
  const rawList = Array.isArray(candidates) ? candidates : [];
  const hasLineageGate = opts.lineageRecords !== undefined && opts.lineageRecords !== null;
  let list = rawList;
  let activeCouplings = couplings;
  let activePairCouplings = opts.pairCouplings;
  let activeAtomicGroups = opts.atomicGroups;
  let lineageRejected = null;

  if (hasLineageGate) {
    const filtered = filterCandidatesByLineage(rawList, {
      lineageRecords: opts.lineageRecords,
      lineageOpts: opts.lineageOpts,
    });
    list = filtered.accepted;
    lineageRejected = filtered.rejected;
    activeCouplings = remapCouplingsList(couplings, filtered.oldToNew);
    activePairCouplings = remapPairCouplingsList(opts.pairCouplings, filtered.oldToNew);
    activeAtomicGroups = remapAtomicGroupsList(opts.atomicGroups, filtered.oldToNew);
  }
  const n = list.length;

  const rawMode = String(opts.mode || DEFAULT_DSB_PACKER_OPTS.mode).toLowerCase();
  const mode = (rawMode === 'greedy' || rawMode === 'knapsack-density' || rawMode === 'dsb')
    ? rawMode
    : 'dsb';
  const budget = Math.max(0, Math.floor(Number.isFinite(Number(opts.budget)) ? Number(opts.budget) : DEFAULT_DSB_PACKER_OPTS.budget));
  const envelopeTokens = Math.max(0, Math.round(Number(opts.envelopeTokens) || 0));

  const effectiveCouplings = mergeCouplingsWithPairCouplings(list, activeCouplings, activePairCouplings);
  const graph = buildCouplingGraph(n, effectiveCouplings);

  if (n === 0) {
    const feasible = envelopeTokens <= budget;
    return {
      ok: feasible,
      ...(feasible ? {} : { code: INFEASIBLE_HARD_BUDGET, infeasible: true }),
      mode,
      states: [],
      selected: [],
      foldedPointers: [],
      omittedPointers: [],
      counterfactuals: [],
      ...(hasLineageGate ? { lineageRejected } : {}),
      usedTokens: envelopeTokens,
      envelopeTokens,
      budget,
      objectiveValue: 0,
      rawDsbObjectiveValue: 0,
      usedGreedyFallback: false,
      metrics: {
        linearValue: 0,
        warningValue: 0,
        positiveCouplingValue: 0,
        negativeCouplingPenalty: 0,
        envelopeTokens,
        fullTokens: 0,
        warningTokens: 0,
        pointerTokens: 0,
        fullCount: 0,
        foldedCount: 0,
        omittedCount: 0,
        warningCount: 0,
        hardConstraintCount: 0,
        hardConstraintKept: 0,
        positivePairsTotal: 0,
        positivePairsKept: 0,
        negativePairsTotal: 0,
        negativePairsTriggered: 0,
        ...(hasLineageGate ? { lineageRejectedCount: lineageRejected.length } : {}),
        budgetCompliant: feasible,
        infeasibleHardBudget: !feasible,
        steps: 0,
        elapsedMs: performance.now() - t0,
      },
    };
  }

  const sc = ensureDsbScratch(n);
  const scores = sc.scores;
  const fullCosts = sc.fullCosts;
  const warnCosts = sc.warnCosts;
  const ptrCosts = sc.ptrCosts;
  const warnVals = sc.warnVals;
  const hardFlags = sc.hardFlags;
  const conflictFlags = sc.conflictFlags;
  const supersededFlags = sc.supersededFlags;
  hardFlags.fill(0, 0, n);
  conflictFlags.fill(0, 0, n);
  supersededFlags.fill(0, 0, n);

  let hardConstraintCount = 0;
  let hardConstraintTokens = 0;

  for (let i = 0; i < n; i++) {
    const c = list[i] || {};
    const scVal = Math.max(0, Number(c.score) || 0);
    scores[i] = scVal;
    let computedFullCost = Math.max(1, Math.round(Number(c.tokenCost) || 1));
    // P0-5 / A4 defense: when candidate carries actual body text + ptr, never under-count serialized `[ptr] text`
    if (typeof c.text === 'string' && c.text.trim().length > 0) {
      const rendered = c.ptr ? `[${String(c.ptr).trim()}] ${c.text.trim()}` : c.text.trim();
      const renderedEst = Math.max(1, approximateTextTokens(rendered));
      if (renderedEst > computedFullCost) computedFullCost = renderedEst;
    }
    fullCosts[i] = computedFullCost;
    warnCosts[i] = estimateWarningTokens(c, opts);
    ptrCosts[i] = estimatePointerTokens(c, opts);
    const hasConf = hasConflictEvidence(c);
    conflictFlags[i] = hasConf ? 1 : 0;
    warnVals[i] = hasConf ? warningBaseValue(scVal, opts) : 0;
    supersededFlags[i] = (c.isSuperseded === true || c.superseded === true) ? 1 : 0;
    if (c.isHardConstraint === true) {
      hardFlags[i] = 1;
      hardConstraintCount += 1;
      hardConstraintTokens += fullCosts[i];
    }
  }

  const atomicGroups = normalizeAtomicGroups(list, activeAtomicGroups, hardFlags);
  if (atomicGroups.length > 0) {
    // Hard atomic groups lock all their members together before hard-budget feasibility verification
    for (const grp of atomicGroups) {
      if (!grp.isHard) continue;
      for (const idx of grp.memberIndices) {
        if (!hardFlags[idx]) {
          hardFlags[idx] = 1;
          hardConstraintCount += 1;
          hardConstraintTokens += fullCosts[idx];
        }
      }
    }
  }

  // A4 invariant #3: Hard constraints (and hard atomic groups) are locked first; if minimum feasible
  // hard cost exceeds budget, explicitly return INFEASIBLE_HARD_BUDGET and NEVER silently drop or split.
  const minHardRequiredTokens = envelopeTokens + hardConstraintTokens;
  if (minHardRequiredTokens > budget) {
    const states = new Array(n);
    const selected = [];
    for (let i = 0; i < n; i++) {
      const c = list[i] || {};
      if (hardFlags[i]) {
        states[i] = 1;
        selected.push({
          originalIdx: i,
          id: c.id ?? `cand-${i}`,
          ptr: c.ptr ?? null,
          score: Number(c.score) || 0,
          tokenCost: fullCosts[i],
          isHardConstraint: true,
          state: 1,
        });
      } else {
        states[i] = 0;
      }
    }
    return {
      ok: false,
      code: INFEASIBLE_HARD_BUDGET,
      infeasible: true,
      mode,
      states,
      selected,
      foldedPointers: [],
      omittedPointers: [],
      counterfactuals: [],
      ...(hasLineageGate ? { lineageRejected } : {}),
      usedTokens: minHardRequiredTokens,
      minRequiredTokens: minHardRequiredTokens,
      hardConstraintTokens,
      envelopeTokens,
      budget,
      objectiveValue: 0,
      rawDsbObjectiveValue: 0,
      usedGreedyFallback: false,
      metrics: {
        linearValue: 0,
        warningValue: 0,
        positiveCouplingValue: 0,
        negativeCouplingPenalty: 0,
        envelopeTokens,
        fullTokens: hardConstraintTokens,
        warningTokens: 0,
        pointerTokens: 0,
        fullCount: hardConstraintCount,
        foldedCount: 0,
        omittedCount: n - hardConstraintCount,
        warningCount: 0,
        hardConstraintCount,
        hardConstraintKept: hardConstraintCount,
        positivePairsTotal: 0,
        positivePairsKept: 0,
        negativePairsTotal: 0,
        negativePairsTriggered: 0,
        ...(hasLineageGate ? { lineageRejectedCount: lineageRejected.length } : {}),
        budgetCompliant: false,
        infeasibleHardBudget: true,
        steps: 0,
        elapsedMs: performance.now() - t0,
      },
    };
  }

  let statesTyped;
  let omittedTyped;
  let steps = 0;
  let rawDsbObjectiveValue = null;
  let usedGreedyFallback = false;

  if (mode === 'greedy' || mode === 'knapsack-density') {
    const bRes = runBaselinePacker(mode, n, scores, fullCosts, ptrCosts, hardFlags, envelopeTokens, budget);
    statesTyped = bRes.states;
    omittedTyped = bRes.omitted;
    if (atomicGroups.length > 0) {
      const lockCopy = new Uint8Array(hardFlags);
      enforceAtomicGroupsHomomorphism(
        n, statesTyped, omittedTyped, lockCopy, scores, fullCosts, warnCosts, ptrCosts, graph, atomicGroups, envelopeTokens, budget
      );
    }
  } else {
    const dRes = runDsbPacker(
      n,
      scores,
      fullCosts,
      warnCosts,
      ptrCosts,
      warnVals,
      hardFlags,
      conflictFlags,
      supersededFlags,
      graph,
      envelopeTokens,
      budget,
      opts
    );
    statesTyped = dRes.states;
    omittedTyped = dRes.omitted;
    steps = dRes.steps;

    if (atomicGroups.length > 0) {
      const lockCopy = new Uint8Array(hardFlags);
      enforceAtomicGroupsHomomorphism(
        n, statesTyped, omittedTyped, lockCopy, scores, fullCosts, warnCosts, ptrCosts, graph, atomicGroups, envelopeTokens, budget
      );
    }

    const rawEval = evaluatePackingObjective(list, effectiveCouplings, statesTyped, {
      ...opts,
      envelopeTokens,
      _graph: graph,
      _omittedFlags: omittedTyped,
    });
    rawDsbObjectiveValue = rawEval.objectiveValue;

    // A4 spec patch: optional greedy-feasible fallback safety net (transparently reported via rawDsbObjectiveValue & usedGreedyFallback)
    if (opts.greedyFallback !== false) {
      const gRes = runBaselinePacker('greedy', n, scores, fullCosts, ptrCosts, hardFlags, envelopeTokens, budget);
      if (atomicGroups.length > 0) {
        const lockCopy = new Uint8Array(hardFlags);
        enforceAtomicGroupsHomomorphism(
          n, gRes.states, gRes.omitted, lockCopy, scores, fullCosts, warnCosts, ptrCosts, graph, atomicGroups, envelopeTokens, budget
        );
      }
      const gEval = evaluatePackingObjective(list, effectiveCouplings, gRes.states, {
        ...opts,
        envelopeTokens,
        _graph: graph,
        _omittedFlags: gRes.omitted,
      });
      if (gEval.usedTokens <= budget && gEval.objectiveValue > rawEval.objectiveValue + 1e-9) {
        statesTyped = gRes.states;
        omittedTyped = gRes.omitted;
        usedGreedyFallback = true;
      }
    }
  }

  // P1-09: Post-serialization budget reconciliation with atomic-group-synchronized eviction.
  // When candidates carry real serialized text (or caller requests serialized budget verification),
  // measure the actual joined materialItems payload; if it exceeds budget, evict/downgrade any affected
  // atomicGroup WHOLE (never splitting a group), then rebuild selected / materialItems / atomicGroupReport.
  const hasSerializedText = list.some(
    (c) => (typeof c?.renderedFullText === 'string' && c.renderedFullText.length > 0)
      || (typeof c?.text === 'string' && c.text.trim().length > 0),
  );
  const runSerializedCheck = opts.verifySerializedBudget === true
    || typeof opts.tokenEstimator === 'function'
    || typeof opts.estimateTokensFn === 'function'
    || (opts.verifySerializedBudget !== false && hasSerializedText);

  const customEstimator = typeof opts.tokenEstimator === 'function'
    ? opts.tokenEstimator
    : (typeof opts.estimateTokensFn === 'function' ? opts.estimateTokensFn : null);
  const measureSerialized = (items) => {
    if (!items || items.length === 0) return envelopeTokens;
    const joined = items.map((x) => x.text).join('\n\n');
    if (customEstimator) {
      return Math.max(0, Math.round(Number(customEstimator(joined)) || 0)) + envelopeTokens;
    }
    return Math.max(approximateTextTokens(joined), estimateSegmentedTokens(joined)) + envelopeTokens;
  };

  let serializedEvictedCount = 0;
  let serializedTokens = null;
  let materialItems = null;

  if (runSerializedCheck) {
    const memberToGroup = new Map();
    for (const grp of atomicGroups) {
      for (const idx of grp.memberIndices) memberToGroup.set(idx, grp);
    }

    materialItems = buildSerializedMaterialItemsFromStates(list, statesTyped, omittedTyped, hardFlags);
    serializedTokens = measureSerialized(materialItems);

    while (serializedTokens > budget) {
      let changed = false;

      // Phase A: Drop lowest-score non-hard folded pointers (whole atomicGroup if grouped)
      let pointerUnit = null;
      let pointerScore = Infinity;
      const seenPtrGrp = new Set();
      for (let i = 0; i < n; i += 1) {
        if (statesTyped[i] !== 0 || (omittedTyped && omittedTyped[i])) continue;
        const grp = memberToGroup.get(i);
        if (grp) {
          if (grp.isHard || seenPtrGrp.has(grp.groupId)) continue;
          seenPtrGrp.add(grp.groupId);
          let sSum = 0;
          for (const m of grp.memberIndices) sSum += scores[m];
          const avgS = sSum / grp.memberIndices.length;
          if (avgS < pointerScore) {
            pointerScore = avgS;
            pointerUnit = grp.memberIndices;
          }
        } else if (!hardFlags[i]) {
          if (scores[i] < pointerScore) {
            pointerScore = scores[i];
            pointerUnit = [i];
          }
        }
      }
      if (pointerUnit) {
        for (const idx of pointerUnit) {
          if (omittedTyped) omittedTyped[idx] = 1;
        }
        serializedEvictedCount += pointerUnit.length;
        changed = true;
      }

      // Phase B: Drop lowest-score non-hard counterfactuals (whole atomicGroup if grouped)
      if (!changed) {
        let warnUnit = null;
        let warnScore = Infinity;
        const seenWarnGrp = new Set();
        for (let i = 0; i < n; i += 1) {
          if (statesTyped[i] !== -1 || hardFlags[i]) continue;
          const grp = memberToGroup.get(i);
          if (grp) {
            if (grp.isHard || seenWarnGrp.has(grp.groupId)) continue;
            seenWarnGrp.add(grp.groupId);
            let sSum = 0;
            for (const m of grp.memberIndices) sSum += scores[m];
            const avgS = sSum / grp.memberIndices.length;
            if (avgS < warnScore) {
              warnScore = avgS;
              warnUnit = grp.memberIndices;
            }
          } else if (scores[i] < warnScore) {
            warnScore = scores[i];
            warnUnit = [i];
          }
        }
        if (warnUnit) {
          for (const idx of warnUnit) {
            statesTyped[idx] = 0;
            if (omittedTyped) omittedTyped[idx] = 1;
          }
          serializedEvictedCount += warnUnit.length;
          changed = true;
        }
      }

      // Phase C: Evict lowest-value non-hard full (+1) unit — WHOLE atomicGroup synchronously if member belongs to one
      if (!changed) {
        let fullUnit = null;
        let fullRatio = Infinity;
        const seenFullGrp = new Set();
        for (let i = 0; i < n; i += 1) {
          if (statesTyped[i] !== 1 || hardFlags[i]) continue;
          const grp = memberToGroup.get(i);
          if (grp) {
            if (grp.isHard || seenFullGrp.has(grp.groupId)) continue;
            seenFullGrp.add(grp.groupId);
            let uScore = 0;
            let uCost = 0;
            for (const m of grp.memberIndices) {
              uScore += scores[m];
              uCost += fullCosts[m];
            }
            const r = uScore / Math.max(1, uCost);
            if (r < fullRatio) {
              fullRatio = r;
              fullUnit = grp.memberIndices;
            }
          } else {
            const r = scores[i] / Math.max(1, fullCosts[i]);
            if (r < fullRatio) {
              fullRatio = r;
              fullUnit = [i];
            }
          }
        }
        if (fullUnit) {
          for (const idx of fullUnit) {
            statesTyped[idx] = 0;
            if (omittedTyped) omittedTyped[idx] = 1;
          }
          serializedEvictedCount += fullUnit.length;
          changed = true;
        }
      }

      if (!changed) break;
      materialItems = buildSerializedMaterialItemsFromStates(list, statesTyped, omittedTyped, hardFlags);
      serializedTokens = measureSerialized(materialItems);
    }

    if (serializedTokens > budget) {
      const failStates = Array.from(statesTyped, (x) => x | 0);
      const failSelected = [];
      for (let i = 0; i < n; i += 1) {
        if (failStates[i] === 1) {
          const c = list[i] || {};
          failSelected.push({
            originalIdx: i,
            id: c.id ?? `cand-${i}`,
            ptr: c.ptr ?? null,
            score: Number(c.score) || 0,
            tokenCost: fullCosts[i],
            isHardConstraint: Boolean(hardFlags[i]),
            state: 1,
          });
        }
      }
      const failReport = buildAtomicGroupReport(atomicGroups, failStates, omittedTyped, failSelected, materialItems);
      return {
        ok: false,
        code: INFEASIBLE_HARD_BUDGET,
        infeasible: true,
        mode,
        states: failStates,
        selected: failSelected,
        foldedPointers: [],
        omittedPointers: [],
        counterfactuals: [],
        materialItems: [],
        ...(atomicGroups.length > 0 ? { atomicGroupStates: failReport.groups, atomicGroupReport: failReport } : {}),
        ...(hasLineageGate ? { lineageRejected } : {}),
        usedTokens: serializedTokens,
        serializedTokens,
        minRequiredTokens: serializedTokens,
        hardConstraintTokens,
        envelopeTokens,
        budget,
        objectiveValue: 0,
        rawDsbObjectiveValue: rawDsbObjectiveValue ?? 0,
        usedGreedyFallback,
        metrics: {
          linearValue: 0,
          warningValue: 0,
          positiveCouplingValue: 0,
          negativeCouplingPenalty: 0,
          envelopeTokens,
          fullTokens: hardConstraintTokens,
          warningTokens: 0,
          pointerTokens: 0,
          fullCount: hardConstraintCount,
          foldedCount: 0,
          omittedCount: n - hardConstraintCount,
          warningCount: 0,
          hardConstraintCount,
          hardConstraintKept: hardConstraintCount,
          positivePairsTotal: 0,
          positivePairsKept: 0,
          negativePairsTotal: 0,
          negativePairsTriggered: 0,
          ...(atomicGroups.length > 0 ? { atomicGroupCount: atomicGroups.length, atomicGroupsIntact: failReport.intact } : {}),
          ...(hasLineageGate ? { lineageRejectedCount: lineageRejected.length } : {}),
          serializedEvictedCount,
          budgetCompliant: false,
          infeasibleHardBudget: true,
          steps,
          elapsedMs: performance.now() - t0,
        },
      };
    }
  }

  const evalRes = evaluatePackingObjective(list, effectiveCouplings, statesTyped, {
    ...opts,
    envelopeTokens,
    _graph: graph,
    _omittedFlags: omittedTyped,
  });
  if (rawDsbObjectiveValue === null) {
    rawDsbObjectiveValue = evalRes.objectiveValue;
  }

  const states = new Array(n);
  const selected = [];
  const foldedPointers = [];
  const omittedPointers = [];
  const counterfactuals = [];
  let hardConstraintKept = 0;

  for (let i = 0; i < n; i++) {
    const c = list[i] || {};
    const st = statesTyped[i] | 0;
    states[i] = st;
    if (hardFlags[i] && st === 1) hardConstraintKept += 1;

    if (st === 1) {
      selected.push({
        originalIdx: i,
        id: c.id ?? `cand-${i}`,
        ptr: c.ptr ?? null,
        score: Number(c.score) || 0,
        tokenCost: fullCosts[i],
        isHardConstraint: Boolean(hardFlags[i]),
        state: 1,
      });
    } else if (st === -1) {
      counterfactuals.push({
        originalIdx: i,
        id: c.id ?? `cand-${i}`,
        ptr: c.ptr ?? null,
        score: Number(c.score) || 0,
        tokenCost: warnCosts[i],
        warningLine: formatCounterfactualWarning(c),
        state: -1,
      });
    } else if (omittedTyped && omittedTyped[i]) {
      omittedPointers.push({
        originalIdx: i,
        id: c.id ?? `cand-${i}`,
        ptr: c.ptr ?? null,
        pointerRef: formatFoldedPointer(c),
        tokenCost: 0,
        state: 0,
        omitted: true,
      });
    } else {
      foldedPointers.push({
        originalIdx: i,
        id: c.id ?? `cand-${i}`,
        ptr: c.ptr ?? null,
        pointerRef: formatFoldedPointer(c),
        tokenCost: ptrCosts[i],
        score: Number(c.score) || 0,
        state: 0,
      });
    }
  }

  const elapsedMs = performance.now() - t0;
  const atomicGroupReport = buildAtomicGroupReport(atomicGroups, states, omittedTyped, selected, materialItems);
  const atomicGroupStates = atomicGroupReport.groups;
  const atomicGroupsIntact = atomicGroupReport.intact;
  const finalUsedTokens = serializedTokens !== null
    ? Math.max(evalRes.usedTokens, serializedTokens)
    : evalRes.usedTokens;

  return {
    ok: true,
    mode,
    states,
    selected,
    foldedPointers,
    omittedPointers,
    counterfactuals,
    ...(materialItems !== null ? { materialItems } : {}),
    ...(atomicGroups.length > 0 ? { atomicGroupStates, atomicGroupReport } : {}),
    ...(hasLineageGate ? { lineageRejected } : {}),
    usedTokens: finalUsedTokens,
    ...(serializedTokens !== null ? { serializedTokens } : {}),
    envelopeTokens,
    budget,
    objectiveValue: evalRes.objectiveValue,
    rawDsbObjectiveValue,
    usedGreedyFallback,
    metrics: {
      linearValue: evalRes.linearValue,
      warningValue: evalRes.warningValue,
      positiveCouplingValue: evalRes.positiveCouplingValue,
      negativeCouplingPenalty: evalRes.negativeCouplingPenalty,
      envelopeTokens: evalRes.envelopeTokens,
      fullTokens: evalRes.fullTokens,
      warningTokens: evalRes.warningTokens,
      pointerTokens: evalRes.pointerTokens,
      fullCount: evalRes.fullCount,
      foldedCount: evalRes.foldedCount,
      omittedCount: evalRes.omittedCount,
      warningCount: evalRes.warningCount,
      hardConstraintCount,
      hardConstraintKept,
      positivePairsTotal: evalRes.positivePairsTotal,
      positivePairsKept: evalRes.positivePairsKept,
      negativePairsTotal: evalRes.negativePairsTotal,
      negativePairsTriggered: evalRes.negativePairsTriggered,
      ...(atomicGroups.length > 0 ? { atomicGroupCount: atomicGroups.length, atomicGroupsIntact } : {}),
      ...(hasLineageGate ? { lineageRejectedCount: lineageRejected.length } : {}),
      ...(runSerializedCheck ? { serializedEvictedCount } : {}),
      budgetCompliant: finalUsedTokens <= budget,
      infeasibleHardBudget: false,
      steps,
      elapsedMs,
    },
  };
}

export { packContextWithDsb as packWithDsb };
