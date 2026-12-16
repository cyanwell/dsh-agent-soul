/**
 * Deterministic, dependency-free math primitives for ECHO retrieval.
 *
 * The module is deliberately side-effect free. Callers own any coefficient
 * reuse by passing a plan returned from precomputeChebyshevHeatCoefficients.
 *
 * v4.3 modular boundary:
 *   - Low-level ternary encoding, soft-whitening, positive-edge Chebyshev heat
 *     kernel, and PAC-Bayes paired bounds live here.
 *   - High-level relational kernel / non-backtracking BP / marginal bundle
 *     selection live in `echo-relational-operator.mjs` and are delegated cleanly.
 */

import {
  directionalSoftGate,
  runEchoRelationalOperator,
  buildEvidenceBundles,
} from './echo-relational-operator.mjs';

export { directionalSoftGate };

const EPSILON = 1e-12;
const MAX_SIMPLEX_DIMENSION = 8;
/** Three-step contraction example constant: 0.21^3 / (1 - 0.21) = 0.01172278... -> 0.0117 */
export const THREE_STEP_CONTRACTION_EXAMPLE_BOUND = 0.0117;

function requireArrayLike(values, name = 'values') {
  if (!values || !Number.isSafeInteger(values.length) || values.length < 0) {
    throw new TypeError(`${name} must be an array-like value`);
  }
  return values;
}

function clamp(value, low, high) {
  return Math.max(low, Math.min(high, value));
}

function popcount32(value) {
  let x = value >>> 0;
  x -= (x >>> 1) & 0x55555555;
  x = (x & 0x33333333) + ((x >>> 2) & 0x33333333);
  x = (x + (x >>> 4)) & 0x0f0f0f0f;
  x += x >>> 8;
  x += x >>> 16;
  return x & 0x3f;
}

function encodeTritsToPlanes(trits) {
  const wordCount = Math.ceil(trits.length / 32);
  const posPlane = new Uint32Array(wordCount);
  const negPlane = new Uint32Array(wordCount);
  for (let index = 0; index < trits.length; index += 1) {
    const trit = Number(trits[index]);
    if (trit !== -1 && trit !== 0 && trit !== 1) {
      throw new RangeError(`invalid trit at index ${index}`);
    }
    const mask = (1 << (index & 31)) >>> 0;
    const word = index >>> 5;
    if (trit === 1) posPlane[word] |= mask;
    else if (trit === -1) negPlane[word] |= mask;
  }
  return { length: trits.length, posPlane, negPlane };
}

/**
 * Quantize a finite vector to {-1, 0, +1} and return both forms used by ECHO.
 * With no deadzone, an adaptive threshold at 25% of the clipped peak is used.
 */
export function quantizeToBalancedTernary(vec, { deadzone, adaptiveFraction = 0.25 } = {}) {
  requireArrayLike(vec, 'vec');
  if (!Number.isFinite(adaptiveFraction) || adaptiveFraction < 0 || adaptiveFraction >= 1) {
    throw new RangeError('adaptiveFraction must be in [0, 1)');
  }

  const clipped = new Float32Array(vec.length);
  let peak = 0;
  for (let index = 0; index < vec.length; index += 1) {
    const value = Number(vec[index]);
    if (!Number.isFinite(value)) throw new RangeError(`non-finite vector value at index ${index}`);
    const normalized = clamp(value, -1, 1);
    clipped[index] = normalized;
    peak = Math.max(peak, Math.abs(normalized));
  }

  const threshold = deadzone === undefined ? peak * adaptiveFraction : Number(deadzone);
  if (!Number.isFinite(threshold) || threshold < 0 || threshold >= 1) {
    throw new RangeError('deadzone must be finite and in [0, 1)');
  }

  const trits = new Int8Array(vec.length);
  for (let index = 0; index < clipped.length; index += 1) {
    const value = clipped[index];
    trits[index] = value > threshold ? 1 : (value < -threshold ? -1 : 0);
  }
  return { ...encodeTritsToPlanes(trits), trits, deadzone: threshold };
}

/** Encode a ternary vector into five trits per byte using base three. */
export function encodeTernaryBase3(values) {
  const trits = values?.trits ?? values;
  requireArrayLike(trits);
  const bytes = new Uint8Array(Math.ceil(trits.length / 5));
  for (let index = 0; index < trits.length; index += 1) {
    const trit = Number(trits[index]);
    if (trit !== -1 && trit !== 0 && trit !== 1) {
      throw new RangeError(`invalid trit at index ${index}`);
    }
    bytes[Math.floor(index / 5)] += (trit + 1) * (3 ** (index % 5));
  }
  return { length: trits.length, bytes };
}

/** Decode the compact representation returned by encodeTernaryBase3. */
export function decodeTernaryBase3(encoded) {
  if (!encoded || !Number.isSafeInteger(encoded.length) || encoded.length < 0) {
    throw new TypeError('encoded value must include a non-negative length');
  }
  if (!(encoded.bytes instanceof Uint8Array) || encoded.bytes.length !== Math.ceil(encoded.length / 5)) {
    throw new RangeError('base-3 byte length does not match trit length');
  }
  const values = new Int8Array(encoded.length);
  for (let index = 0; index < encoded.length; index += 1) {
    const byte = encoded.bytes[Math.floor(index / 5)];
    if (byte >= 243) throw new RangeError('base-3 byte is outside the five-trit code space');
    values[index] = Math.floor(byte / (3 ** (index % 5))) % 3 - 1;
  }
  return values;
}

/** Pack an already quantized vector into two disjoint Uint32 bit planes. */
export function encodeTernaryBitPlanes(values) {
  const trits = values?.trits ?? values;
  requireArrayLike(trits);
  return encodeTritsToPlanes(trits);
}

/** Exact discrete trit dot product using word-level bit operations only. */
export function ternaryBitPlaneDot(aPos, aNeg, bPos, bNeg) {
  // Also accept two plane objects, which is convenient for stored corpus rows.
  if (arguments.length === 2 && aPos && aNeg) {
    const left = aPos;
    const right = aNeg;
    aPos = left.posPlane;
    aNeg = left.negPlane;
    bPos = right.posPlane;
    bNeg = right.negPlane;
  }
  if (!(aPos instanceof Uint32Array) || !(aNeg instanceof Uint32Array)
    || !(bPos instanceof Uint32Array) || !(bNeg instanceof Uint32Array)) {
    throw new TypeError('bit planes must be Uint32Array values');
  }
  const words = aPos.length;
  if (aNeg.length !== words || bPos.length !== words || bNeg.length !== words) {
    throw new RangeError('bit planes must have the same word length');
  }
  let score = 0;
  for (let word = 0; word < words; word += 1) {
    const same = (aPos[word] & bPos[word]) | (aNeg[word] & bNeg[word]);
    const opposite = (aPos[word] & bNeg[word]) | (aNeg[word] & bPos[word]);
    score += popcount32(same) - popcount32(opposite);
  }
  return score;
}

function planeObject(value) {
  if (!value || !(value.posPlane instanceof Uint32Array) || !(value.negPlane instanceof Uint32Array)) {
    throw new TypeError('each corpus row must have posPlane and negPlane Uint32Array fields');
  }
  return value;
}

function betterTopK(left, right) {
  return left.score > right.score || (left.score === right.score && left.index < right.index);
}

function worseTopK(left, right) {
  return left.score < right.score || (left.score === right.score && left.index > right.index);
}

function heapSiftUp(heap, index) {
  while (index > 0) {
    const parent = Math.floor((index - 1) / 2);
    if (!worseTopK(heap[index], heap[parent])) break;
    [heap[index], heap[parent]] = [heap[parent], heap[index]];
    index = parent;
  }
}

function heapSiftDown(heap, index) {
  while (true) {
    const left = index * 2 + 1;
    const right = left + 1;
    let worst = index;
    if (left < heap.length && worseTopK(heap[left], heap[worst])) worst = left;
    if (right < heap.length && worseTopK(heap[right], heap[worst])) worst = right;
    if (worst === index) break;
    [heap[index], heap[worst]] = [heap[worst], heap[index]];
    index = worst;
  }
}

/**
 * Return the best K corpus rows in stable score order. The corpus scan uses a
 * fixed-capacity worst-first heap, O(N log K), with O(K) result storage.
 */
export function ternaryBatchTopK(queryPlanes, corpusPlanes, k) {
  planeObject(queryPlanes);
  if (!Array.isArray(corpusPlanes)) throw new TypeError('corpusPlanes must be an array');
  if (!Number.isSafeInteger(k) || k < 0) throw new RangeError('k must be a non-negative integer');
  const limit = Math.min(k, corpusPlanes.length);
  if (limit === 0) return [];
  const heap = [];
  for (let index = 0; index < corpusPlanes.length; index += 1) {
    const candidate = planeObject(corpusPlanes[index]);
    if (queryPlanes.length !== undefined && candidate.length !== undefined
      && queryPlanes.length !== candidate.length) {
      throw new RangeError(`corpus row ${index} has a different trit length`);
    }
    const row = {
      index,
      score: ternaryBitPlaneDot(queryPlanes.posPlane, queryPlanes.negPlane, candidate.posPlane, candidate.negPlane),
    };
    if (heap.length < limit) {
      heap.push(row);
      heapSiftUp(heap, heap.length - 1);
    } else if (betterTopK(row, heap[0])) {
      heap[0] = row;
      heapSiftDown(heap, 0);
    }
  }
  // Sorting only the retained K results keeps the full scan O(N log K).
  return heap.sort((a, b) => b.score - a.score || a.index - b.index);
}

function ternaryValue(value) {
  const number = Number(value);
  if (number !== -1 && number !== 0 && number !== 1) throw new RangeError('Kleene values must be -1, 0, or +1');
  return number;
}

function logicOperands(values) {
  if (values.length === 1 && Array.isArray(values[0])) return values[0].map(ternaryValue);
  return values.map(ternaryValue);
}

/** Kleene negation for the ordered values false < unknown < true. */
export function kleeneNot(value) {
  const normalized = ternaryValue(value);
  return normalized === 0 ? 0 : -normalized;
}

/** Kleene conjunction. Unknown is retained unless a false operand decides it. */
export function kleeneAnd(...values) {
  const operands = logicOperands(values);
  return operands.length ? Math.min(...operands) : 1;
}

/** Kleene disjunction. Unknown is retained unless a true operand decides it. */
export function kleeneOr(...values) {
  const operands = logicOperands(values);
  return operands.length ? Math.max(...operands) : -1;
}

/** Preserve Belnap's independent support and refutation evidence bits. */
export function aggregateBelnapEvidence(evidence = []) {
  let support = false;
  let refute = false;
  for (const item of evidence || []) {
    if (typeof item === 'number') {
      const value = ternaryValue(item);
      support ||= value === 1;
      refute ||= value === -1;
    } else if (item && typeof item === 'object') {
      support ||= item.support === true || Number(item.support) > 0 || Number(item.value) === 1;
      refute ||= item.refute === true || item.refutation === true || Number(item.refute) > 0
        || Number(item.value) === -1;
    }
  }
  return { support, refute, conflict: support && refute, value: support === refute ? 0 : (support ? 1 : -1) };
}

/** Aggregate weighted trit observations while retaining the Belnap conflict bit. */
export function aggregateTernaryEvidence(evidence = []) {
  let positiveWeight = 0;
  let negativeWeight = 0;
  let totalWeight = 0;
  let supportBit = false;
  let refuteBit = false;
  let verifiedRefuteEvidence = false;
  for (const item of evidence || []) {
    const weight = typeof item === 'number' ? 1 : Number(item?.weight ?? 1);
    if (!Number.isFinite(weight) || weight < 0) throw new RangeError('evidence weights must be finite and non-negative');
    if (weight === 0) continue;
    totalWeight += weight;
    if (typeof item === 'number') {
      const value = ternaryValue(item);
      if (value === 1) positiveWeight += weight;
      else if (value === -1) negativeWeight += weight;
      supportBit ||= value === 1;
      refuteBit ||= value === -1;
      continue;
    }
    const value = item?.value === undefined ? 0 : ternaryValue(item.value);
    const supportSignal = item?.support === true ? 1 : clamp(Number(item?.support ?? (value === 1 ? 1 : 0)), 0, 1);
    const refuteSignal = item?.refute === true || item?.refutation === true
      ? 1
      : clamp(Number(item?.refute ?? (value === -1 ? 1 : 0)), 0, 1);
    if (!Number.isFinite(supportSignal) || !Number.isFinite(refuteSignal)) {
      throw new RangeError('evidence support and refute values must be finite');
    }
    positiveWeight += weight * supportSignal;
    negativeWeight += weight * refuteSignal;
    supportBit ||= supportSignal > 0;
    refuteBit ||= refuteSignal > 0;
    verifiedRefuteEvidence ||= (item?.verified === true || item?.verifiedConflict === true) && refuteSignal > 0;
  }
  return {
    supportEvidence: supportBit,
    refuteEvidence: refuteBit,
    conflict: supportBit && refuteBit,
    verifiedRefuteEvidence,
    value: supportBit === refuteBit ? 0 : (supportBit ? 1 : -1),
    support: totalWeight ? positiveWeight / totalWeight : 0,
    refute: totalWeight ? negativeWeight / totalWeight : 0,
    supportWeight: positiveWeight,
    refuteWeight: negativeWeight,
    totalWeight,
  };
}

