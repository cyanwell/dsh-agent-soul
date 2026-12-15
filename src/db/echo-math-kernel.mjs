/**
 * Deterministic, dependency-free math primitives for ECHO retrieval.
 *
 * The module is deliberately side-effect free. Callers own any coefficient
 * reuse by passing a plan returned from precomputeChebyshevHeatCoefficients.
 */

const EPSILON = 1e-12;
const MAX_SIMPLEX_DIMENSION = 8;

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
