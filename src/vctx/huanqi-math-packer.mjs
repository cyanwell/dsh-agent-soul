import { createHash } from 'node:crypto';

const EPSILON = 1e-12;

function nonNegative(value, name, fallback = 0) {
  const number = value === undefined ? fallback : Number(value);
  if (!Number.isFinite(number) || number < 0) throw new RangeError(`${name} must be finite and non-negative`);
  return number;
}

function readCost(frame) {
  const raw = Number(frame.tokenCost ?? frame.cost ?? frame.tokens ?? 1);
  if (!Number.isFinite(raw) || raw <= 0) throw new RangeError('frame token costs must be positive and finite');
  return Math.max(1, Math.ceil(raw));
}

function readFeatures(frame) {
  const result = new Map();
  for (const feature of frame.features || []) {
    const keyValue = feature && typeof feature === 'object'
      ? (feature.key ?? feature.name ?? feature.value)
      : feature;
    if (keyValue === undefined || keyValue === null) continue;
    const key = String(keyValue);
    const weight = nonNegative(feature && typeof feature === 'object' ? feature.weight : undefined, 'feature weight', 1);
    const amount = nonNegative(feature && typeof feature === 'object' ? feature.amount : undefined, 'feature amount', 1);
    const prior = result.get(key);
    if (!prior || weight > prior.weight || (weight === prior.weight && amount > prior.amount)) {
      result.set(key, { key, weight, amount });
    }
  }
  return [...result.values()];
}

function pairKey(a, b) {
  const left = String(a);
  const right = String(b);
  return left < right ? `${left}\u0000${right}` : `${right}\u0000${left}`;
}

function normalizeConflicts(conflicts) {
  const result = new Map();
  for (const conflict of conflicts || []) {
    const left = conflict.u ?? conflict.source ?? conflict[0];
    const right = conflict.v ?? conflict.target ?? conflict[1];
    if (left === undefined || right === undefined) continue;
    const weight = nonNegative(conflict.weight, 'conflict weight', 1);
    const key = pairKey(left, right);
    result.set(key, Math.max(result.get(key) || 0, weight));
  }
  return result;
}

function frameId(frame, index) {
  return String(frame.id ?? frame.ptr ?? frame.pointer ?? index);
}

function suppressionReason(frame, historicalQuery) {
  if (frame.eligible === false) return 'ineligible';
  if (frame.authorized === false) return 'unauthorized';
  if (frame.integrityState === 'invalid') return 'integrity_invalid';
  if (!historicalQuery && (frame.superseded === true || frame.expired === true || frame.isCurrent === false)) {
    return 'superseded_or_expired_for_current_query';
  }
  return null;
}

function similarity(left, right) {
  const a = new Set(left.features.map((feature) => feature.key));
  const b = new Set(right.features.map((feature) => feature.key));
  if (a.size === 0 || b.size === 0) return 0;
  let shared = 0;
  for (const key of a) if (b.has(key)) shared += 1;
  return shared / (a.size + b.size - shared);
}

function heapBetter(left, right) {
  if (left.bound !== right.bound) return left.bound > right.bound;
  if (left.id !== right.id) return left.id < right.id;
  return left.index < right.index;
}

function heapPush(heap, value) {
  heap.push(value);
  let index = heap.length - 1;
  while (index > 0) {
    const parent = Math.floor((index - 1) / 2);
    if (!heapBetter(heap[index], heap[parent])) break;
    [heap[index], heap[parent]] = [heap[parent], heap[index]];
    index = parent;
  }
}

function heapPop(heap) {
  if (heap.length === 0) return undefined;
  const first = heap[0];
  const last = heap.pop();
  if (heap.length > 0) {
    heap[0] = last;
    let index = 0;
    while (true) {
      const left = index * 2 + 1;
      const right = left + 1;
      let best = index;
      if (left < heap.length && heapBetter(heap[left], heap[best])) best = left;
      if (right < heap.length && heapBetter(heap[right], heap[best])) best = right;
      if (best === index) break;
      [heap[index], heap[best]] = [heap[best], heap[index]];
      index = best;
    }
  }
  return first;
}