/** Conservative retrieval gate. Unknown and unverified conflict always abstain. */
export function evaluateTernaryCragGate({
  support = 0,
  refute = 0,
  verifiedConflict = false,
  evidence,
  high = 0.68,
  margin = 0.18,
  maxRefuteForSupport = 0.2,
} = {}) {
  let unverifiedConflict = false;
  if (evidence !== undefined) {
    const aggregate = aggregateTernaryEvidence(evidence);
    support = aggregate.support;
    refute = aggregate.refute;
    unverifiedConflict = aggregate.conflict && !verifiedConflict && !aggregate.verifiedRefuteEvidence;
    verifiedConflict ||= aggregate.verifiedRefuteEvidence;
  }
  const supportScore = clamp(Number(support), 0, 1);
  const refuteScore = clamp(Number(refute), 0, 1);
  if (![supportScore, refuteScore, high, margin, maxRefuteForSupport].every(Number.isFinite)
    || high < 0 || high > 1 || margin < 0 || margin > 1
    || maxRefuteForSupport < 0 || maxRefuteForSupport > 1) {
    throw new RangeError('CRAG scores and thresholds must be finite values in [0, 1]');
  }
  let value = 0;
  let reason = 'insufficient_or_ambiguous_evidence';
  if (!unverifiedConflict && verifiedConflict && refuteScore >= high && refuteScore > supportScore) {
    value = -1;
    reason = 'verified_refutation';
  } else if (!verifiedConflict && supportScore >= high
    && refuteScore <= maxRefuteForSupport && supportScore - refuteScore >= margin) {
    value = 1;
    reason = 'calibrated_support';
  } else if (unverifiedConflict || verifiedConflict || (supportScore > 0 && refuteScore > 0)) {
    reason = 'conflicting_evidence_abstain';
  }
  return {
    value,
    accepted: value === 1,
    abstain: value === 0,
    support: supportScore,
    refute: refuteScore,
    verifiedConflict: Boolean(verifiedConflict),
    reason,
  };
}

function edgeParts(edge) {
  if (Array.isArray(edge)) return { u: edge[0], v: edge[1], weight: edge[2] ?? 1 };
  return {
    u: edge?.u ?? edge?.source,
    v: edge?.v ?? edge?.target,
    weight: edge?.weight ?? 1,
  };
}

/**
 * Build a symmetric normalized signed Laplacian in CSR form. Only O(N + E)
 * storage is allocated. Negative edge weights are retained and normalized by
 * absolute degree, yielding the standard signed-Laplacian spectral bound 2.
 */
export function buildNormalizedLaplacianCSR(nodes, edges = []) {
  let nodeIds;
  if (Number.isSafeInteger(nodes) && nodes >= 0) {
    nodeIds = Array.from({ length: nodes }, (_, index) => index);
  } else if (Array.isArray(nodes)) {
    nodeIds = nodes.map((node, index) => node && typeof node === 'object'
      ? (node.id ?? node.key ?? index)
      : node);
  } else {
    throw new TypeError('nodes must be a non-negative count or an array');
  }
  const nodeCount = nodeIds.length;
  const indexById = new Map();
  for (let index = 0; index < nodeCount; index += 1) {
    const key = nodeIds[index];
    if (indexById.has(key)) throw new RangeError('node identifiers must be unique');
    indexById.set(key, index);
  }

  const rows = Array.from({ length: nodeCount }, () => new Map());
  const degree = new Float64Array(nodeCount);
  let hasSignedEdges = false;
  for (const rawEdge of edges || []) {
    const parts = edgeParts(rawEdge);
    const u = indexById.has(parts.u) ? indexById.get(parts.u) : Number(parts.u);
    const v = indexById.has(parts.v) ? indexById.get(parts.v) : Number(parts.v);
    const weight = Number(parts.weight);
    if (!Number.isSafeInteger(u) || !Number.isSafeInteger(v) || u < 0 || v < 0
      || u >= nodeCount || v >= nodeCount || u === v) {
      throw new RangeError('edge endpoints must be distinct nodes in the graph');
    }
    if (!Number.isFinite(weight) || weight === 0) throw new RangeError('edge weights must be finite and non-zero');
    hasSignedEdges ||= weight < 0;
    rows[u].set(v, (rows[u].get(v) || 0) + weight);
    rows[v].set(u, (rows[v].get(u) || 0) + weight);
    degree[u] += Math.abs(weight);
    degree[v] += Math.abs(weight);
  }

  const rowPtr = new Uint32Array(nodeCount + 1);
  let nonZeroCount = 0;
  for (const row of rows) nonZeroCount += row.size;
  const colIdx = new Uint32Array(nonZeroCount + nodeCount);
  const values = new Float64Array(nonZeroCount + nodeCount);
  let cursor = 0;
  for (let row = 0; row < nodeCount; row += 1) {
    rowPtr[row] = cursor;
    const neighbors = [...rows[row].entries()].sort((a, b) => a[0] - b[0]);
    if (degree[row] > 0) neighbors.push([row, null]);
    neighbors.sort((a, b) => a[0] - b[0]);
    for (const [column, weight] of neighbors) {
      if (weight === null) {
        colIdx[cursor] = column;
        values[cursor] = 1;
        cursor += 1;
        continue;
      }
      const normalized = weight / Math.sqrt(degree[row] * degree[column]);
      if (normalized === 0) continue;
      colIdx[cursor] = column;
      values[cursor] = -normalized;
      cursor += 1;
    }
  }
  rowPtr[nodeCount] = cursor;
  return {
    nodeCount,
    nodeIds,
    rowPtr,
    colIdx: colIdx.subarray(0, cursor),
    values: values.subarray(0, cursor),
    degree,
    hasSignedEdges,
    spectralRadiusBound: nodeCount ? 2 : 0,
  };
}

function validateCsr(csr) {
  if (!csr || !Number.isSafeInteger(csr.nodeCount) || csr.nodeCount < 0
    || !(csr.rowPtr instanceof Uint32Array) || !(csr.colIdx instanceof Uint32Array)
    || !(csr.values instanceof Float64Array) || csr.rowPtr.length !== csr.nodeCount + 1
    || csr.colIdx.length !== csr.values.length || csr.rowPtr[csr.nodeCount] !== csr.values.length) {
    throw new TypeError('csr must be a normalized Laplacian CSR graph');
  }
  return csr;
}

function applyCsrMatrix(csr, vector) {
  const out = new Float64Array(csr.nodeCount);
  for (let row = 0; row < csr.nodeCount; row += 1) {
    let sum = 0;
    for (let offset = csr.rowPtr[row]; offset < csr.rowPtr[row + 1]; offset += 1) {
      sum += csr.values[offset] * vector[csr.colIdx[offset]];
    }
    out[row] = sum;
  }
  return out;
}

function applyShiftedLaplacian(csr, vector) {
  const out = applyCsrMatrix(csr, vector);
  for (let index = 0; index < out.length; index += 1) out[index] -= vector[index];
  return out;
}

/** Precompute reusable Chebyshev coefficients for exp(-t L). */
export function precomputeChebyshevHeatCoefficients(t, order, { samples } = {}) {
  const time = Number(t);
  if (!Number.isFinite(time) || time < 0) throw new RangeError('t must be finite and non-negative');
  if (!Number.isSafeInteger(order) || order < 0) throw new RangeError('order must be a non-negative integer');
  const sampleCount = samples === undefined ? Math.max(128, 8 * (order + 1)) : Number(samples);
  if (!Number.isSafeInteger(sampleCount) || sampleCount < Math.max(1, order + 1)) {
    throw new RangeError('samples must be an integer at least order + 1');
  }
  const sums = new Float64Array(order + 1);
  for (let sample = 0; sample < sampleCount; sample += 1) {
    const theta = Math.PI * (sample + 0.5) / sampleCount;
    const value = Math.exp(-time * (Math.cos(theta) + 1));
    for (let degree = 0; degree <= order; degree += 1) {
      sums[degree] += value * Math.cos(degree * theta);
    }
  }
  const coefficients = new Float64Array(order + 1);
  coefficients[0] = sums[0] / sampleCount;
  for (let degree = 1; degree <= order; degree += 1) coefficients[degree] = 2 * sums[degree] / sampleCount;
  return { t: time, order, samples: sampleCount, coefficients };
}

/**
 * Approximate exp(-t L)x in O(order * (|E| + N)) time and O(N) workspace.
 * Pass a previously computed coefficient plan to reuse its integration work.
 */
export function chebyshevHeatKernelDiffuse(csrInput, queryVec, {
  t = 0.8,
  order = 20,
  samples,
  signedEdges = false,
  coefficients,
} = {}) {
  const csr = validateCsr(csrInput);
  requireArrayLike(queryVec, 'queryVec');
  if (queryVec.length !== csr.nodeCount) throw new RangeError('queryVec length must equal graph node count');
  if (csr.hasSignedEdges && !signedEdges) throw new RangeError('signed graph requires signedEdges: true');
  for (let index = 0; index < queryVec.length; index += 1) {
    if (!Number.isFinite(Number(queryVec[index]))) throw new RangeError(`non-finite query value at index ${index}`);
  }
  const time = Number(t);
  if (!Number.isFinite(time) || time < 0) throw new RangeError('t must be finite and non-negative');
  if (!Number.isSafeInteger(order) || order < 0) throw new RangeError('order must be a non-negative integer');
  let coeff = coefficients;
  if (coeff && !ArrayBuffer.isView(coeff)) {
    if (coeff.t !== time || coeff.order !== order || !ArrayBuffer.isView(coeff.coefficients)) {
      throw new RangeError('coefficient plan does not match t and order');
    }
    coeff = coeff.coefficients;
  }
  if (coeff === undefined) coeff = precomputeChebyshevHeatCoefficients(time, order, { samples }).coefficients;
  if (coeff.length !== order + 1) throw new RangeError('coefficient count does not match order');

  const t0 = Float64Array.from(queryVec);
  const out = new Float64Array(csr.nodeCount);
  for (let index = 0; index < out.length; index += 1) out[index] = coeff[0] * t0[index];
  if (order === 0) return out;
  let previous = t0;
  let current = applyShiftedLaplacian(csr, t0);
  for (let index = 0; index < out.length; index += 1) out[index] += coeff[1] * current[index];
  for (let degree = 2; degree <= order; degree += 1) {
    const shifted = applyShiftedLaplacian(csr, current);
    const next = new Float64Array(csr.nodeCount);
    for (let index = 0; index < next.length; index += 1) {
      next[index] = 2 * shifted[index] - previous[index];
      out[index] += coeff[degree] * next[index];
    }
    previous = current;
    current = next;
  }
  return out;
}

/**
 * Coherent reranking with per-target constructive and destructive attribution.
 * Evidence scores are copied unchanged; only rankScore/score are adjusted.
 */
export function coherentInterferenceRerank(candidates, graph, options = {}) {
  validateCsr(graph);
  if (!Array.isArray(candidates)) throw new TypeError('candidates must be an array');
  const t = Number(options.t ?? 0.8);
  const order = Number(options.order ?? 20);
  const coefficientPlan = options.coefficients ?? precomputeChebyshevHeatCoefficients(t, order, {
    samples: options.samples,
  });
  const seeds = Array.isArray(options.seeds) ? options.seeds : candidates;
  const coherenceKey = (seed) => String(seed.coherenceGroup ?? 'default');
  const spreads = seeds.map((seed, seedIndex) => {
    const node = Number(seed.node ?? seed.index);
    if (!Number.isSafeInteger(node) || node < 0 || node >= graph.nodeCount) {
      throw new RangeError(`seed ${seedIndex} node is out of range`);
    }
    const amplitude = Number(seed.amplitude ?? 1);
    const phase = Number(seed.phase ?? ((seed.verifiedConflict || seed.stale || seed.superseded) ? Math.PI : 0));
    if (!Number.isFinite(amplitude) || !Number.isFinite(phase)) throw new RangeError('seed amplitude and phase must be finite');
    const basis = new Float64Array(graph.nodeCount);
    basis[node] = amplitude;
    const spread = chebyshevHeatKernelDiffuse(graph, basis, {
      t,
      order,
      signedEdges: Boolean(options.signedEdges),
      coefficients: coefficientPlan,
    });
    return { spread, amplitude, phase, group: coherenceKey(seed) };
  });

  const gainWeight = Number(options.constructiveWeight ?? 1);
  const penaltyWeight = Number(options.destructiveWeight ?? 1);
  if (!Number.isFinite(gainWeight) || gainWeight < 0 || !Number.isFinite(penaltyWeight) || penaltyWeight < 0) {
    throw new RangeError('interference weights must be finite and non-negative');
  }
  const ranked = candidates.map((candidate, originalIndex) => {
    const node = Number(candidate.node ?? candidate.index);
    if (!Number.isSafeInteger(node) || node < 0 || node >= graph.nodeCount) {
      throw new RangeError(`candidate ${originalIndex} node is out of range`);
    }
    const targetGroup = coherenceKey(candidate);
    const byGroup = new Map();
    for (const seed of spreads) {
      if (seed.group !== targetGroup) continue;
      const magnitude = seed.spread[node];
      const real = magnitude * Math.cos(seed.phase);
      const imaginary = magnitude * Math.sin(seed.phase);
      const group = byGroup.get(seed.group) ?? { real: 0, imaginary: 0, incoherent: 0, terms: [] };
      group.real += real;
      group.imaginary += imaginary;
      group.incoherent += real * real + imaginary * imaginary;
      group.terms.push({ real, imaginary });
      byGroup.set(seed.group, group);
    }
    let coherent = 0;
    let incoherent = 0;
    let constructiveGain = 0;
    let destructivePenalty = 0;
    for (const group of byGroup.values()) {
      coherent += group.real * group.real + group.imaginary * group.imaginary;
      incoherent += group.incoherent;
      for (let left = 0; left < group.terms.length; left += 1) {
        for (let right = left + 1; right < group.terms.length; right += 1) {
          const a = group.terms[left];
          const b = group.terms[right];
          const cross = 2 * (a.real * b.real + a.imaginary * b.imaginary);
          if (cross > 0) constructiveGain += cross;
          else if (cross < 0) destructivePenalty -= cross;
        }
      }
    }
    const baseScore = Number(candidate.rankScore ?? candidate.score ?? candidate.evidenceScore ?? 0);
    if (!Number.isFinite(baseScore)) throw new RangeError('candidate score must be finite');
    const score = baseScore + gainWeight * constructiveGain - penaltyWeight * destructivePenalty;
    return {
      ...candidate,
      score,
      rankScore: score,
      constructiveGain,
      destructivePenalty,
      interferenceDelta: coherent - incoherent,
      coherentScore: coherent,
      incoherentScore: incoherent,
      spectralRadiusBound: graph.spectralRadiusBound ?? 2,
      originalIndex,
    };
  });
  ranked.sort((a, b) => b.score - a.score
    || (String(a.id ?? '') < String(b.id ?? '') ? -1 : (String(a.id ?? '') > String(b.id ?? '') ? 1 : 0))
    || a.originalIndex - b.originalIndex);
  return ranked;
}

