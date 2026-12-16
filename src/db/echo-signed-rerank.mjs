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
export const LEGACY_LEDGER_SCOPE = '__mo_ledger__';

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

/**
 * Normalize an entity/edge supersession scope identifier.
 * Fail-closed: returns null when scope is absent or blank.
 *
 * @param {object|string|null|undefined} item
 * @returns {string|null}
 */
export function normalizeScope(item) {
  if (item === null || item === undefined) return null;
  const raw = typeof item === 'object'
    ? (item.echoSourceId ?? item.sourceId ?? item.relationScopeId)
    : item;
  if (raw == null || String(raw).trim() === '') return null;
  return String(raw).trim().toLowerCase();
}

/**
 * Unified fail-closed supersession scope predicate (RFC v4.3 §1.1):
 *   ∀ e=(n→o), scope(n)≠∅ ∧ scope(o)=scope(n) ∧ scope(e)∈{∅, scope(n)}
 *   and explicit edge endpoint scopes (newEchoSourceId / oldEchoSourceId) must match.
 *
 * @param {object|null|undefined} edge
 * @param {object|null|undefined} newer
 * @param {object|null|undefined} older
 * @returns {boolean}
 */
export function sameSupersessionScope(edge, newer, older) {
  const ns = normalizeScope(newer);
  const os = normalizeScope(older);
  const es = normalizeScope(edge);

  return ns !== null
    && os !== null
    && ns === os
    && (es === null || es === ns)
    && (!edge?.newEchoSourceId || normalizeScope({ sourceId: edge.newEchoSourceId }) === ns)
    && (!edge?.oldEchoSourceId || normalizeScope({ sourceId: edge.oldEchoSourceId }) === os);
}

function normalizeAliasToken(alias, opts = {}) {
  const raw = normalizeIdKey(alias);
  if (!raw) return null;
  const normPtr = normalizeExactPtr(raw, opts);
  return normPtr || raw;
}

/**
 * Unified fail-closed scoped alias resolver (RFC v4.3 §1.1).
 * Never resolves any ID or pointer alias when expectedScope is missing.
 * Rejects ambiguous multi-hit buckets instead of guessing.
 *
 * @param {string|number|null|undefined} alias
 * @param {string|object|null|undefined} expectedScope
 * @param {Map<string, Array<any>>} index
 * @param {object} [opts]
 * @returns {{ status: 'missing_scope'|'ok'|'ambiguous'|'not_found', candidate?: any }}
 */
