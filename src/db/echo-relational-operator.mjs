/**
 * ECHO v4.3 Independent Pure-Function Relational Operator.
 *
 * Purity contract (strictly enforced):
 *   - Zero database access
 *   - Zero process.env reads
 *   - Zero wall-clock calls (no Date.now / performance.now)
 *   - Never mutates any caller-supplied object, array, or TypedArray
 *
 * Implements RFC §2.2:
 *   1. Continuous directional soft gate g(z; tau, beta) = 1 / (1 + exp(-beta * (z - tau)))
 *   2. Local degree-damped kernel K^0 with alternating row/column caps (a_i, b_j) -> row-stochastic P
 *   3. Non-backtracking belief propagation (gamma = 0.70) with strict L1 contraction bound
 *   4. Evidence candidate valuation (v_i, u_i) with peer redundancy attenuation
 *   5. Protected top-12 direct seats + marginal bundle competition G(T | Y) -> atomicGroups & pairCouplings
 */

const EPSILON = 1e-12;
const DEFAULT_TAU = 0;
const DEFAULT_BETA = 2.0;
const DEFAULT_KAPPA_OUT = 0.85;
const DEFAULT_KAPPA_IN = 0.85;
const DEFAULT_GAMMA = 0.70;
const DEFAULT_MIN_ROUNDS = 4;
const DEFAULT_MAX_ROUNDS = 8;
const DEFAULT_REL_L1_TOL = 0.01;
const DEFAULT_MAX_SUBGRAPH_NODES = 320;
const DEFAULT_PROTECTED_SEATS = 12;
const DEFAULT_MIN_HARD_NEG_SAMPLES = 4;
const DEFAULT_BUNDLE_SIZE_EXPONENT = 0.88;
const DEFAULT_QC_WEIGHTS = Object.freeze({ a: 1.0, b: 1.5, c: 1.0, d: 1.0, bias: 0.0 });
const DOC_EDGE_KINDS = new Set([
  'doc',
  'document',
  'doc_edge',
  'doc_link',
  'doc_bridge',
  'citation',
  'cross_ref',
  'section_ref',
  'table_ref',
  'formula_ref',
]);

function isDocumentLevelEdge(edge, kind) {
  if (!edge || typeof edge !== 'object') return false;
  if (edge.isDocumentEdge === true || edge.requireExplicitScope === true) return true;
  if (edge.documentScope !== undefined && edge.documentScope !== null && edge.documentScope !== false && edge.documentScope !== '') {
    return true;
  }
  if (edge.docScope !== undefined && edge.docScope !== null && edge.docScope !== false && edge.docScope !== '') {
    return true;
  }
  return DOC_EDGE_KINDS.has(kind);
}

function lookupNodeScalar(source, idx, nodeId) {
  if (!source) return 0;
  let raw;
  if (typeof source === 'function') {
    raw = source(idx, nodeId);
  } else if (source instanceof Map) {
    raw = source.has(idx) ? source.get(idx) : source.get(nodeId);
  } else if (Array.isArray(source) || ArrayBuffer.isView(source)) {
    raw = idx >= 0 && idx < source.length ? source[idx] : 0;
  } else if (typeof source === 'object') {
    raw = source[nodeId] !== undefined ? source[nodeId] : source[String(idx)];
  }
  const n = Number(raw);
  return Number.isFinite(n) ? clamp(n, -2, 2) : 0;
}

function lookupEdgeScalar(source, fromIdx, toIdx, fromId, toId, edgeRec, fallbackVal = 0) {
  let raw;
  if (typeof source === 'function') {
    raw = source(fromIdx, toIdx, edgeRec);
  } else if (source instanceof Map) {
    raw = source.get(`${fromIdx}:${toIdx}`)
      ?? source.get(`${fromId}:${toId}`)
      ?? source.get(`${Math.min(fromIdx, toIdx)}:${Math.max(fromIdx, toIdx)}`);
  } else if (Array.isArray(source) && Array.isArray(source[fromIdx])) {
    raw = source[fromIdx][toIdx];
  } else if (source && typeof source === 'object') {
    raw = source[`${fromIdx}:${toIdx}`]
      ?? source[`${fromId}:${toId}`]
      ?? source[`${Math.min(fromIdx, toIdx)}:${Math.max(fromIdx, toIdx)}`];
  }
  if (raw === undefined || raw === null) raw = fallbackVal;
  const n = Number(raw);
  return Number.isFinite(n) ? clamp(n, -2, 2) : 0;
}

function resolveQueryConditioning(rawQc) {
  if (!rawQc || typeof rawQc !== 'object') return null;
  if (rawQc.enabled === false) return null;
  const w = rawQc.weights && typeof rawQc.weights === 'object' ? rawQc.weights : rawQc;
  const a = Number.isFinite(Number(w.a)) ? Number(w.a) : DEFAULT_QC_WEIGHTS.a;
  const b = Number.isFinite(Number(w.b)) ? Number(w.b) : DEFAULT_QC_WEIGHTS.b;
  const c = Number.isFinite(Number(w.c)) ? Number(w.c) : DEFAULT_QC_WEIGHTS.c;
  const d = Number.isFinite(Number(w.d)) ? Number(w.d) : DEFAULT_QC_WEIGHTS.d;
  const bias = Number.isFinite(Number(w.bias)) ? Number(w.bias) : DEFAULT_QC_WEIGHTS.bias;
  return {
    residualScores: rawQc.residualScores ?? null,
    entityClosure: rawQc.entityClosure ?? null,
    relationMatch: rawQc.relationMatch ?? null,
    a,
    b,
    c,
    d,
    bias,
  };
}

function clamp(value, low, high) {
  return Math.max(low, Math.min(high, value));
}

function stableSigmoid(x) {
  const z = clamp(x, -40, 40);
  if (z >= 0) return 1 / (1 + Math.exp(-z));
  const ez = Math.exp(z);
  return ez / (1 + ez);
}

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