function validateSimplex(weights, name) {
  requireArrayLike(weights, name);
  if (weights.length < 2 || weights.length > MAX_SIMPLEX_DIMENSION) {
    throw new RangeError(`${name} dimension must be between 2 and ${MAX_SIMPLEX_DIMENSION}`);
  }
  const output = Array.from(weights, Number);
  if (output.some((weight) => !Number.isFinite(weight) || weight < 0)
    || Math.abs(output.reduce((sum, value) => sum + value, 0) - 1) > 1e-10) {
    throw new RangeError(`${name} must be a finite probability simplex vector`);
  }
  return output;
}

function simplexKey(weights) {
  return weights.map((weight) => weight.toPrecision(15)).join(',');
}

function enumerateSimplex(coordinates, denominator, maximum) {
  const result = [];
  const counts = new Array(coordinates).fill(0);
  const fill = (index, remaining) => {
    if (index === coordinates - 1) {
      if (result.length >= maximum) throw new RangeError('simplex proposal grid exceeds maxGridSize');
      counts[index] = remaining;
      result.push(counts.map((value) => value / denominator));
      return;
    }
    for (let value = 0; value <= remaining; value += 1) {
      counts[index] = value;
      fill(index + 1, remaining - value);
    }
  };
  fill(0, denominator);
  return result;
}

function extractWeightProposals(candidates, dimension, options) {
  const proposals = [];
  const rejected = [];
  let explicitProposalCount = 0;
  for (let candidateIndex = 0; candidateIndex < (candidates || []).length; candidateIndex += 1) {
    const candidate = candidates[candidateIndex];
    const weights = Array.isArray(candidate) || ArrayBuffer.isView(candidate)
      ? candidate
      : candidate?.weights ?? candidate?.weightVector;
    if (weights === undefined) continue;
    explicitProposalCount += 1;
    try {
      const vector = validateSimplex(weights, 'candidate weights');
      if (vector.length !== dimension) throw new RangeError('candidate simplex dimensions must match baselineWeights');
      proposals.push(vector);
    } catch (error) {
      rejected.push({
        candidateIndex,
        id: candidate && typeof candidate === 'object' && !ArrayBuffer.isView(candidate) ? candidate.id ?? null : null,
        reason: 'outside_simplex',
        detail: error.message,
      });
    }
  }
  if (explicitProposalCount === 0) {
    const denominator = Number(options.gridDenominator ?? 6);
    const maximum = Number(options.maxGridSize ?? 5000);
    if (!Number.isSafeInteger(denominator) || denominator < 1
      || !Number.isSafeInteger(maximum) || maximum < 1) {
      throw new RangeError('gridDenominator and maxGridSize must be positive integers');
    }
    proposals.push(...enumerateSimplex(dimension, denominator, maximum));
  }
  const unique = new Map();
  for (const proposal of proposals) unique.set(simplexKey(proposal), proposal);
  return { proposals: [...unique.values()], rejected };
}

function trainUtility(result) {
  if (typeof result === 'number') return Number.isFinite(result) ? result : -Infinity;
  if (!result || typeof result !== 'object') return -Infinity;
  for (const key of ['utility', 'score', 'accuracy', 'value']) {
    if (Number.isFinite(Number(result[key]))) return Number(result[key]);
  }
  if (Number.isFinite(Number(result.loss))) return -Number(result.loss);
  return -Infinity;
}

function holdoutCounts(result) {
  if (!result || typeof result !== 'object') return null;
  const inferredSampleCount = Array.isArray(result.errors) ? result.errors.length : 0;
  const sampleCount = Math.max(0, Math.floor(Number(result.sampleCount ?? result.count ?? result.total ?? inferredSampleCount)));
  let empiricalAccuracy;
  if (Array.isArray(result.errors)) {
    const errors = result.errors.filter(Boolean).length;
    empiricalAccuracy = result.errors.length ? 1 - errors / result.errors.length : 0;
  } else if (Number.isFinite(Number(result.errors)) && sampleCount > 0) {
    empiricalAccuracy = 1 - clamp(Number(result.errors) / sampleCount, 0, 1);
  } else if (Number.isFinite(Number(result.accuracy))) {
    empiricalAccuracy = clamp(Number(result.accuracy), 0, 1);
  }
  const negatives = Math.max(0, Math.floor(Number(result.negatives ?? result.negativeCount ?? 0)));
  let falsePositiveRate;
  if (Number.isFinite(Number(result.falsePositives)) && negatives > 0) {
    falsePositiveRate = clamp(Number(result.falsePositives) / negatives, 0, 1);
  } else if (Number.isFinite(Number(result.falsePositiveRate))) {
    falsePositiveRate = clamp(Number(result.falsePositiveRate), 0, 1);
  }
  return { sampleCount, empiricalAccuracy, negatives, falsePositiveRate };
}

function bernoulliKl(p, q) {
  if (q <= 0) return p <= 0 ? 0 : Infinity;
  if (q >= 1) return p >= 1 ? 0 : Infinity;
  const left = p === 0 ? 0 : p * Math.log(p / q);
  const right = p === 1 ? 0 : (1 - p) * Math.log((1 - p) / (1 - q));
  return left + right;
}

function pacBayesRiskUpper(empiricalRisk, hypothesisCount, sampleCount, delta) {
  if (sampleCount <= 0) return 1;
  const risk = clamp(empiricalRisk, 0, 1);
  const eta = clamp(delta, Number.MIN_VALUE, 0.999999);
  const complexity = Math.log(Math.max(1, hypothesisCount));
  const radius = (complexity + Math.log((2 * Math.sqrt(sampleCount)) / eta)) / sampleCount;
  let low = risk;
  let high = 1 - Number.EPSILON;
  if (bernoulliKl(risk, high) <= radius) return 1;
  for (let iteration = 0; iteration < 80; iteration += 1) {
    const middle = (low + high) / 2;
    if (bernoulliKl(risk, middle) <= radius) low = middle;
    else high = middle;
  }
  return low;
}

function summarizeHoldout(result, hypothesisCount, delta) {
  const counts = holdoutCounts(result);
  if (!counts || !Number.isFinite(counts.empiricalAccuracy) || counts.sampleCount <= 0) {
    return {
      valid: false,
      empiricalAccuracy: 0,
      accuracyLowerBound: 0,
      falsePositiveRate: 1,
      falsePositiveUpperBound: 1,
      sampleCount: counts?.sampleCount ?? 0,
      negativeCount: counts?.negatives ?? 0,
    };
  }
  const splitDelta = delta / 2;
  const accuracyRiskUpper = pacBayesRiskUpper(1 - counts.empiricalAccuracy, hypothesisCount, counts.sampleCount, splitDelta);
  const fprRiskUpper = counts.falsePositiveRate === undefined
    ? 1
    : pacBayesRiskUpper(counts.falsePositiveRate, hypothesisCount, counts.negatives, splitDelta);
  return {
    valid: counts.falsePositiveRate !== undefined && counts.negatives > 0,
    empiricalAccuracy: counts.empiricalAccuracy,
    accuracyLowerBound: 1 - accuracyRiskUpper,
    falsePositiveRate: counts.falsePositiveRate ?? 1,
    falsePositiveUpperBound: fprRiskUpper,
    sampleCount: counts.sampleCount,
    negativeCount: counts.negatives,
  };
}

/**
 * Search a finite low-dimensional simplex offline. A proposal is returned only
 * when its simultaneous PAC-Bayes accuracy lower bound does not fall below the
 * baseline and its negative-class false-positive upper bound meets the redline.
 * Evaluator contract: evaluator(weightsCopy, candidates) returns a finite train
 * utility or holdout metrics with accuracy/counts and false-positive counts.
 */
export function evolveSimplexWeightsSafe(candidates, trainEvaluator, holdoutEvaluator, {
  baselineWeights = [1 / 3, 1 / 3, 1 / 3],
  delta = 0.05,
  maxFalsePositiveRate = 0.05,
  gridDenominator = 6,
  maxGridSize = 5000,
} = {}) {
  if (typeof trainEvaluator !== 'function' || typeof holdoutEvaluator !== 'function') {
    throw new TypeError('trainEvaluator and holdoutEvaluator must be functions');
  }
  const baseline = validateSimplex(baselineWeights, 'baselineWeights');
  if (!Number.isFinite(delta) || delta <= 0 || delta >= 1) throw new RangeError('delta must be in (0, 1)');
  if (!Number.isFinite(maxFalsePositiveRate) || maxFalsePositiveRate < 0 || maxFalsePositiveRate > 1) {
    throw new RangeError('maxFalsePositiveRate must be in [0, 1]');
  }
  const proposalOptions = { gridDenominator, maxGridSize };
  const { proposals, rejected } = extractWeightProposals(candidates, baseline.length, proposalOptions);
  const hypothesisCount = proposals.length + 1;
  const baselineTrain = trainUtility(trainEvaluator(baseline.slice(), candidates));
  const baselineHoldout = summarizeHoldout(
    holdoutEvaluator(baseline.slice(), candidates), hypothesisCount, delta,
  );
  const baselineBound = baselineHoldout.accuracyLowerBound;
  const evaluations = rejected.map((candidate) => ({
    ...candidate,
    trainUtility: -Infinity,
    holdout: null,
    accuracyNonDecreasing: false,
    falsePositiveSafe: false,
    safe: false,
  }));
  let best = null;

  for (const weights of proposals) {
    const trainScore = trainUtility(trainEvaluator(weights.slice(), candidates));
    const holdout = summarizeHoldout(holdoutEvaluator(weights.slice(), candidates), hypothesisCount, delta);
    const accuracyNonDecreasing = holdout.accuracyLowerBound >= baselineBound;
    const falsePositiveSafe = holdout.falsePositiveUpperBound <= maxFalsePositiveRate;
    const safe = holdout.valid && accuracyNonDecreasing && falsePositiveSafe;
    const evaluation = {
      weights: weights.slice(),
      trainUtility: trainScore,
      holdout,
      accuracyNonDecreasing,
      falsePositiveSafe,
      safe,
    };
    evaluations.push(evaluation);
    if (!safe) continue;
    if (!best || trainScore > best.trainUtility
      || (trainScore === best.trainUtility && simplexKey(weights) < simplexKey(best.weights))) {
      best = evaluation;
    }
  }

  const bestDiffers = best && simplexKey(best.weights) !== simplexKey(baseline);
  const accepted = Boolean(bestDiffers && best.trainUtility > baselineTrain);
  const selectedWeights = accepted ? best.weights.slice() : baseline.slice();
  const selectedHoldout = accepted ? best.holdout : baselineHoldout;
  return {
    weights: selectedWeights,
    baselineWeights: baseline.slice(),
    accepted,
    reason: accepted ? 'holdout_safety_gate_passed' : 'no_safe_improving_proposal',
    hypothesisCount,
    baselineTrainUtility: baselineTrain,
    selectedTrainUtility: accepted ? best.trainUtility : baselineTrain,
    baselineHoldout,
    selectedHoldout,
    maxFalsePositiveRate,
    rejectedCandidates: rejected,
    evaluations,
  };
}

// ============================================================================
// ECHO v4.3 Unified Self-Driving Relational Operator, PAC-Bayes Paired Bound,
// and Normalized Ternary Cosine Primitives
// ============================================================================