function makePreparedFrames(frames, options) {
  if (!Array.isArray(frames)) throw new TypeError('frames must be an array');
  const historicalQuery = options.queryMode === 'historical';
  const accepted = [];
  const suppressed = [];
  frames.forEach((frame, index) => {
    if (!frame || typeof frame !== 'object') throw new TypeError(`frame ${index} must be an object`);
    const reason = suppressionReason(frame, historicalQuery);
    if (reason) {
      suppressed.push({ id: frameId(frame, index), reason });
      return;
    }
    const features = readFeatures(frame);
    const churnCost = nonNegative(frame.prefixChurnCost ?? frame.prefixBreakTokens, 'prefixChurnCost', 0);
    const temporalPenalty = nonNegative(
      frame.temporalPenalty ?? frame.staleExposure ?? (frame.expired ? 1 : 0),
      'temporalPenalty',
      0,
    );
    accepted.push({
      frame,
      index,
      id: frameId(frame, index),
      cost: readCost(frame),
      features,
      featureKeys: new Set(features.map((feature) => feature.key)),
      privateValue: nonNegative(frame.privateValue ?? frame.informationGain ?? frame.infoGain, 'privateValue', 1),
      churnCost,
      temporalPenalty,
    });
  });
  return { accepted, suppressed };
}

function featureWeightsFor(items) {
  const weights = new Map();
  for (const item of items) {
    for (const feature of item.features) weights.set(feature.key, Math.max(weights.get(feature.key) || 0, feature.weight));
    weights.set(`\u0001private:${item.id}:${item.index}`, item.privateValue);
  }
  return weights;
}

function marginalValue(item, selected, coverage, weights, conflicts, lambdas) {
  let informationGain = 0;
  for (const feature of item.features) {
    const current = coverage.get(feature.key) || 0;
    const next = Math.min(1, current + feature.amount);
    informationGain += (weights.get(feature.key) || 0) * (next - current);
  }
  informationGain += weights.get(`\u0001private:${item.id}:${item.index}`) || 0;

  let redundancy = 0;
  let pairConflict = 0;
  for (const previous of selected) {
    redundancy += similarity(item, previous);
    pairConflict += conflicts.get(pairKey(item.id, previous.id)) || 0;
  }
  const prefixPenalty = lambdas.cache * item.churnCost;
  const temporalPenalty = lambdas.temporal * (item.temporalPenalty + pairConflict);
  const redundancyPenalty = lambdas.redundancy * redundancy;
  return {
    value: informationGain - prefixPenalty - temporalPenalty - redundancyPenalty,
    informationGain,
    prefixPenalty,
    temporalPenalty,
    redundancyPenalty,
  };
}

function summarizeSelection(items, selected, options, conflicts, weights) {
  const coverage = new Map();
  let informationGain = 0;
  let redundancyPenalty = 0;
  let prefixPenalty = 0;
  let temporalPenalty = 0;
  for (let index = 0; index < selected.length; index += 1) {
    const item = selected[index];
    const marginal = marginalValue(item, selected.slice(0, index), coverage, weights, conflicts, options);
    informationGain += marginal.informationGain;
    redundancyPenalty += marginal.redundancyPenalty;
    prefixPenalty += marginal.prefixPenalty;
    temporalPenalty += marginal.temporalPenalty;
    for (const feature of item.features) {
      coverage.set(feature.key, Math.min(1, (coverage.get(feature.key) || 0) + feature.amount));
    }
  }
  return {
    value: informationGain - redundancyPenalty - prefixPenalty - temporalPenalty,
    informationGain,
    redundancyPenalty,
    prefixPenalty,
    temporalPenalty,
  };
}