function projectSoftWhiteUnit(vec, frame) {
  const x0 = unitVectorF64(vec);
  if (!x0) return null;
  if (!frame || !frame.mu || !Number.isSafeInteger(frame.mu.length) || frame.mu.length !== x0.length) {
    return x0;
  }
  const dim = x0.length;
  const centered = new Float64Array(dim);
  for (let i = 0; i < dim; i += 1) {
    const m = Number(frame.mu[i]);
    if (!Number.isFinite(m)) return x0;
    centered[i] = x0[i] - m;
  }
  const eigvecs = Array.isArray(frame.eigvecs) ? frame.eigvecs : [];
  const alpha = frame.alpha;
  if (eigvecs.length > 0 && (!alpha || alpha.length < eigvecs.length)) return x0;

  const coeffs = new Float64Array(eigvecs.length);
  for (let k = 0; k < eigvecs.length; k += 1) {
    const axis = eigvecs[k];
    const a = Number(alpha[k]);
    if (!axis || axis.length !== dim || !Number.isFinite(a)) return x0;
    let d = 0;
    for (let i = 0; i < dim; i += 1) {
      const av = Number(axis[i]);
      if (!Number.isFinite(av)) return x0;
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
  return unitVectorF64(out) || x0;
}

function dotF64(a, b) {
  if (!a || !b || a.length !== b.length) return null;
  let sum = 0;
  for (let i = 0; i < a.length; i += 1) sum += a[i] * b[i];
  return clamp(sum, -1, 1);
}

function normalizeScope(raw) {
  if (raw === undefined || raw === null) return '';
  return String(raw).trim().toLowerCase();
}

function nodeKeyOf(node, index) {
  const id = node?.id ?? node?.key ?? node?.ptr ?? `node-${index}`;
  return String(id);
}

function resolveNodeIndex(ref, n, byScopedKey, byId, expectedScope = '', nodeScopes = null) {
  if (ref === undefined || ref === null) return undefined;
  if (typeof ref === 'number') {
    if (!Number.isInteger(ref) || ref < 0 || ref >= n) return undefined;
    if (expectedScope && Array.isArray(nodeScopes)) {
      if (nodeScopes[ref] !== expectedScope) return undefined;
    }
    return ref;
  }
  const s = String(ref);
  if (expectedScope) {
    const scoped = `${expectedScope}\u0000${s}`;
    const scopedHits = byScopedKey.get(scoped);
    if (Array.isArray(scopedHits)) {
      return scopedHits.length === 1 ? scopedHits[0] : undefined;
    }
    if (typeof scopedHits === 'number' && Number.isInteger(scopedHits) && scopedHits >= 0 && scopedHits < n) {
      return scopedHits;
    }
    // Fail-closed (P0-08): never fall back to global unqualified ID index when scope is specified.
    return undefined;
  }
  const hits = byId.get(s);
  if (hits && hits.length === 1) return hits[0];
  return undefined;
}

function resolveHardNegativeStats(queryStats, opts = {}) {
  const minSamples = Number.isInteger(opts.minHardNegativeSamples) && opts.minHardNegativeSamples >= 1
    ? opts.minHardNegativeSamples
    : DEFAULT_MIN_HARD_NEG_SAMPLES;

  if (!queryStats || typeof queryStats !== 'object') {
    return {
      valid: false,
      reason: 'missing_query_stats',
      mean: null,
      std: null,
      sampleCount: 0,
      statsSource: 'unavailable',
      tau: Number.isFinite(Number(opts.tau)) ? Number(opts.tau) : DEFAULT_TAU,
      beta: Number.isFinite(Number(opts.beta)) && Number(opts.beta) > 0 ? Number(opts.beta) : DEFAULT_BETA,
    };
  }

  const tau = Number.isFinite(Number(opts.tau))
    ? Number(opts.tau)
    : (Number.isFinite(Number(queryStats.tau)) ? Number(queryStats.tau) : DEFAULT_TAU);
  const beta = Number.isFinite(Number(opts.beta)) && Number(opts.beta) > 0
    ? Number(opts.beta)
    : (Number.isFinite(Number(queryStats.beta)) && Number(queryStats.beta) > 0 ? Number(queryStats.beta) : DEFAULT_BETA);

  if (Array.isArray(queryStats.hardNegatives)) {
    const vals = queryStats.hardNegatives.map(Number).filter(Number.isFinite);
    const sampleCount = vals.length;
    if (sampleCount < minSamples) {
      return {
        valid: false,
        reason: 'insufficient_hard_negatives',
        mean: null,
        std: null,
        sampleCount,
        statsSource: String(queryStats.statsSource || 'query_pool_hard_negatives'),
        tau,
        beta,
      };
    }
    let sum = 0;
    for (let i = 0; i < sampleCount; i += 1) sum += vals[i];
    const mean = sum / sampleCount;
    let sq = 0;
    for (let i = 0; i < sampleCount; i += 1) {
      const d = vals[i] - mean;
      sq += d * d;
    }
    const variance = sampleCount > 1 ? sq / (sampleCount - 1) : 0;
    const std = Math.sqrt(variance);
    if (!Number.isFinite(std) || !(std > 1e-6)) {
      return {
        valid: false,
        reason: 'invalid_hard_negative_variance',
        mean,
        std: Number.isFinite(std) ? std : 0,
        sampleCount,
        statsSource: String(queryStats.statsSource || 'query_pool_hard_negatives'),
        tau,
        beta,
      };
    }
    return {
      valid: true,
      reason: null,
      mean,
      std,
      sampleCount,
      statsSource: String(queryStats.statsSource || 'query_pool_hard_negatives'),
      tau,
      beta,
    };
  }

  const rawMean = queryStats.mean ?? queryStats.noiseMean ?? queryStats.hardNegMean;
  const rawStd = queryStats.std ?? queryStats.noiseStd ?? queryStats.hardNegStd;
  const mean = Number(rawMean);
  const std = Number(rawStd);
  const hasExplicitCount = queryStats.sampleCount !== undefined && queryStats.sampleCount !== null;
  const sampleCount = hasExplicitCount ? Number(queryStats.sampleCount) : minSamples;

  if (!Number.isFinite(sampleCount) || sampleCount < minSamples) {
    return {
      valid: false,
      reason: 'insufficient_hard_negatives',
      mean: Number.isFinite(mean) ? mean : null,
      std: Number.isFinite(std) ? std : null,
      sampleCount: Number.isFinite(sampleCount) ? sampleCount : 0,
      statsSource: String(queryStats.statsSource || 'query_pool_hard_negatives'),
      tau,
      beta,
    };
  }

  if (!Number.isFinite(mean) || !Number.isFinite(std) || !(std > 1e-6)) {
    return {
      valid: false,
      reason: 'invalid_hard_negative_variance',
      mean: Number.isFinite(mean) ? mean : null,
      std: Number.isFinite(std) ? std : null,
      sampleCount,
      statsSource: String(queryStats.statsSource || 'query_pool_hard_negatives'),
      tau,
      beta,
    };
  }

  return {
    valid: true,
    reason: null,
    mean,
    std,
    sampleCount,
    statsSource: String(queryStats.statsSource || 'query_pool_hard_negatives'),
    tau,
    beta,
  };
}

/**
 * Everywhere-continuous directional soft gate (RFC §2.1 & §2.2):
 *   g(z; tau, beta) = 1 / (1 + exp(-beta * (z - tau)))
 *
 * Eliminates the discontinuous 0 -> 0.5 jump at z = tau.
 * Reports standardized z-score and gate strength only; never represents a
 * calibrated probability or false-positive rate.
 */
export function directionalSoftGate(zOrCos, tauOrStats = DEFAULT_TAU, beta = DEFAULT_BETA, opts = {}) {
  let zScore;
  let resolvedTau;
  let resolvedBeta;
  let statsSource;

  if (tauOrStats && typeof tauOrStats === 'object') {
    const stats = tauOrStats;
    const extra = (beta && typeof beta === 'object') ? beta : opts;
    const rawMean = stats.mean ?? stats.noiseMean ?? stats.dirNoiseMean ?? stats.hardNegMean;
    const rawStd = stats.std ?? stats.noiseStd ?? stats.dirNoiseStd ?? stats.hardNegStd;
    const cos = Number(zOrCos);
    const mean = Number(rawMean);
    const std = Number(rawStd);
    resolvedTau = extra?.tau !== undefined ? Number(extra.tau) : Number(stats.tau ?? DEFAULT_TAU);
    resolvedBeta = extra?.beta !== undefined ? Number(extra.beta) : Number(stats.beta ?? DEFAULT_BETA);
    statsSource = String(extra?.statsSource ?? stats.statsSource ?? 'query_pool_hard_negatives');

    if (!Number.isFinite(cos) || !Number.isFinite(mean) || !Number.isFinite(std) || !(std > 1e-6)
      || !Number.isFinite(resolvedTau) || !Number.isFinite(resolvedBeta) || !(resolvedBeta > 0)) {
      return {
        gate: 0,
        zScore: 0,
        tau: Number.isFinite(resolvedTau) ? resolvedTau : DEFAULT_TAU,
        beta: Number.isFinite(resolvedBeta) ? resolvedBeta : DEFAULT_BETA,
        statsSource: 'invalid',
      };
    }
    zScore = (cos - mean) / (std + EPSILON);
  } else {
    zScore = Number(zOrCos);
    resolvedTau = Number(tauOrStats);
    resolvedBeta = Number(beta);
    statsSource = String(opts?.statsSource ?? 'direct_z');

    if (!Number.isFinite(zScore) || !Number.isFinite(resolvedTau) || !Number.isFinite(resolvedBeta) || !(resolvedBeta > 0)) {
      return {
        gate: 0,
        zScore: 0,
        tau: Number.isFinite(resolvedTau) ? resolvedTau : DEFAULT_TAU,
        beta: Number.isFinite(resolvedBeta) ? resolvedBeta : DEFAULT_BETA,
        statsSource: 'invalid',
      };
    }
  }

  const gate = stableSigmoid(resolvedBeta * (zScore - resolvedTau));
  return {
    gate,
    zScore,
    tau: resolvedTau,
    beta: resolvedBeta,
    statsSource,
  };
}

/**
 * Build the local degree-damped, row/column-capped relational kernel and
 * row-stochastic transition matrix P (RFC §2.2):
 *
 *   K^0_{ij} = w_{ij} * (0.6 + 0.4 * [S_{ij}]_+) * (0.35 + 0.65 * sqrt(f_j)) * g(z_{ij}; tau, beta)
 *              / sqrt(max(1, deg_C(j)))
 *   a_i = min(1, kappa_out / (sum_j K^0_{ij} + eps)),   K^1_{ij} = a_i * K^0_{ij}
 *   b_j = min(1, kappa_in  / (sum_i K^1_{ij} + eps)),   K_{ij}   = K^1_{ij} * b_j
 *   P_{ij} = K_{ij} / max(1e-12, sum_k K_{ik})          (0 for rows with no outgoing weight)
 */
export function buildRelationalKernel(nodes = [], edges = [], queryStats = null, opts = {}) {
  const maxNodes = Number.isInteger(opts.maxSubgraphNodes) && opts.maxSubgraphNodes > 0
    ? opts.maxSubgraphNodes
    : DEFAULT_MAX_SUBGRAPH_NODES;
  const rawNodes = Array.isArray(nodes) ? nodes.slice(0, maxNodes) : [];
  const rawEdges = Array.isArray(edges) ? edges : [];
  const n = rawNodes.length;

  const kappaOut = Number.isFinite(Number(opts.kappaOut)) ? Number(opts.kappaOut) : DEFAULT_KAPPA_OUT;
  const kappaIn = Number.isFinite(Number(opts.kappaIn)) ? Number(opts.kappaIn) : DEFAULT_KAPPA_IN;
  if (!(kappaOut > 0) || !(kappaIn > 0)) {
    throw new RangeError('kappaOut and kappaIn must be positive finite numbers');
  }

  const eps = Number.isFinite(Number(opts.epsilon)) && Number(opts.epsilon) > 0 ? Number(opts.epsilon) : EPSILON;
  const isotropyFrame = opts.isotropyFrame ?? opts.frame ?? null;
  const allowCrossSource = opts.allowCrossSource === true;
  const subStochasticRowNorm = opts.subStochasticRowNorm !== false;
  const queryConditioning = resolveQueryConditioning(opts.queryConditioning ?? queryStats?.queryConditioning ?? null);
  const hardNeg = resolveHardNegativeStats(queryStats, opts);
  const tau = hardNeg.tau;
  const beta = hardNeg.beta;

  const nodeIds = new Array(n);
  const nodeScopes = new Array(n);
  const freqPriors = new Float64Array(n);
  const vectors = new Array(n);
  const byScopedKey = new Map();
  const byId = new Map();

  for (let i = 0; i < n; i += 1) {
    const node = rawNodes[i] || {};
    const id = nodeKeyOf(node, i);
    const scope = normalizeScope(node.echoSourceId ?? node.sourceId);
    nodeIds[i] = id;
    nodeScopes[i] = scope;
    const rawFreq = node.freqPrior ?? node.f ?? node.frequencyPrior ?? 0.5;
    freqPriors[i] = Number.isFinite(Number(rawFreq)) ? clamp(Number(rawFreq), 0, 1) : 0.5;

    const rawVec = node.projectedVector ?? node.vector ?? null;
    vectors[i] = rawVec
      ? (node.projectedVector ? unitVectorF64(node.projectedVector) : projectSoftWhiteUnit(rawVec, isotropyFrame))
      : null;

    if (scope) {
      for (const alias of [node.id, node.key, node.ptr, id]) {
        if (alias === undefined || alias === null || alias === '') continue;
        const sk = `${scope}\u0000${String(alias)}`;
        let sList = byScopedKey.get(sk);
        if (!sList) {
          sList = [];
          byScopedKey.set(sk, sList);
        }
        if (!sList.includes(i)) sList.push(i);
      }
    }
    for (const alias of [node.id, node.key, node.ptr, id]) {
      if (alias === undefined || alias === null || alias === '') continue;
      const a = String(alias);
      let list = byId.get(a);
      if (!list) {
        list = [];
        byId.set(a, list);
      }
      if (!list.includes(i)) list.push(i);
    }
  }

  // Merge candidate positive directed edges (from -> to)
  // Explicit graph edges remain active even when hard-negative stats are invalid;
  // implicit semantic edges are automatically disabled whenever hard-negative stats fail validation.
  let implicitEdgesDisabled = false;
  let implicitDisableReason = null;
  let skippedImplicitCount = 0;
  let skippedEmptyScopeDocEdges = 0;
  let explicitEdgeCount = 0;
  let implicitEdgeCount = 0;

  if (!hardNeg.valid) {
    implicitEdgesDisabled = true;
    implicitDisableReason = hardNeg.reason;
  }

  // Map from i -> Map(j -> { weight, simOverride, kind, isImplicit, entityClosure, relationMatch })
  const merged = Array.from({ length: n }, () => new Map());
  const neighborsUndirected = Array.from({ length: n }, () => new Set());

  const addDirectedCandidate = (
    fromIdx,
    toIdx,
    weight,
    kind,
    isImplicit,
    simOverride = null,
    meta = null,
  ) => {
    if (!Number.isInteger(fromIdx) || !Number.isInteger(toIdx) || fromIdx === toIdx || fromIdx < 0 || fromIdx >= n || toIdx < 0 || toIdx >= n) return;
    if (!allowCrossSource && nodeScopes[fromIdx] !== nodeScopes[toIdx] && (nodeScopes[fromIdx] || nodeScopes[toIdx])) {
      return;
    }
    const w = clamp(Number(weight), 0, 1);
    if (!(w > 0) || !Number.isFinite(w)) return;
    neighborsUndirected[fromIdx].add(toIdx);
    neighborsUndirected[toIdx].add(fromIdx);
    const eClosure = Number.isFinite(Number(meta?.entityClosure)) ? Number(meta.entityClosure) : 0;
    const rMatch = Number.isFinite(Number(meta?.relationMatch)) ? Number(meta.relationMatch) : 0;
    const existing = merged[fromIdx].get(toIdx);
    if (!existing) {
      merged[fromIdx].set(toIdx, {
        weight: w,
        simOverride: Number.isFinite(simOverride) ? clamp(simOverride, -1, 1) : null,
        kind: kind || (isImplicit ? 'implicit' : 'explicit'),
        isImplicit: Boolean(isImplicit),
        entityClosure: eClosure,
        relationMatch: rMatch,
      });
    } else {
      existing.weight = clamp(Math.max(existing.weight, w), 0, 1);
      if (!isImplicit) existing.isImplicit = false;
      if (existing.simOverride === null && Number.isFinite(simOverride)) {
        existing.simOverride = clamp(simOverride, -1, 1);
      }
      if (Math.abs(eClosure) > Math.abs(existing.entityClosure)) existing.entityClosure = eClosure;
      if (Math.abs(rMatch) > Math.abs(existing.relationMatch)) existing.relationMatch = rMatch;
    }
  };

  for (const e of rawEdges) {
    if (!e || typeof e !== 'object') continue;
    const kind = String(e.kind || '').trim().toLowerCase();
    if (e.polarity === -1 || kind === 'supersedes' || kind === 'conflict_supersede' || kind === 'conflict_retire') {
      continue;
    }
    const isImplicit = e.implicit === true || kind === 'implicit' || kind === 'implicit_semantic';
    if (isImplicit && (!hardNeg.valid || opts.enableImplicitEdges === false)) {
      implicitEdgesDisabled = true;
      if (!implicitDisableReason) implicitDisableReason = !hardNeg.valid ? hardNeg.reason : 'disabled_by_opt';
      skippedImplicitCount += 1;
      continue;
    }
    if (!isImplicit && opts.enableExplicitEdges === false) continue;

    const docEdge = isDocumentLevelEdge(e, kind);
    const enforceNonEmptyScope = !allowCrossSource
      && (opts.requireNonEmptyScopeForDocEdges === true
        || (opts.requireNonEmptyScopeForDocEdges !== false && docEdge));

    const rawDocScopeStr = typeof e.documentScope === 'string'
      ? normalizeScope(e.documentScope)
      : (typeof e.docScope === 'string' ? normalizeScope(e.docScope) : '');
    const edgeScope = normalizeScope(e.echoSourceId ?? e.sourceId) || rawDocScopeStr;
    const fromScope = normalizeScope(e.fromEchoSourceId ?? e.fromSourceId) || edgeScope;
    const toScope = normalizeScope(e.toEchoSourceId ?? e.toSourceId) || edgeScope;
    if (!allowCrossSource && fromScope && toScope && fromScope !== toScope) continue;
    const fromIdx = resolveNodeIndex(
      e.fromIdx ?? e.uIdx ?? e.from ?? e.fromId ?? e.fromKey ?? e.u ?? e.source,
      n, byScopedKey, byId, fromScope, nodeScopes,
    );
    const toIdx = resolveNodeIndex(
      e.toIdx ?? e.vIdx ?? e.to ?? e.toId ?? e.toKey ?? e.v ?? e.target,
      n, byScopedKey, byId, toScope, nodeScopes,
    );
    if (fromIdx === undefined || toIdx === undefined || fromIdx === toIdx) continue;
    if (enforceNonEmptyScope) {
      if (!nodeScopes[fromIdx] || !nodeScopes[toIdx] || nodeScopes[fromIdx] !== nodeScopes[toIdx]) {
        skippedEmptyScopeDocEdges += 1;
        continue;
      }
      if (edgeScope && (nodeScopes[fromIdx] !== edgeScope || nodeScopes[toIdx] !== edgeScope)) {
        skippedEmptyScopeDocEdges += 1;
        continue;
      }
    } else if (!allowCrossSource) {
      if (edgeScope && (nodeScopes[fromIdx] !== edgeScope || nodeScopes[toIdx] !== edgeScope)) continue;
      if (nodeScopes[fromIdx] !== nodeScopes[toIdx] && (nodeScopes[fromIdx] || nodeScopes[toIdx])) continue;
    }
    const rawWeight = e.weight ?? e.confidence ?? 1.0;
    const rawSim = e.sim ?? e.similarity ?? e.cosine;
    const simOverride = rawSim !== undefined && rawSim !== null ? Number(rawSim) : null;
    const isDirected = e.directed === true || opts.directedEdges === true;
    const edgeMeta = {
      entityClosure: e.entityClosure ?? e.e_ij ?? 0,
      relationMatch: e.relationMatch ?? e.r_ij ?? 0,
    };

    addDirectedCandidate(fromIdx, toIdx, rawWeight, kind || 'explicit', isImplicit, simOverride, edgeMeta);
    if (!isDirected) {
      addDirectedCandidate(toIdx, fromIdx, rawWeight, kind || 'explicit', isImplicit, simOverride, edgeMeta);
    }
    if (isImplicit) implicitEdgeCount += 1;
    else explicitEdgeCount += 1;
  }

  // Optional implicit semantic edge generation when explicitly requested & hard-negative stats are valid
  if (opts.enableImplicitEdges === true && hardNeg.valid) {
    const implicitWeight = clamp(Number(opts.implicitWeight ?? 0.45), 0, 1);
    const maxAnchors = Number.isInteger(opts.maxImplicitAnchors) && opts.maxImplicitAnchors > 0
      ? opts.maxImplicitAnchors
      : 48;
    const minCos = Number.isFinite(Number(opts.implicitMinCos)) ? Number(opts.implicitMinCos) : 0;
    const anchorOrder = [];
    for (let i = 0; i < n; i += 1) {
      if (vectors[i]) anchorOrder.push(i);
    }
    anchorOrder.sort((a, b) => {
      const sa = Number(rawNodes[a]?.directScore ?? rawNodes[a]?.d ?? rawNodes[a]?.evidenceScore ?? rawNodes[a]?.score ?? 0);
      const sb = Number(rawNodes[b]?.directScore ?? rawNodes[b]?.d ?? rawNodes[b]?.evidenceScore ?? rawNodes[b]?.score ?? 0);
      return sb - sa || a - b;
    });
    const anchors = anchorOrder.slice(0, maxAnchors);
    for (const i of anchors) {
      for (let j = 0; j < n; j += 1) {
        if (i === j || !vectors[j]) continue;
        if (merged[i].has(j)) continue;
        const sim = dotF64(vectors[i], vectors[j]);
        if (sim === null || sim <= minCos) continue;
        addDirectedCandidate(i, j, implicitWeight, 'implicit_semantic', true, sim);
        implicitEdgeCount += 1;
      }
    }
  } else if (opts.enableImplicitEdges === true && !hardNeg.valid) {
    implicitEdgesDisabled = true;
    implicitDisableReason = hardNeg.reason;
  }

  // Subgraph degree deg_C(j) = unique neighbors of node j in induced candidate subgraph C
  const degC = new Int32Array(n);
  for (let i = 0; i < n; i += 1) {
    degC[i] = neighborsUndirected[i].size;
  }

  // Compute K^0_{ij} (with optional Query-Conditioned edge modulation w_tilde_ij(q))
  const k0Rows = Array.from({ length: n }, () => []);
  const rowSumsK0 = new Float64Array(n);
  const colSumsK0 = new Float64Array(n);
  let totalDirectedEdges = 0;
  let closedGateCount = 0;
  let queryConditionedEdgeCount = 0;

  for (let i = 0; i < n; i += 1) {
    const entries = [...merged[i].entries()].sort((a, b) => a[0] - b[0]);
    for (const [j, rec] of entries) {
      const sim = rec.simOverride !== null
        ? rec.simOverride
        : (vectors[i] && vectors[j] ? dotF64(vectors[i], vectors[j]) : 0);
      const safeSim = Number.isFinite(sim) ? clamp(sim, -1, 1) : 0;
      const simPos = Math.max(0, safeSim);
      const fFactor = 0.35 + 0.65 * Math.sqrt(freqPriors[j]);
      const simFactor = 0.6 + 0.4 * simPos;

      let gateVal;
      let zScore = 0;
      let statsSource;
      if (hardNeg.valid) {
        zScore = (safeSim - hardNeg.mean) / (hardNeg.std + eps);
        const gRes = directionalSoftGate(zScore, tau, beta, { statsSource: hardNeg.statsSource });
        gateVal = gRes.gate;
        statsSource = gRes.statsSource;
      } else {
        // Explicit edges keep working when hard-negative stats are missing/invalid
        gateVal = 1.0;
        statsSource = 'explicit_edge_fallback';
      }

      // Optional Query-Conditioned BP edge weight:
      //   w_tilde_{ij}(q) = w_{ij} * sigmoid(a*s_{ij} + b*s_perp_j + c*e_{ij} + d*r_{ij} + bias)
      let qcGate = 1.0;
      let effectiveWeight = rec.weight;
      if (queryConditioning) {
        const sPerpJ = lookupNodeScalar(queryConditioning.residualScores, j, nodeIds[j]);
        const eIJ = lookupEdgeScalar(
          queryConditioning.entityClosure,
          i,
          j,
          nodeIds[i],
          nodeIds[j],
          rec,
          rec.entityClosure,
        );
        const rIJ = lookupEdgeScalar(
          queryConditioning.relationMatch,
          i,
          j,
          nodeIds[i],
          nodeIds[j],
          rec,
          rec.relationMatch,
        );
        const qcLogit = queryConditioning.bias
          + queryConditioning.a * safeSim
          + queryConditioning.b * sPerpJ
          + queryConditioning.c * eIJ
          + queryConditioning.d * rIJ;
        qcGate = stableSigmoid(qcLogit);
        effectiveWeight = rec.weight * qcGate;
        queryConditionedEdgeCount += 1;
      }

      if (gateVal < 0.5) closedGateCount += 1;
      const degDamping = Math.sqrt(Math.max(1, degC[j]));
      const k0 = (effectiveWeight * simFactor * fFactor * gateVal) / degDamping;
      if (!(k0 > 0) || !Number.isFinite(k0)) continue;

      k0Rows[i].push({
        from: i,
        to: j,
        weight: effectiveWeight,
        rawWeight: rec.weight,
        qcGate,
        sim: safeSim,
        zScore,
        gate: gateVal,
        statsSource,
        kind: rec.kind,
        isImplicit: rec.isImplicit,
        k0,
        k1: 0,
        k: 0,
        p: 0,
      });
      rowSumsK0[i] += k0;
      colSumsK0[j] += k0;
      totalDirectedEdges += 1;
    }
  }

  // Local alternating row cap (a_i) -> column cap (b_j)
  const a = new Float64Array(n);
  const colSumsK1 = new Float64Array(n);
  for (let i = 0; i < n; i += 1) {
    a[i] = Math.min(1, kappaOut / (rowSumsK0[i] + eps));
    for (const e of k0Rows[i]) {
      e.k1 = a[i] * e.k0;
      colSumsK1[e.to] += e.k1;
    }
  }

  const b = new Float64Array(n);
  for (let j = 0; j < n; j += 1) {
    b[j] = Math.min(1, kappaIn / (colSumsK1[j] + eps));
  }

  const rowSumsK = new Float64Array(n);
  const colSumsK = new Float64Array(n);
  for (let i = 0; i < n; i += 1) {
    for (const e of k0Rows[i]) {
      e.k = e.k1 * b[e.to];
      rowSumsK[i] += e.k;
      colSumsK[e.to] += e.k;
    }
  }

  // Row normalization:
  //   Default (subStochasticRowNorm !== false):
  //     P_{ij} = K_{ij} / max(kappa_out, sum_k K_{ik})
  //     Preserves sum_j P_{ij} <= 1 (strict L1 contraction) while retaining true row-mass
  //     differences between capped hubs and low-mass rows (fixes row-cap cancellation).
  //   Legacy (subStochasticRowNorm === false):
  //     P_{ij} = K_{ij} / max(1e-12, sum_k K_{ik})
  const outgoingP = Array.from({ length: n }, () => []);
  const rowSumsP = new Float64Array(n);
  for (let i = 0; i < n; i += 1) {
    const denom = rowSumsK[i];
    if (!(denom > 0)) continue;
    const normDenom = subStochasticRowNorm
      ? Math.max(kappaOut, denom)
      : Math.max(EPSILON, denom);
    for (const e of k0Rows[i]) {
      e.p = e.k / normDenom;
      rowSumsP[i] += e.p;
      outgoingP[i].push({
        from: e.from,
        to: e.to,
        p: e.p,
        k: e.k,
        k0: e.k0,
        weight: e.weight,
        rawWeight: e.rawWeight,
        qcGate: e.qcGate,
        sim: e.sim,
        zScore: e.zScore,
        gate: e.gate,
        kind: e.kind,
      });
    }
  }

  // Diagnostics: compare against legacy global scalar c scaling & verify zero collateral damage on low-degree nodes
  let maxRawRowSum = 0;
  let maxRawColSum = 0;
  let maxRowSumK = 0;
  let maxColSumK = 0;
  let maxRowSumP = 0;
  for (let i = 0; i < n; i += 1) {
    if (rowSumsK0[i] > maxRawRowSum) maxRawRowSum = rowSumsK0[i];
    if (colSumsK0[i] > maxRawColSum) maxRawColSum = colSumsK0[i];
    if (rowSumsK[i] > maxRowSumK) maxRowSumK = rowSumsK[i];
    if (colSumsK[i] > maxColSumK) maxColSumK = colSumsK[i];
    if (rowSumsP[i] > maxRowSumP) maxRowSumP = rowSumsP[i];
  }

  const legacyDivisor = Math.max(
    1,
    maxRawRowSum > 0 ? maxRawRowSum / kappaOut : 1,
    maxRawColSum > 0 ? maxRawColSum / kappaIn : 1,
  );
  const legacyGlobalScaleC = 1 / legacyDivisor;

  let diffL1 = 0;
  let localL1 = 0;
  let lowDegreeEdgesChecked = 0;
  let lowDegreeCollateralFree = true;

  for (let i = 0; i < n; i += 1) {
    for (const e of k0Rows[i]) {
      const legacyVal = legacyGlobalScaleC * e.k0;
      diffL1 += Math.abs(e.k - legacyVal);
      localL1 += Math.abs(e.k);
      // An edge whose endpoints are both strictly below their local caps must suffer zero attenuation
      if (rowSumsK0[e.from] <= kappaOut - eps && colSumsK0[e.to] <= kappaIn - eps) {
        lowDegreeEdgesChecked += 1;
        if (Math.abs(a[e.from] - 1) > 1e-12 || Math.abs(b[e.to] - 1) > 1e-12 || Math.abs(e.k - e.k0) > 1e-12) {
          lowDegreeCollateralFree = false;
        }
      }
    }
  }

  const globalVsLocalDiffRatio = localL1 > eps ? diffL1 / localL1 : 0;
  const gateClosedRate = totalDirectedEdges > 0 ? closedGateCount / totalDirectedEdges : 0;

  return {
    n,
    nodeIds,
    nodeScopes,
    freqPriors,
    vectors,
    degC,
    k0Rows,
    outgoingP,
    rowScaleFactors: a,
    colScaleFactors: b,
    rowSumsK0,
    colSumsK0,
    rowSumsK,
    colSumsK,
    rowSumsP,
    kappaOut,
    kappaIn,
    tau,
    beta,
    diagnostics: {
      nodeCount: n,
      directedEdgeCount: totalDirectedEdges,
      explicitEdgeCount,
      implicitEdgeCount,
      skippedImplicitCount,
      skippedEmptyScopeDocEdges,
      implicitEdgesDisabled,
      implicitDisableReason,
      subStochasticRowNorm,
      queryConditioned: Boolean(queryConditioning),
      queryConditionedEdgeCount,
      hardNegativeStats: {
        valid: hardNeg.valid,
        reason: hardNeg.reason,
        mean: hardNeg.mean,
        std: hardNeg.std,
        sampleCount: hardNeg.sampleCount,
        statsSource: hardNeg.statsSource,
      },
      maxRawRowSum,
      maxRawColSum,
      maxRowSumK,
      maxColSumK,
      maxRowSumP,
      legacyGlobalScaleC,
      globalVsLocalDiffRatio,
      lowDegreeEdgesChecked,
      lowDegreeCollateralFree,
      gateClosedRate,
    },
  };
}

/**
 * Non-backtracking belief propagation on row-stochastic transition matrix P (RFC §2.2):
 *   m_{ij}^{r+1} = P_{ij} * (o_i + gamma * [z_i^r - m_{ji}^r]_+)
 *   z_i^r        = sum_{k in N_in(i)} m_{ki}^r
 *
 * Strict L1 contraction guarantee:
 *   ||T(m) - T(n)||_1 <= gamma * ||m - n||_1
 *   ||m^r - m^*||_1   <= (gamma / (1 - gamma)) * ||m^r - m^{r-1}||_1
 */
export function iterateNonBacktrackingBP(kernel, directSeeds = [], opts = {}) {
  if (!kernel || !Number.isSafeInteger(kernel.n) || !Array.isArray(kernel.outgoingP)) {
    throw new TypeError('kernel must be an object returned by buildRelationalKernel');
  }
  const n = kernel.n;
  const gamma = opts.gamma !== undefined ? Number(opts.gamma) : DEFAULT_GAMMA;
  const minRounds = Number.isInteger(opts.minRounds) && opts.minRounds >= 1 ? opts.minRounds : DEFAULT_MIN_ROUNDS;
  const maxRounds = Number.isInteger(opts.maxRounds) && opts.maxRounds >= 1 ? opts.maxRounds : DEFAULT_MAX_ROUNDS;
  const relL1Tol = Number.isFinite(Number(opts.relL1Tol)) && Number(opts.relL1Tol) >= 0
    ? Number(opts.relL1Tol)
    : DEFAULT_REL_L1_TOL;

  if (!Number.isFinite(gamma) || gamma < 0 || gamma >= 1) {
    throw new RangeError('gamma must be finite and in [0, 1)');
  }
  if (maxRounds < minRounds) {
    throw new RangeError('maxRounds must be >= minRounds');
  }

  const seeds = new Float64Array(n);
  for (let i = 0; i < n; i += 1) {
    const raw = directSeeds && i < directSeeds.length ? Number(directSeeds[i]) : 0;
    seeds[i] = Number.isFinite(raw) && raw > 0 ? raw : 0;
  }

  // Flatten directed edges and index reverse edge (j -> i) for O(1) non-backtracking lookup
  const edgeFrom = [];
  const edgeTo = [];
  const edgeP = [];
  const edgeIndexMap = new Map();

  for (let i = 0; i < n; i += 1) {
    const row = kernel.outgoingP[i] || [];
    for (const e of row) {
      const pVal = Number(e.p);
      if (!(pVal > 0) || !Number.isFinite(pVal)) continue;
      const idx = edgeFrom.length;
      edgeFrom.push(i);
      edgeTo.push(e.to);
      edgeP.push(pVal);
      edgeIndexMap.set(`${i}:${e.to}`, idx);
    }
  }

  const mCount = edgeFrom.length;
  const reverseIdx = new Int32Array(mCount);
  for (let e = 0; e < mCount; e += 1) {
    const rev = edgeIndexMap.get(`${edgeTo[e]}:${edgeFrom[e]}`);
    reverseIdx[e] = rev !== undefined ? rev : -1;
  }

  let mCur = new Float64Array(mCount);
  let zCur = new Float64Array(n);
  const history = [];
  let rounds = 0;
  let deltaL1 = 0;
  let relativeL1Change = 0;
  let converged = mCount === 0;

  for (let r = 1; r <= maxRounds; r += 1) {
    const mNext = new Float64Array(mCount);
    const zNext = new Float64Array(n);
    let diffL1 = 0;
    let normL1 = 0;

    for (let e = 0; e < mCount; e += 1) {
      const i = edgeFrom[e];
      const j = edgeTo[e];
      const rev = reverseIdx[e];
      const backMsg = rev >= 0 ? mCur[rev] : 0;
      const nonBack = Math.max(0, zCur[i] - backMsg);
      const val = edgeP[e] * (seeds[i] + gamma * nonBack);
      mNext[e] = val;
      zNext[j] += val;
      diffL1 += Math.abs(val - mCur[e]);
      normL1 += Math.abs(val);
    }

    mCur = mNext;
    zCur = zNext;
    rounds = r;
    deltaL1 = diffL1;
    relativeL1Change = normL1 > EPSILON ? diffL1 / normL1 : (diffL1 > 0 ? 1 : 0);
    const bound = (gamma / (1 - gamma)) * deltaL1;
    history.push({ round: r, deltaL1, normL1, relativeL1Change, errorBound: bound });

    if (deltaL1 <= EPSILON) {
      converged = true;
      break;
    }
    if (r >= minRounds && relativeL1Change < relL1Tol) {
      converged = true;
      break;
    }
  }

  const errorBound = (gamma / (1 - gamma)) * deltaL1;

  const directedMessages = [];
  for (let e = 0; e < mCount; e += 1) {
    directedMessages.push({
      from: edgeFrom[e],
      to: edgeTo[e],
      p: edgeP[e],
      value: mCur[e],
    });
  }

  return {
    z: zCur,
    directSeeds: seeds,
    messages: directedMessages,
    messageVector: mCur,
    rounds,
    minRounds,
    maxRounds,
    gamma,
    deltaL1,
    relativeL1Change,
    errorBound,
    converged,
    history,
  };
}

/**
 * Compute node evidence value v_i and redundancy-attenuated utility u_i (RFC §2.2):
 *   v_i = 0.30 * d_i + 0.15 * f_i + 0.55 * sqrt(N_C(o + z)_i)
 *   u_i = v_i * (1 - 0.2 * [max_{j != i} S_{ij} - 0.55]_+ / 0.45)
 */
export function scoreEvidenceCandidates(nodes = [], messages = null, opts = {}) {
  const list = Array.isArray(nodes) ? nodes : [];
  const n = list.length;
  const isotropyFrame = opts.isotropyFrame ?? opts.frame ?? null;

  const zVec = messages?.z || new Float64Array(n);
  const directSeeds = opts.directSeeds ?? messages?.directSeeds ?? list.map((node) => {
    const raw = node?.directSeed ?? node?.o ?? node?.directScore ?? node?.d ?? node?.evidenceScore ?? node?.score ?? 0;
    return Number.isFinite(Number(raw)) && Number(raw) > 0 ? Number(raw) : 0;
  });

  const combined = new Float64Array(n);
  let maxCombined = 0;
  let maxSeed = 0;
  for (let i = 0; i < n; i += 1) {
    const o = i < directSeeds.length && Number.isFinite(Number(directSeeds[i])) ? Math.max(0, Number(directSeeds[i])) : 0;
    const z = i < zVec.length && Number.isFinite(Number(zVec[i])) ? Math.max(0, Number(zVec[i])) : 0;
    combined[i] = o + z;
    if (combined[i] > maxCombined) maxCombined = combined[i];
    if (o > maxSeed) maxSeed = o;
  }

  const vectors = opts.vectors || list.map((node) => {
    const rawVec = node?.projectedVector ?? node?.vector ?? null;
    if (!rawVec) return null;
    return node?.projectedVector ? unitVectorF64(node.projectedVector) : projectSoftWhiteUnit(rawVec, isotropyFrame);
  });

  const maxPeerSim = new Float64Array(n);
  if (Array.isArray(opts.simMatrix) && opts.simMatrix.length === n) {
    for (let i = 0; i < n; i += 1) {
      let best = -1;
      const row = opts.simMatrix[i] || [];
      for (let j = 0; j < n; j += 1) {
        if (i === j) continue;
        const s = Number(row[j]);
        if (Number.isFinite(s) && s > best) best = clamp(s, -1, 1);
      }
      maxPeerSim[i] = best > -1 ? best : 0;
    }
  } else {
    for (let i = 0; i < n; i += 1) {
      if (!vectors[i]) {
        maxPeerSim[i] = 0;
        continue;
      }
      let best = -1;
      for (let j = 0; j < n; j += 1) {
        if (i === j || !vectors[j]) continue;
        const s = dotF64(vectors[i], vectors[j]);
        if (s !== null && s > best) best = s;
      }
      maxPeerSim[i] = best > -1 ? best : 0;
    }
  }

  const v = new Float64Array(n);
  const u = new Float64Array(n);
  const normalizedPropagation = new Float64Array(n);
  const items = new Array(n);

  for (let i = 0; i < n; i += 1) {
    const node = list[i] || {};
    const o = i < directSeeds.length && Number.isFinite(Number(directSeeds[i])) ? Math.max(0, Number(directSeeds[i])) : 0;
    const z = i < zVec.length && Number.isFinite(Number(zVec[i])) ? Math.max(0, Number(zVec[i])) : 0;
    const rawD = node.d ?? node.directNorm;
    const d = rawD !== undefined && Number.isFinite(Number(rawD))
      ? clamp(Number(rawD), 0, 1)
      : (maxSeed > EPSILON ? clamp(o / maxSeed, 0, 1) : 0);
    const rawF = node.freqPrior ?? node.f ?? node.frequencyPrior ?? 0.5;
    const f = Number.isFinite(Number(rawF)) ? clamp(Number(rawF), 0, 1) : 0.5;
    const normProp = maxCombined > EPSILON ? combined[i] / maxCombined : 0;
    normalizedPropagation[i] = normProp;

    const vi = 0.30 * d + 0.15 * f + 0.55 * Math.sqrt(Math.max(0, normProp));
    const excessSim = Math.max(0, maxPeerSim[i] - 0.55);
    const ui = vi * (1 - 0.2 * (excessSim / 0.45));
    v[i] = vi;
    u[i] = ui;

    const rawEvidence = node.evidenceScore !== undefined && Number.isFinite(Number(node.evidenceScore))
      ? Number(node.evidenceScore)
      : (Number.isFinite(Number(node.score)) ? Number(node.score) : 0);

    items[i] = {
      index: i,
      id: nodeKeyOf(node, i),
      evidenceScore: rawEvidence,
      directScore: d,
      freqPrior: f,
      directSeed: o,
      propagatedZ: z,
      normalizedPropagation: normProp,
      maxPeerSim: maxPeerSim[i],
      v: vi,
      u: ui,
    };
  }

  return {
    v,
    u,
    normalizedPropagation,
    maxPeerSim,
    items,
  };
}

/**
 * Protected top-12 direct seats + marginal utility competition between single
 * passages and directly-connected passage pairs (RFC §2.2):
 *
 *   A_{i,j} = 0.25 * w_{ij} * sqrt(v_i * v_j)   (when S_{ij} > 0)
 *   G(T | Y) = (sum_{i in T \ Y} u_i + A_{T | Y}) / |T \ Y|^{0.88}
 *
 * Produces `atomicGroups` and `pairCouplings` ready for dSB context packing.
 */
export function buildEvidenceBundles(
  nodes = [],
  edges = [],
  protectedSet = null,
  hardGroups = [],
  budget = {},
  opts = {},
) {
  const list = Array.isArray(nodes) ? nodes : [];
  const rawEdges = Array.isArray(edges) ? edges : [];
  const n = list.length;

  const sizeExp = Number.isFinite(Number(opts.sizeExponent)) && Number(opts.sizeExponent) > 0
    ? Number(opts.sizeExponent)
    : DEFAULT_BUNDLE_SIZE_EXPONENT;
  const protectedLimit = Number.isInteger(opts.protectedSeats) && opts.protectedSeats >= 0
    ? opts.protectedSeats
    : DEFAULT_PROTECTED_SEATS;

  let maxSlots = n;
  let maxTokens = Infinity;
  if (typeof budget === 'number' && Number.isFinite(budget)) {
    if (opts.budgetUnit === 'tokens') maxTokens = Math.max(0, Math.floor(budget));
    else maxSlots = Math.max(0, Math.floor(budget));
  } else if (budget && typeof budget === 'object') {
    if (Number.isFinite(Number(budget.maxSlots))) maxSlots = Math.max(0, Math.floor(Number(budget.maxSlots)));
    if (Number.isFinite(Number(budget.maxTokens))) maxTokens = Math.max(0, Math.floor(Number(budget.maxTokens)));
  }

  const allowCrossSource = opts.allowCrossSource === true;
  const byScopedKey = new Map();
  const byId = new Map();
  const nodeIds = new Array(n);
  const nodeScopes = new Array(n);
  const vArr = new Float64Array(n);
  const uArr = new Float64Array(n);
  const tokenCosts = new Int32Array(n);
  const vectors = opts.vectors || new Array(n);

  for (let i = 0; i < n; i += 1) {
    const node = list[i] || {};
    const id = nodeKeyOf(node, i);
    const scope = normalizeScope(node.echoSourceId ?? node.sourceId);
    nodeIds[i] = id;
    nodeScopes[i] = scope;
    for (const alias of [node.id, node.key, node.ptr, id]) {
      if (alias === undefined || alias === null || alias === '') continue;
      const a = String(alias);
      if (scope) {
        const sk = `${scope}\u0000${a}`;
        let sList = byScopedKey.get(sk);
        if (!sList) {
          sList = [];
          byScopedKey.set(sk, sList);
        }
        if (!sList.includes(i)) sList.push(i);
      }
      let gList = byId.get(a);
      if (!gList) {
        gList = [];
        byId.set(a, gList);
      }
      if (!gList.includes(i)) gList.push(i);
    }

    const vi = Number.isFinite(Number(opts.v?.[i])) ? Math.max(0, Number(opts.v[i]))
      : (Number.isFinite(Number(node.v)) ? Math.max(0, Number(node.v)) : Math.max(0, Number(node.score) || 0));
    const ui = Number.isFinite(Number(opts.u?.[i])) ? Math.max(0, Number(opts.u[i]))
      : (Number.isFinite(Number(node.u)) ? Math.max(0, Number(node.u)) : vi);
    vArr[i] = vi;
    uArr[i] = ui;
    tokenCosts[i] = Math.max(1, Math.round(Number(node.tokenCost) || 1));

    if (!opts.vectors) {
      const rawVec = node.projectedVector ?? node.vector ?? null;
      vectors[i] = rawVec ? unitVectorF64(rawVec) : null;
    }
  }

  const resolveRef = (ref, expectedScope = '') => resolveNodeIndex(ref, n, byScopedKey, byId, expectedScope, nodeScopes);

  // Deduplicate positive undirected edges and compute pair bonus A_{i,j} = 0.25 * w_{ij} * sqrt(v_i * v_j) for S_{ij} > 0
  const pairBonusMap = new Map();
  const adjPairs = Array.from({ length: n }, () => []);
  const pairCouplings = [];

  for (const e of rawEdges) {
    if (!e || typeof e !== 'object') continue;
    const kind = String(e.kind || '').trim().toLowerCase();
    if (e.polarity === -1 || kind === 'supersedes' || kind === 'conflict_supersede' || kind === 'conflict_retire') {
      continue;
    }
    const docEdge = isDocumentLevelEdge(e, kind);
    const enforceNonEmptyScope = !allowCrossSource
      && (opts.requireNonEmptyScopeForDocEdges === true
        || (opts.requireNonEmptyScopeForDocEdges !== false && docEdge));
    const rawDocScopeStr = typeof e.documentScope === 'string'
      ? normalizeScope(e.documentScope)
      : (typeof e.docScope === 'string' ? normalizeScope(e.docScope) : '');
    const edgeScope = normalizeScope(e.echoSourceId ?? e.sourceId) || rawDocScopeStr;
    const fromScope = normalizeScope(e.fromEchoSourceId ?? e.fromSourceId) || edgeScope;
    const toScope = normalizeScope(e.toEchoSourceId ?? e.toSourceId) || edgeScope;
    if (!allowCrossSource && fromScope && toScope && fromScope !== toScope) continue;
    const a = resolveRef(e.fromIdx ?? e.uIdx ?? e.from ?? e.fromId ?? e.u ?? e.source, fromScope);
    const b = resolveRef(e.toIdx ?? e.vIdx ?? e.to ?? e.toId ?? e.v ?? e.target, toScope);
    if (a === undefined || b === undefined || a === b) continue;
    if (enforceNonEmptyScope) {
      if (!nodeScopes[a] || !nodeScopes[b] || nodeScopes[a] !== nodeScopes[b]) continue;
      if (edgeScope && (nodeScopes[a] !== edgeScope || nodeScopes[b] !== edgeScope)) continue;
    } else if (!allowCrossSource) {
      if (edgeScope && (nodeScopes[a] !== edgeScope || nodeScopes[b] !== edgeScope)) continue;
      if (nodeScopes[a] !== nodeScopes[b] && (nodeScopes[a] || nodeScopes[b])) continue;
    }
    const u = a < b ? a : b;
    const v = a < b ? b : a;
    const w = clamp(Number(e.weight ?? e.confidence ?? 1), 0, 1);
    if (!(w > 0)) continue;

    let sim;
    if (e.sim !== undefined && Number.isFinite(Number(e.sim))) {
      sim = clamp(Number(e.sim), -1, 1);
    } else if (e.similarity !== undefined && Number.isFinite(Number(e.similarity))) {
      sim = clamp(Number(e.similarity), -1, 1);
    } else if (vectors[u] && vectors[v]) {
      sim = dotF64(vectors[u], vectors[v]);
    } else {
      sim = 1.0; // Explicit positive graph edge without vectors defaults to positive orientation
    }
    if (!(sim > 0)) continue;

    const key = `${u}:${v}`;
    const prev = pairBonusMap.get(key);
    if (!prev || w > prev.weight) {
      const bonus = 0.25 * w * Math.sqrt(Math.max(0, vArr[u] * vArr[v]));
      pairBonusMap.set(key, { u, v, weight: w, sim, bonus, kind: kind || 'explicit' });
    }
  }

  const pairList = [...pairBonusMap.values()].sort((x, y) => x.u - y.u || x.v - y.v);
  for (const p of pairList) {
    adjPairs[p.u].push({ peer: p.v, bonus: p.bonus });
    adjPairs[p.v].push({ peer: p.u, bonus: p.bonus });
    if (p.bonus > 0) {
      pairCouplings.push({
        uIdx: p.u,
        vIdx: p.v,
        uId: nodeIds[p.u],
        vId: nodeIds[p.v],
        weight: p.bonus,
        edgeWeight: p.weight,
        sim: p.sim,
        kind: p.kind,
      });
    }
  }

  // Determine protected seats (default: top-12 direct retrieval candidates)
  const protectedIndices = [];
  const protectedLookup = new Set();
  if (protectedSet !== null && protectedSet !== undefined) {
    const iter = protectedSet instanceof Set ? [...protectedSet] : (Array.isArray(protectedSet) ? protectedSet : []);
    for (const ref of iter) {
      const idx = resolveRef(ref);
      if (idx !== undefined && !protectedLookup.has(idx)) {
        protectedLookup.add(idx);
        protectedIndices.push(idx);
      }
    }
  } else {
    const directOrder = [];
    for (let i = 0; i < n; i += 1) {
      const node = list[i] || {};
      const ds = Number(node.directScore ?? node.directSeed ?? node.evidenceScore ?? node.score ?? 0);
      if (Number.isFinite(ds) && ds > 0) directOrder.push({ i, ds });
    }
    directOrder.sort((a, b) => b.ds - a.ds || a.i - b.i);
    for (let k = 0; k < Math.min(protectedLimit, directOrder.length); k += 1) {
      const idx = directOrder[k].i;
      protectedLookup.add(idx);
      protectedIndices.push(idx);
    }
  }

  const selectedSet = new Set();
  const selectedOrder = [];
  let usedTokens = 0;

  const tryAddIndices = (indices) => {
    const added = [];
    let addTok = 0;
    for (const idx of indices) {
      if (selectedSet.has(idx)) continue;
      added.push(idx);
      addTok += tokenCosts[idx];
    }
    if (added.length === 0) return { ok: true, added: [] };
    if (selectedOrder.length + added.length > maxSlots) return { ok: false, added: [] };
    if (usedTokens + addTok > maxTokens) return { ok: false, added: [] };
    for (const idx of added) {
      selectedSet.add(idx);
      selectedOrder.push(idx);
    }
    usedTokens += addTok;
    return { ok: true, added };
  };

  // Normalize hard atomic groups first
  const atomicGroups = [];
  const atomicGroupKeySet = new Set();
  const normalizedHardGroups = [];
  if (Array.isArray(hardGroups)) {
    for (let gIdx = 0; gIdx < hardGroups.length; gIdx += 1) {
      const rawGroup = hardGroups[gIdx];
      const rawMembers = Array.isArray(rawGroup)
        ? rawGroup
        : (Array.isArray(rawGroup?.memberIndices) ? rawGroup.memberIndices
          : (Array.isArray(rawGroup?.members) ? rawGroup.members : []));
      const members = [];
      const seenM = new Set();
      for (const m of rawMembers) {
        const idx = resolveRef(m);
        if (idx !== undefined && !seenM.has(idx)) {
          seenM.add(idx);
          members.push(idx);
        }
      }
      members.sort((a, b) => a - b);
      if (members.length === 0) continue;
      const gKey = members.join(',');
      if (atomicGroupKeySet.has(gKey)) continue;
      atomicGroupKeySet.add(gKey);
      const grp = {
        groupId: String(rawGroup?.groupId ?? `hard-group-${gIdx}`),
        memberIndices: members,
        memberIds: members.map((idx) => nodeIds[idx]),
        kind: 'hard',
        isHard: true,
        couplingWeight: Number(rawGroup?.couplingWeight ?? 0),
      };
      normalizedHardGroups.push(grp);
      atomicGroups.push(grp);
    }
  }

  // Lock hard groups and protected seats into initial Y
  for (const hg of normalizedHardGroups) {
    tryAddIndices(hg.memberIndices);
  }
  for (const pIdx of protectedIndices) {
    tryAddIndices([pIdx]);
  }

  // Helper: evaluate G(T | Y) = (sum_{i in T \ Y} u_i + A_{T | Y}) / |T \ Y|^0.88
  const evaluateMarginalBundle = (bundleIndices) => {
    const added = [];
    let addTok = 0;
    for (const idx of bundleIndices) {
      if (!selectedSet.has(idx)) {
        added.push(idx);
        addTok += tokenCosts[idx];
      }
    }
    if (added.length === 0) return null;
    if (selectedOrder.length + added.length > maxSlots) return null;
    if (usedTokens + addTok > maxTokens) return null;

    let uSum = 0;
    for (const idx of added) uSum += uArr[idx];

    // New edges completed inside Y U T that were not already inside Y
    let edgeBonus = 0;
    const addedSet = new Set(added);
    for (const idx of added) {
      for (const nb of adjPairs[idx]) {
        if (selectedSet.has(nb.peer)) {
          edgeBonus += nb.bonus;
        } else if (addedSet.has(nb.peer) && idx < nb.peer) {
          edgeBonus += nb.bonus;
        }
      }
    }

    const gain = (uSum + edgeBonus) / (added.length ** sizeExp);
    return {
      bundleIndices: added,
      uSum,
      edgeBonus,
      marginalGain: gain,
      addTokens: addTok,
    };
  };

  const steps = [];
  let pairGroupSeq = 0;

  while (selectedOrder.length < maxSlots && usedTokens < maxTokens) {
    let best = null;
    let bestKind = 'single';

    // Candidate single passages
    for (let i = 0; i < n; i += 1) {
      if (selectedSet.has(i)) continue;
      const ev = evaluateMarginalBundle([i]);
      if (!ev) continue;
      if (!best || ev.marginalGain > best.marginalGain + 1e-12
        || (Math.abs(ev.marginalGain - best.marginalGain) <= 1e-12 && i < best.bundleIndices[0])) {
        best = ev;
        bestKind = 'single';
      }
    }

    // Candidate directly-connected positive pairs
    for (const p of pairList) {
      if (selectedSet.has(p.u) && selectedSet.has(p.v)) continue;
      const ev = evaluateMarginalBundle([p.u, p.v]);
      if (!ev || ev.bundleIndices.length < 2) continue;
      if (!best || ev.marginalGain > best.marginalGain + 1e-12
        || (Math.abs(ev.marginalGain - best.marginalGain) <= 1e-12 && bestKind === 'single' && ev.edgeBonus > 0)) {
        best = ev;
        bestKind = 'pair';
      }
    }

    if (!best) break;
    const addRes = tryAddIndices(best.bundleIndices);
    if (!addRes.ok || addRes.added.length === 0) break;

    steps.push({
      kind: bestKind,
      addedIndices: best.bundleIndices.slice(),
      addedIds: best.bundleIndices.map((idx) => nodeIds[idx]),
      uSum: best.uSum,
      edgeBonus: best.edgeBonus,
      marginalGain: best.marginalGain,
      addTokens: best.addTokens,
    });

    if (bestKind === 'pair' && best.bundleIndices.length === 2) {
      const sortedPair = best.bundleIndices.slice().sort((a, b) => a - b);
      const gKey = sortedPair.join(',');
      if (!atomicGroupKeySet.has(gKey)) {
        atomicGroupKeySet.add(gKey);
        atomicGroups.push({
          groupId: `pair-group-${pairGroupSeq}`,
          memberIndices: sortedPair,
          memberIds: sortedPair.map((idx) => nodeIds[idx]),
          kind: 'complementary_pair',
          isHard: false,
          couplingWeight: best.edgeBonus,
        });
        pairGroupSeq += 1;
      }
    }
  }

  return {
    selectedIndices: selectedOrder,
    selectedIds: selectedOrder.map((idx) => nodeIds[idx]),
    protectedIndices,
    protectedIds: protectedIndices.map((idx) => nodeIds[idx]),
    atomicGroups,
    pairCouplings,
    steps,
    usedTokens,
    selectedCount: selectedOrder.length,
    maxSlots,
    maxTokens: Number.isFinite(maxTokens) ? maxTokens : null,
  };
}

/**
 * Full pure-function orchestration for ECHO v4.3 relational operator:
 *   buildRelationalKernel -> iterateNonBacktrackingBP -> scoreEvidenceCandidates -> buildEvidenceBundles
 *
 * Guarantees:
 *   - Original `evidenceScore` and `score` are copied untouched
 *   - Emits independent `rankScore`, contraction error bound, atomicGroups, pairCouplings & shadow diagnostics
 */
export function runEchoRelationalOperator(input = {}, opts = {}) {
  const mergedOpts = { ...opts, ...(input.opts || {}) };
  const nodes = Array.isArray(input.nodes)
    ? input.nodes
    : (Array.isArray(input.candidates) ? input.candidates : []);
  const edges = Array.isArray(input.edges) ? input.edges : [];
  const queryStats = input.queryStats ?? mergedOpts.queryStats ?? null;
  const n = nodes.length;

  if (n === 0) {
    return {
      status: 'empty_candidates',
      ranked: [],
      kernel: null,
      bp: null,
      scores: null,
      bundles: {
        selectedIndices: [],
        selectedIds: [],
        protectedIndices: [],
        protectedIds: [],
        atomicGroups: [],
        pairCouplings: [],
        steps: [],
        usedTokens: 0,
        selectedCount: 0,
        maxSlots: 0,
        maxTokens: null,
      },
      diagnostics: {
        candidateCount: 0,
        edgeCount: 0,
        rounds: 0,
        gamma: Number(mergedOpts.gamma ?? DEFAULT_GAMMA),
        deltaL1: 0,
        relativeL1Change: 0,
        errorBound: 0,
        converged: true,
        orderChangeRate: 0,
        top10Displacement: 0,
        top1Changed: false,
        legacyGlobalScaleC: 1,
        globalVsLocalDiffRatio: 0,
        lowDegreeCollateralFree: true,
        gateClosedRate: 0,
        implicitEdgesDisabled: false,
        implicitDisableReason: null,
        skippedEmptyScopeDocEdges: 0,
        subStochasticRowNorm: mergedOpts.subStochasticRowNorm !== false,
        queryConditioned: false,
        queryConditionedEdgeCount: 0,
        protectedCount: 0,
        atomicGroupCount: 0,
        pairCouplingCount: 0,
      },
    };
  }

  const kernelOpts = input.queryConditioning && !mergedOpts.queryConditioning
    ? { ...mergedOpts, queryConditioning: input.queryConditioning }
    : mergedOpts;
  const kernel = buildRelationalKernel(nodes, edges, queryStats, kernelOpts);

  // Extract direct retrieval seed vector o_i >= 0
  const directSeeds = new Float64Array(kernel.n);
  let maxSeed = 0;
  for (let i = 0; i < kernel.n; i += 1) {
    const node = nodes[i] || {};
    const raw = Array.isArray(input.directSeeds) && input.directSeeds[i] !== undefined
      ? Number(input.directSeeds[i])
      : Number(node.directSeed ?? node.o ?? node.activation ?? node.evidenceScore ?? node.score ?? 0);
    const val = Number.isFinite(raw) && raw > 0 ? raw : 0;
    directSeeds[i] = val;
    if (val > maxSeed) maxSeed = val;
  }

  const bp = iterateNonBacktrackingBP(kernel, directSeeds, {
    gamma: mergedOpts.gamma ?? DEFAULT_GAMMA,
    minRounds: mergedOpts.minRounds ?? DEFAULT_MIN_ROUNDS,
    maxRounds: mergedOpts.maxRounds ?? DEFAULT_MAX_ROUNDS,
    relL1Tol: mergedOpts.relL1Tol ?? DEFAULT_REL_L1_TOL,
  });

  const subNodes = nodes.slice(0, kernel.n);
  const scores = scoreEvidenceCandidates(subNodes, bp, {
    directSeeds,
    vectors: kernel.vectors,
    isotropyFrame: mergedOpts.isotropyFrame ?? mergedOpts.frame ?? null,
    simMatrix: mergedOpts.simMatrix,
  });

  // Collect positive edges in normalized index form for bundle competition
  const bundleEdges = [];
  for (let i = 0; i < kernel.n; i += 1) {
    for (const e of kernel.outgoingP[i]) {
      bundleEdges.push({
        fromIdx: e.from,
        toIdx: e.to,
        weight: e.weight,
        sim: e.sim,
        kind: e.kind,
      });
    }
  }

  const bundles = buildEvidenceBundles(
    subNodes.map((node, i) => ({
      ...node,
      id: kernel.nodeIds[i],
      v: scores.v[i],
      u: scores.u[i],
      directScore: scores.items[i].directScore,
    })),
    bundleEdges,
    input.protectedSet ?? mergedOpts.protectedSet ?? null,
    input.hardGroups ?? mergedOpts.hardGroups ?? [],
    input.budget ?? mergedOpts.budget ?? { maxSlots: kernel.n },
    {
      v: scores.v,
      u: scores.u,
      vectors: kernel.vectors,
      protectedSeats: mergedOpts.protectedSeats ?? DEFAULT_PROTECTED_SEATS,
      sizeExponent: mergedOpts.sizeExponent ?? DEFAULT_BUNDLE_SIZE_EXPONENT,
    },
  );

  // Build non-mutating ranked output preserving evidenceScore & score
  const protectedLookup = new Set(bundles.protectedIndices);
  const bundleRankByIdx = new Map();
  bundles.selectedIndices.forEach((idx, pos) => bundleRankByIdx.set(idx, pos));

  const ranked = subNodes.map((node, i) => {
    const rawScore = Number.isFinite(Number(node?.score)) ? Number(node.score) : 0;
    const evidenceScore = node?.evidenceScore !== undefined && Number.isFinite(Number(node.evidenceScore))
      ? Number(node.evidenceScore)
      : rawScore;
    const propagatedZ = bp.z[i];
    const directO = directSeeds[i];
    const retrievalRole = (directO <= EPSILON && propagatedZ > EPSILON)
      || (propagatedZ > directO && propagatedZ > 1e-9)
      ? 'relational_support'
      : 'direct';

    return {
      ...node,
      id: kernel.nodeIds[i],
      originalIndex: i,
      score: rawScore,
      evidenceScore,
      rankScore: scores.u[i],
      utilityScore: scores.u[i],
      valueScore: scores.v[i],
      propagatedZ,
      directSeed: directO,
      protectedSeat: protectedLookup.has(i),
      bundleRank: bundleRankByIdx.has(i) ? bundleRankByIdx.get(i) : null,
      retrievalRole,
      relationalProvenance: {
        retrievalRole,
        rounds: bp.rounds,
        gamma: bp.gamma,
        deltaL1: bp.deltaL1,
        errorBound: bp.errorBound,
        valueScore: scores.v[i],
        utilityScore: scores.u[i],
        propagatedZ,
      },
    };
  });

  // Sort deterministically by rankScore desc, tie-break by id then originalIndex
  ranked.sort((a, b) => (b.rankScore - a.rankScore)
    || (a.id < b.id ? -1 : (a.id > b.id ? 1 : 0))
    || (a.originalIndex - b.originalIndex));

  // Shadow diagnostics: order change rate & Top-10 displacement vs baseline input order
  const newPosByOrig = new Map();
  let changedPositions = 0;
  ranked.forEach((item, pos) => {
    newPosByOrig.set(item.originalIndex, pos);
    if (item.originalIndex !== pos) changedPositions += 1;
  });
  const top10K = Math.min(10, kernel.n);
  let top10DispSum = 0;
  for (let origIdx = 0; origIdx < top10K; origIdx += 1) {
    const newPos = newPosByOrig.get(origIdx) ?? origIdx;
    top10DispSum += Math.abs(newPos - origIdx);
  }
  const orderChangeRate = kernel.n > 0 ? changedPositions / kernel.n : 0;
  const top10Displacement = top10K > 0 ? top10DispSum / top10K : 0;
  const top1Changed = ranked.length > 0 && ranked[0].originalIndex !== 0;

  return {
    status: 'ok',
    ranked,
    kernel,
    bp,
    scores,
    bundles,
    diagnostics: {
      candidateCount: kernel.n,
      edgeCount: kernel.diagnostics.directedEdgeCount,
      explicitEdgeCount: kernel.diagnostics.explicitEdgeCount,
      implicitEdgeCount: kernel.diagnostics.implicitEdgeCount,
      rounds: bp.rounds,
      gamma: bp.gamma,
      deltaL1: bp.deltaL1,
      relativeL1Change: bp.relativeL1Change,
      errorBound: bp.errorBound,
      converged: bp.converged,
      orderChangeRate,
      top10Displacement,
      top1Changed,
      legacyGlobalScaleC: kernel.diagnostics.legacyGlobalScaleC,
      globalVsLocalDiffRatio: kernel.diagnostics.globalVsLocalDiffRatio,
      lowDegreeCollateralFree: kernel.diagnostics.lowDegreeCollateralFree,
      gateClosedRate: kernel.diagnostics.gateClosedRate,
      implicitEdgesDisabled: kernel.diagnostics.implicitEdgesDisabled,
      implicitDisableReason: kernel.diagnostics.implicitDisableReason,
      skippedEmptyScopeDocEdges: kernel.diagnostics.skippedEmptyScopeDocEdges,
      subStochasticRowNorm: kernel.diagnostics.subStochasticRowNorm,
      queryConditioned: kernel.diagnostics.queryConditioned,
      queryConditionedEdgeCount: kernel.diagnostics.queryConditionedEdgeCount,
      hardNegativeStats: kernel.diagnostics.hardNegativeStats,
      protectedCount: bundles.protectedIndices.length,
      atomicGroupCount: bundles.atomicGroups.length,
      pairCouplingCount: bundles.pairCouplings.length,
      maxDirectSeed: maxSeed,
    },
  };
}