function unitVectorF64(vec) {
  if (!vec || !Number.isSafeInteger(vec.length) || vec.length === 0) return null;
  let sumSq = 0;
  for (let i = 0; i < vec.length; i += 1) {
    const x = Number(vec[i]);
    if (!Number.isFinite(x)) return null;
    sumSq += x * x;
  }
  if (!(sumSq > EPSILON * EPSILON)) return null;
  const invNorm = 1 / Math.sqrt(sumSq);
  const out = new Float64Array(vec.length);
  for (let i = 0; i < vec.length; i += 1) out[i] = Number(vec[i]) * invNorm;
  return out;
}

function dotF64(a, b) {
  if (!a || !b || a.length !== b.length) return NaN;
  let sum = 0;
  for (let i = 0; i < a.length; i += 1) sum += a[i] * b[i];
  return sum;
}

function stableSigmoid(x) {
  const z = clamp(x, -40, 40);
  if (z >= 0) return 1 / (1 + Math.exp(-z));
  const ez = Math.exp(z);
  return ez / (1 + ez);
}

function finiteUnitInterval(value, fallback = 0) {
  const n = Number(value);
  return Number.isFinite(n) ? clamp(n, 0, 1) : fallback;
}

function lpNorm(values, p) {
  let maxVal = 0;
  for (let i = 0; i < values.length; i += 1) {
    if (values[i] > maxVal) maxVal = values[i];
  }
  if (maxVal <= 0) return 0;
  if (p === 1) {
    let sum = 0;
    for (let i = 0; i < values.length; i += 1) sum += values[i];
    return sum;
  }
  let sum = 0;
  for (let i = 0; i < values.length; i += 1) {
    sum += (values[i] / maxVal) ** p;
  }
  return maxVal * (sum ** (1 / p));
}

function isPlaneObjectLike(x) {
  return Boolean(x && x.posPlane instanceof Uint32Array && x.negPlane instanceof Uint32Array);
}

function planeNonZeroCount(planes) {
  let count = 0;
  const words = planes.posPlane.length;
  for (let w = 0; w < words; w += 1) {
    count += popcount32((planes.posPlane[w] | planes.negPlane[w]) >>> 0);
  }
  return count;
}

/**
 * Normalized ternary cosine similarity: <q, x> / sqrt(||q||_0 * ||x||_0).
 * Accepts either trit array-likes ({-1, 0, +1}) or bit-plane objects ({ posPlane, negPlane }).
 * Returns 0 safely when either vector has zero non-zero trits.
 */
export function normalizedTernaryCosine(qTrits, xTrits) {
  if (!qTrits || !xTrits) return 0;

  if (isPlaneObjectLike(qTrits) && isPlaneObjectLike(xTrits)) {
    if (qTrits.posPlane.length !== xTrits.posPlane.length
      || qTrits.negPlane.length !== xTrits.negPlane.length) {
      throw new RangeError('bit planes must have the same word length');
    }
    const qNz = planeNonZeroCount(qTrits);
    const xNz = planeNonZeroCount(xTrits);
    if (qNz === 0 || xNz === 0) return 0;
    const dot = ternaryBitPlaneDot(qTrits.posPlane, qTrits.negPlane, xTrits.posPlane, xTrits.negPlane);
    return clamp(dot / Math.sqrt(qNz * xNz), -1, 1);
  }

  const q = qTrits.trits ?? qTrits;
  const x = xTrits.trits ?? xTrits;
  requireArrayLike(q, 'qTrits');
  requireArrayLike(x, 'xTrits');
  if (q.length !== x.length) {
    throw new RangeError('qTrits and xTrits must have the same length');
  }
  let dot = 0;
  let qNz = 0;
  let xNz = 0;
  for (let i = 0; i < q.length; i += 1) {
    const qv = Number(q[i]);
    const xv = Number(x[i]);
    if (qv !== -1 && qv !== 0 && qv !== 1) throw new RangeError(`invalid q trit at index ${i}`);
    if (xv !== -1 && xv !== 0 && xv !== 1) throw new RangeError(`invalid x trit at index ${i}`);
    if (qv !== 0) qNz += 1;
    if (xv !== 0) xNz += 1;
    dot += qv * xv;
  }
  if (qNz === 0 || xNz === 0) return 0;
  return clamp(dot / Math.sqrt(qNz * xNz), -1, 1);
}

/**
 * Streaming Top-K over an iterable cursor of ternary bit-plane rows using O(K) heap memory.
 */
export function ternaryStreamingTopK(queryPlanes, cursorIterable, k, { normalized = true } = {}) {
  planeObject(queryPlanes);
  if (!Number.isSafeInteger(k) || k < 0) throw new RangeError('k must be a non-negative integer');
  if (k === 0 || !cursorIterable) return [];
  const qNz = normalized ? planeNonZeroCount(queryPlanes) : 1;
  const heap = [];
  let index = 0;
  for (const item of cursorIterable) {
    const candidate = item?.planes ?? item;
    planeObject(candidate);
    let score = 0;
    if (normalized) {
      const xNz = planeNonZeroCount(candidate);
      if (qNz > 0 && xNz > 0) {
        const raw = ternaryBitPlaneDot(
          queryPlanes.posPlane, queryPlanes.negPlane,
          candidate.posPlane, candidate.negPlane,
        );
        score = clamp(raw / Math.sqrt(qNz * xNz), -1, 1);
      }
    } else {
      score = ternaryBitPlaneDot(
        queryPlanes.posPlane, queryPlanes.negPlane,
        candidate.posPlane, candidate.negPlane,
      );
    }
    const row = {
      index,
      id: item?.id ?? null,
      score,
    };
    if (heap.length < k) {
      heap.push(row);
      heapSiftUp(heap, heap.length - 1);
    } else if (betterTopK(row, heap[0])) {
      heap[0] = row;
      heapSiftDown(heap, 0);
    }
    index += 1;
  }
  return heap.sort((a, b) => b.score - a.score
    || (String(a.id ?? '') < String(b.id ?? '') ? -1 : (String(a.id ?? '') > String(b.id ?? '') ? 1 : 0))
    || a.index - b.index);
}

/**
 * Scale-invariant unit soft-whitening direction projection:
 *   phi_F(x) = unit( T_F( unit(x) - mu_F ) )
 * Rejects zero / non-finite vectors and invalid frames by returning null.
 */
export function projectUnitSoftWhiteDirection(vec, frame) {
  const x0 = unitVectorF64(vec);
  if (!x0 || !frame || !frame.mu || !Number.isSafeInteger(frame.mu.length) || frame.mu.length !== x0.length) {
    return null;
  }
  const dim = x0.length;
  const centered = new Float64Array(dim);
  for (let i = 0; i < dim; i += 1) {
    const m = Number(frame.mu[i]);
    if (!Number.isFinite(m)) return null;
    centered[i] = x0[i] - m;
  }
  const eigvecs = Array.isArray(frame.eigvecs) ? frame.eigvecs : [];
  const alpha = frame.alpha;
  if (eigvecs.length > 0 && (!alpha || alpha.length < eigvecs.length)) return null;

  const coeffs = new Float64Array(eigvecs.length);
  for (let k = 0; k < eigvecs.length; k += 1) {
    const axis = eigvecs[k];
    const a = Number(alpha[k]);
    if (!axis || axis.length !== dim || !Number.isFinite(a)) return null;
    let d = 0;
    for (let i = 0; i < dim; i += 1) {
      const av = Number(axis[i]);
      if (!Number.isFinite(av)) return null;
      d += centered[i] * av;
    }
    coeffs[k] = a * d;
  }

  const out = new Float64Array(centered);
  for (let k = 0; k < eigvecs.length; k += 1) {
    const axis = eigvecs[k];
    const c = coeffs[k];
    for (let i = 0; i < dim; i += 1) out[i] += c * Number(axis[i]);
  }
  return unitVectorF64(out);
}

/**
 * Backward-compatible wrapper over `directionalSoftGate` (RFC §2.1).
 *
 * Uses the continuous zero-anchored projection
 *   g_compat(z; tau, beta) = max(0, 2 * directionalSoftGate(z, tau, beta).gate - 1)
 * which is strictly 0 for z <= tau, smoothly increases in (0, 1) for z > tau,
 * and eliminates the old discontinuous 0 -> 0.5 jump at z = tau.
 *
 * Reports standardized z-score and gate strength only (never a probability
 * confidence or false-positive rate).
 */
export function calibratedDirectionGate(cosVal, stats, { tau, beta } = {}) {
  const rawMean = stats?.mean ?? stats?.noiseMean ?? stats?.dirNoiseMean;
  const rawStd = stats?.std ?? stats?.noiseStd ?? stats?.dirNoiseStd;
  const resolvedTau = tau !== undefined ? Number(tau) : Number(stats?.tau ?? 1.0);
  const resolvedBeta = beta !== undefined ? Number(beta) : Number(stats?.beta ?? 2.0);
  const cos = Number(cosVal);
  const mean = Number(rawMean);
  const std = Number(rawStd);
  const statsSource = String(stats?.statsSource ?? 'frame_or_pool_stats');

  if (!Number.isFinite(cos) || !Number.isFinite(mean) || !Number.isFinite(std) || !(std > 0)
    || !Number.isFinite(resolvedTau) || !Number.isFinite(resolvedBeta) || !(resolvedBeta > 0)) {
    return {
      value: 0,
      gate: 0,
      z: 0,
      zScore: 0,
      passed: false,
      mean: Number.isFinite(mean) ? mean : null,
      std: Number.isFinite(std) ? std : null,
      tau: Number.isFinite(resolvedTau) ? resolvedTau : null,
      beta: Number.isFinite(resolvedBeta) ? resolvedBeta : null,
      statsSource: 'invalid',
    };
  }
  const safeStd = Math.max(std, 1e-4);
  const z = (cos - mean) / safeStd;
  const soft = directionalSoftGate(z, resolvedTau, resolvedBeta, { statsSource });
  const passed = z > resolvedTau;
  // Continuous everywhere at z = tau: 2 * sigmoid(0) - 1 === 0 (zero 0 -> 0.5 jump)
  const value = passed ? Math.max(0, 2 * soft.gate - 1) : 0;
  return {
    value,
    gate: value,
    z,
    zScore: z,
    passed,
    mean,
    std: safeStd,
    tau: resolvedTau,
    beta: resolvedBeta,
    statsSource,
  };
}

function normalizeScopeId(raw) {
  if (raw === undefined || raw === null) return '';
  return String(raw).trim().toLowerCase();
}

function candidateScopedKey(candidate, fallbackIndex) {
  const sourceId = candidate?.sourceId ?? candidate?.echoSourceId ?? '';
  const id = candidate?.id ?? candidate?.key ?? candidate?.ptr ?? fallbackIndex;
  return `${String(sourceId)}\u0000${String(id)}`;
}

function candidateClueGroup(candidate, scopedKey) {
  const raw = candidate?.clueGroup ?? candidate?.sourceGroup ?? candidate?.docId ?? candidate?.wordOrd;
  if (raw !== undefined && raw !== null && raw !== '') {
    const sid = candidate?.sourceId ?? candidate?.echoSourceId ?? '';
    return `${String(sid)}\u0000grp:${String(raw)}`;
  }
  return scopedKey;
}

function resolveCandidateIndex(rawKey, byKey, byId, expectedSourceId = null, n = Infinity, sourceIds = null, byScopedAlias = null) {
  if (rawKey === undefined || rawKey === null) return undefined;
  const expectedScope = normalizeScopeId(expectedSourceId);
  if (typeof rawKey === 'number') {
    if (!Number.isInteger(rawKey) || rawKey < 0 || rawKey >= n) return undefined;
    if (expectedScope && Array.isArray(sourceIds)) {
      if (normalizeScopeId(sourceIds[rawKey]) !== expectedScope) return undefined;
    }
    return rawKey;
  }
  const str = String(rawKey);
  if (expectedScope) {
    if (byScopedAlias) {
      const scopedHits = byScopedAlias.get(`${expectedScope}\u0000${str}`);
      if (Array.isArray(scopedHits)) {
        return scopedHits.length === 1 ? scopedHits[0] : undefined;
      }
    }
    const rawScoped = `${String(expectedSourceId)}\u0000${str}`;
    if (byKey.has(rawScoped)) {
      const hit = byKey.get(rawScoped);
      if (Number.isInteger(hit) && hit >= 0 && hit < n) return hit;
    }
    const sep = str.indexOf('\u0000');
    if (sep >= 0 && normalizeScopeId(str.slice(0, sep)) === expectedScope && byKey.has(str)) {
      const hit = byKey.get(str);
      if (Number.isInteger(hit) && hit >= 0 && hit < n) return hit;
    }
    // Fail-closed (P0-08): never fall back to global unqualified ID index when sourceId/echoSourceId is specified.
    return undefined;
  }
  if (byKey.has(str)) {
    const hit = byKey.get(str);
    if (Number.isInteger(hit) && hit >= 0 && hit < n) return hit;
  }
  const matches = byId.get(str);
  if (!matches || matches.length === 0) return undefined;
  if (matches.length === 1) {
    const hit = matches[0];
    return (Number.isInteger(hit) && hit >= 0 && hit < n) ? hit : undefined;
  }
  return undefined;
}