export function resolveScopedAlias(alias, expectedScope, index, opts = {}) {
  const scope = normalizeScope(expectedScope);
  if (!scope) return { status: 'missing_scope' };

  const rawKey = normalizeIdKey(alias);
  if (!rawKey) return { status: 'not_found' };
  const normKey = normalizeAliasToken(rawKey, opts);

  const hits = (normKey ? index.get(`${scope}\u0000${normKey}`) : undefined)
    ?? index.get(`${scope}\u0000${rawKey}`)
    ?? [];
  if (hits.length === 1) return { status: 'ok', candidate: hits[0] };
  if (hits.length > 1) return { status: 'ambiguous' };
  return { status: 'not_found' };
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
 * Validate that a single ledger supersede hop strictly belongs to `expectedScope`.
 * Fail-closed: rejects cross-source hops, missing scopes under strict mode,
 * or any transition out of/into the legacy ledger scope.
 */
function validateSupersededHopScope(rec, expectedScope, { requireExplicitScope = false, isMultiHop = false } = {}) {
  if (!rec || !expectedScope) return 'missing_scope';
  const oldSc = rec.oldEchoSourceId;
  const newSc = rec.newEchoSourceId;
  const edgeSc = rec.declaredEdgeScope;

  if (edgeSc !== null && edgeSc !== expectedScope) return 'cross_source';
  if (oldSc !== null && oldSc !== expectedScope) return 'cross_source';
  if (newSc !== null && newSc !== expectedScope) return 'cross_source';

  if (expectedScope === LEGACY_LEDGER_SCOPE) {
    if (requireExplicitScope) return 'missing_scope';
    if (oldSc !== null || newSc !== null || edgeSc !== null) return 'cross_source';
    return 'ok';
  }

  // Explicit scope chain: old endpoint must explicitly match expectedScope.
  if (oldSc !== expectedScope) return 'missing_scope';
  if (rec.newKey !== null) {
    if (requireExplicitScope && newSc !== expectedScope) return 'missing_scope';
    // Transitive multi-hop chains MUST declare matching scope on every hop endpoint.
    if (isMultiHop && newSc !== expectedScope) return 'missing_scope';
  }
  return 'ok';
}

/**
 * Resolve transitive supersede chain strictly within a single `(scope, normalizedId)` namespace
 * with per-hop source validation, ambiguity rejection, cycle detection, and strict hop limit.
 *
 * Returns `{ status: 'resolved', finalNewKey, scope, record, hops }`,
 * `{ status: 'pure_retire', record, hops }`,
 * or `{ status: 'cross_source' | 'missing_scope' | 'ambiguous' | 'cycle' | 'hop_limit', record, hops }`.
 */
function resolveFinalTarget(byScopedKey, startRec, maxHops = MAX_SUPERSEDE_CHAIN_HOPS, opts = {}) {
  const requireExplicitScope = opts.requireExplicitScope === true;
  if (!startRec || !startRec.oldKey) return null;

  const chainScope = startRec.lookupScope;
  if (!chainScope || (requireExplicitScope && chainScope === LEGACY_LEDGER_SCOPE)) {
    return { status: 'missing_scope', record: startRec, hops: 0 };
  }

  const startBucket = byScopedKey.get(`${chainScope}\u0000${startRec.oldKey}`);
  if (startBucket && startBucket.length > 1) {
    return { status: 'ambiguous', record: startRec, hops: 0 };
  }

  const firstHopCheck = validateSupersededHopScope(startRec, chainScope, {
    requireExplicitScope,
    isMultiHop: false,
  });
  if (firstHopCheck !== 'ok') {
    return { status: firstHopCheck, record: startRec, hops: 0 };
  }

  if (startRec.newKey === null) {
    return { status: 'pure_retire', record: startRec, hops: 0 };
  }

  const visited = new Set([`${chainScope}\u0000${startRec.oldKey}`]);
  let curKey = startRec.newKey;
  let lastRecord = startRec;
  let hops = 1;

  if (visited.has(`${chainScope}\u0000${curKey}`)) {
    return { status: 'cycle', record: startRec, hops };
  }
  visited.add(`${chainScope}\u0000${curKey}`);

  while (true) {
    const scopedNextKey = `${chainScope}\u0000${curKey}`;
    const nextBucket = byScopedKey.get(scopedNextKey);
    if (!nextBucket || nextBucket.length === 0) break;
    if (nextBucket.length > 1) {
      return { status: 'ambiguous', record: lastRecord, hops };
    }
    const rec = nextBucket[0];
    // Re-check previous hop as part of a multi-hop chain (must have explicit matching newEchoSourceId when scoped)
    if (hops === 1) {
      const prevCheck = validateSupersededHopScope(startRec, chainScope, {
        requireExplicitScope,
        isMultiHop: true,
      });
      if (prevCheck !== 'ok') {
        return { status: prevCheck, record: startRec, hops };
      }
    }
    const hopCheck = validateSupersededHopScope(rec, chainScope, {
      requireExplicitScope,
      isMultiHop: true,
    });
    if (hopCheck !== 'ok') {
      return { status: hopCheck, record: rec, hops };
    }
    if (rec.newKey === null) {
      return { status: 'pure_retire', record: rec, hops };
    }
    const nextKey = rec.newKey;
    const nextScoped = `${chainScope}\u0000${nextKey}`;
    if (visited.has(nextScoped)) {
      return { status: 'cycle', record: rec, hops };
    }
    if (hops >= maxHops) {
      return { status: 'hop_limit', record: rec, hops };
    }
    visited.add(nextScoped);
    lastRecord = rec;
    curKey = nextKey;
    hops += 1;
  }

  return { status: 'resolved', finalNewKey: curKey, scope: chainScope, record: lastRecord, hops };
}

/**
 * Normalize supersededMap shapes (Map, Object, or Array) into:
 *   - `entries`: all normalized records (preserving duplicates/missing scopes for fail-closed checks)
 *   - `byScopedKey`: Map<`${scope}\u0000${normalizedOldId}`, Array<record>>
 *
 * Keying strictly by `(scope, normalizedId)` eliminates cross-source overwrite & bounce-back chains.
 */
function normalizeSupersededLookup(supersededMap, ptrOpts, opts = {}) {
  const entries = [];
  const byScopedKey = new Map();
  const requireExplicitScope = opts.requireExplicitScope === true;
  if (!supersededMap) return { entries, byScopedKey };

  const pushRecord = (rec) => {
    entries.push(rec);
    if (!rec.lookupScope) return;
    const sk = `${rec.lookupScope}\u0000${rec.oldKey}`;
    let bucket = byScopedKey.get(sk);
    if (!bucket) {
      bucket = [];
      byScopedKey.set(sk, bucket);
    }
    bucket.push(rec);
  };

  const insertEntry = (rawOldKey, rawVal) => {
    const oldKey = normalizeIdKey(rawOldKey);
    if (!oldKey) return;
    if (rawVal === null) {
      pushRecord({
        oldKey,
        newKey: null,
        oldPtr: null,
        oldEchoSourceId: null,
        newPtr: null,
        newEchoSourceId: null,
        declaredEdgeScope: null,
        lookupScope: requireExplicitScope ? null : LEGACY_LEDGER_SCOPE,
        weight: 1.0,
      });
      return;
    }
    if (rawVal === undefined) return;
    if (typeof rawVal === 'string' || typeof rawVal === 'number') {
      const newKey = normalizeIdKey(rawVal);
      if (newKey && newKey !== oldKey) {
        pushRecord({
          oldKey,
          newKey,
          oldPtr: null,
          oldEchoSourceId: null,
          newPtr: null,
          newEchoSourceId: null,
          declaredEdgeScope: null,
          lookupScope: requireExplicitScope ? null : LEGACY_LEDGER_SCOPE,
          weight: 1.0,
        });
      }
      return;
    }
    if (typeof rawVal === 'object') {
      const rawNew = rawVal.supersededBy ?? rawVal.newId ?? rawVal.targetId ?? rawVal.new_mo_id ?? rawVal.toId;
      const newKey = rawNew === null || rawNew === undefined || rawNew === '' ? null : normalizeIdKey(rawNew);
      const wRaw = Number(rawVal.weight);
      const weight = Number.isFinite(wRaw) && wRaw > 0 ? wRaw : 1.0;
      const oldPtr = normalizeExactPtr(rawVal.oldRef ?? rawVal.oldPtr ?? rawVal.ref ?? rawVal.ptr, ptrOpts);
      const newPtr = normalizeExactPtr(rawVal.newRef ?? rawVal.newPtr, ptrOpts);

      const declaredEdgeScope = normalizeScope(rawVal.echoSourceId ?? rawVal.sourceId ?? rawVal.relationScopeId);
      const rawOldScope = normalizeScope(rawVal.oldEchoSourceId ?? rawVal.oldSourceId);
      const rawNewScope = normalizeScope(rawVal.newEchoSourceId ?? rawVal.newSourceId);
      const oldEchoSourceId = rawOldScope ?? declaredEdgeScope;
      const newEchoSourceId = rawNewScope ?? declaredEdgeScope;

      // Reject self-mapping within the same scope (or unscoped), keep cross-source same-id so cross_source gate flags it
      if (newKey !== null && newKey === oldKey && oldEchoSourceId === newEchoSourceId) return;

      const hasAnyDeclaredScope = oldEchoSourceId !== null || newEchoSourceId !== null || declaredEdgeScope !== null;
      const lookupScope = oldEchoSourceId
        ?? (!hasAnyDeclaredScope && !requireExplicitScope ? LEGACY_LEDGER_SCOPE : null);

      pushRecord({
        oldKey,
        newKey,
        oldPtr,
        oldEchoSourceId,
        newPtr,
        newEchoSourceId,
        declaredEdgeScope,
        lookupScope,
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
  return { entries, byScopedKey };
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
    diag.skippedMissingScope = 0;
    diag.skippedCrossSource = 0;
    diag.edgesBuilt = 0;
  }

  if (list.length < 2) return [];

  const requireExplicitScope = opts.requireExplicitScope === true;

  // Detect whether any candidate in the pool carries an explicit scope.
  // Authoritative `mo_ledger` rows without an explicit `echoSourceId` belong to
  // the internal ledger domain; unscoped non-ledger utterances may NEVER be matched
  // when mixed with any explicitly scoped candidate or on candidate-alias paths.
  let hasAnyExplicitScope = false;
  for (let i = 0; i < list.length; i += 1) {
    if (normalizeScope(list[i]) !== null) {
      hasAnyExplicitScope = true;
      break;
    }
  }

  const scopedIndex = new Map();        // `${scope}\u0000${alias}` -> idx[]
  const scopedPtrIndex = new Map();     // `${scope}\u0000${normPtr}` -> idx[]
  const unscopedIdIndex = new Map();    // for diagnostics & legacy mo_ledger-only fixtures
  const unscopedPtrIndex = new Map();   // for diagnostics & legacy mo_ledger-only fixtures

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

    const explicitScope = normalizeScope(c);
    const ledgerImplicitScope = (!requireExplicitScope && explicitScope === null && c.kind === 'mo_ledger')
      ? LEGACY_LEDGER_SCOPE
      : null;
    const indexScopes = [];
    if (explicitScope) indexScopes.push(explicitScope);
    else if (ledgerImplicitScope) indexScopes.push(ledgerImplicitScope);

    const idKeys = [
      normalizeIdKey(c.id),
      normalizeIdKey(c.key),
      normalizeIdKey(c.rowId),
      normalizeIdKey(c.moId),
    ];
    for (const k of idKeys) {
      if (!k) continue;
      addIndex(unscopedIdIndex, k, i);
      for (const sc of indexScopes) addIndex(scopedIndex, `${sc}\u0000${k}`, i);
      if (/^\d+$/.test(k)) {
        addIndex(unscopedIdIndex, `mo:${k}`, i);
        addIndex(unscopedIdIndex, `墨:${k}`, i);
        for (const sc of indexScopes) {
          addIndex(scopedIndex, `${sc}\u0000mo:${k}`, i);
          addIndex(scopedIndex, `${sc}\u0000墨:${k}`, i);
        }
      }
      const normK = normalizeExactPtr(k, ptrOpts);
      if (normK && normK !== k) {
        addIndex(unscopedIdIndex, normK, i);
        for (const sc of indexScopes) addIndex(scopedIndex, `${sc}\u0000${normK}`, i);
      }
    }

    const rawPtrs = [c.ptr, c.ref];
    for (const rawP of rawPtrs) {
      const p = normalizeExactPtr(rawP, ptrOpts);
      if (!p) continue;
      addIndex(unscopedPtrIndex, p, i);
      for (const sc of indexScopes) {
        addIndex(scopedPtrIndex, `${sc}\u0000${p}`, i);
        addIndex(scopedIndex, `${sc}\u0000${p}`, i);
      }
    }
    const scopedWord = buildScopedWordKey(c, ptrOpts);
    if (scopedWord) {
      if (scopedWord.startsWith('src:') && explicitScope) {
        addIndex(scopedPtrIndex, `${explicitScope}\u0000${scopedWord}`, i);
        addIndex(scopedIndex, `${explicitScope}\u0000${scopedWord}`, i);
      } else {
        addIndex(unscopedPtrIndex, scopedWord, i);
        for (const sc of indexScopes) {
          addIndex(scopedPtrIndex, `${sc}\u0000${scopedWord}`, i);
          addIndex(scopedIndex, `${sc}\u0000${scopedWord}`, i);
        }
      }
    }
  }

  const edgeByPair = new Map();
  const tryAddEdge = (fromIdx, toIdx, weight, source, edgeMeta = null) => {
    if (fromIdx === toIdx) return;
    if (fromIdx < 0 || fromIdx >= list.length || toIdx < 0 || toIdx >= list.length) return;
    const newCand = list[fromIdx];
    const oldCand = list[toIdx];

    if (isAppendOnlyCandidate(oldCand)) {
      if (diag) diag.skippedAppendOnly += 1;
      return;
    }
    if (oldCand && oldCand.isSharedActiveAnchor === true && oldCand.kind !== 'mo_ledger') {
      if (diag) diag.skippedSharedActiveAnchor += 1;
      return;
    }

    // Final fail-closed scope gate via unified sameSupersessionScope predicate (RFC v4.3 §1.1)
    let gateNewer = newCand;
    let gateOlder = oldCand;
    let gateEdge = edgeMeta || null;
    if (source === 'mo_ledger_supersede' && !requireExplicitScope) {
      const ns = normalizeScope(newCand);
      const os = normalizeScope(oldCand);
      const declaredOldScope = edgeMeta?.oldEchoSourceId ? normalizeScope(edgeMeta.oldEchoSourceId) : null;
      const declaredNewScope = edgeMeta?.newEchoSourceId ? normalizeScope(edgeMeta.newEchoSourceId) : null;

      if (ns === null && os === null && newCand?.kind === 'mo_ledger' && oldCand?.kind === 'mo_ledger'
        && !declaredNewScope && !declaredOldScope) {
        // Authoritative ledger-to-ledger supersession inside the mo_ledger domain
        gateNewer = { ...newCand, echoSourceId: LEGACY_LEDGER_SCOPE };
        gateOlder = { ...oldCand, echoSourceId: LEGACY_LEDGER_SCOPE };
      } else if (ns === null && newCand?.kind === 'mo_ledger' && os !== null && declaredOldScope === os
        && (!declaredNewScope || declaredNewScope === os)) {
        // Authoritative ledger entry targeting a specifically source-scoped utterance
        gateNewer = { ...newCand, echoSourceId: os };
      } else if (ns === null && os === null && !hasAnyExplicitScope && newCand?.kind === 'mo_ledger'
        && oldCand?.kind === 'echo_word' && !declaredNewScope && !declaredOldScope) {
        // Legacy unscoped single-source mo_ledger -> echo_word fixture (only when pool has zero scoped items)
        gateNewer = { ...newCand, echoSourceId: LEGACY_LEDGER_SCOPE };
        gateOlder = { ...oldCand, echoSourceId: LEGACY_LEDGER_SCOPE };
      }
    }

    if (!sameSupersessionScope(gateEdge, gateNewer, gateOlder)) {
      const ns = normalizeScope(gateNewer);
      const os = normalizeScope(gateOlder);
      if (diag) {
        if (ns === null || os === null) diag.skippedMissingScope += 1;
        else diag.skippedCrossSource += 1;
        diag.skippedAmbiguousCrossSource += 1;
      }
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
        echoSourceId: normalizeScope(newCand) ?? normalizeScope(oldCand) ?? null,
      });
    }
  };

  /**
   * Look up candidate index for a pointer using the unified fail-closed `resolveScopedAlias`.
   * Returns at most one unambiguous same-scope index; missing scope or multi-hit returns [].
   */
  const lookupByPtrScoped = (normPtr, expectedSourceId = null) => {
    if (!normPtr) return [];
    const scope = normalizeScope(expectedSourceId);
    if (!scope) {
      const rawHits = unscopedPtrIndex.get(normPtr);
      if (rawHits && rawHits.length > 0 && diag) {
        diag.skippedMissingScope += 1;
        diag.skippedAmbiguousCrossSource += 1;
      }
      return [];
    }
    const res = resolveScopedAlias(normPtr, scope, scopedPtrIndex, ptrOpts);
    if (res.status === 'ok') return [res.candidate];
    if (res.status === 'ambiguous' && diag) {
      diag.skippedAmbiguousCrossSource += 1;
    }
    return [];
  };

  /**
   * Look up candidate index by ID or pointer strictly via unified fail-closed `resolveScopedAlias`.
   * Never resolves any ID or pointer alias when expectedSourceId is missing.
   */
  const lookupIndicesByIdOrPtr = (rawKey, expectedSourceId = null) => {
    const key = normalizeIdKey(rawKey);
    if (!key) return [];
    const scope = normalizeScope(expectedSourceId);
    if (!scope) {
      const normPtr = normalizeExactPtr(key, ptrOpts);
      const anyUnscoped = unscopedIdIndex.get(key) || (normPtr ? unscopedPtrIndex.get(normPtr) : null);
      if (anyUnscoped && anyUnscoped.length > 0 && diag) {
        diag.skippedMissingScope += 1;
        diag.skippedAmbiguousCrossSource += 1;
      }
      return [];
    }

    const res = resolveScopedAlias(key, scope, scopedIndex, ptrOpts);
    if (res.status === 'ok') return [res.candidate];
    if (res.status === 'ambiguous') {
      if (diag) diag.skippedAmbiguousCrossSource += 1;
      return [];
    }
    const normPtr = normalizeExactPtr(key, ptrOpts);
    if (normPtr && normPtr !== key) {
      const ptrRes = resolveScopedAlias(normPtr, scope, scopedPtrIndex, ptrOpts);
      if (ptrRes.status === 'ok') return [ptrRes.candidate];
      if (ptrRes.status === 'ambiguous' && diag) diag.skippedAmbiguousCrossSource += 1;
    }
    return [];
  };

  // Source 1: Explicit mo_ledger_supersede map / chains (strictly keyed by (scope, normalizedId))
  const { entries: ledgerEntries, byScopedKey } = normalizeSupersededLookup(supersededMap, ptrOpts, {
    requireExplicitScope,
  });
  for (const rec of ledgerEntries) {
    const oldKey = rec.oldKey;
    const resolved = resolveFinalTarget(byScopedKey, rec, maxHops, { requireExplicitScope });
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
    if (resolved.status === 'cross_source') {
      if (diag) {
        diag.skippedCrossSource += 1;
        diag.skippedAmbiguousCrossSource += 1;
      }
      continue;
    }
    if (resolved.status === 'missing_scope') {
      if (diag) {
        diag.skippedMissingScope += 1;
        diag.skippedAmbiguousCrossSource += 1;
      }
      continue;
    }
    if (resolved.status === 'ambiguous') {
      if (diag) diag.skippedAmbiguousCrossSource += 1;
      continue;
    }

    const finalNewKey = resolved.finalNewKey;
    const chainScope = resolved.scope;
    const effOldScope = rec.oldEchoSourceId
      ?? (chainScope === LEGACY_LEDGER_SCOPE && !requireExplicitScope ? LEGACY_LEDGER_SCOPE : null);
    const explicitNewScope = normalizeScope(resolved.record?.newEchoSourceId ?? rec.newEchoSourceId);
    const effNewScope = explicitNewScope
      ?? (!requireExplicitScope ? LEGACY_LEDGER_SCOPE : null);

    // Record append-only diagnostics cleanly when an explicit ledger map targets an append-only row
    const rawOldCheck = unscopedIdIndex.get(oldKey) || [];
    for (const idx of rawOldCheck) {
      if (isAppendOnlyCandidate(list[idx])) {
        if (diag) diag.skippedAppendOnly += 1;
      }
    }

    const oldIndices = new Set();
    if (rec.oldEchoSourceId) {
      for (const idx of lookupIndicesByIdOrPtr(oldKey, rec.oldEchoSourceId)) oldIndices.add(idx);
      if (rec.oldPtr) {
        for (const idx of lookupByPtrScoped(rec.oldPtr, rec.oldEchoSourceId)) oldIndices.add(idx);
      }
    } else if (effOldScope === LEGACY_LEDGER_SCOPE) {
      // Match authoritative mo_ledger row by ledger scope
      for (const idx of lookupIndicesByIdOrPtr(oldKey, LEGACY_LEDGER_SCOPE)) oldIndices.add(idx);
      if (rec.oldPtr) {
        if (hasAnyExplicitScope) {
          // Pool has explicit sources, yet record omitted oldEchoSourceId -> fail-closed!
          const rawHits = unscopedPtrIndex.get(rec.oldPtr) || [];
          if (rawHits.some((idx) => normalizeScope(list[idx]) !== null) && diag) {
            diag.skippedMissingScope += 1;
            diag.skippedAmbiguousCrossSource += 1;
          }
        } else {
          // Pure legacy unscoped mo_ledger fixture: resolve unique exact-namespace echo_word anchor
          const legacyHits = (unscopedPtrIndex.get(rec.oldPtr) || []).filter((idx) => list[idx]?.kind === 'echo_word');
          if (legacyHits.length === 1) oldIndices.add(legacyHits[0]);
        }
      }
    } else if (diag) {
      diag.skippedMissingScope += 1;
    }
    if (oldIndices.size === 0) continue;

    const newIndices = new Set();
    if (explicitNewScope) {
      for (const idx of lookupIndicesByIdOrPtr(finalNewKey, explicitNewScope)) newIndices.add(idx);
      if (rec.newPtr) {
        for (const idx of lookupByPtrScoped(rec.newPtr, explicitNewScope)) newIndices.add(idx);
      }
      if (resolved.record && resolved.record.newPtr) {
        for (const idx of lookupByPtrScoped(resolved.record.newPtr, explicitNewScope)) newIndices.add(idx);
      }
    } else if (effNewScope === LEGACY_LEDGER_SCOPE) {
      for (const idx of lookupIndicesByIdOrPtr(finalNewKey, LEGACY_LEDGER_SCOPE)) newIndices.add(idx);
    } else if (diag) {
      diag.skippedMissingScope += 1;
    }
    if (newIndices.size === 0) continue;

    const edgeMeta = {
      echoSourceId: chainScope === LEGACY_LEDGER_SCOPE ? null : chainScope,
      oldEchoSourceId: rec.oldEchoSourceId,
      newEchoSourceId: explicitNewScope,
    };
    for (const fromIdx of newIndices) {
      for (const toIdx of oldIndices) {
        tryAddEdge(fromIdx, toIdx, rec.weight ?? defaultWeight, 'mo_ledger_supersede', edgeMeta);
      }
    }
  }

  // Source 2: Explicit per-candidate exact pointer/ID fields (`supersedesPtr` / `supersedesPtrs` / `supersedesId` / `supersedesIds` / `supersedes` / `supersededBy`)
  // Strictly fail-closed: preserves declared target scope (`supersedesEchoSourceId` / `supersededByEchoSourceId`) without overwriting it.
  for (let i = 0; i < list.length; i++) {
    const c = list[i];
    if (!c || typeof c !== 'object') continue;
    const candScope = normalizeScope(c);
    const declaredTargetScope = normalizeScope({ sourceId: c.supersedesEchoSourceId });
    const targetScope = declaredTargetScope ?? candScope;
    const forwardEdgeMeta = declaredTargetScope
      ? { echoSourceId: candScope, newEchoSourceId: candScope, oldEchoSourceId: declaredTargetScope }
      : { echoSourceId: candScope };

    const targetPtrs = [
      ...toStringArray(c.supersedesPtr),
      ...toStringArray(c.supersedesPtrs),
    ];
    for (const rawPtr of targetPtrs) {
      const norm = normalizeExactPtr(rawPtr, ptrOpts);
      if (!norm) continue;
      if (!candScope || !targetScope || targetScope !== candScope) {
        if (diag) {
          if (!candScope || !targetScope) diag.skippedMissingScope += 1;
          else diag.skippedCrossSource += 1;
          diag.skippedAmbiguousCrossSource += 1;
        }
        continue;
      }
      for (const toIdx of lookupByPtrScoped(norm, targetScope)) {
        tryAddEdge(i, toIdx, defaultWeight, 'exact_supersedes_ptr', forwardEdgeMeta);
      }
    }

    const targetIds = [
      ...toStringArray(c.supersedesId),
      ...toStringArray(c.supersedesIds),
      ...toStringArray(c.supersedes),
    ];
    for (const rawTarget of targetIds) {
      if (!candScope || !targetScope || targetScope !== candScope) {
        if (diag) {
          if (!candScope || !targetScope) diag.skippedMissingScope += 1;
          else diag.skippedCrossSource += 1;
          diag.skippedAmbiguousCrossSource += 1;
        }
        continue;
      }
      for (const toIdx of lookupIndicesByIdOrPtr(rawTarget, targetScope)) {
        tryAddEdge(i, toIdx, defaultWeight, 'exact_supersedes_id', forwardEdgeMeta);
      }
    }

    const newerKeys = toStringArray(c.supersededBy);
    const declaredNewerScope = normalizeScope({ sourceId: c.supersededByEchoSourceId });
    const reverseEdgeMeta = declaredNewerScope
      ? { echoSourceId: candScope, newEchoSourceId: declaredNewerScope, oldEchoSourceId: candScope }
      : { echoSourceId: candScope };
    for (const rawNew of newerKeys) {
      if (!candScope || (declaredNewerScope && declaredNewerScope !== candScope)) {
        if (diag) {
          if (!candScope) diag.skippedMissingScope += 1;
          else diag.skippedCrossSource += 1;
          diag.skippedAmbiguousCrossSource += 1;
        }
        continue;
      }
      for (const fromIdx of lookupIndicesByIdOrPtr(rawNew, candScope)) {
        tryAddEdge(fromIdx, i, defaultWeight, 'exact_superseded_by', reverseEdgeMeta);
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
 * Tarjan Strongly Connected Components (SCC) analyzer for directed supersession edges.
 * Isolates cyclic components (|SCC| > 1 or self-loop u -> u) by stripping ONLY edges internal
 * to cyclic SCCs and recording them as `unresolvedConflictCycles` (`CONFLICT_UNRESOLVED`),
 * while preserving EVERY acyclic edge (including edges disjoint from or crossing between SCCs).
 * Because the condensation graph of SCCs is strictly a DAG, `acyclicEdges` is mathematically
 * guaranteed to be cycle-free.
 *
 * @param {number} n
 * @param {Array<{fromIdx?: number, toIdx?: number, newIdx?: number, oldIdx?: number}>} edges
 * @param {Array<object>} [candidates=[]]
 * @returns {{ acyclicEdges: Array<object>, cyclicEdges: Array<object>, unresolvedConflictCycles: Array<object> }}
 */
export function analyzeSupersessionScc(n, edges, candidates = []) {
  if (!Number.isInteger(n) || n <= 0 || !Array.isArray(edges) || edges.length === 0) {
    return { acyclicEdges: [], cyclicEdges: [], unresolvedConflictCycles: [] };
  }

  const adj = Array.from({ length: n }, () => []);
  const hasSelfLoop = new Uint8Array(n);
  for (let k = 0; k < edges.length; k += 1) {
    const e = edges[k];
    const u = e.newIdx !== undefined ? e.newIdx : e.fromIdx;
    const v = e.oldIdx !== undefined ? e.oldIdx : e.toIdx;
    if (!Number.isInteger(u) || !Number.isInteger(v) || u < 0 || u >= n || v < 0 || v >= n) continue;
    if (u === v) {
      hasSelfLoop[u] = 1;
    } else {
      adj[u].push(v);
    }
  }
  for (let i = 0; i < n; i += 1) {
    if (adj[i].length > 1) adj[i].sort((a, b) => a - b);
  }

  // Iterative Tarjan SCC (immune to deep call-stack overflow, deterministic order)
  const index = new Int32Array(n).fill(-1);
  const lowlink = new Int32Array(n);
  const onStack = new Uint8Array(n);
  const compOf = new Int32Array(n).fill(-1);
  const tarjanStack = [];
  const sccs = [];
  let nextIndex = 0;

  for (let start = 0; start < n; start += 1) {
    if (index[start] !== -1) continue;
    const callStack = [{ u: start, edgePos: 0 }];
    index[start] = lowlink[start] = nextIndex++;
    tarjanStack.push(start);
    onStack[start] = 1;

    while (callStack.length > 0) {
      const frame = callStack[callStack.length - 1];
      const u = frame.u;
      const neighbors = adj[u];
      if (frame.edgePos < neighbors.length) {
        const v = neighbors[frame.edgePos++];
        if (index[v] === -1) {
          index[v] = lowlink[v] = nextIndex++;
          tarjanStack.push(v);
          onStack[v] = 1;
          callStack.push({ u: v, edgePos: 0 });
        } else if (onStack[v] === 1) {
          if (index[v] < lowlink[u]) lowlink[u] = index[v];
        }
      } else {
        callStack.pop();
        if (callStack.length > 0) {
          const parent = callStack[callStack.length - 1].u;
          if (lowlink[u] < lowlink[parent]) lowlink[parent] = lowlink[u];
        }
        if (lowlink[u] === index[u]) {
          const compId = sccs.length;
          const nodes = [];
          while (true) {
            const w = tarjanStack.pop();
            onStack[w] = 0;
            compOf[w] = compId;
            nodes.push(w);
            if (w === u) break;
          }
          nodes.sort((a, b) => a - b);
          sccs.push(nodes);
        }
      }
    }
  }

  const cyclicCompIds = new Set();
  for (let cId = 0; cId < sccs.length; cId += 1) {
    const nodes = sccs[cId];
    if (nodes.length > 1 || (nodes.length === 1 && hasSelfLoop[nodes[0]] === 1)) {
      cyclicCompIds.add(cId);
    }
  }

  const acyclicEdges = [];
  const cyclicEdges = [];
  const edgesByCyclicComp = new Map();

  for (let k = 0; k < edges.length; k += 1) {
    const e = edges[k];
    const u = e.newIdx !== undefined ? e.newIdx : e.fromIdx;
    const v = e.oldIdx !== undefined ? e.oldIdx : e.toIdx;
    const cu = compOf[u];
    const cv = compOf[v];
    if (cu >= 0 && cu === cv && cyclicCompIds.has(cu)) {
      cyclicEdges.push(e);
      let bucket = edgesByCyclicComp.get(cu);
      if (!bucket) {
        bucket = [];
        edgesByCyclicComp.set(cu, bucket);
      }
      bucket.push(e);
    } else {
      acyclicEdges.push(e);
    }
  }

  const unresolvedConflictCycles = [];
  for (const cId of Array.from(cyclicCompIds).sort((a, b) => sccs[a][0] - sccs[b][0])) {
    const nodes = sccs[cId];
    const compEdges = edgesByCyclicComp.get(cId) || [];
    unresolvedConflictCycles.push({
      sccId: `scc-${cId}`,
      state: 'CONFLICT_UNRESOLVED',
      kind: nodes.length === 1 ? 'self_loop_conflict' : 'supersession_cycle_conflict',
      nodeIndices: nodes,
      nodeIds: nodes.map((idx) => {
        const c = candidates[idx];
        return c && (c.id ?? c.key ?? c.ptr) != null ? String(c.id ?? c.key ?? c.ptr) : String(idx);
      }),
      ptrs: nodes.map((idx) => candidates[idx]?.ptr ?? null).filter(Boolean),
      edges: compEdges.map((e) => ({
        newIdx: e.newIdx !== undefined ? e.newIdx : e.fromIdx,
        oldIdx: e.oldIdx !== undefined ? e.oldIdx : e.toIdx,
        sourceId: e.sourceId ?? e.echoSourceId ?? normalizeScope(candidates[e.newIdx !== undefined ? e.newIdx : e.fromIdx]) ?? null,
      })),
    });
  }

  return { acyclicEdges, cyclicEdges, unresolvedConflictCycles };
}

/**
 * Compute topological ordering of acyclic dominance edges (`u -> v` meaning `u` must outrank `v`).
 * Uses Tarjan SCC isolation so cyclic components never loop or corrupt acyclic edges.
 */
function buildAcyclicDominancePlan(n, dominanceEdges, candidates = []) {
  if (dominanceEdges.length === 0) {
    return {
      topoOrder: [],
      outgoing: null,
      indeg: new Int32Array(n),
      cycleEdgesSkipped: 0,
      acyclicEdges: [],
      unresolvedConflictCycles: [],
    };
  }

  const scc = analyzeSupersessionScc(n, dominanceEdges, candidates);
  const indeg = new Int32Array(n);
  const outgoing = Array.from({ length: n }, () => []);
  for (let k = 0; k < scc.acyclicEdges.length; k++) {
    const { fromIdx: u, toIdx: v } = scc.acyclicEdges[k];
    outgoing[u].push(v);
    indeg[v] += 1;
  }

  const queue = [];
  for (let i = 0; i < n; i++) {
    if (indeg[i] === 0 && outgoing[i].length > 0) queue.push(i);
  }
  const topoOrder = [];
  let head = 0;
  while (head < queue.length) {
    const u = queue[head++];
    topoOrder.push(u);
    const outs = outgoing[u];
    for (let j = 0; j < outs.length; j++) {
      const v = outs[j];
      indeg[v] -= 1;
      if (indeg[v] === 0) {
        queue.push(v);
      }
    }
  }

  return {
    topoOrder,
    outgoing,
    indeg,
    cycleEdgesSkipped: scc.cyclicEdges.length,
    acyclicEdges: scc.acyclicEdges,
    unresolvedConflictCycles: scc.unresolvedConflictCycles,
  };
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
  const dominanceEpsilon = parseFinitePos(opts.dominanceEpsilon, DEFAULT_SIGNED_RERANK_OPTS.dominanceEpsilon);
  const requireScope = opts.requireScope === true;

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
        skippedCrossSource: 0,
        cycleEdgesSkipped: 0,
        cycleBroken: false,
        unresolvedConflictCycles: [],
        topologicalOrderApplied: true,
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
  const evidenceScores = new Array(n);

  for (let i = 0; i < n; i++) {
    const c = list[i];
    // P1-02: Separate current ranking base score from original immutable evidenceScore
    const rawCandidateScore = c && Number.isFinite(Number(c.baseScore))
      ? Number(c.baseScore)
      : (c && Number.isFinite(Number(c.rankScore))
        ? Number(c.rankScore)
        : (c && Number.isFinite(Number(c.score))
          ? Number(c.score)
          : (c && Number.isFinite(Number(c.evidenceScore)) ? Number(c.evidenceScore) : 0)));
    const bVal = rawCandidateScore > 0 ? rawCandidateScore : 0;
    rawBase[i] = bVal;
    baseF64[i] = bVal;
    sqrtBaseF64[i] = Math.sqrt(bVal);

    const hasExplicitEvidence = c && c.evidenceScore !== undefined && c.evidenceScore !== null && Number.isFinite(Number(c.evidenceScore));
    evidenceScores[i] = hasExplicitEvidence ? Number(c.evidenceScore) : bVal;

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
  //   - Negative edges: directed dedup key `u->v` (INCLUDING self-loops u===v for Tarjan SCC unresolved conflict metadata)
  const posEdgeMap = new Map();
  const negEdgeMap = new Map();
  let skippedAppendOnly = 0;
  let skippedInvalidEdges = 0;
  let skippedCrossSource = 0;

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
    if (u < 0 || u >= n || v < 0 || v >= n) {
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
      if (u === v) {
        skippedInvalidEdges += 1;
        continue;
      }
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
      // P0-02: NO source === 'mo_ledger_supersede' bypass!
      // Any edge whose endpoints carry different explicit scopes (or single-sided missing scope) is strictly rejected.
      // Legacy compatibility only permits both endpoints having NO explicit scope when !requireScope
      // and edge scope is absent or assigned the internal legacy ledger scope by the trusted adapter.
      const ns = normalizeScope(list[u]);
      const os = normalizeScope(list[v]);
      const es = normalizeScope(e);
      const hasAnyExplicitEndpointScope = ns !== null || os !== null;
      const hasExplicitEdgeEndpointScope = Boolean(e.newEchoSourceId || e.oldEchoSourceId);
      const isUnscopedLegacyPair = !requireScope
        && !hasAnyExplicitEndpointScope
        && !hasExplicitEdgeEndpointScope
        && (es === null || es === LEGACY_LEDGER_SCOPE);
      if (!isUnscopedLegacyPair) {
        if (!sameSupersessionScope(e, list[u], list[v])) {
          skippedCrossSource += 1;
          continue;
        }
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

  // P1-01 & P1-10: Run Tarjan SCC FIRST on all validated negative edges (including self-loops)
  // so cyclic SCC edges are isolated as unresolved conflict metadata and NEVER apply numeric suppression,
  // confirmation, suppressedBy, or topological dominance projection.
  // Only when explicit `skipSccCycleIsolation === true` (strictly for v4.2.9 pre-SCC ablation baseline A0)
  // do we execute legacy pre-SCC non-self-loop negative edges so A5 measures true SCC + topo delta vs A0.
  const skipSccCycleIsolation = opts.skipSccCycleIsolation === true;
  const candidateNegEdges = [];
  for (let k = 0; k < negKeys.length; k++) {
    const key = negKeys[k];
    const u = Math.floor(key / n);
    const v = key - u * n;
    const w = negEdgeMap.get(key);
    candidateNegEdges.push({ fromIdx: u, toIdx: v, weight: w });
  }

  const allNegPlan = skipSccCycleIsolation
    ? {
      acyclicEdges: candidateNegEdges.filter((e) => e.fromIdx !== e.toIdx),
      cycleEdges: [],
      cycleEdgeCount: 0,
      unresolvedConflictCycles: [],
      topoOrder: [],
      outgoing: Array.from({ length: n }, () => []),
    }
    : buildAcyclicDominancePlan(n, candidateNegEdges, list);
  const suppressedByIdx = new Int32Array(n);
  suppressedByIdx.fill(-1);
  const strongestSuppressW = new Float64Array(n);
  const dominanceEdges = [];
  const isSupersederU8 = new Uint8Array(n);

  let negEdgesApplied = 0;
  for (let k = 0; k < allNegPlan.acyclicEdges.length; k++) {
    const edge = allNegPlan.acyclicEdges[k];
    const u = edge.fromIdx;
    const v = edge.toIdx;
    const w = edge.weight;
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

    // Every verified acyclic supersession edge with positive new baseScore is eligible for Phase 2 projection
    if (baseF64[u] > 0) {
      dominanceEdges.push({ fromIdx: u, toIdx: v });
    }
    negEdgesApplied += 1;
  }

  const suppressionTier = new Int32Array(n);
  if (allNegPlan.acyclicEdges.length > 0) {
    for (let t = 0; t < allNegPlan.topoOrder.length; t++) {
      const u = allNegPlan.topoOrder[t];
      const outs = allNegPlan.outgoing[u];
      for (let j = 0; j < outs.length; j++) {
        const v = outs[j];
        if (appendOnlyU8[v] === 1) continue;
        const nextTier = suppressionTier[u] + 1;
        if (nextTier > suppressionTier[v]) {
          suppressionTier[v] = nextTier;
        }
      }
    }
  }

  // Phase 1 synthesis: untouched nodes return bit-exact original rank baseScore while evidenceScores stay untouched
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
  let cycleEdgesSkipped = allNegPlan.cycleEdgesSkipped;
  let projectedCount = 0;
  const projectedU8 = new Uint8Array(n);

  if (enforceDominance && dominanceEdges.length > 0) {
    const plan = buildAcyclicDominancePlan(n, dominanceEdges, list);
    cycleEdgesSkipped = Math.max(cycleEdgesSkipped, plan.cycleEdgesSkipped);

    for (let t = 0; t < plan.topoOrder.length; t++) {
      const u = plan.topoOrder[t];
      const outs = plan.outgoing[u];
      for (let j = 0; j < outs.length; j++) {
        const v = outs[j];
        if (appendOnlyU8[v] === 1) continue;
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
  const baseItems = new Array(n);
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
    const rBase = rawBase[i];
    baseItems[i] = {
      ...orig,
      originalIdx: i,
      baseScore: rBase,
      evidenceScore: evScore,
      rankScore: finalRankScore,
      score: finalRankScore,
      rerankDelta: finalRankScore - rBase,
      posBoost: posDeltaF64[i],
      negPenalty: negSuppressF64[i],
      negConfirm: negConfirmF64[i],
      orderProjected: projectedU8[i] === 1,
      suppressionTier: suppressionTier[i],
      isSuperseder: isSupersederU8[i] === 1,
      suppressedBy,
    };
  }

  // Phase 3 (RFC v4.3 §1.2 default main-path terminal topological order):
  //   Guarantees EVERY verified acyclic supersession edge strictly satisfies pos(new) < pos(old)
  //   even across extreme score gaps (e.g. 0.1 vs 1.0) or when enforceDominance=false, while
  //   using the strictly transitive comparator for ready zero-indegree nodes and NEVER altering evidenceScore.
  const cmpIdx = (i, j) => {
    const a = baseItems[i];
    const b = baseItems[j];
    if (b.rankScore !== a.rankScore) return b.rankScore - a.rankScore;
    if (a.suppressionTier !== b.suppressionTier) return a.suppressionTier - b.suppressionTier;
    if (a.isSuperseder !== b.isSuperseder) return a.isSuperseder ? -1 : 1;
    return a.originalIdx - b.originalIdx;
  };

  let orderedIndices;
  if (allNegPlan.acyclicEdges.length > 0) {
    const indeg = new Int32Array(n);
    const outgoing = Array.from({ length: n }, () => []);
    for (let k = 0; k < allNegPlan.acyclicEdges.length; k += 1) {
      const { fromIdx: u, toIdx: v } = allNegPlan.acyclicEdges[k];
      outgoing[u].push(v);
      indeg[v] += 1;
    }
    const ready = [];
    for (let i = 0; i < n; i += 1) {
      if (indeg[i] === 0) ready.push(i);
    }
    orderedIndices = [];
    while (ready.length > 0) {
      ready.sort(cmpIdx);
      const u = ready.shift();
      orderedIndices.push(u);
      const outs = outgoing[u];
      for (let j = 0; j < outs.length; j += 1) {
        const v = outs[j];
        indeg[v] -= 1;
        if (indeg[v] === 0) ready.push(v);
      }
    }
  } else {
    orderedIndices = Array.from({ length: n }, (_, i) => i).sort(cmpIdx);
  }

  const items = orderedIndices.map((idx, r) => {
    const item = baseItems[idx];
    item.signedRank = r;
    return item;
  });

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
      skippedCrossSource,
      cycleEdgesSkipped,
      cycleBroken: allNegPlan.unresolvedConflictCycles.length > 0,
      unresolvedConflictCycles: allNegPlan.unresolvedConflictCycles,
      topologicalOrderApplied: true,
      projectedCount,
      suppressedCount,
      elapsedMs,
    },
  };
}

/**
 * Deterministic SCC-safe Kahn topological linearization for exact same-source `supersedes` DAG edges
 * (RFC v4.3 §§1.1–1.2).
 *
 * Guarantees:
 *   - Uses unified fail-closed `normalizeScope`, `resolveScopedAlias`, and `sameSupersessionScope`
 *     across ALL index and alias endpoints (missing scope, cross-source, or ambiguous hits are refused).
 *   - Accepts ONLY exact supersession directed edges (`kind: 'supersedes' | 'conflict_supersede'` or
 *     `polarity === -1`); ignores positive/topic/similarity edges so unrelated same-topic positive
 *     memories are never harmed or demoted.
 *   - Exempts `append_only` / `diary` / `experience` / `feeling` and shared active anchors from demotion.
 *   - Runs Tarjan SCC analysis to strip ONLY edges inside cyclic components (|SCC| > 1 or self-loops)
 *     and reports them in `unresolvedConflictCycles` (`CONFLICT_UNRESOLVED`), NEVER wiping valid acyclic
 *     edges elsewhere in the graph.
 *   - Deterministic Kahn topological expansion guarantees every acyclic new version ranks strictly
 *     before its superseded old version regardless of base score gap (e.g. 0.1 vs 1.0), without ever
 *     mutating input candidates or altering `evidenceScore` / `rankScore`.
 *
 * @param {Array<object>} candidates
 * @param {Array<object>} [scopedEdges=[]]
 * @returns {{ items: Array<object>, order: Array<number>, appliedEdges: Array<object>, unresolvedConflictCycles: Array<object>, cycleBroken: boolean, stats: object }}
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
      unresolvedConflictCycles: [],
      cycleBroken: false,
      stats: {
        candidateCount: 0,
        inputEdgeCount: edgeList.length,
        appliedEdgeCount: 0,
        skippedNonSupersede: 0,
        skippedCrossSource: 0,
        skippedMissingScope: 0,
        skippedAmbiguous: 0,
        skippedProtected: 0,
        skippedInvalid: 0,
        cycleEdgesStripped: 0,
        unresolvedConflictCycleCount: 0,
        cycleBroken: false,
      },
    };
  }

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
    const sid = normalizeScope(c);
    sourceIds[i] = sid;
    rankScores[i] = candRankScore(c);
    const idToken = normalizeIdKey(c.id ?? c.key ?? c.ptr ?? c.ref) ?? String(i);
    const sKey = `${sid ?? ''}\u0000${idToken}`;
    scopedKeys[i] = sKey;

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
      if (sid) pushBucket(byScopedKey, `${sid}\u0000${alias}`, i);
      pushBucket(byUnscopedId, alias, i);
    }
  }

  const resolveEndpoint = (rawIdx, rawKey, expectedScope) => {
    if (rawIdx !== undefined && rawIdx !== null && Number.isInteger(Number(rawIdx))) {
      const idx = Number(rawIdx);
      if (idx < 0 || idx >= n) return { status: 'invalid' };
      const candScope = sourceIds[idx];
      if (!candScope) return { status: 'missing_scope' };
      if (expectedScope && candScope !== expectedScope) {
        return { status: 'cross_source' };
      }
      return { status: 'ok', idx };
    }
    const keyStr = normalizeIdKey(rawKey);
    if (!keyStr) return { status: 'invalid' };

    const res = resolveScopedAlias(keyStr, expectedScope, byScopedKey);
    if (res.status === 'ok') return { status: 'ok', idx: res.candidate };
    if (res.status === 'missing_scope') return { status: 'missing_scope' };
    if (res.status === 'ambiguous') return { status: 'ambiguous' };
    // Distinguish cross_source when alias exists under another scope
    const normPtr = normalizeExactPtr(keyStr);
    const otherHits = byUnscopedId.get(keyStr) ?? (normPtr ? byUnscopedId.get(normPtr) : undefined);
    if (otherHits && otherHits.length > 0) return { status: 'cross_source' };
    return { status: 'not_found' };
  };

  let skippedNonSupersede = 0;
  let skippedCrossSource = 0;
  let skippedMissingScope = 0;
  let skippedAmbiguous = 0;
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

    const edgeScope = normalizeScope(e);
    const newScope = normalizeScope({ sourceId: e.newEchoSourceId ?? e.newSourceId }) ?? edgeScope;
    const oldScope = normalizeScope({ sourceId: e.oldEchoSourceId ?? e.oldSourceId }) ?? edgeScope;
    if (newScope && oldScope && newScope !== oldScope) {
      skippedCrossSource += 1;
      continue;
    }

    const newRes = resolveEndpoint(e.newIdx ?? e.newIndex ?? e.fromIdx, e.newKey ?? e.newId ?? e.fromKey ?? e.fromId, newScope);
    const oldRes = resolveEndpoint(e.oldIdx ?? e.oldIndex ?? e.toIdx, e.oldKey ?? e.oldId ?? e.toKey ?? e.toId, oldScope);
    if (newRes.status === 'cross_source' || oldRes.status === 'cross_source') {
      skippedCrossSource += 1;
      continue;
    }
    if (newRes.status === 'missing_scope' || oldRes.status === 'missing_scope') {
      skippedMissingScope += 1;
      continue;
    }
    if (newRes.status === 'ambiguous' || oldRes.status === 'ambiguous') {
      skippedAmbiguous += 1;
      continue;
    }
    if (newRes.status !== 'ok' || oldRes.status !== 'ok') {
      skippedInvalid += 1;
      continue;
    }

    const newIdx = newRes.idx;
    const oldIdx = oldRes.idx;
    if (!sameSupersessionScope(e, list[newIdx], list[oldIdx])) {
      if (!sourceIds[newIdx] || !sourceIds[oldIdx]) skippedMissingScope += 1;
      else skippedCrossSource += 1;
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
        sourceId: sourceIds[newIdx],
      });
    }
  }

  const validEdges = [...dedupEdges.values()].sort((a, b) => a.newIdx - b.newIdx || a.oldIdx - b.oldIdx);

  // Tarjan SCC isolation: strip cyclic SCC internal edges only, keep all acyclic edges intact!
  const scc = analyzeSupersessionScc(n, validEdges, list);
  const appliedEdges = scc.acyclicEdges;
  const unresolvedConflictCycles = scc.unresolvedConflictCycles;
  const cycleBroken = unresolvedConflictCycles.length > 0;

  const cmp = (i, j) => {
    if (rankScores[j] !== rankScores[i]) return rankScores[j] - rankScores[i];
    if (scopedKeys[i] < scopedKeys[j]) return -1;
    if (scopedKeys[i] > scopedKeys[j]) return 1;
    return i - j;
  };

  const indegree = new Int32Array(n);
  const outgoing = Array.from({ length: n }, () => []);
  for (const e of appliedEdges) {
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

  const items = order.map((idx) => (list[idx] && typeof list[idx] === 'object' ? { ...list[idx] } : list[idx]));

  return {
    items,
    order,
    appliedEdges,
    unresolvedConflictCycles,
    cycleBroken,
    stats: {
      candidateCount: n,
      inputEdgeCount: edgeList.length,
      appliedEdgeCount: appliedEdges.length,
      skippedNonSupersede,
      skippedCrossSource,
      skippedMissingScope,
      skippedAmbiguous,
      skippedProtected,
      skippedInvalid,
      cycleEdgesStripped: scc.cyclicEdges.length,
      unresolvedConflictCycleCount: unresolvedConflictCycles.length,
      cycleBroken,
    },
  };
}
