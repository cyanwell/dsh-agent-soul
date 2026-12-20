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
  const a = left.featureKeys;
  const b = right.featureKeys;
  if (a.size === 0 || b.size === 0) return 0;
  let shared = 0;
  const [small, large] = a.size <= b.size ? [a, b] : [b, a];
  for (const key of small) if (large.has(key)) shared += 1;
  return shared / (a.size + b.size - shared);
}

function heapBetter(left, right) {
  if (left.bound !== right.bound) return left.bound > right.bound;
  if (left.id !== right.id) return left.id < right.id;
  return left.index < right.index;
}

function heapPush(heap, value, better = heapBetter) {
  heap.push(value);
  let index = heap.length - 1;
  while (index > 0) {
    const parent = Math.floor((index - 1) / 2);
    if (!better(heap[index], heap[parent])) break;
    [heap[index], heap[parent]] = [heap[parent], heap[index]];
    index = parent;
  }
}

function heapPop(heap, better = heapBetter) {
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
      if (left < heap.length && better(heap[left], heap[best])) best = left;
      if (right < heap.length && better(heap[right], heap[best])) best = right;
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

function marginalValue(item, selected, coverage, weights, conflicts, lambdas, cache = null, limit = selected.length) {
  let informationGain = 0;
  for (const feature of item.features) {
    const current = coverage.get(feature.key) || 0;
    const next = Math.min(1, current + feature.amount);
    informationGain += (weights.get(feature.key) || 0) * (next - current);
  }
  informationGain += weights.get(`\u0001private:${item.id}:${item.index}`) || 0;

  // The greedy selection grows by appending. Sum only pairs added since the
  // last heap evaluation. The final log-order pass uses its own fresh prefix.
  let redundancy = cache?.redundancy ?? 0;
  let pairConflict = cache?.pairConflict ?? 0;
  for (let i = cache?.seen ?? 0; i < limit; i += 1) {
    const previous = selected[i];
    redundancy += similarity(item, previous);
    if (conflicts.size) pairConflict += conflicts.get(pairKey(item.id, previous.id)) || 0;
  }
  if (cache) Object.assign(cache, { redundancy, pairConflict, seen: limit });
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
    const marginal = marginalValue(item, selected, coverage, weights, conflicts, options, null, index);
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
  const marginalFor = (item) => marginalValue(item, selected, coverage, featureWeights, conflicts, lambdas, item.pairs ??= {});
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
    complexity: 'O(N^2 (log N + f) + m) worst case for N frames, f maximal features, m conflicts',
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

// Keep support by object identity. The original selector excluded *all* other
// appearances of the same JS object, but only one occurrence is folded at a time.
function foldSupport(rows) {
  const features = new Map();
  const ids = new Map();
  const copies = new Map();
  for (const row of rows) {
    const { frame } = row;
    const id = frameId(frame, -1);
    ids.set(id, (ids.get(id) || 0) + 1);
    copies.set(frame, (copies.get(frame) || 0) + 1);
    row.features = readFeatures(frame);
    for (const f of row.features) {
      let group = features.get(f.key);
      if (!group) features.set(f.key, group = { count: 0, fractional: false, entries: [] });
      f.group = group;
      if (f.amount <= 0) continue;
      group.count += 1;
      if (f.amount < 1) group.fractional = true;
      group.entries.push({ row, amount: f.amount });
    }
  }
  return {
    remove(row) {
      const id = frameId(row.frame, -1);
      ids.set(id, ids.get(id) - 1);
      copies.set(row.frame, copies.get(row.frame) - 1);
      for (const f of row.features) if (f.amount > 0) f.group.count -= 1;
    },
    score(row) {
      if (row.explicit !== undefined) return row.explicit;
      const own = copies.get(row.frame);
      let info = 0;
      for (const f of row.features) {
        if (f.amount === 0) continue;
        if (!f.group.fractional) {
          if (f.group.count === own) info += f.weight;
          continue;
        }
        // Match the old IEEE-754 accumulation order, even on nearly tied
        // densities. A rounded total minus the candidate is not equivalent.
        let covered = 0;
        for (const entry of f.group.entries) {
          if (!entry.row.removed && entry.row.frame !== row.frame) {
            covered = Math.min(1, covered + entry.amount);
            if (covered === 1) break;
          }
        }
        info += f.weight * (Math.min(1, covered + f.amount) - covered);
      }
      if (ids.get(frameId(row.frame, -2)) === own) info += row.privateValue;
      return info;
    },
  };
}

function lessLoss(a, b) {
  if (a.density !== b.density) return a.density < b.density;
  if (a.cmi !== b.cmi) return a.cmi < b.cmi;
  if (a.sortKey !== b.sortKey) return a.sortKey < b.sortKey;
  return a.index < b.index;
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
  const prefix = frames.slice(0, preservePrefixCount);
  const rows = frames.map((frame, index) => ({ frame, index, cost: readCost(frame) }));
  const tail = rows.slice(preservePrefixCount);
  const foldedFrames = [];
  let currentTokens = rows.reduce((sum, row) => sum + row.cost, 0);
  let blocked = [];

  if (currentTokens > tokenBudget) {
    const candidates = [];
    let nonSaving = false;
    let needsSupport = false;
    for (const row of tail) {
      const { frame, cost } = row;
      if (frame.foldable === false || frame.locked === true || frame.activeTool === true
        || frame.unsettledDecision === true || frame.highSurprise === true || framePointer(frame) == null) continue;
      const bytes = originalBytes(frame);
      if (bytes == null) continue;
      const replacementCost = Number(frame.pointerTokenCost ?? defaultPointerCost);
      if (!Number.isSafeInteger(replacementCost) || replacementCost < 0) {
        throw new RangeError('frame pointerTokenCost must be a non-negative integer');
      }
      const given = frame.conditionalMutualInformation ?? frame.conditionalInfoGain;
      if (given !== undefined) row.explicit = nonNegative(given, 'conditionalMutualInformation', 0);
      else {
        needsSupport = true;
        row.privateValue = nonNegative(frame.privateValue ?? frame.informationGain ?? frame.infoGain, 'privateValue', 0);
      }
      // Check *all* eligible sources once, even if the pointer saves no tokens.
      const sha256 = digestHex(bytes);
      const expected = suppliedDigest(frame);
      if (expected !== null && expected !== sha256) throw new Error(`original content digest mismatch for ${frameId(frame, -1)}`);
      if (cost <= replacementCost) { nonSaving = true; continue; }
      Object.assign(row, { replacementCost, saving: cost - replacementCost, sha256,
        byteLength: bytes.length, sortKey: String(framePointer(frame)) });
      candidates.push(row);
    }

    const support = needsSupport ? foldSupport([...tail, ...rows.slice(0, preservePrefixCount)]) : null;
    const heap = [];
    const fractional = [];
    function price(row) {
      row.cmi = row.explicit ?? support.score(row);
      row.density = row.cmi / row.saving;
    }
    for (const row of candidates) {
      if (row.explicit === undefined && row.features.some(f => f.group.fractional)) fractional.push(row);
      else {
        price(row);
        heapPush(heap, row, lessLoss);
      }
    }
    while (currentTokens > tokenBudget) {
      // For saturated features, deleting evidence can only increase the loss
      // of deleting the next frame. A stale heap entry is a lower bound.
      let choice;
      while (heap.length) {
        const head = heap[0];
        const previous = head.cmi;
        price(head);
        if (head.cmi === previous) { choice = head; break; }
        heapPop(heap, lessLoss);
        heapPush(heap, head, lessLoss);
      }
      for (const row of fractional) {
        if (row.removed) continue;
        price(row);
        if (!choice || lessLoss(row, choice)) choice = row;
      }
      if (!choice) {
        blocked = tail.filter(row => !row.removed).map(({frame}) => ({
          id: frameId(frame, -1),
          reason: nonSaving ? 'pointer_does_not_reduce_budget' : framePointer(frame) == null ? 'missing_pointer' : 'not_foldable',
        }));
        break;
      }
      if (choice === heap[0]) heapPop(heap, lessLoss);
      foldedFrames.push({
        id: frameId(choice.frame, -1),
        pointer: framePointer(choice.frame),
        sha256: choice.sha256,
        byteLength: choice.byteLength,
        tokenCost: choice.replacementCost,
        originalTokenCost: choice.cost,
        conditionalMutualInformation: choice.cmi,
      });
      choice.removed = true;
      support?.remove(choice);
      currentTokens -= choice.saving;
    }
  }
  return {
    keptFrames: rows.filter(row => !row.removed).map(row => row.frame),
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