function resolveStatsPair(isotropyFrame, opts = {}) {
  const defaultImplicitTau = Number.isFinite(Number(opts.implicitTau)) ? Number(opts.implicitTau) : 1.5;
  const defaultImplicitBeta = Number.isFinite(Number(opts.implicitBeta)) ? Number(opts.implicitBeta) : 2.0;
  const defaultDirectionTau = Number.isFinite(Number(opts.directionTau)) ? Number(opts.directionTau) : 1.5;
  const defaultDirectionBeta = Number.isFinite(Number(opts.directionBeta)) ? Number(opts.directionBeta) : 2.0;

  let implicitStats = opts.implicitStats ?? null;
  if (!implicitStats && isotropyFrame && Number.isFinite(isotropyFrame.noiseMean) && Number.isFinite(isotropyFrame.noiseStd)) {
    implicitStats = {
      mean: Number(isotropyFrame.noiseMean),
      std: Math.max(1e-4, Number(isotropyFrame.noiseStd)),
      tau: defaultImplicitTau,
      beta: defaultImplicitBeta,
    };
  }
  if (!implicitStats) {
    implicitStats = { mean: 0, std: 0.15, tau: defaultImplicitTau, beta: defaultImplicitBeta };
  }

  let directionStats = opts.directionStats ?? null;
  let directionStatsSource = 'explicit_override';
  if (!directionStats) {
    if (isotropyFrame && isotropyFrame.dirNoiseMean != null && isotropyFrame.dirNoiseStd != null
      && Number.isFinite(Number(isotropyFrame.dirNoiseMean))
      && Number.isFinite(Number(isotropyFrame.dirNoiseStd))
      && Number(isotropyFrame.dirNoiseStd) >= 1e-4) {
      directionStats = {
        mean: Number(isotropyFrame.dirNoiseMean),
        std: Math.max(1e-4, Number(isotropyFrame.dirNoiseStd)),
        tau: defaultDirectionTau,
        beta: defaultDirectionBeta,
      };
      directionStatsSource = 'frame_calibrated';
    } else {
      directionStats = {
        mean: Number(implicitStats.mean ?? implicitStats.noiseMean ?? 0),
        std: Math.max(1e-4, Number(implicitStats.std ?? implicitStats.noiseStd ?? 0.15)),
        tau: defaultDirectionTau,
        beta: defaultDirectionBeta,
      };
      directionStatsSource = 'fallback_implicit';
    }
  }
  return { implicitStats, directionStats, directionStatsSource };
}

/**
 * Build the positive 3-channel ECHO v4.3 relational kernel:
 *   K^0_{ja} = gamma_I * g(z^I_{aj})
 *            + gamma_R * 1{a->j} * e_{a->j} * g(z^R_{qaj})
 *            + gamma_H * h^+_{ja} * g(z^I_{aj})
 * with independent clue-source deduplication and dual row/column norm scaling
 * enforcing ||K||_inf <= kappaIn and ||K||_1 <= kappaOut.
 */
export function buildRelationalKernel(candidatesArg, queryVecArg, edgesArg = [], optsArg = {}) {
  let candidates = candidatesArg;
  let queryVec = queryVecArg;
  let edges = edgesArg;
  let opts = optsArg;
  if (!Array.isArray(candidatesArg) && candidatesArg && typeof candidatesArg === 'object') {
    opts = candidatesArg;
    candidates = opts.candidates || [];
    queryVec = opts.queryVec ?? opts.queryVector ?? null;
    edges = opts.edges ?? opts.directedEdges ?? [];
  }
  const list = Array.isArray(candidates) ? candidates : [];
  const edgeList = Array.isArray(edges) ? edges : [];
  const heatPairsInput = Array.isArray(opts.heatPairs) ? opts.heatPairs : null;

  const isotropyFrame = opts.isotropyFrame ?? opts.frame ?? null;
  const kappaIn = Number(opts.kappaIn ?? 0.35);
  const kappaOut = Number(opts.kappaOut ?? 0.35);
  if (!(kappaIn > 0 && kappaIn < 1) || !(kappaOut > 0 && kappaOut < 1)) {
    throw new RangeError('kappaIn and kappaOut must be in (0, 1)');
  }

  const rawCh = opts.channel || { implicit: 0.45, explicit: 0.40, heat: 0.15 };
  let gammaI = finiteUnitInterval(rawCh.implicit ?? 0.45, 0);
  let gammaR = finiteUnitInterval(rawCh.explicit ?? 0.40, 0);
  let gammaH = finiteUnitInterval(rawCh.heat ?? 0.15, 0);
  const gammaSum = gammaI + gammaR + gammaH;
  if (gammaSum > 1) {
    gammaI /= gammaSum;
    gammaR /= gammaSum;
    gammaH /= gammaSum;
  }

  const maxAnchors = Number.isInteger(opts.maxAnchors) && opts.maxAnchors > 0 ? opts.maxAnchors : 48;
  const maxLocalEdgesPerTarget = Number.isInteger(opts.maxLocalEdgesPerTarget) && opts.maxLocalEdgesPerTarget > 0
    ? opts.maxLocalEdgesPerTarget
    : 64;
  const validAtMs = opts.validAtMs !== undefined ? Number(opts.validAtMs) : null;
  const knownAtMs = opts.knownAtMs !== undefined ? Number(opts.knownAtMs) : null;

  const projectedQuery = opts.projectedQueryVec
    ? unitVectorF64(opts.projectedQueryVec)
    : (isotropyFrame ? projectUnitSoftWhiteDirection(queryVec, isotropyFrame) : unitVectorF64(queryVec));

  const n = list.length;
  const keys = new Array(n);
  const sourceIds = new Array(n);
  const clueGroups = new Array(n);
  const projectedVectors = new Array(n);
  const activeMask = new Uint8Array(n);
  const byKey = new Map();
  const byId = new Map();
  const byScopedAlias = new Map();

  for (let i = 0; i < n; i += 1) {
    const c = list[i] || {};
    const key = candidateScopedKey(c, i);
    if (byKey.has(key)) throw new RangeError(`duplicate scoped candidate id: ${key}`);
    byKey.set(key, i);
    keys[i] = key;
    const sid = c.sourceId ?? c.echoSourceId ?? '';
    const normSid = normalizeScopeId(sid);
    sourceIds[i] = String(sid);
    clueGroups[i] = candidateClueGroup(c, key);

    for (const alias of [c.id, c.key, c.ptr]) {
      if (alias === undefined || alias === null || alias === '') continue;
      const aKey = String(alias);
      if (normSid) {
        const sKey = `${normSid}\u0000${aKey}`;
        let sBucket = byScopedAlias.get(sKey);
        if (!sBucket) { sBucket = []; byScopedAlias.set(sKey, sBucket); }
        if (!sBucket.includes(i)) sBucket.push(i);
      }
      let bucket = byId.get(aKey);
      if (!bucket) { bucket = []; byId.set(aKey, bucket); }
      if (!bucket.includes(i)) bucket.push(i);
    }

    const v = c.projectedVector
      ? unitVectorF64(c.projectedVector)
      : (c.vector
        ? (isotropyFrame ? projectUnitSoftWhiteDirection(c.vector, isotropyFrame) : unitVectorF64(c.vector))
        : null);
    projectedVectors[i] = v;

    const recorded = knownAtMs === null || c.recordedAtMs == null || Number(c.recordedAtMs) <= knownAtMs;
    const valid = validAtMs === null || (
      (c.validFromMs == null || Number(c.validFromMs) <= validAtMs)
      && (c.validUntilMs == null || validAtMs < Number(c.validUntilMs))
    );
    activeMask[i] = (v && recorded && valid) ? 1 : 0;
  }

  const { implicitStats, directionStats, directionStatsSource } = resolveStatsPair(isotropyFrame, opts);

  // Determine anchor indices
  let anchorIndices;
  if (Array.isArray(opts.anchorIndices)) {
    anchorIndices = [...new Set(opts.anchorIndices)]
      .filter((idx) => Number.isInteger(idx) && idx >= 0 && idx < n && activeMask[idx] === 1);
  } else if (Array.isArray(opts.anchorKeys)) {
    anchorIndices = [...new Set(opts.anchorKeys)]
      .map((k) => resolveCandidateIndex(k, byKey, byId, null, n, sourceIds, byScopedAlias))
      .filter((idx) => idx !== undefined && activeMask[idx] === 1);
  } else {
    anchorIndices = [];
    for (let i = 0; i < n; i += 1) {
      if (activeMask[i] === 1) anchorIndices.push(i);
    }
    anchorIndices.sort((a, b) => {
      const sa = Number(list[a]?.activation ?? list[a]?.evidenceScore ?? list[a]?.score ?? 0);
      const sb = Number(list[b]?.activation ?? list[b]?.evidenceScore ?? list[b]?.score ?? 0);
      return sb - sa || a - b;
    });
    if (anchorIndices.length > maxAnchors) anchorIndices = anchorIndices.slice(0, maxAnchors);
  }

  // Accumulate raw channel weights per (target -> from -> { weight, implicit, explicit, heat })
  const rawIncoming = Array.from({ length: n }, () => new Map());
  const addLink = (from, to, weight, kind) => {
    if (from === to || activeMask[from] !== 1 || activeMask[to] !== 1) return;
    const w = Number(weight);
    if (!(w > 0) || !Number.isFinite(w)) return;
    let rec = rawIncoming[to].get(from);
    if (!rec) {
      rec = { weight: 0, implicit: 0, explicit: 0, heat: 0 };
      rawIncoming[to].set(from, rec);
    }
    rec.weight += w;
    rec[kind] += w;
  };

  // Channel 1: Implicit semantic diffusion (independent implicit Z-gate)
  if (gammaI > 0) {
    for (const a of anchorIndices) {
      const va = projectedVectors[a];
      for (let j = 0; j < n; j += 1) {
        if (a === j || activeMask[j] !== 1) continue;
        const g = calibratedDirectionGate(dotF64(va, projectedVectors[j]), implicitStats);
        if (g.value > 0) addLink(a, j, gammaI * g.value, 'implicit');
      }
    }
  }

  // Channel 2: Confidence-weighted query-anchor directed positive edges
  const positiveGraphEdges = [];
  if (edgeList.length > 0) {
    for (const e of edgeList) {
      if (!e || typeof e !== 'object') continue;
      if (e.polarity === -1 || e.kind === 'supersedes' || e.kind === 'conflict_supersede') continue;
      const edgeSid = e.sourceId ?? e.echoSourceId ?? null;
      const edgeScope = normalizeScopeId(edgeSid);
      const fromSid = e.fromSourceId ?? e.fromEchoSourceId ?? edgeSid;
      const toSid = e.toSourceId ?? e.toEchoSourceId ?? edgeSid;
      const fromScope = normalizeScopeId(fromSid);
      const toScope = normalizeScopeId(toSid);
      if (fromScope && toScope && fromScope !== toScope) continue;
      const a = resolveCandidateIndex(e.fromIdx ?? e.fromKey ?? e.fromId ?? e.from ?? e.source, byKey, byId, fromSid, n, sourceIds, byScopedAlias);
      const j = resolveCandidateIndex(e.toIdx ?? e.toKey ?? e.toId ?? e.to ?? e.target, byKey, byId, toSid, n, sourceIds, byScopedAlias);
      if (a === undefined || j === undefined || a === j) continue;
      if (activeMask[a] !== 1 || activeMask[j] !== 1) continue;
      const sa = normalizeScopeId(sourceIds[a]);
      const sj = normalizeScopeId(sourceIds[j]);
      if (edgeScope && (sa !== edgeScope || sj !== edgeScope)) continue;
      if (sa !== sj && (sa || sj)) continue;

      const conf = finiteUnitInterval(e.confidence ?? e.weight ?? 1, 0);
      if (!(conf > 0)) continue;
      positiveGraphEdges.push({ u: a, v: j, weight: conf });

      if (gammaR > 0 && projectedQuery) {
        const va = projectedVectors[a];
        const sumVec = new Float64Array(projectedQuery.length);
        for (let d = 0; d < sumVec.length; d += 1) sumVec[d] = projectedQuery[d] + va[d];
        const midpoint = unitVectorF64(sumVec);
        if (!midpoint) continue;
        const g = calibratedDirectionGate(dotF64(midpoint, projectedVectors[j]), directionStats);
        if (g.value > 0) addLink(a, j, gammaR * conf * g.value, 'explicit');
      }
    }
  }

  // Channel 3: Positive-graph Chebyshev heat kernel (negative edges strictly excluded)
  if (gammaH > 0) {
    if (heatPairsInput && heatPairsInput.length > 0) {
      for (const h of heatPairsInput) {
        if (!h || typeof h !== 'object') continue;
        const hSid = h.sourceId ?? h.echoSourceId ?? null;
        const hScope = normalizeScopeId(hSid);
        const fromSid = h.fromSourceId ?? h.fromEchoSourceId ?? hSid;
        const toSid = h.toSourceId ?? h.toEchoSourceId ?? hSid;
        const fromScope = normalizeScopeId(fromSid);
        const toScope = normalizeScopeId(toSid);
        if (fromScope && toScope && fromScope !== toScope) continue;
        const a = resolveCandidateIndex(h.fromIdx ?? h.fromKey ?? h.fromId ?? h.from, byKey, byId, fromSid, n, sourceIds, byScopedAlias);
        const j = resolveCandidateIndex(h.toIdx ?? h.toKey ?? h.toId ?? h.to, byKey, byId, toSid, n, sourceIds, byScopedAlias);
        if (a === undefined || j === undefined || a === j) continue;
        if (activeMask[a] !== 1 || activeMask[j] !== 1) continue;
        const sa = normalizeScopeId(sourceIds[a]);
        const sj = normalizeScopeId(sourceIds[j]);
        if (hScope && (sa !== hScope || sj !== hScope)) continue;
        if (sa !== sj && (sa || sj)) continue;
        const hw = finiteUnitInterval(h.weight, 0);
        if (!(hw > 0)) continue;
        const g = calibratedDirectionGate(dotF64(projectedVectors[a], projectedVectors[j]), implicitStats);
        if (g.value > 0) addLink(a, j, gammaH * hw * g.value, 'heat');
      }
    } else if (positiveGraphEdges.length > 0 && anchorIndices.length > 0 && n > 1) {
      // Deduplicate positive undirected edges before building symmetric normalized Laplacian
      const posDedup = new Map();
      for (const pe of positiveGraphEdges) {
        const lo = pe.u < pe.v ? pe.u : pe.v;
        const hi = pe.u < pe.v ? pe.v : pe.u;
        const pk = `${lo}:${hi}`;
        const prev = posDedup.get(pk) || 0;
        if (pe.weight > prev) posDedup.set(pk, pe.weight);
      }
      const csrEdges = [];
      for (const [pk, w] of posDedup.entries()) {
        const [uStr, vStr] = pk.split(':');
        csrEdges.push({ u: Number(uStr), v: Number(vStr), weight: w });
      }
      if (csrEdges.length > 0) {
        const csr = buildNormalizedLaplacianCSR(n, csrEdges);
        const heatT = Number.isFinite(Number(opts.heatT)) && Number(opts.heatT) >= 0 ? Number(opts.heatT) : 0.8;
        const heatOrder = Number.isInteger(opts.heatOrder) && opts.heatOrder >= 1 ? opts.heatOrder : 12;
        const plan = precomputeChebyshevHeatCoefficients(heatT, heatOrder);
        const heatAnchors = anchorIndices.filter((idx) => csr.degree[idx] > 0);
        for (const a of heatAnchors) {
          const basis = new Float64Array(n);
          basis[a] = 1;
          const diffused = chebyshevHeatKernelDiffuse(csr, basis, { t: heatT, order: heatOrder, coefficients: plan });
          for (let j = 0; j < n; j += 1) {
            if (j === a || activeMask[j] !== 1) continue;
            const hw = finiteUnitInterval(diffused[j], 0);
            if (!(hw > 1e-6)) continue;
            const g = calibratedDirectionGate(dotF64(projectedVectors[a], projectedVectors[j]), implicitStats);
            if (g.value > 0) addLink(a, j, gammaH * hw * g.value, 'heat');
          }
        }
      }
    }
  }

  // Independent clue-source deduplication + per-target cap
  let dedupedEdges = 0;
  let truncatedEdges = 0;
  const incoming = Array.from({ length: n }, () => new Map());
  const incomingDetails = Array.from({ length: n }, () => new Map());

  for (let j = 0; j < n; j += 1) {
    const bestByGroup = new Map();
    for (const [a, rec] of rawIncoming[j].entries()) {
      const grp = clueGroups[a];
      const existing = bestByGroup.get(grp);
      if (!existing) {
        bestByGroup.set(grp, { from: a, rec });
      } else {
        dedupedEdges += 1;
        if (rec.weight > existing.rec.weight || (rec.weight === existing.rec.weight && a < existing.from)) {
          bestByGroup.set(grp, { from: a, rec });
        }
      }
    }
    let entries = [...bestByGroup.values()];
    if (entries.length > maxLocalEdgesPerTarget) {
      entries.sort((x, y) => y.rec.weight - x.rec.weight || x.from - y.from);
      truncatedEdges += entries.length - maxLocalEdgesPerTarget;
      entries = entries.slice(0, maxLocalEdgesPerTarget);
    }
    for (const { from, rec } of entries) {
      incoming[j].set(from, rec.weight);
      incomingDetails[j].set(from, rec);
    }
  }

  // Dual norm scaling: ||K||_inf <= kappaIn, ||K||_1 <= kappaOut
  let rawMaxIn = 0;
  let rawMaxOut = 0;
  const outSums = new Float64Array(n);
  let localEdges = 0;
  for (let j = 0; j < n; j += 1) {
    let rowSum = 0;
    for (const [a, w] of incoming[j].entries()) {
      rowSum += w;
      outSums[a] += w;
      localEdges += 1;
    }
    if (rowSum > rawMaxIn) rawMaxIn = rowSum;
  }
  for (let a = 0; a < n; a += 1) {
    if (outSums[a] > rawMaxOut) rawMaxOut = outSums[a];
  }
  const divisor = Math.max(
    1,
    rawMaxIn > 0 ? rawMaxIn / kappaIn : 1,
    rawMaxOut > 0 ? rawMaxOut / kappaOut : 1,
  );
  const scale = 1 / divisor;
  if (scale < 1) {
    for (let j = 0; j < n; j += 1) {
      for (const [a, w] of incoming[j].entries()) {
        incoming[j].set(a, w * scale);
        const det = incomingDetails[j].get(a);
        if (det) {
          det.weight *= scale;
          det.implicit *= scale;
          det.explicit *= scale;
          det.heat *= scale;
        }
      }
    }
  }

  const actualKappaIn = rawMaxIn * scale;
  const actualKappaOut = rawMaxOut * scale;

  return {
    n,
    keys,
    sourceIds,
    clueGroups,
    byKey,
    byId,
    byScopedAlias,
    activeMask,
    projectedQuery,
    projectedVectors,
    anchorIndices,
    incoming,
    incomingDetails,
    rawMaxIn,
    rawMaxOut,
    scale,
    kappaIn,
    kappaOut,
    actualKappaIn,
    actualKappaOut,
    localEdges,
    dedupedEdges,
    truncatedEdges,
    channel: { implicit: gammaI, explicit: gammaR, heat: gammaH },
    implicitStats,
    directionStats,
    directionStatsSource,
  };
}

