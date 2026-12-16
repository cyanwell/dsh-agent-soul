// src/db/echo-signed-rerank.mjs — Two-Phase Directed Signed-Edge Reranker & Exact Supersede Builder
// ===================================================================================================
// Implements Wave 3 W3-B + Architecture Blueprint A1/A2 hardened invariants:
//   1. Single-polarity source (eliminates whitepaper QIR double-negation & symmetric pollution):
//      - Positive edges (polarity === +1, weight > 0): deduplicated undirected, canonical order,
//        kappa_uv = cos(thetaTime * |tanh(age_u / H) - tanh(age_v / H)|) with age >= 0, H > 0,
//        thetaTime clamped to [0, pi/2] so kappa_uv in [0, 1] strictly.
//      - Directed negative edges (polarity === -1, fromIdx = new, toIdx = old, weight > 0):
//        suppresses old node (toIdx) only; gentle positive confirmation on new node (fromIdx);
//        physically exempts mutability === 'append_only' targets.
//   2. Two-phase solver (A2):
//      - Phase 1 (Continuous scoring): freezes input base scores in Float64, accumulates canonicalized
//        edge deltas once, applies final non-negative clamping.
//      - Phase 2 (Acyclic discrete order projection): detects and isolates cycles, projects eligible
//        acyclic supersede edges (base(new) >= dominanceRatio * base(old)) in topological order
//        (newest -> oldest) by suppressing old's rankScore strictly below new's rankScore by at least
//        one output-precision unit (default 1e-5 > 1e-6 6-decimal serialization), solving weak edges
//        such as w = 0.01 at r = 0.5 without ever inflating new's evidenceScore.
//   3. Strict separation of `evidenceScore` (immutable retrieval evidence) vs `rankScore` (`score`).
//   4. Exact scoped pointer identity `(echoSourceId, namespace, sessionId, seq)` (A1): prevents
//      cross-source and unmapped cross-namespace (`v4log:` vs `log:`) collateral suppression.

export const HALF_PI = Math.PI / 2;
export const MAX_SUPERSEDE_CHAIN_HOPS = 16;

export const DEFAULT_SIGNED_RERANK_OPTS = Object.freeze({
  lambdaPos: 0.22,
  lambdaNeg: 0.95,
  eta: null, // defaults to 0.15 * lambdaPos
  thetaTime: Math.PI / 3,
  horizonHours: 168,
  minScore: 0,
  enforceDominance: true,
  dominanceRatioThreshold: 0.5,
  dominanceEpsilon: 1e-5, // > 1e-6 so 6-decimal serialization preserves strict order
});

/**
 * Parse a log/v4log/mo pointer into structured fields while preserving namespace (`v4log` vs `log`).
 *
 * @param {string|number|null|undefined} rawPtr
 * @returns {object|null}
 */