function byteBuffer(value) {
  if (value === undefined || value === null) return Buffer.alloc(0);
  if (Buffer.isBuffer(value)) return Buffer.from(value);
  if (value instanceof Uint8Array) return Buffer.from(value.buffer, value.byteOffset, value.byteLength);
  return Buffer.from(String(value), 'utf8');
}

/**
 * Lazy greedy cost-normalized joint context selection. Stale facts marked by
 * source metadata are suppressed for current queries. The locked prefix is
 * copied byte-for-byte and every selected frame is appended after it.
 */
export function packJointContext(frames, budget, options = {}) {
  const budgetTokens = Number(budget);
  if (!Number.isSafeInteger(budgetTokens) || budgetTokens < 0) throw new RangeError('budget must be a non-negative integer');
  const { accepted, suppressed } = makePreparedFrames(frames, options);
  const lambdas = {
    redundancy: nonNegative(options.lambdaRed, 'lambdaRed', 0.08),
    cache: nonNegative(options.lambdaCache, 'lambdaCache', 0.1),
    temporal: nonNegative(options.lambdaTemp, 'lambdaTemp', 0.25),
  };
  const conflicts = normalizeConflicts(options.conflicts);
  const featureWeights = featureWeightsFor(accepted);
  const selected = [];
  const coverage = new Map();
  const queue = [];
  const marginalFor = (item) => marginalValue(item, selected, coverage, featureWeights, conflicts, lambdas);
  for (const item of accepted) {
    const marginal = marginalFor(item).value;
    heapPush(queue, { item, index: item.index, id: item.id, bound: marginal / item.cost, evaluatedAt: 0 });
  }

  let usedTokens = 0;
  let selectionOrder = 0;
  while (queue.length > 0) {
    const entry = heapPop(queue);
    const item = entry.item;
    if (usedTokens + item.cost > budgetTokens) continue;
    const marginal = marginalFor(item);
    const density = marginal.value / item.cost;
    const currentBestBound = queue[0]?.bound ?? -Infinity;
    if (density + EPSILON < currentBestBound) {
      heapPush(queue, { ...entry, bound: density, evaluatedAt: selected.length });
      continue;
    }
    if (marginal.value <= EPSILON) break;
    selected.push(item);
    usedTokens += item.cost;
    item.selectionOrder = selectionOrder;
    selectionOrder += 1;
    for (const feature of item.features) {
      coverage.set(feature.key, Math.min(1, (coverage.get(feature.key) || 0) + feature.amount));
    }
  }

  const outputItems = selected.slice().sort((a, b) => a.index - b.index);
  const objective = summarizeSelection(accepted, outputItems, lambdas, conflicts, featureWeights);
  const prefix = byteBuffer(options.lockedPrefixBytes ?? options.prefixBytes ?? options.prefixText ?? '');
  const separator = byteBuffer(options.separator ?? '\n');
  const suffixParts = [];
  for (const item of outputItems) {
    const content = item.frame.bytes ?? item.frame.text ?? item.frame.content ?? '';
    if (suffixParts.length > 0 || prefix.length > 0) suffixParts.push(separator);
    suffixParts.push(byteBuffer(content));
  }
  const contextBytes = Buffer.concat([prefix, ...suffixParts]);
  const prefixCopy = contextBytes.subarray(0, prefix.length);
  if (prefixCopy.length !== prefix.length || !prefixCopy.equals(prefix)) {
    throw new Error('locked Prefix Cache bytes changed during packing');
  }
  return {
    selectedFrames: outputItems.map((item) => item.frame),
    selectedIds: outputItems.map((item) => item.id),
    selectionOrder: selected.slice().sort((a, b) => a.selectionOrder - b.selectionOrder).map((item) => item.id),
    suppressedFrames: suppressed,
    usedTokens,
    budget: budgetTokens,
    objective: objective.value,
    objectiveComponents: objective,
    prefixByteStability: 1.0,
    prefixBytes: prefix,
    contextBytes,
    lazyGreedy: true,
    complexity: 'O(N log N) expected priority work, O(N^2 + Nf + m) worst case',
  };
}