/**
 * Source-deduplicated L_p Soft-Tropical Banach contraction fixed-point iteration:
 *   W^(t+1) = (1 - omega) * W^(t) + omega * clip_{[0,1]}( b + eta * F_p(W^(t)) )
 * Guarantees contraction rate rho = 1 - omega * (1 - eta * kappa_in) < 1
 * and returns certified Banach residual error bounds.
 * Example (rho = 0.21, 3 hops, d1 = 1): 0.21^3 / (1 - 0.21) = 0.01172... (reported as 0.0117).
 */
export function iterateRelationalActivation(w0Arg, kernelArg, optsArg = {}) {
  let w0 = w0Arg;
  let kernel = kernelArg;
  let opts = optsArg;
  if (!ArrayBuffer.isView(w0Arg) && !Array.isArray(w0Arg) && w0Arg && typeof w0Arg === 'object') {
    opts = w0Arg;
    w0 = opts.w0 ?? opts.base ?? [];
    kernel = opts.kernel;
  }
  requireArrayLike(w0, 'w0');
  if (!kernel || !Array.isArray(kernel.incoming) || kernel.incoming.length !== w0.length) {
    throw new TypeError('kernel must match w0 length');
  }

  const p = Number(opts.p ?? 2);
  const eta = Number(opts.eta ?? 0.60);
  const omega = Number(opts.relaxation ?? opts.omega ?? 1.0);
  const maxHops = Number(opts.maxHops ?? 3);
  const tolerance = Number(opts.tolerance ?? 0.02);

  if (!Number.isInteger(p) || p < 1) throw new RangeError('p must be an integer >= 1');
  if (!Number.isFinite(eta) || eta < 0) throw new RangeError('eta must be finite and >= 0');
  if (!Number.isFinite(omega) || !(omega > 0 && omega <= 1)) throw new RangeError('relaxation must be in (0, 1]');
  if (!Number.isInteger(maxHops) || maxHops < 1) throw new RangeError('maxHops must be an integer >= 1');
  if (!Number.isFinite(tolerance) || tolerance <= 0) throw new RangeError('tolerance must be finite and > 0');

  // Recompute actual row-sum norm directly from kernel.incoming to guarantee invariant even on custom kernels
  const n = w0.length;
  let actualIn = 0;
  for (let j = 0; j < n; j += 1) {
    let sum = 0;
    for (const w of kernel.incoming[j].values()) {
      if (!Number.isFinite(w) || w < 0) throw new RangeError('kernel weights must be finite and non-negative');
      sum += w;
    }
    if (sum > actualIn) actualIn = sum;
  }

  const rho = 1 - omega * (1 - eta * actualIn);
  if (!Number.isFinite(rho) || !(rho < 1)) {
    throw new RangeError(`kernel does not satisfy contraction bound (rho=${rho}, eta=${eta}, kappaIn=${actualIn})`);
  }

  const base = new Float64Array(n);
  for (let i = 0; i < n; i += 1) base[i] = finiteUnitInterval(w0[i], 0);

  let W = Float64Array.from(base);
  let residual = 0;
  let d1 = 0;
  let hops = 0;
  const clueGroups = Array.isArray(kernel.clueGroups) ? kernel.clueGroups : null;

  for (let step = 0; step < maxHops; step += 1) {
    const next = new Float64Array(n);
    residual = 0;
    for (let j = 0; j < n; j += 1) {
      const row = kernel.incoming[j];
      let propagated = 0;
      if (row.size > 0) {
        if (clueGroups) {
          const byGroup = new Map();
          for (const [a, w] of row.entries()) {
            const msg = w * W[a];
            if (!(msg > 0)) continue;
            const grp = clueGroups[a];
            const prev = byGroup.get(grp) || 0;
            if (msg > prev) byGroup.set(grp, msg);
          }
          if (byGroup.size > 0) propagated = lpNorm([...byGroup.values()], p);
        } else {
          const messages = [];
          for (const [a, w] of row.entries()) {
            const msg = w * W[a];
            if (msg > 0) messages.push(msg);
          }
          if (messages.length > 0) propagated = lpNorm(messages, p);
        }
      }
      const target = clamp(base[j] + eta * propagated, 0, 1);
      next[j] = (1 - omega) * W[j] + omega * target;
      const diff = Math.abs(next[j] - W[j]);
      if (diff > residual) residual = diff;
    }
    W = next;
    hops = step + 1;
    if (step === 0) d1 = residual;
    if (residual === 0) break;
  }

  const denom = Math.max(EPSILON, 1 - rho);
  const certifiedErrorBound = residual / denom;
  const posteriorErrorBound = (rho * residual) / denom;
  const aPrioriErrorBound = ((rho ** hops) * d1) / denom;
  const converged = certifiedErrorBound <= tolerance;

  return {
    activations: W,
    initial: base,
    hops,
    maxHops,
    actualKappaIn: actualIn,
    rho,
    d1,
    residual,
    certifiedErrorBound,
    posteriorErrorBound,
    aPrioriErrorBound,
    converged,
    truncated: !converged,
  };
}

function isolateSupersessionCycles(n, directedEdges) {
  const validEdges = [];
  const cyclicEdges = [];
  let skippedInvalid = 0;
  const seen = new Set();

  for (const e of (Array.isArray(directedEdges) ? directedEdges : [])) {
    const u = e?.newIndex;
    const v = e?.oldIndex;
    if (!Number.isInteger(u) || !Number.isInteger(v) || u < 0 || u >= n || v < 0 || v >= n) {
      skippedInvalid += 1;
      continue;
    }
    const key = `${u}->${v}`;
    if (seen.has(key)) continue;
    seen.add(key);
    if (u === v) {
      cyclicEdges.push(e);
      continue;
    }
    validEdges.push(e);
  }

  if (validEdges.length === 0) {
    return {
      acyclicEdges: [],
      cyclicEdges,
      skippedInvalid,
      cyclic: cyclicEdges.length > 0,
    };
  }

  const adj = Array.from({ length: n }, () => []);
  for (const e of validEdges) {
    adj[e.newIndex].push(e.oldIndex);
  }

  // Tarjan SCC decomposition (P1-06): strip only intra-cycle SCC edges, preserving all unrelated acyclic supersessions
  let timer = 0;
  const disc = new Int32Array(n).fill(-1);
  const low = new Int32Array(n);
  const onStack = new Uint8Array(n);
  const stack = [];
  const compId = new Int32Array(n).fill(-1);
  const compSize = [];

  const dfs = (u) => {
    disc[u] = low[u] = timer++;
    stack.push(u);
    onStack[u] = 1;
    for (const v of adj[u]) {
      if (disc[v] === -1) {
        dfs(v);
        if (low[v] < low[u]) low[u] = low[v];
      } else if (onStack[v]) {
        if (disc[v] < low[u]) low[u] = disc[v];
      }
    }
    if (low[u] === disc[u]) {
      const cid = compSize.length;
      let sz = 0;
      while (true) {
        const w = stack.pop();
        onStack[w] = 0;
        compId[w] = cid;
        sz += 1;
        if (w === u) break;
      }
      compSize.push(sz);
    }
  };

  for (let i = 0; i < n; i += 1) {
    if (disc[i] === -1) dfs(i);
  }

  const acyclicEdges = [];
  for (const e of validEdges) {
    const cu = compId[e.newIndex];
    const cv = compId[e.oldIndex];
    if (cu >= 0 && cu === cv && compSize[cu] > 1) {
      cyclicEdges.push(e);
    } else {
      acyclicEdges.push(e);
    }
  }

  return {
    acyclicEdges,
    cyclicEdges,
    skippedInvalid,
    cyclic: cyclicEdges.length > 0,
  };
}