export function parseExactScopedPtr(rawPtr) {
  if (rawPtr === null || rawPtr === undefined) return null;
  const s = String(rawPtr).trim();
  if (!s) return null;

  const logMatch = /^(v4log|log):([^#]+)#(?:seq=)?(\d+)$/i.exec(s);
  if (logMatch) {
    return {
      kind: 'word',
      namespace: logMatch[1].toLowerCase(),
      session: logMatch[2].toLowerCase(),
      seq: Number(logMatch[3]),
    };
  }
  const ledgerMatch = /^(?:mo|ledger|墨):(\d+)$/i.exec(s);
  if (ledgerMatch) {
    return {
      kind: 'mo',
      rowId: Number(ledgerMatch[1]),
    };
  }
  return { kind: 'other', raw: s.toLowerCase() };
}

/**
 * Normalize an exact memory pointer.
 * Preserves namespace (`v4log:` vs `log:`) by default per A1 invariant #1 to prevent unmapped
 * cross-namespace collisions; pass `{ allowCrossNamespaceAlias: true }` only when an explicit
 * namespace mapping has been verified.
 *
 * @param {string|number|null|undefined} rawPtr
 * @param {object} [opts]
 * @returns {string|null}
 */
export function normalizeExactPtr(rawPtr, opts = {}) {
  const parsed = parseExactScopedPtr(rawPtr);
  if (!parsed) return null;
  if (parsed.kind === 'word') {
    const ns = opts && opts.allowCrossNamespaceAlias === true ? 'log' : parsed.namespace;
    return `${ns}:${parsed.session}#${parsed.seq}`;
  }
  if (parsed.kind === 'mo') {
    return `mo:${parsed.rowId}`;
  }
  return parsed.raw;
}

/**
 * Build a source-scoped utterance identity `(echoSourceId, namespace, session, seq)`.
 * Returns null if insufficient fields exist.
 */
export function buildScopedWordKey(record, opts = {}) {
  if (!record || typeof record !== 'object') return null;
  const parsed = parseExactScopedPtr(record.ptr ?? record.ref);
  const namespace = (record.namespace ? String(record.namespace).trim().toLowerCase() : null)
    || (parsed && parsed.kind === 'word' ? parsed.namespace : null);
  const session = (record.session ? String(record.session).trim().toLowerCase() : null)
    || (parsed && parsed.kind === 'word' ? parsed.session : null);
  const rawSeq = record.seq !== undefined && record.seq !== null
    ? Number(record.seq)
    : (parsed && parsed.kind === 'word' ? parsed.seq : NaN);

  if (!namespace || !session || !Number.isInteger(rawSeq) || rawSeq < 0) return null;
  const nsKey = opts && opts.allowCrossNamespaceAlias === true ? 'log' : namespace;
  const sourceId = record.echoSourceId ? String(record.echoSourceId).trim().toLowerCase() : '';
  return sourceId
    ? `src:${sourceId}|${nsKey}:${session}#${rawSeq}`
    : `${nsKey}:${session}#${rawSeq}`;
}

function normalizeIdKey(rawId) {
  if (rawId === null || rawId === undefined) return null;
  const s = String(rawId).trim();
  return s ? s : null;
}

function isAppendOnlyCandidate(cand) {
  if (!cand || typeof cand !== 'object') return false;
  if (cand.mutability === 'append_only') return true;
  if (cand.ledgerType === 'diary' || cand.ledgerType === 'experience' || cand.ledgerType === 'feeling') return true;
  return false;
}

function toStringArray(val) {
  if (val === null || val === undefined) return [];
  if (Array.isArray(val)) return val.map((x) => normalizeIdKey(x)).filter(Boolean);
  const single = normalizeIdKey(val);
  return single ? [single] : [];
}

/**
 * Resolve transitive supersede chain (oldId -> ... -> finalNewId) with cycle detection
 * and strict hop limit (MAX_SUPERSEDE_CHAIN_HOPS = 16).
 * Returns `{ status: 'resolved', finalNewKey, record, hops }`,
 * `{ status: 'pure_retire', record }`, or `{ status: 'cycle' | 'hop_limit' }`.
 */
function resolveFinalTarget(lookupMap, startOldKey, maxHops = MAX_SUPERSEDE_CHAIN_HOPS) {
  let cur = startOldKey;
  const visited = new Set([cur]);
  let lastRecord = null;
  let hops = 0;

  while (lookupMap.has(cur)) {
    const rec = lookupMap.get(cur);
    if (!rec) break;
    if (rec.newKey === null) {
      return { status: 'pure_retire', record: rec, hops };
    }
    const nextKey = rec.newKey;
    if (visited.has(nextKey)) {
      return { status: 'cycle', record: rec, hops };
    }
    if (hops >= maxHops) {
      return { status: 'hop_limit', record: rec, hops };
    }
    visited.add(nextKey);
    lastRecord = rec;
    cur = nextKey;
    hops += 1;
  }

  if (cur === startOldKey) return null;
  return { status: 'resolved', finalNewKey: cur, record: lastRecord, hops };
}

/**
 * Normalize supersededMap shapes (Map, Object, or Array) into Map<oldKey, record>.
 * Preserves pure retirements (`newId === null`) and optional `oldEchoSourceId` / `newEchoSourceId`.
 */
function normalizeSupersededLookup(supersededMap, ptrOpts) {
  const lookup = new Map();
  if (!supersededMap) return lookup;

  const insertEntry = (rawOldKey, rawVal) => {
    const oldKey = normalizeIdKey(rawOldKey);
    if (!oldKey) return;
    if (rawVal === null) {
      lookup.set(oldKey, {
        oldKey,
        newKey: null,
        oldPtr: null,
        oldEchoSourceId: null,
        newPtr: null,
        newEchoSourceId: null,
        weight: 1.0,
      });
      return;
    }
    if (rawVal === undefined) return;
    if (typeof rawVal === 'string' || typeof rawVal === 'number') {
      const newKey = normalizeIdKey(rawVal);
      if (newKey && newKey !== oldKey) {
        lookup.set(oldKey, {
          oldKey,
          newKey,
          oldPtr: null,
          oldEchoSourceId: null,
          newPtr: null,
          newEchoSourceId: null,
          weight: 1.0,
        });
      }
      return;
    }
    if (typeof rawVal === 'object') {
      const rawNew = rawVal.supersededBy ?? rawVal.newId ?? rawVal.targetId ?? rawVal.new_mo_id ?? rawVal.toId;
      const newKey = rawNew === null || rawNew === undefined || rawNew === '' ? null : normalizeIdKey(rawNew);
      if (newKey !== null && newKey === oldKey) return;
      const wRaw = Number(rawVal.weight);
      const weight = Number.isFinite(wRaw) && wRaw > 0 ? wRaw : 1.0;
      const oldPtr = normalizeExactPtr(rawVal.oldRef ?? rawVal.oldPtr ?? rawVal.ref ?? rawVal.ptr, ptrOpts);
      const newPtr = normalizeExactPtr(rawVal.newRef ?? rawVal.newPtr, ptrOpts);
      const oldEchoSourceId = normalizeIdKey(rawVal.oldEchoSourceId ?? rawVal.echoSourceId ?? rawVal.oldSourceId);
      const newEchoSourceId = normalizeIdKey(rawVal.newEchoSourceId ?? rawVal.newSourceId);
      lookup.set(oldKey, {
        oldKey,
        newKey,
        oldPtr,
        oldEchoSourceId: oldEchoSourceId ? oldEchoSourceId.toLowerCase() : null,
        newPtr,
        newEchoSourceId: newEchoSourceId ? newEchoSourceId.toLowerCase() : null,
        weight,
      });
    }
  };

  if (supersededMap instanceof Map) {
    for (const [k, v] of supersededMap.entries()) insertEntry(k, v);
  } else if (Array.isArray(supersededMap)) {
    for (const entry of supersededMap) {
      if (!entry || typeof entry !== 'object') continue;
      const oldKey = entry.oldId ?? entry.old_mo_id ?? entry.fromOldId ?? entry.id;
      insertEntry(oldKey, entry);
    }
  } else if (typeof supersededMap === 'object') {
    for (const [k, v] of Object.entries(supersededMap)) insertEntry(k, v);
  }
  return lookup;
}

/**
 * Build directed negative conflict edges (`polarity: -1`, `fromIdx = new`, `toIdx = old`)
 * strictly from exact scoped pointers or explicit `mo_ledger_supersede` chains.
 *
 * Enforces A1 invariants:
 *   - Source-scoped utterance identity `(echoSourceId, namespace, session, seq)` prevents
 *     cross-source collisions when two sources share the same session & seq.
 *   - Namespace-exact matching (`v4log:` vs `log:`) unless explicit `opts.allowCrossNamespaceAlias`.
 *   - Pure retirements (`new_mo_id === null`), cycles, and chains > 16 hops never synthesize fake targets.
 *   - `append_only` and `isSharedActiveAnchor` nodes are physically protected.
 *
 * @param {Array<object>} candidates
 * @param {Map|object|Array|null} [supersededMap]
 * @param {object} [opts]
 * @returns {Array<{fromIdx: number, toIdx: number, kind: string, polarity: -1, weight: number, source: string}>}
 */
export function buildExactSupersedeEdges(candidates, supersededMap = null, opts = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  const defaultWeight = Number.isFinite(Number(opts.defaultWeight)) && Number(opts.defaultWeight) > 0
    ? Number(opts.defaultWeight)
    : 1.0;
  const allowCrossNamespaceAlias = opts.allowCrossNamespaceAlias === true;
  const ptrOpts = { allowCrossNamespaceAlias };
  const maxHops = Number.isInteger(opts.maxHops) && opts.maxHops > 0
    ? opts.maxHops
    : MAX_SUPERSEDE_CHAIN_HOPS;
  const diag = opts && typeof opts.diagnostics === 'object' && opts.diagnostics !== null
    ? opts.diagnostics
    : null;

  if (diag) {
    diag.skippedAppendOnly = 0;
    diag.skippedSharedActiveAnchor = 0;
    diag.skippedPureRetirements = 0;
    diag.skippedCycles = 0;
    diag.skippedHopLimit = 0;
    diag.skippedAmbiguousCrossSource = 0;
    diag.edgesBuilt = 0;
  }

  if (list.length < 2) return [];

  const idxById = new Map();
  const idxByPtr = new Map();       // unscoped normalized ptr -> idx[]
  const idxByScopedPtr = new Map(); // `src:<sid>|<ns>:<sess>#<seq>` -> idx[]

  const addIndex = (map, key, idx) => {
    if (!key) return;
    let bucket = map.get(key);
    if (!bucket) {
      bucket = [];
      map.set(key, bucket);
    }
    if (!bucket.includes(idx)) bucket.push(idx);
  };

  for (let i = 0; i < list.length; i++) {
    const c = list[i];
    if (!c || typeof c !== 'object') continue;

    const idKeys = [
      normalizeIdKey(c.id),
      normalizeIdKey(c.key),
      normalizeIdKey(c.rowId),
      normalizeIdKey(c.moId),
    ];
    for (const k of idKeys) {
      if (!k) continue;
      addIndex(idxById, k, i);
      if (/^\d+$/.test(k)) {
        addIndex(idxById, `mo:${k}`, i);
        addIndex(idxById, `墨:${k}`, i);
      }
      const normK = normalizeExactPtr(k, ptrOpts);
      if (normK && normK !== k) {
        addIndex(idxById, normK, i);
      }
    }

    const rawPtrs = [c.ptr, c.ref];
    const candSid = c.echoSourceId ? String(c.echoSourceId).trim().toLowerCase() : null;
    for (const rawP of rawPtrs) {
      const p = normalizeExactPtr(rawP, ptrOpts);
      if (!p) continue;
      addIndex(idxByPtr, p, i);
      if (candSid) {
        addIndex(idxByScopedPtr, `src:${candSid}|${p}`, i);
      }
    }
    const scopedWord = buildScopedWordKey(c, ptrOpts);
    if (scopedWord) {
      if (scopedWord.startsWith('src:')) addIndex(idxByScopedPtr, scopedWord, i);
      else addIndex(idxByPtr, scopedWord, i);
    }
  }

  const edgeByPair = new Map();
  const tryAddEdge = (fromIdx, toIdx, weight, source) => {
    if (fromIdx === toIdx) return;
    if (fromIdx < 0 || fromIdx >= list.length || toIdx < 0 || toIdx >= list.length) return;
    const oldCand = list[toIdx];
    if (isAppendOnlyCandidate(oldCand)) {
      if (diag) diag.skippedAppendOnly += 1;
      return;
    }
    if (oldCand && oldCand.isSharedActiveAnchor === true && oldCand.kind !== 'mo_ledger') {
      if (diag) diag.skippedSharedActiveAnchor += 1;
      return;
    }
    const w = Number.isFinite(Number(weight)) && Number(weight) > 0 ? Number(weight) : defaultWeight;
    const pairKey = `${fromIdx}->${toIdx}`;
    const prev = edgeByPair.get(pairKey);
    if (!prev || w > prev.weight) {
      edgeByPair.set(pairKey, {
        fromIdx,
        toIdx,
        kind: 'conflict_supersede',
        polarity: -1,
        weight: w,
        source,
      });
    }
  };

  /**
   * Look up candidate indices for a pointer, respecting echoSourceId isolation (A1).
   * - If `expectedSourceId` is specified, match ONLY scoped hits from that source (never cross-source).
   * - If `expectedSourceId` is absent, look up unscoped ptr; if hits span multiple distinct non-empty
   *   `echoSourceId` values, refuse to collaterally hit ambiguous multi-source candidates!
   */
  const lookupByPtrScoped = (normPtr, expectedSourceId = null) => {
    if (!normPtr) return [];
    if (expectedSourceId) {
      const scoped = idxByScopedPtr.get(`src:${expectedSourceId}|${normPtr}`);
      return scoped ? scoped.slice() : [];
    }
    const hits = idxByPtr.get(normPtr);
    if (!hits || hits.length === 0) return [];
    const distinctSources = new Set();
    for (const idx of hits) {
      const sid = list[idx] && list[idx].echoSourceId
        ? String(list[idx].echoSourceId).trim().toLowerCase()
        : null;
      if (sid) distinctSources.add(sid);
    }
    if (distinctSources.size > 1) {
      // Multiple distinct sources share the same (namespace, session, seq) without explicit sourceId:
      // refuse ambiguous cross-source suppression per A1 invariant #1.
      if (diag) diag.skippedAmbiguousCrossSource += 1;
      return [];
    }
    return hits.slice();
  };

  const lookupIndicesByIdOrPtr = (rawKey, expectedSourceId = null) => {
    const out = [];
    const seen = new Set();
    const pushAll = (arr) => {
      if (!arr) return;
      for (const idx of arr) {
        if (!seen.has(idx)) {
          seen.add(idx);
          out.push(idx);
        }
      }
    };
    const key = normalizeIdKey(rawKey);
    if (key) pushAll(idxById.get(key));
    const normPtr = normalizeExactPtr(rawKey, ptrOpts);
    if (normPtr) {
      pushAll(idxById.get(normPtr));
      pushAll(lookupByPtrScoped(normPtr, expectedSourceId));
    }
    // Scoped relations may only resolve inside their declared source. For an unscoped
    // relation, refuse ambiguous IDs shared by multiple sources.
    let scoped = out;
    if (expectedSourceId) {
      const sid = String(expectedSourceId).trim().toLowerCase();
      scoped = out.filter((idx) => {
        const candidateSid = list[idx]?.echoSourceId == null ? '' : String(list[idx].echoSourceId).trim().toLowerCase();
        return candidateSid === sid;
      });
    } else {
      const sourceIds = new Set(out.map((idx) => list[idx]?.echoSourceId == null ? '' : String(list[idx].echoSourceId).trim().toLowerCase()).filter(Boolean));
      if (sourceIds.size > 1) {
        if (diag) diag.skippedAmbiguousCrossSource += 1;
        scoped = [];
      }
    }
    return scoped;
  };

  // Source 1: Explicit mo_ledger_supersede map / chains
  const lookup = normalizeSupersededLookup(supersededMap, ptrOpts);
  for (const [oldKey, rec] of lookup.entries()) {
    const resolved = resolveFinalTarget(lookup, oldKey, maxHops);
    if (!resolved) continue;
    if (resolved.status === 'pure_retire') {
      if (diag) diag.skippedPureRetirements += 1;
      continue;
    }
    if (resolved.status === 'cycle') {
      if (diag) diag.skippedCycles += 1;
      continue;
    }
    if (resolved.status === 'hop_limit') {
      if (diag) diag.skippedHopLimit += 1;
      continue;
    }

    const finalNewKey = resolved.finalNewKey;
    const oldIndices = new Set(lookupIndicesByIdOrPtr(oldKey, rec.oldEchoSourceId));
    if (rec.oldPtr) {
      for (const idx of lookupByPtrScoped(rec.oldPtr, rec.oldEchoSourceId)) {
        oldIndices.add(idx);
      }
    }
    if (oldIndices.size === 0) continue;

    const newIndices = new Set(lookupIndicesByIdOrPtr(finalNewKey, rec.newEchoSourceId));
    if (rec.newPtr) {
      for (const idx of lookupByPtrScoped(rec.newPtr, rec.newEchoSourceId)) {
        newIndices.add(idx);
      }
    }
    if (resolved.record && resolved.record.newPtr) {
      for (const idx of lookupByPtrScoped(resolved.record.newPtr, resolved.record.newEchoSourceId)) {
        newIndices.add(idx);
      }
    }
    if (newIndices.size === 0) continue;

    for (const fromIdx of newIndices) {
      for (const toIdx of oldIndices) {
        tryAddEdge(fromIdx, toIdx, rec.weight ?? defaultWeight, 'mo_ledger_supersede');
      }
    }
  }

  // Source 2: Explicit per-candidate exact pointer fields (`supersedesPtr` / `supersedesId` / `supersededBy`)
  for (let i = 0; i < list.length; i++) {
    const c = list[i];
    if (!c || typeof c !== 'object') continue;
    const candSid = c.echoSourceId ? String(c.echoSourceId).trim().toLowerCase() : null;
    const targetSid = c.supersedesEchoSourceId
      ? String(c.supersedesEchoSourceId).trim().toLowerCase()
      : candSid;

    const targetPtrs = [
      ...toStringArray(c.supersedesPtr),
      ...toStringArray(c.supersedesPtrs),
    ];
    for (const rawPtr of targetPtrs) {
      const norm = normalizeExactPtr(rawPtr, ptrOpts);
      if (!norm) continue;
      for (const toIdx of lookupByPtrScoped(norm, targetSid)) {
        tryAddEdge(i, toIdx, defaultWeight, 'exact_supersedes_ptr');
      }
    }

    const targetIds = [
      ...toStringArray(c.supersedesId),
      ...toStringArray(c.supersedesIds),
      ...toStringArray(c.supersedes),
    ];
    for (const rawTarget of targetIds) {
      for (const toIdx of lookupIndicesByIdOrPtr(rawTarget, targetSid)) {
        tryAddEdge(i, toIdx, defaultWeight, 'exact_supersedes_id');
      }
    }

    const newerKeys = toStringArray(c.supersededBy);
    for (const rawNew of newerKeys) {
      for (const fromIdx of lookupIndicesByIdOrPtr(rawNew, candSid)) {
        tryAddEdge(fromIdx, i, defaultWeight, 'exact_superseded_by');
      }
    }
  }

  // Canonical edge ordering (fromIdx asc, toIdx asc) for input-permutation stability
  const edges = Array.from(edgeByPair.values());
  edges.sort((a, b) => (a.fromIdx !== b.fromIdx ? a.fromIdx - b.fromIdx : a.toIdx - b.toIdx));
  if (diag) diag.edgesBuilt = edges.length;
  return edges;
}

/**
 * Compute topological ordering of acyclic dominance edges (`u -> v` meaning `u` must outrank `v`).
 * Detects and isolates cycles via Kahn's algorithm so cycles never loop or corrupt acyclic edges.
 */
function buildAcyclicDominancePlan(n, dominanceEdges) {
  if (dominanceEdges.length === 0) {
    return { topoOrder: [], outgoing: null, cycleEdgesSkipped: 0 };
  }

  const indeg = new Int32Array(n);
  const outgoing = Array.from({ length: n }, () => []);
  for (let k = 0; k < dominanceEdges.length; k++) {
    const { fromIdx: u, toIdx: v } = dominanceEdges[k];
    outgoing[u].push(v);
    indeg[v] += 1;
  }

  // Deterministic min-index queue (simple sorted priority via insertion for small n <= 64)
  const queue = [];
  for (let i = 0; i < n; i++) {
    if (indeg[i] === 0 && outgoing[i].length > 0) queue.push(i);
  }
  const topoOrder = [];
  const inTopo = new Uint8Array(n);
  let head = 0;
  while (head < queue.length) {
    const u = queue[head++];
    topoOrder.push(u);
    inTopo[u] = 1;
    const outs = outgoing[u];
    for (let j = 0; j < outs.length; j++) {
      const v = outs[j];
      indeg[v] -= 1;
      if (indeg[v] === 0) {
        queue.push(v);
      }
    }
  }

  // Count any edges whose endpoints remained in a cycle (indeg > 0)
  let cycleEdgesSkipped = 0;
  for (let k = 0; k < dominanceEdges.length; k++) {
    const { fromIdx: u, toIdx: v } = dominanceEdges[k];
    if (indeg[u] > 0 || indeg[v] > 0) {
      cycleEdgesSkipped += 1;
    }
  }

  return { topoOrder, outgoing, indeg, cycleEdgesSkipped };
}

/**
 * Two-Phase Directed Signed-Edge Subgraph Reranker (pure function, Float64 precision, permutation-invariant).
 *
 * Phase 1 (Continuous scoring):
 *   - Positive edges (polarity === +1, weight > 0): deduplicated undirected, canonical order;
 *       kappa_uv = cos(thetaTime * |tanh(age_u / H) - tanh(age_v / H)|) in [0, 1];
 *       symmetric boost += lambdaPos * w * sqrt(base_u * base_v) * kappa_uv.
 *   - Negative edges (polarity === -1, fromIdx = new, toIdx = old, weight > 0): deduplicated directed;
 *       exempts mutability === 'append_only';
 *       old penalty -= lambdaNeg * w * sqrt(base_new * base_old);
 *       new confirm += eta * w * sqrt(base_new * base_old).
 *
 * Phase 2 (Acyclic discrete order projection — A2):
 *   - Separates `evidenceScore` (frozen original retrieval score; never inflated by projection) from
 *     `rankScore` (`score`).
 *   - On verified acyclic supersede edges meeting `base(new) >= dominanceRatio * base(old)` (and `base(new) > 0`),
 *     projects in topological order (newest -> oldest) by suppressing `rankScore[old]` strictly below
 *     `rankScore[new]` by at least `dominanceEpsilon` (default 1e-5 > 1e-6 6-decimal serialization).
 *   - Handles weak edges (e.g., w = 0.01, r = 0.5), zero-score pairs (deterministic order tie-break
 *     without fabricating positive evidence), negative/NaN ages, and random edge permutations.
 *
 * @param {Array<object>} candidates
 * @param {Array<object>} [edges=[]]
 * @param {object} [opts={}]
 * @returns {{ items: Array<object>, scores: Array<number>, evidenceScores: Array<number>, stats: object }}
 */
export function signedEdgeRerank(candidates, edges = [], opts = {}) {
  const t0 = performance.now();
  const list = Array.isArray(candidates) ? candidates : [];
  const edgeList = Array.isArray(edges) ? edges : [];
  const n = list.length;

  const parseFiniteNonNeg = (val, fallback) => {
    const num = Number(val);
    return Number.isFinite(num) && num >= 0 ? num : fallback;
  };
  const parseFinitePos = (val, fallback) => {
    const num = Number(val);
    return Number.isFinite(num) && num > 0 ? num : fallback;
  };

  const lambdaPos = parseFiniteNonNeg(opts.lambdaPos, DEFAULT_SIGNED_RERANK_OPTS.lambdaPos);
  const lambdaNeg = parseFiniteNonNeg(opts.lambdaNeg, DEFAULT_SIGNED_RERANK_OPTS.lambdaNeg);
  const eta = opts.eta !== undefined && opts.eta !== null
    ? parseFiniteNonNeg(opts.eta, 0.15 * lambdaPos)
    : 0.15 * lambdaPos;

  const rawTheta = Number(opts.thetaTime);
  const thetaTime = Number.isFinite(rawTheta)
    ? Math.max(0, Math.min(HALF_PI, rawTheta))
    : DEFAULT_SIGNED_RERANK_OPTS.thetaTime;

  const horizonHours = parseFinitePos(opts.horizonHours, DEFAULT_SIGNED_RERANK_OPTS.horizonHours);
  const invHorizon = 1 / horizonHours;

  const minScore = Number.isFinite(Number(opts.minScore))
    ? Number(opts.minScore)
    : DEFAULT_SIGNED_RERANK_OPTS.minScore;
  const enforceDominance = opts.enforceDominance !== false;
  const dominanceRatio = parseFiniteNonNeg(opts.dominanceRatioThreshold, DEFAULT_SIGNED_RERANK_OPTS.dominanceRatioThreshold);
  const dominanceEpsilon = parseFinitePos(opts.dominanceEpsilon, DEFAULT_SIGNED_RERANK_OPTS.dominanceEpsilon);

  if (n === 0) {
    return {
      items: [],
      scores: [],
      evidenceScores: [],
      stats: {
        candidateCount: 0,
        edgeCount: edgeList.length,
        posEdgesApplied: 0,
        negEdgesApplied: 0,
        skippedAppendOnly: 0,
        skippedInvalidEdges: 0,
        cycleEdgesSkipped: 0,
        projectedCount: 0,
        suppressedCount: 0,
        elapsedMs: performance.now() - t0,
      },
    };
  }

  // Float64 buffers prevent Float32 quantization collapse (e.g., 1 + 1e-8 vs 1) while staying sub-0.3ms at n <= 48
  const baseF64 = new Float64Array(n);
  const sqrtBaseF64 = new Float64Array(n);
  const ageTanhF64 = new Float64Array(n);
  const posDeltaF64 = new Float64Array(n);
  const negSuppressF64 = new Float64Array(n);
  const negConfirmF64 = new Float64Array(n);
  const touchedU8 = new Uint8Array(n);
  const appendOnlyU8 = new Uint8Array(n);
  const rawBase = new Array(n);

  for (let i = 0; i < n; i++) {
    const c = list[i];
    const rawCandidateScore = c && Number.isFinite(Number(c.baseScore))
      ? Number(c.baseScore)
      : (c && Number.isFinite(Number(c.score)) ? Number(c.score) : 0);
    const bVal = rawCandidateScore > 0 ? rawCandidateScore : 0;
    rawBase[i] = bVal;
    baseF64[i] = bVal;
    sqrtBaseF64[i] = Math.sqrt(bVal);

    // Clamp negative / future / NaN ageHours strictly to >= 0 so tanh in [0, 1] and kappa >= 0
    const rawAge = c && Number.isFinite(Number(c.ageHours)) ? Number(c.ageHours) : 0;
    const clampedAge = rawAge > 0 ? rawAge : 0;
    ageTanhF64[i] = Math.tanh(clampedAge * invHorizon);
    if (isAppendOnlyCandidate(c)) {
      appendOnlyU8[i] = 1;
    }
  }

  // Canonicalize & deduplicate edges for strict input-permutation invariance:
  //   - Positive edges: undirected dedup key `lo:hi`, keep max positive weight
  //   - Negative edges: directed dedup key `u->v`, keep max positive weight
  const posEdgeMap = new Map();
  const negEdgeMap = new Map();
  let skippedAppendOnly = 0;
  let skippedInvalidEdges = 0;

  for (let eIdx = 0; eIdx < edgeList.length; eIdx++) {
    const e = edgeList[eIdx];
    if (!e || typeof e !== 'object') {
      skippedInvalidEdges += 1;
      continue;
    }
    const rawU = e.fromIdx;
    const rawV = e.toIdx;
    if (!Number.isInteger(rawU) || !Number.isInteger(rawV)) {
      skippedInvalidEdges += 1;
      continue;
    }
    const u = rawU;
    const v = rawV;
    if (u < 0 || u >= n || v < 0 || v >= n || u === v) {
      skippedInvalidEdges += 1;
      continue;
    }

    const w = Number(e.weight);
    if (!Number.isFinite(w) || w <= 0) {
      skippedInvalidEdges += 1;
      continue;
    }

    const pol = e.polarity;
    if (pol === 1) {
      const lo = u < v ? u : v;
      const hi = u < v ? v : u;
      const key = lo * n + hi;
      const prev = posEdgeMap.get(key);
      if (prev === undefined || w > prev) {
        posEdgeMap.set(key, w);
      }
    } else if (pol === -1) {
      if (appendOnlyU8[v] === 1) {
        skippedAppendOnly += 1;
        continue;
      }
      const key = u * n + v;
      const prev = negEdgeMap.get(key);
      if (prev === undefined || w > prev) {
        negEdgeMap.set(key, w);
      }
    } else {
      skippedInvalidEdges += 1;
    }
  }

  // Canonical sorted iteration for exact floating-point determinism regardless of input edge shuffle
  const posKeys = Array.from(posEdgeMap.keys()).sort((a, b) => a - b);
  const negKeys = Array.from(negEdgeMap.keys()).sort((a, b) => a - b);

  let posEdgesApplied = 0;
  for (let k = 0; k < posKeys.length; k++) {
    const key = posKeys[k];
    const u = Math.floor(key / n);
    const v = key - u * n;
    const w = posEdgeMap.get(key);
    const geo = sqrtBaseF64[u] * sqrtBaseF64[v];
    if (geo > 0) {
      const dt = Math.abs(ageTanhF64[u] - ageTanhF64[v]);
      const kappa = Math.cos(thetaTime * dt);
      const boost = lambdaPos * w * geo * (kappa > 0 ? kappa : 0);
      if (boost > 0) {
        posDeltaF64[u] += boost;
        posDeltaF64[v] += boost;
        touchedU8[u] = 1;
        touchedU8[v] = 1;
      }
    }
    posEdgesApplied += 1;
  }

  const suppressedByIdx = new Int32Array(n);
  suppressedByIdx.fill(-1);
  const strongestSuppressW = new Float64Array(n);
  const dominanceEdges = [];
  const allNegEdges = [];
  const isSupersederU8 = new Uint8Array(n);

  let negEdgesApplied = 0;
  for (let k = 0; k < negKeys.length; k++) {
    const key = negKeys[k];
    const u = Math.floor(key / n);
    const v = key - u * n;
    const w = negEdgeMap.get(key);
    const geo = sqrtBaseF64[u] * sqrtBaseF64[v];
    const suppress = lambdaNeg * w * geo;
    const confirm = eta * w * geo;

    if (suppress > 0) {
      negSuppressF64[v] += suppress;
      touchedU8[v] = 1;
    }
    if (confirm > 0) {
      negConfirmF64[u] += confirm;
      touchedU8[u] = 1;
    }
    if (w > strongestSuppressW[v] || suppressedByIdx[v] === -1) {
      strongestSuppressW[v] = w;
      suppressedByIdx[v] = u;
    }
    isSupersederU8[u] = 1;
    allNegEdges.push({ fromIdx: u, toIdx: v });

    // Eligible for Phase 2 discrete order projection when base(new) >= dominanceRatio * base(old)
    if (baseF64[u] > 0) {
      dominanceEdges.push({ fromIdx: u, toIdx: v });
    }
    negEdgesApplied += 1;
  }

  // Compute transitive suppressionTier on all acyclic negative edges so even equal/zero-score
  // triples like [old: 0, irrelevant: 0, new: 0] satisfy a strict transitive total order (P0-3).
  const suppressionTier = new Int32Array(n);
  if (allNegEdges.length > 0) {
    const tierPlan = buildAcyclicDominancePlan(n, allNegEdges);
    for (let t = 0; t < tierPlan.topoOrder.length; t++) {
      const u = tierPlan.topoOrder[t];
      const outs = tierPlan.outgoing[u];
      for (let j = 0; j < outs.length; j++) {
        const v = outs[j];
        if (tierPlan.indeg[v] > 0 || appendOnlyU8[v] === 1) continue;
        const nextTier = suppressionTier[u] + 1;
        if (nextTier > suppressionTier[v]) {
          suppressionTier[v] = nextTier;
        }
      }
    }
  }

  // Phase 1 synthesis: untouched nodes return bit-exact original baseScore
  const evidenceScores = rawBase.slice();
  const rankScores = new Array(n);
  for (let i = 0; i < n; i++) {
    if (touchedU8[i] === 0) {
      rankScores[i] = rawBase[i];
    } else {
      const updated = baseF64[i] + posDeltaF64[i] + negConfirmF64[i] - negSuppressF64[i];
      rankScores[i] = updated > minScore ? updated : minScore;
    }
  }

  // Phase 2: Acyclic discrete order projection (topological order: newest -> oldest).
  // Never inflates evidenceScore or new's score; only projects old's rankScore strictly below new's rankScore.
  let cycleEdgesSkipped = 0;
  let projectedCount = 0;
  const projectedU8 = new Uint8Array(n);

  if (enforceDominance && dominanceEdges.length > 0) {
    const plan = buildAcyclicDominancePlan(n, dominanceEdges);
    cycleEdgesSkipped = plan.cycleEdgesSkipped;

    for (let t = 0; t < plan.topoOrder.length; t++) {
      const u = plan.topoOrder[t];
      const outs = plan.outgoing[u];
      for (let j = 0; j < outs.length; j++) {
        const v = outs[j];
        if (plan.indeg[v] > 0 || appendOnlyU8[v] === 1) continue;
        // Require margin >= max(dominanceEpsilon, 1e-5) so even 6-decimal rounding keeps rankScore[u] > rankScore[v]
        const step = Math.max(dominanceEpsilon, 1e-5);
        const cap = rankScores[u] > minScore + step
          ? rankScores[u] - step
          : (rankScores[u] > minScore ? Math.max(minScore, rankScores[u] * 0.5) : minScore);
        if (rankScores[v] > cap || rankScores[v] >= rankScores[u]) {
          rankScores[v] = cap;
          touchedU8[v] = 1;
          if (projectedU8[v] === 0) {
            projectedU8[v] = 1;
            projectedCount += 1;
          }
        }
      }
    }
  }

  let suppressedCount = 0;
  const items = new Array(n);
  for (let i = 0; i < n; i++) {
    const orig = list[i] || {};
    const supIdx = suppressedByIdx[i];
    let suppressedBy = orig.suppressedBy ?? null;
    if (supIdx >= 0 && appendOnlyU8[i] === 0) {
      const supNode = list[supIdx];
      suppressedBy = supNode && supNode.id !== undefined ? supNode.id : supIdx;
      suppressedCount += 1;
    }
    const finalRankScore = rankScores[i];
    const evScore = evidenceScores[i];
    items[i] = {
      ...orig,
      originalIdx: i,
      baseScore: evScore,
      evidenceScore: evScore,
      rankScore: finalRankScore,
      score: finalRankScore,
      rerankDelta: finalRankScore - evScore,
      posBoost: posDeltaF64[i],
      negPenalty: negSuppressF64[i],
      negConfirm: negConfirmF64[i],
      orderProjected: projectedU8[i] === 1,
      suppressionTier: suppressionTier[i],
      isSuperseder: isSupersederU8[i] === 1,
      suppressedBy,
    };
  }

  // Strictly transitive total order comparator (P0-3):
  //   1. rankScore descending (full IEEE-754 precision)
  //   2. suppressionTier ascending (non-suppressed tier 0 strictly ahead of suppressed tier >= 1)
  //   3. isSuperseder descending (active superseder ahead of unrelated equal-score nodes)
  //   4. originalIdx ascending (deterministic tie-break)
  items.sort((a, b) => {
    if (b.rankScore !== a.rankScore) return b.rankScore - a.rankScore;
    if (a.suppressionTier !== b.suppressionTier) return a.suppressionTier - b.suppressionTier;
    if (a.isSuperseder !== b.isSuperseder) return a.isSuperseder ? -1 : 1;
    return a.originalIdx - b.originalIdx;
  });
  for (let r = 0; r < items.length; r++) {
    items[r].signedRank = r;
  }

  const elapsedMs = performance.now() - t0;

  return {
    items,
    scores: rankScores,
    evidenceScores,
    stats: {
      candidateCount: n,
      edgeCount: edgeList.length,
      posEdgesApplied,
      negEdgesApplied,
      skippedAppendOnly,
      skippedInvalidEdges,
      cycleEdgesSkipped,
      projectedCount,
      suppressedCount,
      elapsedMs,
    },
  };
}

/**
 * Deterministic Kahn topological linearization for exact same-source `supersedes` DAG edges.
 *
 * Guarantees:
 *   - Enforces same-source identity verification (refuses cross-source and ambiguous multi-source edges).
 *   - Accepts ONLY exact supersession directed edges (`kind: 'supersedes' | 'conflict_supersede'` or
 *     `polarity === -1`); ignores positive/topic/similarity edges so unrelated same-topic positive
 *     memories are never harmed or demoted.
 *   - Exempts `append_only` / `diary` / `experience` / `feeling` and shared active anchors from demotion.
 *   - Deterministic Kahn topological expansion guarantees every active new version ranks strictly
 *     before its superseded old version regardless of base score gap, while preserving `rankScore`
 *     ordering among unconstrained nodes.
 *   - Detects cycles and safely degrades back to `rankScore` descending order with `cycleBroken: true`.
 *   - Never mutates input candidates or alters `evidenceScore` / `rankScore`.
 *
 * @param {Array<object>} candidates
 * @param {Array<object>} [scopedEdges=[]]
 * @returns {{ items: Array<object>, order: Array<number>, appliedEdges: Array<object>, cycleBroken: boolean, stats: object }}
 */
export function linearizeExactSupersessionOrder(candidates, scopedEdges = []) {
  const list = Array.isArray(candidates) ? candidates : [];
  const edgeList = Array.isArray(scopedEdges) ? scopedEdges : [];
  const n = list.length;

  if (n === 0) {
    return {
      items: [],
      order: [],
      appliedEdges: [],
      cycleBroken: false,
      stats: {
        candidateCount: 0,
        inputEdgeCount: edgeList.length,
        appliedEdgeCount: 0,
        skippedNonSupersede: 0,
        skippedCrossSource: 0,
        skippedProtected: 0,
        skippedInvalid: 0,
        cycleBroken: false,
      },
    };
  }

  const normalizeSource = (val) => {
    if (val === null || val === undefined) return '';
    return String(val).trim().toLowerCase();
  };

  const candRankScore = (c) => {
    if (!c || typeof c !== 'object') return 0;
    if (c.rankScore !== undefined && Number.isFinite(Number(c.rankScore))) return Number(c.rankScore);
    if (c.score !== undefined && Number.isFinite(Number(c.score))) return Number(c.score);
    if (c.evidenceScore !== undefined && Number.isFinite(Number(c.evidenceScore))) return Number(c.evidenceScore);
    return 0;
  };

  const sourceIds = new Array(n);
  const scopedKeys = new Array(n);
  const rankScores = new Float64Array(n);
  const byScopedKey = new Map();
  const byUnscopedId = new Map();

  const pushBucket = (map, key, idx) => {
    if (!key) return;
    let bucket = map.get(key);
    if (!bucket) { bucket = []; map.set(key, bucket); }
    if (!bucket.includes(idx)) bucket.push(idx);
  };

  for (let i = 0; i < n; i += 1) {
    const c = list[i] || {};
    const sid = normalizeSource(c.echoSourceId ?? c.sourceId);
    sourceIds[i] = sid;
    rankScores[i] = candRankScore(c);
    const idToken = normalizeIdKey(c.id ?? c.key ?? c.ptr ?? c.ref) ?? String(i);
    const sKey = `${sid}\u0000${idToken}`;
    scopedKeys[i] = sKey;
    pushBucket(byScopedKey, sKey, i);

    const aliases = [
      normalizeIdKey(c.id),
      normalizeIdKey(c.key),
      normalizeIdKey(c.rowId),
      normalizeIdKey(c.moId),
      normalizeExactPtr(c.ptr),
      normalizeExactPtr(c.ref),
      buildScopedWordKey(c),
    ];
    for (const alias of aliases) {
      if (!alias) continue;
      pushBucket(byScopedKey, `${sid}\u0000${alias}`, i);
      pushBucket(byUnscopedId, alias, i);
    }
  }

  const resolveEndpoint = (rawIdx, rawKey, expectedSid) => {
    if (rawIdx !== undefined && rawIdx !== null && Number.isInteger(Number(rawIdx))) {
      const idx = Number(rawIdx);
      if (idx < 0 || idx >= n) return { status: 'invalid' };
      if (expectedSid && sourceIds[idx] && sourceIds[idx] !== expectedSid) {
        return { status: 'cross_source' };
      }
      return { status: 'ok', idx };
    }
    const keyStr = normalizeIdKey(rawKey);
    if (!keyStr) return { status: 'invalid' };

    const normPtr = normalizeExactPtr(keyStr);
    if (expectedSid) {
      const hits = byScopedKey.get(`${expectedSid}\u0000${keyStr}`)
        ?? (normPtr ? byScopedKey.get(`${expectedSid}\u0000${normPtr}`) : undefined);
      if (hits && hits.length === 1) return { status: 'ok', idx: hits[0] };
      if (hits && hits.length > 1) return { status: 'invalid' };
      // Check if it only exists in a different source -> cross_source
      const otherHits = byUnscopedId.get(keyStr) ?? (normPtr ? byUnscopedId.get(normPtr) : undefined);
      if (otherHits && otherHits.length > 0) return { status: 'cross_source' };
      return { status: 'invalid' };
    }

    const hits = byUnscopedId.get(keyStr) ?? (normPtr ? byUnscopedId.get(normPtr) : undefined);
    if (!hits || hits.length === 0) return { status: 'invalid' };
    if (hits.length > 1) {
      const distinctSources = new Set(hits.map((idx) => sourceIds[idx]).filter(Boolean));
      if (distinctSources.size > 1) return { status: 'cross_source' };
      return { status: 'invalid' };
    }
    return { status: 'ok', idx: hits[0] };
  };

  let skippedNonSupersede = 0;
  let skippedCrossSource = 0;
  let skippedProtected = 0;
  let skippedInvalid = 0;

  const dedupEdges = new Map();
  for (let eIdx = 0; eIdx < edgeList.length; eIdx += 1) {
    const e = edgeList[eIdx];
    if (!e || typeof e !== 'object') {
      skippedInvalid += 1;
      continue;
    }

    // Strict exact-supersession filter: reject positive/topic/similarity edges
    const kind = e.kind !== undefined && e.kind !== null ? String(e.kind).trim().toLowerCase() : null;
    const pol = e.polarity;
    const isExactSupersede = kind === 'supersedes'
      || kind === 'conflict_supersede'
      || (pol === -1 && (kind === null || kind === 'supersedes' || kind === 'conflict_supersede'))
      || (kind === null && pol === undefined
        && (e.newId !== undefined || e.oldId !== undefined || e.newKey !== undefined || e.oldKey !== undefined));
    if (!isExactSupersede || pol === 1) {
      skippedNonSupersede += 1;
      continue;
    }

    const edgeSid = normalizeSource(e.echoSourceId ?? e.sourceId);
    const newSid = normalizeSource(e.newEchoSourceId ?? e.newSourceId) || edgeSid;
    const oldSid = normalizeSource(e.oldEchoSourceId ?? e.oldSourceId) || edgeSid;
    if (newSid && oldSid && newSid !== oldSid) {
      skippedCrossSource += 1;
      continue;
    }

    const newRes = resolveEndpoint(e.newIdx ?? e.newIndex ?? e.fromIdx, e.newKey ?? e.newId ?? e.fromKey ?? e.fromId, newSid);
    const oldRes = resolveEndpoint(e.oldIdx ?? e.oldIndex ?? e.toIdx, e.oldKey ?? e.oldId ?? e.toKey ?? e.toId, oldSid);
    if (newRes.status === 'cross_source' || oldRes.status === 'cross_source') {
      skippedCrossSource += 1;
      continue;
    }
    if (newRes.status !== 'ok' || oldRes.status !== 'ok' || newRes.idx === oldRes.idx) {
      skippedInvalid += 1;
      continue;
    }

    const newIdx = newRes.idx;
    const oldIdx = oldRes.idx;
    if (sourceIds[newIdx] && sourceIds[oldIdx] && sourceIds[newIdx] !== sourceIds[oldIdx]) {
      skippedCrossSource += 1;
      continue;
    }

    const oldCand = list[oldIdx];
    if (isAppendOnlyCandidate(oldCand) || oldCand?.appendOnly === true
      || (oldCand?.isSharedActiveAnchor === true && oldCand?.kind !== 'mo_ledger')) {
      skippedProtected += 1;
      continue;
    }

    const pairKey = `${newIdx}->${oldIdx}`;
    if (!dedupEdges.has(pairKey)) {
      dedupEdges.set(pairKey, {
        newIdx,
        oldIdx,
        sourceId: sourceIds[newIdx] || sourceIds[oldIdx] || null,
      });
    }
  }

  const validEdges = [...dedupEdges.values()].sort((a, b) => a.newIdx - b.newIdx || a.oldIdx - b.oldIdx);

  const cmp = (i, j) => {
    if (rankScores[j] !== rankScores[i]) return rankScores[j] - rankScores[i];
    if (scopedKeys[i] < scopedKeys[j]) return -1;
    if (scopedKeys[i] > scopedKeys[j]) return 1;
    return i - j;
  };

  const indegree = new Int32Array(n);
  const outgoing = Array.from({ length: n }, () => []);
  for (const e of validEdges) {
    outgoing[e.newIdx].push(e.oldIdx);
    indegree[e.oldIdx] += 1;
  }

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

  const cycleBroken = order.length !== n;
  const finalOrder = cycleBroken
    ? Array.from({ length: n }, (_, i) => i).sort(cmp)
    : order;
  const appliedEdges = cycleBroken ? [] : validEdges;
  const items = finalOrder.map((idx) => (list[idx] && typeof list[idx] === 'object' ? { ...list[idx] } : list[idx]));

  return {
    items,
    order: finalOrder,
    appliedEdges,
    cycleBroken,
    stats: {
      candidateCount: n,
      inputEdgeCount: edgeList.length,
      appliedEdgeCount: appliedEdges.length,
      skippedNonSupersede,
      skippedCrossSource,
      skippedProtected,
      skippedInvalid,
      cycleBroken,
    },
  };
}
