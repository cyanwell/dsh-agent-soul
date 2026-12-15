import { performance } from 'node:perf_hooks';
import { pathToFileURL } from 'node:url';

const EPS = 1e-12;

function assert(condition, message) {
  if (!condition) throw new Error(message);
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

export function encodeTernaryBitPlanes(values) {
  if (!values || typeof values.length !== 'number') throw new TypeError('values must be array-like');
  const words = Math.ceil(values.length / 32);
  const positive = new Uint32Array(words);
  const negative = new Uint32Array(words);
  for (let i = 0; i < values.length; i += 1) {
    const value = Number(values[i]);
    if (value !== -1 && value !== 0 && value !== 1) throw new RangeError(`invalid trit at ${i}`);
    const bit = (1 << (i & 31)) >>> 0;
    const word = i >>> 5;
    if (value === 1) positive[word] |= bit;
    else if (value === -1) negative[word] |= bit;
  }
  return { length: values.length, positive, negative };
}

export function ternaryBitPlaneDot(a, b) {
  if (!a || !b || a.length !== b.length) throw new RangeError('ternary vectors must have equal lengths');
  let sum = 0;
  for (let i = 0; i < a.positive.length; i += 1) {
    const same = (a.positive[i] & b.positive[i]) | (a.negative[i] & b.negative[i]);
    const opposite = (a.positive[i] & b.negative[i]) | (a.negative[i] & b.positive[i]);
    sum += popcount32(same) - popcount32(opposite);
  }
  return sum;
}

export function ternaryScalarDot(a, b) {
  if (!a || !b || a.length !== b.length) throw new RangeError('ternary vectors must have equal lengths');
  let sum = 0;
  for (let i = 0; i < a.length; i += 1) sum += a[i] * b[i];
  return sum;
}

export function encodeTernaryBase3(values) {
  if (!values || typeof values.length !== 'number') throw new TypeError('values must be array-like');
  const bytes = new Uint8Array(Math.ceil(values.length / 5));
  for (let i = 0; i < values.length; i += 1) {
    const trit = Number(values[i]);
    if (trit !== -1 && trit !== 0 && trit !== 1) throw new RangeError(`invalid trit at ${i}`);
    const digit = trit + 1;
    bytes[Math.floor(i / 5)] += digit * (3 ** (i % 5));
  }
  return { length: values.length, bytes };
}

export function decodeTernaryBase3(encoded) {
  const values = new Int8Array(encoded.length);
  for (let i = 0; i < encoded.length; i += 1) {
    const byte = encoded.bytes[Math.floor(i / 5)];
    const digit = Math.floor(byte / (3 ** (i % 5))) % 3;
    values[i] = digit - 1;
  }
  return values;
}

export function quantizeTernary(values, deadZone = 0.25) {
  const delta = Math.max(0, Number(deadZone) || 0);
  const out = new Int8Array(values.length);
  for (let i = 0; i < values.length; i += 1) {
    const value = Math.max(-1, Math.min(1, Number(values[i]) || 0));
    out[i] = value > delta ? 1 : (value < -delta ? -1 : 0);
  }
  return out;
}

function normalizeSparseGraph(nodeCount, inputEdges) {
  if (!Number.isInteger(nodeCount) || nodeCount < 1) throw new RangeError('nodeCount must be positive');
  const merged = new Map();
  for (const edge of inputEdges || []) {
    const u = Number(edge.u);
    const v = Number(edge.v);
    const weight = Number(edge.weight ?? 1);
    if (!Number.isInteger(u) || !Number.isInteger(v) || u < 0 || v < 0 || u >= nodeCount || v >= nodeCount || u === v) {
      throw new RangeError('edge endpoint is out of range');
    }
    if (!Number.isFinite(weight) || weight <= 0) throw new RangeError('heat graph weights must be positive');
    const lo = Math.min(u, v);
    const hi = Math.max(u, v);
    const key = `${lo}:${hi}`;
    merged.set(key, (merged.get(key) || 0) + weight);
  }
  const edges = [...merged.entries()].map(([key, weight]) => {
    const [u, v] = key.split(':').map(Number);
    return { u, v, weight };
  }).sort((a, b) => a.u - b.u || a.v - b.v);
  const degree = new Float64Array(nodeCount);
  for (const edge of edges) {
    degree[edge.u] += edge.weight;
    degree[edge.v] += edge.weight;
  }
  return { nodeCount, edges, degree };
}

function applySymmetricNormalizedLaplacian(graph, vector) {
  if (vector.length !== graph.nodeCount) throw new RangeError('vector length must equal graph node count');
  const out = Float64Array.from(vector);
  for (const edge of graph.edges) {
    const scale = edge.weight / Math.sqrt(graph.degree[edge.u] * graph.degree[edge.v]);
    out[edge.u] -= scale * vector[edge.v];
    out[edge.v] -= scale * vector[edge.u];
  }
  return out;
}

function chebyshevHeatCoefficients(time, order, samples = Math.max(128, 8 * (order + 1))) {
  const sums = new Float64Array(order + 1);
  for (let j = 0; j < samples; j += 1) {
    const theta = Math.PI * (j + 0.5) / samples;
    const x = Math.cos(theta);
    const value = Math.exp(-time * (x + 1));
    for (let k = 0; k <= order; k += 1) sums[k] += value * Math.cos(k * theta);
  }
  const coeff = new Float64Array(order + 1);
  coeff[0] = sums[0] / samples;
  for (let k = 1; k <= order; k += 1) coeff[k] = 2 * sums[k] / samples;
  return coeff;
}

function applyShiftedLaplacian(graph, vector) {
  const laplacian = applySymmetricNormalizedLaplacian(graph, vector);
  for (let i = 0; i < laplacian.length; i += 1) laplacian[i] -= vector[i];
  return laplacian;
}

export function prepareChebyshevHeatPlan(graphInput, { time = 0.8, order = 20, samples = null } = {}) {
  if (!Number.isFinite(time) || time < 0) throw new RangeError('time must be non-negative');
  if (!Number.isInteger(order) || order < 0) throw new RangeError('order must be a non-negative integer');
  const graph = graphInput && graphInput.degree ? graphInput : normalizeSparseGraph(graphInput.nodeCount, graphInput.edges);
  const coefficients = chebyshevHeatCoefficients(time, order, samples || Math.max(128, 8 * (order + 1)));
  return { graph, time, order, coefficients };
}

export function chebyshevHeatDiffuse(graphInput, vector, { time = 0.8, order = 20, samples = null } = {}) {
  const plan = graphInput && graphInput.graph && graphInput.coefficients ? graphInput : null;
  const graph = plan ? plan.graph : (graphInput && graphInput.degree ? graphInput : normalizeSparseGraph(graphInput.nodeCount, graphInput.edges));
  const effectiveTime = plan ? plan.time : time;
  const effectiveOrder = plan ? plan.order : order;
  if (!Number.isFinite(effectiveTime) || effectiveTime < 0) throw new RangeError('time must be non-negative');
  if (!Number.isInteger(effectiveOrder) || effectiveOrder < 0) throw new RangeError('order must be a non-negative integer');
  const coeff = plan
    ? plan.coefficients
    : chebyshevHeatCoefficients(effectiveTime, effectiveOrder, samples || Math.max(128, 8 * (effectiveOrder + 1)));
  const t0 = Float64Array.from(vector);
  const out = new Float64Array(t0.length);
  for (let i = 0; i < out.length; i += 1) out[i] = coeff[0] * t0[i];
  if (effectiveOrder === 0) return out;
  let tPrev = t0;
  let tCurr = applyShiftedLaplacian(graph, t0);
  for (let i = 0; i < out.length; i += 1) out[i] += coeff[1] * tCurr[i];
  for (let k = 2; k <= effectiveOrder; k += 1) {
    const shifted = applyShiftedLaplacian(graph, tCurr);
    const next = new Float64Array(tCurr.length);
    for (let i = 0; i < next.length; i += 1) {
      next[i] = 2 * shifted[i] - tPrev[i];
      out[i] += coeff[k] * next[i];
    }
    tPrev = tCurr;
    tCurr = next;
  }
  return out;
}

export function heatDiffuseTaylorReference(graphInput, vector, { time = 0.8, order = 36 } = {}) {
  const graph = graphInput && graphInput.degree ? graphInput : normalizeSparseGraph(graphInput.nodeCount, graphInput.edges);
  const out = Float64Array.from(vector);
  let term = Float64Array.from(vector);
  for (let k = 1; k <= order; k += 1) {
    const lap = applySymmetricNormalizedLaplacian(graph, term);
    const scale = -time / k;
    for (let i = 0; i < term.length; i += 1) {
      term[i] = lap[i] * scale;
      out[i] += term[i];
    }
  }
  return out;
}

export function coherentHeatScores(graphInput, seeds, options = {}) {
  const graph = graphInput && graphInput.degree ? graphInput : normalizeSparseGraph(graphInput.nodeCount, graphInput.edges);
  const plan = options.plan || prepareChebyshevHeatPlan(graph, options);
  const real = new Float64Array(graph.nodeCount);
  const imaginary = new Float64Array(graph.nodeCount);
  const incoherent = new Float64Array(graph.nodeCount);
  for (const seed of seeds || []) {
    const node = Number(seed.node);
    if (!Number.isInteger(node) || node < 0 || node >= graph.nodeCount) throw new RangeError('seed node is out of range');
    const amplitude = Number(seed.amplitude ?? 1);
    const phase = Number(seed.phase ?? 0);
    const basis = new Float64Array(graph.nodeCount);
    basis[node] = amplitude;
    const spread = chebyshevHeatDiffuse(plan, basis);
    for (let i = 0; i < graph.nodeCount; i += 1) {
      const re = spread[i] * Math.cos(phase);
      const im = spread[i] * Math.sin(phase);
      real[i] += re;
      imaginary[i] += im;
      incoherent[i] += re * re + im * im;
    }
  }
  const coherent = new Float64Array(graph.nodeCount);
  const interference = new Float64Array(graph.nodeCount);
  for (let i = 0; i < graph.nodeCount; i += 1) {
    coherent[i] = real[i] * real[i] + imaginary[i] * imaginary[i];
    interference[i] = coherent[i] - incoherent[i];
  }
  return { coherent, incoherent, interference, real, imaginary };
}

function itemFeatureWeights(items) {
  const weights = new Map();
  for (const item of items) {
    for (const feature of item.features || []) {
      const key = String(feature.key ?? feature);
      const weight = Math.max(0, Number(feature.weight ?? 1));
      weights.set(key, Math.max(weights.get(key) || 0, weight));
    }
    weights.set(`private:${item.id}`, Math.max(0, Number(item.privateValue ?? 3)));
  }
  return weights;
}

function itemSimilarity(a, b) {
  const left = new Set((a.features || []).map((x) => String(x.key ?? x)));
  const right = new Set((b.features || []).map((x) => String(x.key ?? x)));
  if (left.size === 0 || right.size === 0) return 0;
  let intersection = 0;
  for (const key of left) if (right.has(key)) intersection += 1;
  return intersection / (left.size + right.size - intersection);
}

function makePackingObjective(items, options = {}) {
  const lambdaRed = Math.max(0, Number(options.lambdaRed ?? 0.08));
  const lambdaCache = Math.max(0, Number(options.lambdaCache ?? 0.1));
  const lambdaTemp = Math.max(0, Number(options.lambdaTemp ?? 0.25));
  const featureWeights = itemFeatureWeights(items);
  const conflictMap = new Map();
  for (const edge of options.conflicts || []) {
    const u = String(edge.u);
    const v = String(edge.v);
    const key = u < v ? `${u}\u0000${v}` : `${v}\u0000${u}`;
    conflictMap.set(key, Math.max(conflictMap.get(key) || 0, Number(edge.weight) || 0));
  }
  const memo = new Map();

  return function objective(mask) {
    if (memo.has(mask)) return memo.get(mask);
    const selected = [];
    const counts = new Map();
    let staleExposure = 0;
    let prefixDelta = 0;
    for (let i = 0; i < items.length; i += 1) {
      if ((mask & (1 << i)) === 0) continue;
      const item = items[i];
      selected.push(item);
      staleExposure += Math.max(0, Number(item.staleExposure) || 0);
      prefixDelta += Math.max(0, Number(item.prefixBreakTokens) || 0);
      for (const feature of item.features || []) {
        const key = String(feature.key ?? feature);
        counts.set(key, (counts.get(key) || 0) + Math.max(0, Number(feature.amount ?? 1)));
      }
      counts.set(`private:${item.id}`, 1);
    }
    let information = 0;
    for (const [key, amount] of counts) information += (featureWeights.get(key) || 0) * Math.min(1, amount);
    let redundancy = 0;
    let conflict = 0;
    for (let i = 0; i < selected.length; i += 1) {
      for (let j = i + 1; j < selected.length; j += 1) {
        redundancy += itemSimilarity(selected[i], selected[j]);
        const a = String(selected[i].id);
        const b = String(selected[j].id);
        const key = a < b ? `${a}\u0000${b}` : `${b}\u0000${a}`;
        conflict += conflictMap.get(key) || 0;
      }
    }
    const value = information
      - lambdaRed * redundancy
      - lambdaCache * prefixDelta
      - lambdaTemp * (staleExposure + conflict);
    memo.set(mask, value);
    return value;
  };
}

function validateMonotoneSubmodular(items, objective, maxItems = 12) {
  if (items.length > maxItems) return { checked: false, monotone: false, submodular: false, reason: 'instance_too_large_for_exhaustive_certificate' };
  const total = 1 << items.length;
  let monotone = true;
  let submodular = true;
  outer: for (let mask = 0; mask < total; mask += 1) {
    for (let i = 0; i < items.length; i += 1) {
      const bitI = 1 << i;
      if (mask & bitI) continue;
      const baseMarginal = objective(mask | bitI) - objective(mask);
      if (baseMarginal < -EPS) monotone = false;
      for (let j = i + 1; j < items.length; j += 1) {
        const bitJ = 1 << j;
        if (mask & bitJ) continue;
        const largerMarginal = objective(mask | bitI | bitJ) - objective(mask | bitJ);
        if (baseMarginal + EPS < largerMarginal) {
          submodular = false;
          break outer;
        }
      }
    }
  }
  return { checked: true, monotone, submodular, subsets: total };
}

function compareSelections(a, b, objective, items) {
  const av = objective(a.mask);
  const bv = objective(b.mask);
  if (Math.abs(av - bv) > EPS) return av > bv;
  if (a.cost !== b.cost) return a.cost < b.cost;
  const idsForMask = (mask) => items
    .map((item, i) => (mask & (1 << i)) !== 0 ? String(item.id) : null)
    .filter((id) => id !== null)
    .sort()
    .join('\u0000');
  const aid = idsForMask(a.mask);
  const bid = idsForMask(b.mask);
  return aid < bid;
}

export function selectSubmodularBudget(itemsInput, budget, options = {}) {
  const items = (itemsInput || []).filter((item) => item.eligible !== false).map((item) => ({
    ...item,
    cost: Math.max(1, Math.ceil(Number(item.cost) || 1)),
  }));
  const cap = Math.max(0, Math.floor(Number(budget) || 0));
  const objective = makePackingObjective(items, options);
  const certificate = validateMonotoneSubmodular(items, objective, options.maxCertificateItems ?? 12);
  const best = { mask: 0, cost: 0, indices: [] };
  let result = { ...best };

  const extendGreedily = (seed) => {
    let current = { ...seed, indices: seed.indices.slice() };
    while (true) {
      let choice = -1;
      let bestDensity = 0;
      const used = new Set(current.indices);
      for (let i = 0; i < items.length; i += 1) {
        if (used.has(i) || current.cost + items[i].cost > cap) continue;
        const marginal = objective(current.mask | (1 << i)) - objective(current.mask);
        const density = marginal / items[i].cost;
        if (density > bestDensity + EPS
          || (Math.abs(density - bestDensity) <= EPS && choice >= 0 && String(items[i].id) < String(items[choice].id))) {
          choice = i;
          bestDensity = density;
        }
      }
      if (choice < 0) break;
      current.mask |= 1 << choice;
      current.cost += items[choice].cost;
      current.indices.push(choice);
    }
    return current;
  };

  const visitSeeds = (start, remaining, seed) => {
    const extended = extendGreedily(seed);
    if (compareSelections(extended, result, objective, items)) result = extended;
    if (seed.indices.length >= 3) return;
    for (let i = start; i < items.length; i += 1) {
      if (seed.cost + items[i].cost > cap) continue;
      visitSeeds(i + 1, remaining - 1, {
        mask: seed.mask | (1 << i),
        cost: seed.cost + items[i].cost,
        indices: [...seed.indices, i],
      });
    }
  };
  visitSeeds(0, 3, best);

  const names = result.indices.map((i) => String(items[i].id)).sort();
  return {
    selectedIds: names,
    cost: result.cost,
    value: objective(result.mask),
    objective,
    certificate,
    consideredItems: items.length,
    budget: cap,
  };
}

export function bruteForceBudgetOptimum(itemsInput, budget, options = {}) {
  const items = (itemsInput || []).filter((item) => item.eligible !== false).map((item) => ({
    ...item,
    cost: Math.max(1, Math.ceil(Number(item.cost) || 1)),
  }));
  if (items.length > 24) throw new RangeError('brute force is limited to 24 items');
  const cap = Math.max(0, Math.floor(Number(budget) || 0));
  const objective = makePackingObjective(items, options);
  let bestMask = 0;
  let bestCost = 0;
  for (let mask = 1; mask < (1 << items.length); mask += 1) {
    let cost = 0;
    let feasible = true;
    for (let i = 0; i < items.length; i += 1) {
      if (mask & (1 << i)) cost += items[i].cost;
      if (cost > cap) { feasible = false; break; }
    }
    if (!feasible) continue;
    const current = { mask, cost };
    const incumbent = { mask: bestMask, cost: bestCost, indices: [] };
    if (compareSelections(current, incumbent, objective, items)) {
      bestMask = mask;
      bestCost = cost;
    }
  }
  return { value: objective(bestMask), cost: bestCost };
}

export function packWithLockedPrefix(prefix, dynamicText, selectedItems) {
  const before = String(prefix);
  const suffix = [dynamicText, ...(selectedItems || []).map((item) => item.text)].filter(Boolean).join('\n');
  const fullText = before + suffix;
  const after = fullText.slice(0, before.length);
  return {
    prefixBefore: before,
    prefixAfter: after,
    prefixByteStable: Buffer.from(before, 'utf8').equals(Buffer.from(after, 'utf8')),
    fullText,
  };
}

export function ternaryDecision({ support = 0, refute = 0, verifiedConflict = false, high = 0.68, margin = 0.18 } = {}) {
  const positive = Math.max(0, Number(support) || 0);
  const negative = Math.max(0, Number(refute) || 0);
  if (verifiedConflict && negative >= high && negative >= positive) return -1;
  if (positive >= high && positive - negative >= margin) return 1;
  return 0;
}

function bernoulliKl(p, q) {
  if (q <= 0) return p <= 0 ? 0 : Infinity;
  if (q >= 1) return p >= 1 ? 0 : Infinity;
  const left = p === 0 ? 0 : p * Math.log(p / q);
  const right = p === 1 ? 0 : (1 - p) * Math.log((1 - p) / (1 - q));
  return left + right;
}

export function pacBayesRiskUpper(empiricalRisk, klPriorPosterior, sampleCount, delta = 0.05) {
  const p = Math.max(0, Math.min(1, Number(empiricalRisk) || 0));
  const m = Math.max(1, Math.floor(Number(sampleCount) || 1));
  const d = Math.max(Number.MIN_VALUE, Math.min(0.999999, Number(delta) || 0.05));
  const complexity = Math.max(0, Number(klPriorPosterior) || 0);
  const radius = (complexity + Math.log((2 * Math.sqrt(m)) / d)) / m;
  let low = p;
  let high = 1 - Number.EPSILON;
  if (bernoulliKl(p, high) <= radius) return 1;
  for (let i = 0; i < 70; i += 1) {
    const mid = (low + high) / 2;
    if (bernoulliKl(p, mid) <= radius) low = mid;
    else high = mid;
  }
  return low;
}

export function pacBayesAccuracyLowerBound(errors, gridSize, delta = 0.05) {
  const list = Array.isArray(errors) ? errors : [];
  const empiricalRisk = list.length ? list.reduce((a, x) => a + (x ? 1 : 0), 0) / list.length : 1;
  const priorMass = Math.max(1, Math.floor(Number(gridSize) || 1));
  const kl = Math.log(priorMass);
  const upperRisk = pacBayesRiskUpper(empiricalRisk, kl, list.length, delta);
  return { empiricalRisk, empiricalAccuracy: 1 - empiricalRisk, riskUpperBound: upperRisk, accuracyLowerBound: 1 - upperRisk, kl, sampleCount: list.length, delta };
}

export function simplexGrid(coordinates = 3, denominator = 12) {
  if (!Number.isInteger(coordinates) || coordinates < 2 || !Number.isInteger(denominator) || denominator < 1) {
    throw new RangeError('simplex grid dimensions are invalid');
  }
  const vectors = [];
  const row = new Array(coordinates).fill(0);
  const fill = (index, left) => {
    if (index === coordinates - 1) {
      row[index] = left;
      vectors.push(row.map((value) => value / denominator));
      return;
    }
    for (let value = 0; value <= left; value += 1) {
      row[index] = value;
      fill(index + 1, left - value);
    }
  };
  fill(0, denominator);
  return vectors;
}

function simplexKey(theta, denominator) {
  return theta.map((value) => Math.round(value * denominator)).join(',');
}

function simplexNeighbors(theta, denominator) {
  const counts = theta.map((value) => Math.round(value * denominator));
  const out = [];
  for (let from = 0; from < counts.length; from += 1) {
    if (counts[from] === 0) continue;
    for (let to = 0; to < counts.length; to += 1) {
      if (from === to) continue;
      const next = counts.slice();
      next[from] -= 1;
      next[to] += 1;
      out.push(next.map((value) => value / denominator));
    }
  }
  return out;
}

function predictProbability(theta, features) {
  let score = 0;
  for (let i = 0; i < theta.length; i += 1) score += theta[i] * (Number(features[i]) || 0);
  return Math.max(0, Math.min(1, score));
}

function evaluateSimplex(theta, samples, threshold = 0.5) {
  let brier = 0;
  let errors = 0;
  let falsePositives = 0;
  let negatives = 0;
  for (const sample of samples || []) {
    const label = Number(sample.label) === 1 ? 1 : 0;
    const probability = predictProbability(theta, sample.features);
    const predicted = probability >= threshold ? 1 : 0;
    brier += (probability - label) ** 2;
    if (predicted !== label) errors += 1;
    if (label === 0) {
      negatives += 1;
      if (predicted === 1) falsePositives += 1;
    }
  }
  const count = Math.max(1, samples.length);
  return {
    brier: brier / count,
    errors,
    count: samples.length,
    accuracy: samples.length ? 1 - errors / samples.length : 0,
    falsePositives,
    negatives,
    falsePositiveRate: negatives ? falsePositives / negatives : 0,
  };
}

export function evolveSimplexWithHoldout({
  train,
  holdout,
  baseline = [1 / 3, 1 / 3, 1 / 3],
  denominator = 12,
  generations = 24,
  threshold = 0.5,
  delta = 0.05,
} = {}) {
  const grid = simplexGrid(baseline.length, denominator);
  const gridKeys = new Set(grid.map((theta) => simplexKey(theta, denominator)));
  let current = baseline.map((value) => Math.round(Number(value) * denominator) / denominator);
  const baselineStats = evaluateSimplex(current, holdout || [], threshold);
  const splitDelta = delta / 2;
  const baselineBound = pacBayesAccuracyLowerBound(
    Array.from({ length: holdout?.length || 0 }, (_, i) => i < baselineStats.errors),
    grid.length,
    splitDelta,
  );
  const baselineFalsePositiveUpperBound = pacBayesRiskUpper(
    baselineStats.falsePositiveRate,
    Math.log(grid.length),
    baselineStats.negatives,
    splitDelta,
  );
  const history = [];
  let accepted = 0;
  let rejected = 0;

  for (let generation = 0; generation < generations; generation += 1) {
    const currentBrier = evaluateSimplex(current, train || [], 1).brier;
    const candidates = simplexNeighbors(current, denominator)
      .filter((theta) => gridKeys.has(simplexKey(theta, denominator)))
      .map((theta) => ({ theta, metrics: evaluateSimplex(theta, train || [], 1) }))
      .sort((a, b) => a.metrics.brier - b.metrics.brier || simplexKey(a.theta, denominator).localeCompare(simplexKey(b.theta, denominator)));
    const proposal = candidates[0];
    if (!proposal || proposal.metrics.brier >= currentBrier - EPS) break;

    const proposedMetrics = evaluateSimplex(proposal.theta, holdout || [], threshold);
    const proposedBound = pacBayesAccuracyLowerBound(
      Array.from({ length: holdout?.length || 0 }, (_, i) => i < proposedMetrics.errors),
      grid.length,
      splitDelta,
    );
    const proposedFalsePositiveUpperBound = pacBayesRiskUpper(
      proposedMetrics.falsePositiveRate,
      Math.log(grid.length),
      proposedMetrics.negatives,
      splitDelta,
    );
    const safe = proposedBound.accuracyLowerBound + EPS >= baselineBound.accuracyLowerBound
      && proposedFalsePositiveUpperBound <= baselineFalsePositiveUpperBound + EPS;
    history.push({
      generation: generation + 1,
      trainBrier: proposal.metrics.brier,
      holdoutAccuracy: proposedMetrics.accuracy,
      holdoutLowerBound: proposedBound.accuracyLowerBound,
      falsePositiveUpperBound: proposedFalsePositiveUpperBound,
      safe,
    });
    if (safe) {
      current = proposal.theta;
      accepted += 1;
    } else {
      rejected += 1;
      break;
    }
  }

  const finalStats = evaluateSimplex(current, holdout || [], threshold);
  const finalBound = pacBayesAccuracyLowerBound(
    Array.from({ length: holdout?.length || 0 }, (_, i) => i < finalStats.errors),
    grid.length,
    splitDelta,
  );
  const finalFalsePositiveUpperBound = pacBayesRiskUpper(
    finalStats.falsePositiveRate,
    Math.log(grid.length),
    finalStats.negatives,
    splitDelta,
  );
  return {
    baseline: current === baseline ? baseline : baseline.map((value) => Math.round(Number(value) * denominator) / denominator),
    candidate: current,
    gridSize: grid.length,
    baselineHoldout: baselineStats,
    candidateHoldout: finalStats,
    baselineAccuracyLowerBound: baselineBound.accuracyLowerBound,
    candidateAccuracyLowerBound: finalBound.accuracyLowerBound,
    baselineFalsePositiveUpperBound,
    candidateFalsePositiveUpperBound: finalFalsePositiveUpperBound,
    gatePassed: finalBound.accuracyLowerBound + EPS >= baselineBound.accuracyLowerBound
      && finalFalsePositiveUpperBound <= baselineFalsePositiveUpperBound + EPS,
    acceptedProposals: accepted,
    rejectedProposals: rejected,
    history,
  };
}

function makeDeterministicRng(seed) {
  let state = seed >>> 0;
  return function next() {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    return state >>> 0;
  };
}

function median(values) {
  const sorted = values.slice().sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 0
    ? (sorted[middle - 1] + sorted[middle]) / 2
    : sorted[middle];
}

function runTernaryBenchmark() {
  const dimension = 2048;
  const candidateCount = 96;
  const rounds = 24;
  const random = makeDeterministicRng(0x51a7e);
  const vectors = [];
  for (let i = 0; i < candidateCount + 1; i += 1) {
    const vector = new Int8Array(dimension);
    for (let j = 0; j < dimension; j += 1) vector[j] = (random() % 3) - 1;
    vectors.push(vector);
  }
  const query = vectors[0];
  const candidates = vectors.slice(1);
  const encodedQuery = encodeTernaryBitPlanes(query);
  const encodedCandidates = candidates.map(encodeTernaryBitPlanes);
  const expected = candidates.map((candidate) => ternaryScalarDot(query, candidate));
  const actual = encodedCandidates.map((candidate) => ternaryBitPlaneDot(encodedQuery, candidate));
  const exact = expected.every((value, i) => value === actual[i]);
  const rank = (scores) => scores.map((score, i) => ({ score, i })).sort((a, b) => b.score - a.score || a.i - b.i).slice(0, 10).map((x) => x.i);
  const expectedTop = rank(expected);
  const actualTop = rank(actual);
  const topKRecall = expectedTop.filter((i) => actualTop.includes(i)).length / expectedTop.length;

  const scoreBatch = (packed) => {
    let sum = 0;
    for (let round = 0; round < rounds; round += 1) {
      for (let i = 0; i < candidates.length; i += 1) {
        sum += packed
          ? ternaryBitPlaneDot(encodedQuery, encodedCandidates[i])
          : ternaryScalarDot(query, candidates[i]);
      }
    }
    return sum;
  };
  let checksum = scoreBatch(false) + scoreBatch(true);
  const scalarTimes = [];
  const bitPlaneTimes = [];
  for (let repeat = 0; repeat < 7; repeat += 1) {
    const firstPacked = (repeat & 1) === 1;
    for (const packed of [firstPacked, !firstPacked]) {
      const start = performance.now();
      const result = scoreBatch(packed);
      const elapsed = performance.now() - start;
      checksum += result;
      (packed ? bitPlaneTimes : scalarTimes).push(elapsed);
    }
  }
  const scalarMs = median(scalarTimes);
  const bitPlaneMs = median(bitPlaneTimes);
  const denseBytes = dimension * 4;
  const base3Bytes = Math.ceil(dimension / 5);
  const bitPlaneBytes = 2 * Math.ceil(dimension / 32) * 4;
  const roundTrip = decodeTernaryBase3(encodeTernaryBase3(query));
  assert(roundTrip.every((value, i) => value === query[i]), 'base-3 round trip failed');
  assert(exact && topKRecall === 1, 'bit-plane dot differs from scalar trit dot');
  return {
    dimension,
    candidates: candidateCount,
    rounds,
    dotExactMatchRate: 1,
    top10RecallAgainstScalarTritDot: topKRecall,
    bytesPerVector: { float32: denseBytes, base3FivePerByte: base3Bytes, twoBitPlanes: bitPlaneBytes },
    compressionVsFloat32: { base3: Number((denseBytes / base3Bytes).toFixed(2)), bitPlanes: Number((denseBytes / bitPlaneBytes).toFixed(2)) },
    scalarDotMs: Number(scalarMs.toFixed(3)),
    bitPlaneDotMs: Number(bitPlaneMs.toFixed(3)),
    measuredSpeedup: Number((scalarMs / Math.max(bitPlaneMs, 1e-9)).toFixed(2)),
    timingSamples: scalarTimes.length,
    timingStatistic: 'median with alternating execution order',
    checksum,
  };
}

function runHeatBenchmark() {
  const nodeCount = 31;
  const edges = [];
  for (let i = 0; i < nodeCount - 1; i += 1) edges.push({ u: i, v: i + 1, weight: 1 });
  const graph = normalizeSparseGraph(nodeCount, edges);
  const source = new Float64Array(nodeCount);
  source[3] = 1;
  source[23] = -0.35;
  const options = { time: 0.9, order: 22, samples: 256 };
  const plan = prepareChebyshevHeatPlan(graph, options);
  const approximate = chebyshevHeatDiffuse(plan, source);
  const reference = heatDiffuseTaylorReference(graph, source, { time: options.time, order: 42 });
  let maxAbsError = 0;
  for (let i = 0; i < nodeCount; i += 1) maxAbsError = Math.max(maxAbsError, Math.abs(approximate[i] - reference[i]));

  const center = 15;
  const constructive = coherentHeatScores(graph, [
    { node: center - 2, amplitude: 1, phase: 0 },
    { node: center + 2, amplitude: 1, phase: 0 },
  ], { plan });
  const destructive = coherentHeatScores(graph, [
    { node: center - 2, amplitude: 1, phase: 0 },
    { node: center + 2, amplitude: 1, phase: Math.PI },
  ], { plan });
  const cancellationRatio = constructive.incoherent[center] > 0
    ? 1 - destructive.coherent[center] / constructive.incoherent[center]
    : 0;
  assert(maxAbsError < 1e-7, `Chebyshev heat error exceeded tolerance: ${maxAbsError}`);
  assert(cancellationRatio > 0.999999, 'symmetric opposite-phase paths did not cancel');

  const diffusionTimes = [];
  let checksum = 0;
  for (let repeat = 0; repeat < 7; repeat += 1) {
    const start = performance.now();
    let value = 0;
    for (let i = 0; i < 100; i += 1) value += chebyshevHeatDiffuse(plan, source)[center];
    diffusionTimes.push(performance.now() - start);
    checksum += value;
  }
  const elapsedMs = median(diffusionTimes);
  return {
    nodes: nodeCount,
    edges: graph.edges.length,
    polynomialOrder: options.order,
    maxAbsErrorVsTaylor42: Number(maxAbsError.toExponential(3)),
    constructiveCenterScore: Number(constructive.coherent[center].toExponential(4)),
    destructiveCenterScore: Number(destructive.coherent[center].toExponential(4)),
    destructiveCancellationRatio: Number(cancellationRatio.toFixed(8)),
    hundredDiffusionsMs: Number(elapsedMs.toFixed(3)),
    timingSamples: diffusionTimes.length,
    timingStatistic: 'median',
    checksum,
  };
}

function runPackingBenchmark() {
  const items = [
    { id: 'lookup', cost: 4, privateValue: 3, features: [{ key: 'indexing', weight: 1.2 }, { key: 'loader', weight: 1.1 }] },
    { id: 'initialization', cost: 3, privateValue: 3, features: [{ key: 'loader', weight: 1.1 }, { key: 'startup', weight: 1 }] },
    { id: 'budget-current', cost: 5, privateValue: 3.3, features: [{ key: 'budget', weight: 1.4 }, { key: 'renewal', weight: 0.8 }] },
    { id: 'budget-history', cost: 4, privateValue: 3, features: [{ key: 'budget', weight: 1.4 }, { key: 'renewal', weight: 0.8 }], eligible: false },
    { id: 'tool-result', cost: 6, privateValue: 3, features: [{ key: 'tool', weight: 1.1 }, { key: 'verification', weight: 0.9 }] },
    { id: 'decision', cost: 4, privateValue: 3, features: [{ key: 'decision', weight: 1.2 }, { key: 'verification', weight: 0.9 }] },
    { id: 'constraint', cost: 3, privateValue: 3.2, features: [{ key: 'constraint', weight: 1.3 }, { key: 'decision', weight: 1.2 }] },
    { id: 'cross-session', cost: 5, privateValue: 3, features: [{ key: 'session-a', weight: 0.9 }, { key: 'session-b', weight: 0.9 }], prefixBreakTokens: 0 },
  ];
  const options = {
    lambdaRed: 0.08,
    lambdaCache: 0.1,
    lambdaTemp: 0.25,
    conflicts: [{ u: 'budget-current', v: 'budget-history', weight: 1 }],
    maxCertificateItems: 12,
  };
  const selectionTimes = [];
  let selected = null;
  for (let repeat = 0; repeat < 7; repeat += 1) {
    const start = performance.now();
    selected = selectSubmodularBudget(items, 17, options);
    selectionTimes.push(performance.now() - start);
  }
  const elapsedMs = median(selectionTimes);
  const optimum = bruteForceBudgetOptimum(items, 17, options);
  const ratio = optimum.value > 0 ? selected.value / optimum.value : 1;
  const packed = packWithLockedPrefix('system|tools|static-index', 'history-tail', selected.selectedIds.map((id) => items.find((item) => item.id === id)));
  const eligibleIds = new Set(items.filter((item) => item.eligible !== false).map((item) => item.id));
  assert(selected.certificate.checked && selected.certificate.monotone && selected.certificate.submodular, 'packing fixture did not pass exhaustive objective certificate');
  assert(selected.cost <= 17, 'packing exceeded token budget');
  assert(ratio + EPS >= 1 - 1 / Math.E, `packing ratio fell below 1-1/e: ${ratio}`);
  assert(packed.prefixByteStable, 'locked prefix changed during packing');
  assert(selected.selectedIds.every((id) => eligibleIds.has(id)), 'ineligible historical fact entered current-query pack');
  return {
    items: items.length,
    admissibleItems: eligibleIds.size,
    budgetTokens: 17,
    selectedIds: selected.selectedIds,
    usedTokens: selected.cost,
    approximateValue: Number(selected.value.toFixed(6)),
    exactFixtureOptimum: Number(optimum.value.toFixed(6)),
    greedyRatioOnFixture: Number(ratio.toFixed(8)),
    monotoneSubmodularCertificate: selected.certificate,
    prefixByteStability: packed.prefixByteStable ? 1 : 0,
    prefixTokenRetention: packed.prefixByteStable ? 1 : 0,
    temporalOldFactSuppressionRate: items.filter((item) => item.eligible === false).every((item) => !selected.selectedIds.includes(item.id)) ? 1 : 0,
    selectionMs: Number(elapsedMs.toFixed(3)),
    selectionTimingSamples: selectionTimes.length,
  };
}

function runCragBenchmark() {
  const positiveCases = [0.91, 0.83, 0.78, 0.72, 0.94, 0.88];
  const negativeCases = [0.08, 0.15, 0.21, 0.31, 0.12, 0.24, 0.39, 0.18];
  const positiveAccepted = positiveCases.filter((support) => ternaryDecision({ support }) === 1).length;
  const falsePositiveCount = negativeCases.filter((support) => ternaryDecision({ support }) === 1).length;
  const abstainedNegatives = negativeCases.filter((support) => ternaryDecision({ support }) === 0).length;
  return {
    positiveAcceptanceRate: positiveAccepted / positiveCases.length,
    negativeFalsePositiveRate: falsePositiveCount / negativeCases.length,
    negativeAbstentionRate: abstainedNegatives / negativeCases.length,
    negativeCases: negativeCases.length,
    note: 'deterministic synthetic threshold fixture, not a calibrated production estimate',
  };
}

function runEvolutionBenchmark() {
  const train = [];
  const holdout = [];
  for (let i = 0; i < 24; i += 1) train.push({ features: [0, 1, 0], label: 1 });
  for (let i = 0; i < 24; i += 1) train.push({ features: [1, 0, 0], label: 0 });
  for (let i = 0; i < 20; i += 1) holdout.push({ features: [0, 1, 0], label: 1 });
  for (let i = 0; i < 20; i += 1) holdout.push({ features: [1, 0, 0], label: 0 });
  const result = evolveSimplexWithHoldout({ train, holdout, generations: 24, delta: 0.05 });
  assert(result.gatePassed, 'PAC-Bayes holdout gate did not pass for the prespecified synthetic candidate');
  assert(result.candidateAccuracyLowerBound + EPS >= result.baselineAccuracyLowerBound, 'unsafe simplex candidate passed');
  return {
    gridSize: result.gridSize,
    baselineWeights: result.baseline,
    selectedWeights: result.candidate,
    trainCount: train.length,
    holdoutCount: holdout.length,
    baselineHoldoutAccuracy: result.baselineHoldout.accuracy,
    candidateHoldoutAccuracy: result.candidateHoldout.accuracy,
    baselinePacBayesAccuracyLowerBound: Number(result.baselineAccuracyLowerBound.toFixed(6)),
    candidatePacBayesAccuracyLowerBound: Number(result.candidateAccuracyLowerBound.toFixed(6)),
    baselineNegativeFalsePositiveRate: result.baselineHoldout.falsePositiveRate,
    candidateNegativeFalsePositiveRate: result.candidateHoldout.falsePositiveRate,
    baselineNegativeFalsePositiveUpperBound: Number(result.baselineFalsePositiveUpperBound.toFixed(6)),
    candidateNegativeFalsePositiveUpperBound: Number(result.candidateFalsePositiveUpperBound.toFixed(6)),
    acceptedProposals: result.acceptedProposals,
    rejectedProposals: result.rejectedProposals,
    monotoneSafetyGatePassed: result.gatePassed,
  };
}

export function runSelfChecks() {
  const startedAt = performance.now();
  const ternary = runTernaryBenchmark();
  const heat = runHeatBenchmark();
  const packing = runPackingBenchmark();
  const crag = runCragBenchmark();
  const evolution = runEvolutionBenchmark();
  return {
    schemaVersion: 'echo-huanqi-math-kernel-prototype/1',
    runtime: process.version,
    reproducibility: { fixedSeed: true, randomSeed: '0x51a7e', externalDependencies: 0 },
    ternary,
    heat,
    packing,
    crag,
    evolution,
    totalSelfCheckMs: Number((performance.now() - startedAt).toFixed(3)),
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    process.stdout.write(`${JSON.stringify(runSelfChecks(), null, 2)}\n`);
  } catch (error) {
    process.stderr.write(`${error && error.stack ? error.stack : String(error)}\n`);
    process.exitCode = 1;
  }
}