function kahnLinearizeIndices(rows, directedEdges) {
  const n = rows.length;
  const indegree = new Int32Array(n);
  const outgoing = Array.from({ length: n }, () => []);
  const seen = new Set();
  let skippedInvalid = 0;
  for (const e of (Array.isArray(directedEdges) ? directedEdges : [])) {
    const u = e?.newIndex;
    const v = e?.oldIndex;
    if (!Number.isInteger(u) || !Number.isInteger(v) || u < 0 || u >= n || v < 0 || v >= n || u === v) {
      skippedInvalid += 1;
      continue;
    }
    const key = `${u}->${v}`;
    if (seen.has(key)) continue;
    seen.add(key);
    outgoing[u].push(v);
    indegree[v] += 1;
  }

  const cmp = (i, j) => (rows[j].rankScore - rows[i].rankScore)
    || (rows[i].key < rows[j].key ? -1 : (rows[i].key > rows[j].key ? 1 : 0))
    || (i - j);

  const ready = [];
  for (let i = 0; i < n; i += 1) {
    if (indegree[i] === 0) ready.push(i);
  }
  const order = [];
  while (ready.length > 0) {
    ready.sort(cmp);
    const u = ready.shift();
    order.push(u);
    for (const v of outgoing[u]) {
      indegree[v] -= 1;
      if (indegree[v] === 0) ready.push(v);
    }
  }
  if (order.length === n) {
    return { order, cyclic: false, skippedInvalid };
  }
  const fallback = rows.map((_, i) => i).sort(cmp);
  return { order: fallback, cyclic: true, skippedInvalid };
}

/**
 * Full ECHO v4.3 self-driving relational reranking orchestrator.
 *
 * Delegates the v4.3 non-backtracking BP & evidence-bundle operator cleanly to
 * `echo-relational-operator.mjs` when `operatorMode: 'non_backtracking'` (or
 * explicit `queryStats`) is requested, while preserving 100% backward-compatible
 * input/output contracts for legacy Banach callers (`maxHops`, `rho`, etc.).
 */
export function selfDrivingRelationalRerank({
  queryVec,
  queryVector,
  candidates = [],
  edges = [],
  directedEdges,
  heatPairs,
  supersedes = [],
  isotropyFrame,
  frame,
  queryStats,
  opts = {},
  ...topLevelOpts
} = {}) {
  const mergedOpts = { ...topLevelOpts, ...opts };
  const qVec = queryVec ?? queryVector ?? null;
  const activeFrame = isotropyFrame ?? frame ?? mergedOpts.isotropyFrame ?? mergedOpts.frame ?? null;
  const list = Array.isArray(candidates) ? candidates : [];
  const allEdges = Array.isArray(directedEdges) ? directedEdges : (Array.isArray(edges) ? edges : []);
  const explicitSupersedes = Array.isArray(supersedes) ? supersedes : [];
  const resolvedQueryStats = queryStats ?? mergedOpts.queryStats ?? null;
  const useNonBacktracking = mergedOpts.operatorMode === 'non_backtracking'
    || mergedOpts.useNonBacktrackingOperator === true
    || (resolvedQueryStats !== null && mergedOpts.operatorMode !== 'banach');

  const fallbackNowMs = mergedOpts.nowMs !== undefined ? Number(mergedOpts.nowMs) : Date.now();
  if (!Number.isFinite(fallbackNowMs)) {
    throw new TypeError('nowMs must be a finite timestamp');
  }
  const validAtMs = mergedOpts.validAtMs !== undefined ? Number(mergedOpts.validAtMs) : fallbackNowMs;
  const knownAtMs = mergedOpts.knownAtMs !== undefined ? Number(mergedOpts.knownAtMs) : fallbackNowMs;
  if (!Number.isFinite(validAtMs) || !Number.isFinite(knownAtMs)) {
    throw new TypeError('validAtMs and knownAtMs must be finite timestamps');
  }

  const relationScale = Number.isFinite(Number(mergedOpts.relationScale)) ? Number(mergedOpts.relationScale) : 1.0;
  const terminalSupersede = mergedOpts.terminalSupersede !== false;

  if (list.length === 0) {
    return {
      status: 'empty_candidates',
      ranked: [],
      activeSupersedes: [],
      bundles: null,
      diagnostics: {
        frameId: activeFrame?.frameId ?? null,
        inputNormalized: Boolean(activeFrame?.inputNormalized),
        rho: 0,
        hops: 0,
        residual: 0,
        certifiedErrorBound: 0,
        converged: true,
        truncated: false,
        localEdges: 0,
        dedupedEdges: 0,
        cycleBroken: false,
      },
    };
  }

  // Primary v4.3 delegation path: pure-function non-backtracking relational operator
  if (useNonBacktracking) {
    const opRes = runEchoRelationalOperator({
      nodes: list,
      edges: allEdges,
      queryStats: resolvedQueryStats,
      protectedSet: mergedOpts.protectedSet ?? null,
      hardGroups: mergedOpts.hardGroups ?? [],
      budget: mergedOpts.budget ?? { maxSlots: list.length },
      opts: {
        ...mergedOpts,
        isotropyFrame: activeFrame,
      },
    });
    const opDiag = opRes.diagnostics || {};
    const byOrig = new Map();
    const keys = list.map((c, i) => candidateScopedKey(c, i));
    const byKey = new Map();
    const byId = new Map();
    const byScopedAlias = new Map();
    const sourceIds = list.map((c) => String(c?.sourceId ?? c?.echoSourceId ?? ''));
    for (let i = 0; i < list.length; i += 1) {
      byKey.set(keys[i], i);
      const normSid = normalizeScopeId(sourceIds[i]);
      for (const alias of [list[i]?.id, list[i]?.key, list[i]?.ptr]) {
        if (alias === undefined || alias === null || alias === '') continue;
        const aKey = String(alias);
        if (normSid) {
          const sKey = `${normSid}\u0000${aKey}`;
          let sBucket = byScopedAlias.get(sKey);
          if (!sBucket) { sBucket = []; byScopedAlias.set(sKey, sBucket); }
          if (!sBucket.includes(i)) sBucket.push(i);
        }
        let bucket = byId.get(aKey);
        if (!bucket) { bucket = []; byId.set(aKey, bucket); }
        if (!bucket.includes(i)) bucket.push(i);
      }
    }
    for (const item of opRes.ranked) byOrig.set(item.originalIndex, item);

    const rawSupersedes = [...explicitSupersedes];
    for (const e of allEdges) {
      if (e && (e.polarity === -1 || e.kind === 'supersedes' || e.kind === 'conflict_supersede')) {
        rawSupersedes.push(e);
      }
    }
    const activeSupersedes = [];
    let skippedInvalidSupersedes = 0;
    if (terminalSupersede && rawSupersedes.length > 0) {
      for (const e of rawSupersedes) {
        if (!e || typeof e !== 'object') {
          skippedInvalidSupersedes += 1;
          continue;
        }
        if (e.recordedAtMs != null && Number(e.recordedAtMs) > knownAtMs) continue;
        if (e.validFromMs != null && Number(e.validFromMs) > validAtMs) continue;
        if (e.validUntilMs != null && validAtMs >= Number(e.validUntilMs)) continue;
        const sid = e.sourceId ?? e.echoSourceId ?? null;
        const edgeScope = normalizeScopeId(sid);
        const newSid = e.newSourceId ?? e.newEchoSourceId ?? e.fromSourceId ?? e.fromEchoSourceId ?? sid;
        const oldSid = e.oldSourceId ?? e.oldEchoSourceId ?? e.toSourceId ?? e.toEchoSourceId ?? sid;
        const newScope = normalizeScopeId(newSid);
        const oldScope = normalizeScopeId(oldSid);
        if (newScope && oldScope && newScope !== oldScope) continue;
        const newIdx = resolveCandidateIndex(
          e.newIndex ?? e.fromIdx ?? e.newKey ?? e.newId ?? e.fromId ?? e.fromKey,
          byKey, byId, newSid, list.length, sourceIds, byScopedAlias,
        );
        const oldIdx = resolveCandidateIndex(
          e.oldIndex ?? e.toIdx ?? e.oldKey ?? e.oldId ?? e.toId ?? e.toKey,
          byKey, byId, oldSid, list.length, sourceIds, byScopedAlias,
        );
        if (newIdx === undefined || oldIdx === undefined || newIdx === oldIdx) {
          skippedInvalidSupersedes += 1;
          continue;
        }
        const sNew = normalizeScopeId(sourceIds[newIdx]);
        const sOld = normalizeScopeId(sourceIds[oldIdx]);
        if (edgeScope && (sNew !== edgeScope || sOld !== edgeScope)) {
          skippedInvalidSupersedes += 1;
          continue;
        }
        if (sNew !== sOld && (sNew || sOld)) {
          skippedInvalidSupersedes += 1;
          continue;
        }
        const oldCand = list[oldIdx];
        const oldLedgerType = String(oldCand?.ledgerType ?? oldCand?.type ?? '').trim().toLowerCase();
        if (
          oldCand?.appendOnly === true
          || oldCand?.mutability === 'append_only'
          || oldLedgerType === 'diary'
          || oldLedgerType === 'experience'
          || oldLedgerType === 'feeling'
          || oldCand?.isSharedActiveAnchor === true
        ) continue;
        const conf = finiteUnitInterval(e.confidence ?? e.weight ?? 1.0, 0);
        if (!(conf > 0)) continue;
        activeSupersedes.push({ newIndex: newIdx, oldIndex: oldIdx, confidence: conf });
      }
    }

    const sccRes = isolateSupersessionCycles(list.length, activeSupersedes);
    const validDagEdges = sccRes.acyclicEdges;
    const penalty = new Float64Array(list.length);
    penalty.fill(1);
    for (const e of validDagEdges) {
      penalty[e.oldIndex] = Math.min(penalty[e.oldIndex], 1 - e.confidence);
    }

    const scored = list.map((c, i) => {
      const opItem = byOrig.get(i) || {};
      const baseScore = Number.isFinite(Number(c?.score)) ? Number(c.score) : 0;
      const evidenceScore = c?.evidenceScore !== undefined && Number.isFinite(Number(c.evidenceScore))
        ? Number(c.evidenceScore)
        : baseScore;
      const baseAct = Number(opItem.directSeed ?? 0);
      const posAct = Number(opItem.utilityScore ?? opItem.rankScore ?? 0);
      const rankScore = posAct * penalty[i];
      return {
        ...c,
        key: keys[i],
        originalIndex: i,
        score: baseScore,
        evidenceScore,
        rankScore,
        baseActivation: baseAct,
        positiveActivation: posAct,
        activation: rankScore,
        relationalGain: Number(opItem.propagatedZ ?? 0),
        terminalPenalty: penalty[i],
        retrievalRole: opItem.retrievalRole || 'direct',
        protectedSeat: Boolean(opItem.protectedSeat),
        bundleRank: opItem.bundleRank ?? null,
        relationalProvenance: {
          retrievalRole: opItem.retrievalRole || 'direct',
          hops: Number(opDiag.rounds ?? 0),
          rho: Number(opDiag.gamma ?? 0.7),
          certifiedErrorBound: Number(opDiag.errorBound ?? 0),
          topContributors: [],
        },
      };
    });

    const orderRes = kahnLinearizeIndices(scored, validDagEdges);
    const ranked = orderRes.order.map((idx, rankPos) => ({
      ...scored[idx],
      relationalRank: rankPos,
    }));

    return {
      status: 'ok',
      ranked,
      activeSupersedes: validDagEdges,
      bundles: opRes.bundles,
      diagnostics: {
        frameId: activeFrame?.frameId ?? null,
        inputNormalized: Boolean(activeFrame?.inputNormalized),
        directionStatsSource: opDiag.hardNegativeStats?.statsSource ?? 'query_pool_hard_negatives',
        anchorCount: opDiag.candidateCount ?? list.length,
        localEdges: opDiag.edgeCount ?? 0,
        dedupedEdges: 0,
        truncatedEdges: 0,
        rawMaxIn: opRes.kernel?.diagnostics?.maxRawColSum ?? 0,
        rawMaxOut: opRes.kernel?.diagnostics?.maxRawRowSum ?? 0,
        actualKappaIn: opRes.kernel?.diagnostics?.maxColSumK ?? 0,
        actualKappaOut: opRes.kernel?.diagnostics?.maxRowSumK ?? 0,
        scale: opDiag.legacyGlobalScaleC ?? 1,
        legacyGlobalScaleC: opDiag.legacyGlobalScaleC ?? 1,
        globalVsLocalDiffRatio: opDiag.globalVsLocalDiffRatio ?? 0,
        lowDegreeCollateralFree: opDiag.lowDegreeCollateralFree ?? true,
        gateClosedRate: opDiag.gateClosedRate ?? 0,
        implicitEdgesDisabled: opDiag.implicitEdgesDisabled ?? false,
        implicitDisableReason: opDiag.implicitDisableReason ?? null,
        rho: Number(opDiag.gamma ?? 0.7),
        hops: Number(opDiag.rounds ?? 0),
        maxHops: Number(opRes.bp?.maxRounds ?? 8),
        residual: Number(opDiag.deltaL1 ?? 0),
        certifiedErrorBound: Number(opDiag.errorBound ?? 0),
        posteriorErrorBound: Number(opDiag.errorBound ?? 0),
        aPrioriErrorBound: Number(opDiag.errorBound ?? 0),
        converged: Boolean(opDiag.converged),
        truncated: !opDiag.converged,
        orderChangeRate: opDiag.orderChangeRate ?? 0,
        top10Displacement: opDiag.top10Displacement ?? 0,
        activeSupersedesCount: validDagEdges.length,
        cycleEdgesStripped: sccRes.cyclicEdges.length,
        skippedInvalid: skippedInvalidSupersedes + sccRes.skippedInvalid + orderRes.skippedInvalid,
        cycleBroken: sccRes.cyclic || orderRes.cyclic,
        cyclicSupersessionIgnored: sccRes.cyclic || orderRes.cyclic,
        operatorMode: 'non_backtracking',
      },
    };
  }

  const kernel = buildRelationalKernel(list, qVec, allEdges, {
    ...mergedOpts,
    isotropyFrame: activeFrame,
    heatPairs: heatPairs ?? mergedOpts.heatPairs ?? null,
    validAtMs,
    knownAtMs,
  });

  if (!kernel.projectedQuery) {
    const passthrough = list.map((c, idx) => {
      const baseScore = Number.isFinite(Number(c?.score)) ? Number(c.score) : 0;
      const evidenceScore = c?.evidenceScore !== undefined ? Number(c.evidenceScore) : baseScore;
      return {
        ...c,
        evidenceScore,
        rankScore: baseScore,
        retrievalRole: 'direct',
        relationalGain: 0,
        terminalPenalty: 1,
        originalIndex: idx,
      };
    });
    return {
      status: 'invalid_query_vector',
      ranked: passthrough,
      activeSupersedes: [],
      diagnostics: {
        frameId: activeFrame?.frameId ?? null,
        inputNormalized: Boolean(activeFrame?.inputNormalized),
        directionStatsSource: kernel.directionStatsSource,
        rho: 0,
        hops: 0,
        residual: 0,
        certifiedErrorBound: 0,
        converged: true,
        truncated: false,
        localEdges: 0,
        dedupedEdges: 0,
        cycleBroken: false,
      },
    };
  }

  const w0 = new Float64Array(list.length);
  for (let i = 0; i < list.length; i += 1) {
    const c = list[i] || {};
    const rawAct = c.activation ?? c.evidenceScore ?? c.score ?? 0;
    w0[i] = kernel.activeMask[i] === 1 ? finiteUnitInterval(rawAct, 0) : 0;
  }

  const iter = iterateRelationalActivation(w0, kernel, {
    p: mergedOpts.p ?? 2,
    eta: mergedOpts.eta ?? 0.60,
    relaxation: mergedOpts.relaxation ?? mergedOpts.omega ?? 1.0,
    maxHops: mergedOpts.maxHops ?? 3,
    tolerance: mergedOpts.tolerance ?? 0.02,
  });

  // Collect exact scoped supersession edges (only applied terminally after positive propagation)
  const rawSupersedes = [...explicitSupersedes];
  for (const e of allEdges) {
    if (e && (e.polarity === -1 || e.kind === 'supersedes' || e.kind === 'conflict_supersede')) {
      rawSupersedes.push(e);
    }
  }

  const activeSupersedes = [];
  let skippedInvalidSupersedes = 0;
  if (terminalSupersede && rawSupersedes.length > 0) {
    for (const e of rawSupersedes) {
      if (!e || typeof e !== 'object') {
        skippedInvalidSupersedes += 1;
        continue;
      }
      if (e.recordedAtMs != null && Number(e.recordedAtMs) > knownAtMs) continue;
      if (e.validFromMs != null && Number(e.validFromMs) > validAtMs) continue;
      if (e.validUntilMs != null && validAtMs >= Number(e.validUntilMs)) continue;

      const sid = e.sourceId ?? e.echoSourceId ?? null;
      const edgeScope = normalizeScopeId(sid);
      const newSid = e.newSourceId ?? e.newEchoSourceId ?? e.fromSourceId ?? e.fromEchoSourceId ?? sid;
      const oldSid = e.oldSourceId ?? e.oldEchoSourceId ?? e.toSourceId ?? e.toEchoSourceId ?? sid;
      const newScope = normalizeScopeId(newSid);
      const oldScope = normalizeScopeId(oldSid);
      if (newScope && oldScope && newScope !== oldScope) continue;
      const newIdx = resolveCandidateIndex(
        e.newIndex ?? e.fromIdx ?? e.newKey ?? e.newId ?? e.fromId ?? e.fromKey,
        kernel.byKey, kernel.byId, newSid, list.length, kernel.sourceIds, kernel.byScopedAlias,
      );
      const oldIdx = resolveCandidateIndex(
        e.oldIndex ?? e.toIdx ?? e.oldKey ?? e.oldId ?? e.toId ?? e.toKey,
        kernel.byKey, kernel.byId, oldSid, list.length, kernel.sourceIds, kernel.byScopedAlias,
      );
      if (newIdx === undefined || oldIdx === undefined || newIdx === oldIdx) {
        skippedInvalidSupersedes += 1;
        continue;
      }
      const sNew = normalizeScopeId(kernel.sourceIds[newIdx]);
      const sOld = normalizeScopeId(kernel.sourceIds[oldIdx]);
      if (edgeScope && (sNew !== edgeScope || sOld !== edgeScope)) {
        skippedInvalidSupersedes += 1;
        continue;
      }
      if (sNew !== sOld && (sNew || sOld)) {
        skippedInvalidSupersedes += 1;
        continue;
      }
      const oldCand = list[oldIdx];
      const oldLedgerType = String(oldCand?.ledgerType ?? oldCand?.type ?? '').trim().toLowerCase();
      if (
        oldCand?.appendOnly === true
        || oldCand?.mutability === 'append_only'
        || oldLedgerType === 'diary'
        || oldLedgerType === 'experience'
        || oldLedgerType === 'feeling'
        || oldCand?.isSharedActiveAnchor === true
      ) {
        continue;
      }
      const conf = finiteUnitInterval(e.confidence ?? e.weight ?? 1.0, 0);
      if (!(conf > 0)) continue;
      activeSupersedes.push({ newIndex: newIdx, oldIndex: oldIdx, confidence: conf });
    }
  }

  // Isolate cyclic supersession SCCs via Tarjan SCC before applying terminal decay (P1-06)
  const sccRes = isolateSupersessionCycles(list.length, activeSupersedes);
  const validDagEdges = sccRes.acyclicEdges;
  const penalty = new Float64Array(list.length);
  penalty.fill(1);
  for (const e of validDagEdges) {
    penalty[e.oldIndex] = Math.min(penalty[e.oldIndex], 1 - e.confidence);
  }

  const scored = list.map((c, i) => {
    const baseScore = Number.isFinite(Number(c?.score)) ? Number(c.score) : 0;
    const evidenceScore = c?.evidenceScore !== undefined && Number.isFinite(Number(c.evidenceScore))
      ? Number(c.evidenceScore)
      : baseScore;
    const baseActivation = w0[i];
    const positiveActivation = iter.activations[i];
    const activation = positiveActivation * penalty[i];
    const relationalGain = positiveActivation - baseActivation;
    const rankScore = baseScore + relationScale * (activation - baseActivation);
    const retrievalRole = (baseActivation <= 1e-12 && positiveActivation > 1e-12)
      || (relationalGain > baseActivation && relationalGain > 1e-9)
      ? 'relational_support'
      : 'direct';

    const topContributors = [];
    for (const [fromIdx, weight] of kernel.incoming[i].entries()) {
      const msg = weight * iter.activations[fromIdx];
      if (msg > 0) {
        topContributors.push({
          fromIndex: fromIdx,
          fromId: list[fromIdx]?.id ?? list[fromIdx]?.ptr ?? kernel.keys[fromIdx],
          weight,
          contribution: msg,
        });
      }
    }
    topContributors.sort((a, b) => b.contribution - a.contribution || a.fromIndex - b.fromIndex);

    return {
      ...c,
      key: kernel.keys[i],
      originalIndex: i,
      evidenceScore,
      rankScore,
      baseActivation,
      positiveActivation,
      activation,
      relationalGain,
      terminalPenalty: penalty[i],
      retrievalRole,
      relationalProvenance: {
        retrievalRole,
        hops: iter.hops,
        rho: iter.rho,
        certifiedErrorBound: iter.certifiedErrorBound,
        topContributors: topContributors.slice(0, 5),
      },
    };
  });

  const orderRes = kahnLinearizeIndices(scored, validDagEdges);
  const ranked = orderRes.order.map((idx, rankPos) => ({
    ...scored[idx],
    relationalRank: rankPos,
  }));

  const bundles = buildEvidenceBundles(
    scored.map((s) => ({
      id: s.key,
      echoSourceId: s.echoSourceId ?? s.sourceId ?? null,
      v: s.positiveActivation,
      u: s.positiveActivation,
      directScore: s.baseActivation,
    })),
    allEdges.filter((e) => e && e.polarity !== -1 && e.kind !== 'supersedes' && e.kind !== 'conflict_supersede'),
    mergedOpts.protectedSet ?? null,
    mergedOpts.hardGroups ?? [],
    mergedOpts.budget ?? { maxSlots: list.length },
  );

  return {
    status: 'ok',
    ranked,
    activeSupersedes: validDagEdges,
    bundles,
    diagnostics: {
      frameId: activeFrame?.frameId ?? null,
      inputNormalized: Boolean(activeFrame?.inputNormalized),
      directionStatsSource: kernel.directionStatsSource,
      anchorCount: kernel.anchorIndices.length,
      localEdges: kernel.localEdges,
      dedupedEdges: kernel.dedupedEdges,
      truncatedEdges: kernel.truncatedEdges,
      rawMaxIn: kernel.rawMaxIn,
      rawMaxOut: kernel.rawMaxOut,
      actualKappaIn: kernel.actualKappaIn,
      actualKappaOut: kernel.actualKappaOut,
      scale: kernel.scale,
      rho: iter.rho,
      hops: iter.hops,
      maxHops: iter.maxHops,
      residual: iter.residual,
      certifiedErrorBound: iter.certifiedErrorBound,
      posteriorErrorBound: iter.posteriorErrorBound,
      aPrioriErrorBound: iter.aPrioriErrorBound,
      converged: iter.converged,
      truncated: iter.truncated,
      activeSupersedesCount: validDagEdges.length,
      cycleEdgesStripped: sccRes.cyclicEdges.length,
      skippedInvalid: skippedInvalidSupersedes + sccRes.skippedInvalid + orderRes.skippedInvalid,
      cycleBroken: sccRes.cyclic || orderRes.cyclic,
      cyclicSupersessionIgnored: sccRes.cyclic || orderRes.cyclic,
    },
  };
}