/** Alias with a name that emphasizes the selector contract. */
export const selectJointContext = packJointContext;

/** Trigger only near the configured waterline when marginal value is low and cache churn is affordable. */
export function shouldTriggerHuanqi({
  tokenRatio,
  marginalEntropyDensity,
  prefixChurnCost,
  waterline = 0.72,
  maxMarginalEntropyDensity = 0.12,
  maxPrefixChurnCost = 0.15,
} = {}) {
  const ratio = Number(tokenRatio);
  const entropy = Number(marginalEntropyDensity);
  const churn = Number(prefixChurnCost);
  if (![ratio, entropy, churn, waterline, maxMarginalEntropyDensity, maxPrefixChurnCost].every(Number.isFinite)
    || ratio < 0 || entropy < 0 || churn < 0 || waterline < 0 || waterline > 1
    || maxMarginalEntropyDensity < 0 || maxPrefixChurnCost < 0) {
    throw new RangeError('Huanqi trigger metrics must be finite and non-negative');
  }
  return ratio >= waterline
    && entropy <= maxMarginalEntropyDensity
    && churn <= maxPrefixChurnCost;
}

function originalBytes(frame) {
  const source = frame.originalBytes ?? frame.rawBytes ?? frame.originalText ?? frame.text;
  if (source === undefined || source === null) return null;
  return byteBuffer(source);
}

function digestHex(bytes) {
  return createHash('sha256').update(bytes).digest('hex');
}

function suppliedDigest(frame) {
  const value = frame.sha256 ?? frame.digest;
  if (value === undefined || value === null) return null;
  return String(value).replace(/^sha256:/i, '').toLowerCase();
}

function conditionalInformation(frame, remaining, protectedFrames) {
  const given = frame.conditionalMutualInformation ?? frame.conditionalInfoGain;
  if (given !== undefined) return nonNegative(given, 'conditionalMutualInformation', 0);
  const allOthers = [...remaining, ...protectedFrames].filter((item) => item !== frame);
  const otherCoverage = new Map();
  for (const other of allOthers) {
    for (const feature of readFeatures(other)) {
      otherCoverage.set(feature.key, Math.min(1, (otherCoverage.get(feature.key) || 0) + feature.amount));
    }
  }
  let information = 0;
  for (const feature of readFeatures(frame)) {
    const current = otherCoverage.get(feature.key) || 0;
    const next = Math.min(1, current + feature.amount);
    information += feature.weight * (next - current);
  }
  const privateInformation = nonNegative(frame.privateValue ?? frame.informationGain ?? frame.infoGain, 'privateValue', 0);
  if (privateInformation > 0 && !allOthers.some((other) => frameId(other, -1) === frameId(frame, -2))) {
    information += privateInformation;
  }
  return information;
}

function framePointer(frame) {
  return frame.pointer ?? frame.ptr;
}

/** Resolve a VCTX fold pointer and verify the original bytes before returning. */
export function resolveFoldedFrame(foldedFrame, resolver) {
  if (!foldedFrame || typeof resolver !== 'function') throw new TypeError('folded frame and resolver are required');
  const resolved = resolver(foldedFrame.pointer, foldedFrame);
  if (resolved && typeof resolved.then === 'function') {
    throw new TypeError('resolver must be synchronous');
  }
  const bytes = byteBuffer(resolved);
  const actualDigest = digestHex(bytes);
  if (actualDigest !== foldedFrame.sha256) throw new Error('VCTX pointer content failed SHA-256 verification');
  return bytes;
}

/**
 * Fold the lowest conditional-information frames until the inline budget fits.
 * The first preservePrefixCount entries are never folded. Folded entries require
 * an original pointer and byte source so the pointer can be integrity-checked.
 */
export function selectFramesToFoldToVctx(frames, budget, { preservePrefixCount = 0, pointerTokenCost = 1 } = {}) {
  if (!Array.isArray(frames)) throw new TypeError('frames must be an array');
  const tokenBudget = Number(budget);
  if (!Number.isSafeInteger(tokenBudget) || tokenBudget < 0) throw new RangeError('budget must be a non-negative integer');
  if (!Number.isSafeInteger(preservePrefixCount) || preservePrefixCount < 0 || preservePrefixCount > frames.length) {
    throw new RangeError('preservePrefixCount must be within the frame list');
  }
  const defaultPointerCost = Number(pointerTokenCost);
  if (!Number.isSafeInteger(defaultPointerCost) || defaultPointerCost < 0) {
    throw new RangeError('pointerTokenCost must be a non-negative integer');
  }
  const costs = frames.map(readCost);
  const prefix = frames.slice(0, preservePrefixCount);
  const remaining = frames.slice(preservePrefixCount);
  const folded = [];
  let currentTokens = costs.reduce((sum, value) => sum + value, 0);
  let blocked = [];

  while (currentTokens > tokenBudget) {
    const available = remaining.filter((frame) => frame.foldable !== false && frame.locked !== true
      && frame.activeTool !== true && frame.unsettledDecision !== true && frame.highSurprise !== true
      && framePointer(frame) !== undefined && framePointer(frame) !== null && originalBytes(frame) !== null);
    if (available.length === 0) {
      blocked = remaining.filter((frame) => !folded.some((entry) => entry.frame === frame))
        .map((frame) => ({ id: frameId(frame, -1), reason: framePointer(frame) == null ? 'missing_pointer' : 'not_foldable' }));
      break;
    }

    const selected = available.map((frame) => {
      const frameCost = readCost(frame);
      const replacementCost = Number(frame.pointerTokenCost ?? defaultPointerCost);
      if (!Number.isSafeInteger(replacementCost) || replacementCost < 0) {
        throw new RangeError('frame pointerTokenCost must be a non-negative integer');
      }
      const saving = frameCost - replacementCost;
      const cmi = conditionalInformation(frame, remaining, prefix);
      const density = saving > 0 ? cmi / saving : Infinity;
      const bytes = originalBytes(frame);
      const sha256 = digestHex(bytes);
      const expected = suppliedDigest(frame);
      if (expected !== null && expected !== sha256) {
        throw new Error(`original content digest mismatch for ${frameId(frame, -1)}`);
      }
      return { frame, frameCost, replacementCost, saving, cmi, density, bytes, sha256 };
    }).filter((entry) => entry.saving > 0)
      .sort((a, b) => a.density - b.density || a.cmi - b.cmi
        || (String(framePointer(a.frame)) < String(framePointer(b.frame)) ? -1
          : (String(framePointer(a.frame)) > String(framePointer(b.frame)) ? 1 : 0)));

    if (selected.length === 0) {
      blocked = remaining.filter((frame) => !folded.some((entry) => entry.frame === frame))
        .map((frame) => ({ id: frameId(frame, -1), reason: 'pointer_does_not_reduce_budget' }));
      break;
    }
    const choice = selected[0];
    const descriptor = {
      id: frameId(choice.frame, -1),
      pointer: framePointer(choice.frame),
      sha256: choice.sha256,
      byteLength: choice.bytes.length,
      tokenCost: choice.replacementCost,
      originalTokenCost: choice.frameCost,
      conditionalMutualInformation: choice.cmi,
    };
    folded.push({ ...choice, descriptor });
    remaining.splice(remaining.indexOf(choice.frame), 1);
    currentTokens -= choice.saving;
  }

  const foldedFrames = folded.map((entry) => entry.descriptor);
  return {
    keptFrames: [...prefix, ...remaining],
    foldedFrames,
    foldedPointers: foldedFrames.map((entry) => entry.pointer),
    preservedPrefix: prefix,
    usedTokens: currentTokens,
    budget: tokenBudget,
    budgetSatisfied: currentTokens <= tokenBudget,
    blockedFrames: blocked,
    reversible: foldedFrames.every((entry) => entry.pointer !== undefined && /^[a-f0-9]{64}$/.test(entry.sha256)),
  };
}