/**
 * Paired loss-difference PAC-Bayes-kl upper bound on D_i = L_{E,i} - L_{A,i} in [-1, 1].
 * Affinely maps [-1, 1] -> [0, 1], computes the Bernoulli-KL upper bound via pacBayesRiskUpper,
 * and maps the upper bound back to [-1, 1].
 *
 * Supports `hypothesisCount: 6` for the v4.3 six-arm pre-registered ablation matrix while
 * retaining the legacy default `5` for backward compatibility with five-arm callers.
 */
export function pacBayesPairedUpperBound(diffs, { hypothesisCount = 5, delta = 0.05 } = {}) {
  requireArrayLike(diffs, 'diffs');
  const hCount = Number(hypothesisCount);
  const dVal = Number(delta);
  if (!Number.isFinite(hCount) || hCount < 1) {
    throw new RangeError('hypothesisCount must be finite and >= 1');
  }
  if (!Number.isFinite(dVal) || !(dVal > 0 && dVal < 1)) {
    throw new RangeError('delta must be in (0, 1)');
  }
  const n = diffs.length;
  if (n === 0) {
    return {
      valid: false,
      sampleCount: 0,
      hypothesisCount: hCount,
      delta: dVal,
      klComplexity: Math.log(hCount),
      empiricalMean: 0,
      mappedMean: 0.5,
      mappedUpperBound: 1,
      upperBound: 1,
      nonInferior: false,
    };
  }
  let sumDiff = 0;
  for (let i = 0; i < n; i += 1) {
    const x = Number(diffs[i]);
    if (!Number.isFinite(x) || x < -1 || x > 1) {
      throw new RangeError(`paired loss diff at index ${i} must be finite and in [-1, 1]`);
    }
    sumDiff += x;
  }
  const empiricalMean = sumDiff / n;
  const mappedMean = clamp((empiricalMean + 1) / 2, 0, 1);
  const mappedUpperBound = pacBayesRiskUpper(mappedMean, hCount, n, dVal);
  const upperBound = clamp(2 * mappedUpperBound - 1, -1, 1);
  return {
    valid: true,
    sampleCount: n,
    hypothesisCount: hCount,
    delta: dVal,
    klComplexity: Math.log(hCount),
    empiricalMean,
    mappedMean,
    mappedUpperBound,
    upperBound,
    nonInferior: upperBound <= 0,
  };
}
