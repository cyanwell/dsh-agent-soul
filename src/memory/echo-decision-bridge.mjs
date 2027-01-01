// src/memory/echo-decision-bridge.mjs
// Online Zero-False-Reject echo-decision Gate for AgentSoul 4.6.5-preview.3.
//
// Two-lane epistemic architecture:
//   - Hard-evidence lane (`closed: true`): ONLY host-verifiable structured facts
//     (contextEvidence / mo_ledger with explicit key, echoSourceId+epoch, validity/revocation
//     metadata, parents, and live permit check) enter the Book for `evidence::impact` hard veto.
//     Same-source derived summaries fold to a single root ID (zero double-voting, zero
//     revoked-value resurrection).
//   - Soft-evidence lane (`closed: false`): Unannotated natural language, omitted-subject prose,
//     or metaphor stays advisory (`gaps` / `reviewCue`), is NEVER auto-promoted to retired/denied,
//     and is strictly Fail-Open on ordinary recall (zero false-rejects).
//
// Safety invariants:
//   - Circuit-breaker trips on timeoutMs / REBUILD_REQUIRED / invalid snapshot and falls back
//     gracefully to normal recall without crashing or blocking the caller.
//   - Mode switch: echo.decisionGate.mode = 'live-guarded' | 'shadow' | 'off' (default 'off').
//   - ERB1 remains strictly default OFF (DEFAULT_ERB1_ENABLED = false).

import { createHash } from 'node:crypto';

export const DECISION_GATE_MODES = Object.freeze(['off', 'shadow', 'live-guarded']);
export const DEFAULT_ERB1_ENABLED = false;

const VALID_ROOT_STATES = new Set(['live', 'pending', 'retired', 'denied']);
const MODE_SET = new Set(DECISION_GATE_MODES);

export function normalizeDecisionGateMode(raw, fallback = 'off') {
  const s = typeof raw === 'string' ? raw.trim().toLowerCase() : '';
  return MODE_SET.has(s) ? s : fallback;
}

function stableHandle(prefix, raw) {
  const clean = String(raw ?? '').trim();
  if (/^[a-zA-Z0-9_.:-]{1,80}$/.test(clean)) return clean;
  const h = createHash('sha256').update(clean).digest('hex').slice(0, 24);
  return `${prefix}:${h}`;
}

function safePositiveEpoch(item) {
  const ev = item?.contextEvidence;
  const candidates = [item?.epoch, item?.sourceEpoch, item?.revision, item?.generation, ev?.epoch, ev?.revision];
  for (const v of candidates) {
    const n = Number(v);
    if (Number.isSafeInteger(n) && n > 0) return n;
  }
  return null;
}

function extractStructuredKey(item) {
  const ev = item?.contextEvidence;
  if (typeof ev?.key === 'string' && ev.key.trim()) return ev.key.trim();
  if (typeof item?.factKey === 'string' && item.factKey.trim()) return item.factKey.trim();
  if (typeof item?.key === 'string' && item.key.trim() && (item?.kind === 'mo_ledger' || item?.kind === 'context_evidence')) {
    return item.key.trim();
  }
  if (item?.kind === 'mo_ledger' && typeof item?.ptr === 'string' && item.ptr.trim()) return item.ptr.trim();
  if (item?.kind === 'context_evidence' && typeof item?.ptr === 'string' && item.ptr.trim()) return item.ptr.trim();
  return null;
}

function hasExplicitValidityOrLifecycle(item) {
  const ev = item?.contextEvidence;
  if (ev && typeof ev === 'object') {
    if (
      ev.from !== undefined || ev.until !== undefined ||
      ev.validFrom !== undefined || ev.validUntil !== undefined ||
      ev.state !== undefined || ev.revoked !== undefined ||
      ev.superseded !== undefined || Array.isArray(ev.parents)
    ) {
      return true;
    }
  }
  return (
    item?.validFrom !== undefined ||
    item?.validUntil !== undefined ||
    item?.revoked !== undefined ||
    item?.superseded !== undefined ||
    item?.supersededBy !== undefined ||
    Array.isArray(item?.parents)
  );
}

/**
 * Determine whether a candidate item is eligible for the HARD-evidence lane (`closed: true`).
 * Unannotated prose / omitted-subject / metaphor / missing source+epoch+key ALWAYS return false
 * so they remain in the soft-evidence lane (`closed: false`, Fail-Open).
 */
export function isHardEvidenceFact(item, { permit } = {}) {
  if (!item || typeof item !== 'object') return false;
  const isStructuredKind = (
    item.kind === 'mo_ledger' ||
    item.kind === 'context_evidence' ||
    item.source === 'ledger' ||
    item.structuredEvidence === true
  );
  if (!isStructuredKind) return false;
  const key = extractStructuredKey(item);
  if (!key) return false;
  const sourceId = typeof item.echoSourceId === 'string' && item.echoSourceId.trim()
    ? item.echoSourceId.trim()
    : (typeof item.sourceId === 'string' && item.sourceId.trim() ? item.sourceId.trim() : null);
  if (!sourceId) return false;
  if (safePositiveEpoch(item) === null) return false;
  if (!hasExplicitValidityOrLifecycle(item)) return false;
  if (typeof permit === 'function') {
    // Host-supplied permit decides hard-lane authorization.
    // Denied items stay trackable for revocation veto only when explicitly revoked/denied by host.
    return true;
  }
  return true;
}

function classifyHardRootState(item, { nowMs = Date.now(), permit } = {}) {
  if (typeof permit === 'function') {
    let allowed = false;
    try { allowed = permit(item) === true; } catch { allowed = false; }
    if (!allowed) return { state: 'denied', reason: 'permit_denied' };
  }
  if (item.accessDenied === true || item.readable === false || item.private === true) {
    return { state: 'denied', reason: 'access_denied' };
  }
  const ev = item.contextEvidence;
  if (item.revoked === true || ev?.revoked === true) {
    return { state: 'retired', reason: 'revoked' };
  }
  if (item.deleted === true || item.redacted === true) {
    return { state: 'retired', reason: 'deleted' };
  }
  if (item.superseded === true || item.supersededBy != null || ev?.superseded === true || ev?.supersededBy != null) {
    return { state: 'retired', reason: 'superseded' };
  }
  const state = ev?.state ?? item.evidenceState;
  if (state === 'revoked' || state === 'retired' || state === 'superseded') {
    return { state: 'retired', reason: `state_${state}` };
  }
  if (state === 'denied') {
    return { state: 'denied', reason: 'state_denied' };
  }
  if (ev?.pending === true || item.pending === true || state === 'pending') {
    return { state: 'pending', reason: 'pending' };
  }
  const rawFrom = ev?.validFrom ?? ev?.from ?? item.validFrom;
  if (rawFrom !== undefined && rawFrom !== null) {
    const fromMs = typeof rawFrom === 'number' ? rawFrom : Date.parse(rawFrom);
    if (!Number.isFinite(fromMs) || fromMs > nowMs) {
      return { state: 'pending', reason: 'not_yet_valid' };
    }
  }
  const rawUntil = ev?.validUntil ?? ev?.until ?? item.validUntil;
  if (rawUntil !== undefined && rawUntil !== null) {
    const untilMs = typeof rawUntil === 'number' ? rawUntil : Date.parse(rawUntil);
    if (!Number.isFinite(untilMs) || untilMs <= nowMs) {
      return { state: 'retired', reason: 'expired' };
    }
  }
  return { state: 'live', reason: 'verified_live' };
}

/**
 * Pure deterministic Book evaluator matching `native/echo-decision/src/evidence.rs` (`Index::new`).
 * Throws coded errors on invalid snapshots (`INVALID_SNAPSHOT`, `INVALID_ROOT`, `UNBOUND_ROOT`).
 */
export function evaluateDecisionBook(book) {
  if (!book || typeof book !== 'object' || !Array.isArray(book.roots) || !Array.isArray(book.claims)) {
    throw Object.assign(new Error('Invalid decision Book snapshot'), { code: 'INVALID_SNAPSHOT' });
  }
  const roots = new Map();
  for (const r of book.roots) {
    if (!r || typeof r.id !== 'string' || !VALID_ROOT_STATES.has(r.state) ||
        !Number.isSafeInteger(r.revision) || r.revision <= 0) {
      throw Object.assign(new Error('Invalid root in Book snapshot'), { code: 'INVALID_ROOT' });
    }
    if (roots.has(r.id)) {
      throw Object.assign(new Error(`Duplicate root: ${r.id}`), { code: 'DUPLICATE_ROOT' });
    }
    roots.set(r.id, r);
  }

  function evalPath(pathRefs) {
    let result = 'yes';
    for (const ref of pathRefs) {
      const root = roots.get(ref?.id);
      if (!root) {
        throw Object.assign(new Error(`Unbound root: ${ref?.id}`), { code: 'UNBOUND_ROOT' });
      }
      if (!Number.isSafeInteger(ref.revision) || ref.revision <= 0 || ref.revision > root.revision) {
        throw Object.assign(new Error(`Invalid ref revision: ${ref?.id}`), { code: 'INVALID_REFERENCE' });
      }
      if (root.state === 'retired') return 'no';
      if (root.revision !== ref.revision || root.state !== 'live') result = 'maybe';
    }
    return result;
  }

  function evalSigns(paths) {
    let yes = false;
    let maybe = false;
    for (const p of paths || []) {
      const v = evalPath(p);
      if (v === 'yes') yes = true;
      else if (v === 'maybe') maybe = true;
    }
    return { yes, maybe };
  }

  const states = new Map();
  for (const c of book.claims) {
    if (!c || typeof c.id !== 'string' || typeof c.closed !== 'boolean') {
      throw Object.assign(new Error('Invalid claim in Book snapshot'), { code: 'INVALID_CLAIM' });
    }
    const pos = evalSigns(c.positive);
    const neg = evalSigns(c.negative);
    let state = 'unknown';
    if (pos.yes && neg.yes) state = 'conflict';
    else if (!c.closed) state = 'unknown';
    else if (pos.yes && !neg.maybe) state = 'supported';
    else if (neg.yes && !pos.maybe) state = 'refuted';
    states.set(c.id, state);
  }
  return { roots, states };
}

function resolveCanonicalSourceRootId(item) {
  const sourceId = String(item.echoSourceId ?? item.sourceId ?? '').trim();
  const explicitOrigin = item.originRootId ?? item.contextEvidence?.originRootId ?? item.derivedFrom;
  if (typeof explicitOrigin === 'string' && explicitOrigin.trim()) {
    return stableHandle('root', `${sourceId}::${explicitOrigin.trim()}`);
  }
  const key = extractStructuredKey(item) ?? item.ptr ?? item.id ?? 'unknown';
  return stableHandle('root', `${sourceId}::${key}`);
}

function isDerivedFromRetiredRoot(item, retiredEpochsBySource, itemEpoch = null, retiredDerivedEpochsBySource = null) {
  const sourceId = String(item?.echoSourceId ?? item?.sourceId ?? '').trim();
  if (!sourceId) return false;
  const retiredMap = retiredEpochsBySource.get(sourceId);
  const derivedMap = retiredDerivedEpochsBySource?.get(sourceId);
  if ((!retiredMap || retiredMap.size === 0) && (!derivedMap || derivedMap.size === 0)) return false;
  const effEpoch = itemEpoch !== null ? itemEpoch : (safePositiveEpoch(item) ?? 0);

  const isRetiredKey = (k, refEpoch = null) => {
    if (!k) return false;
    const retiredAt = retiredMap?.get(k);
    const derivedSet = derivedMap?.get(k);
    if (retiredAt !== undefined) {
      if (retiredAt === Infinity) return true;
      // NEW-01: An unversioned parent/origin reference MUST NOT inherit the descendant's
      // newer epoch (fail-closed: a newer summary cannot resurrect a retired ancestor
      // unless it explicitly pins a strictly newer revision proof!).
      if (refEpoch === null) return true;
      if (refEpoch <= retiredAt) return true;
    }
    // Exact-epoch derived retirement: vetoes explicit references to a vetoed derived epoch
    // (e.g. grandchild citing { key: 'shared.origin', epoch: 5 }) without raising primary max.
    if (refEpoch !== null && derivedSet && derivedSet.has(refEpoch)) return true;
    return false;
  };

  const key = extractStructuredKey(item);
  // Same-key revision-aware self check: newer revision of the SAME key supersedes older retired revision.
  if (key && retiredMap?.has(key)) {
    const retiredAt = retiredMap.get(key);
    if (retiredAt === Infinity || effEpoch <= retiredAt) return true;
  }

  // Origin reference: never let a derived summary's descendant epoch override a retired origin
  // unless an explicit originEpoch/originRevision strictly exceeds retiredAt.
  const selfOrigin = item.originRootId ?? item.contextEvidence?.originRootId ?? item.derivedFrom;
  if (typeof selfOrigin === 'string' && selfOrigin.trim()) {
    const originKey = selfOrigin.trim();
    const rawOriginEp = item.originEpoch ?? item.originRevision ?? item.contextEvidence?.originEpoch ?? item.contextEvidence?.originRevision;
    const originEpoch = (rawOriginEp !== undefined && rawOriginEp !== null && Number.isSafeInteger(Number(rawOriginEp)) && Number(rawOriginEp) > 0)
      ? Number(rawOriginEp)
      : null;
    if (isRetiredKey(originKey, originEpoch)) return true;
  }

  const parents = item.contextEvidence?.parents ?? item.parents ?? [];
  if (Array.isArray(parents)) {
    for (const p of parents) {
      const pKey = typeof p === 'string' ? p.trim() : (typeof p?.key === 'string' ? p.key.trim() : (typeof p?.ptr === 'string' ? p.ptr.trim() : ''));
      const pEpoch = (p && typeof p === 'object' && Number.isSafeInteger(Number(p.epoch ?? p.revision)) && Number(p.epoch ?? p.revision) > 0)
        ? Number(p.epoch ?? p.revision)
        : null;
      if (!pKey) continue;
      if (isRetiredKey(pKey, pEpoch)) return true;
    }
  }
  return false;
}

function isDerivedCandidate(item) {
  return Boolean(
    item?.isDerivedSummary === true ||
    (typeof item?.derivedFrom === 'string' && item.derivedFrom.trim()) ||
    (typeof item?.originRootId === 'string' && item.originRootId.trim())
  );
}

function isKeyAliasingOrigin(item, key) {
  if (!key || !isDerivedCandidate(item)) return false;
  const origin = item?.originRootId ?? item?.contextEvidence?.originRootId ?? item?.derivedFrom;
  return typeof origin === 'string' && origin.trim() === key;
}

const INTERROGATIVE_OR_SOFT_CUE_RE = /[?？]|(?:吗|呢|是否|会不会|是不是|可能|或许|好像|似乎|打比方|喻作|比如|大概)/u;

/**
 * Partition candidates into:
 *   - hard-evidence lane (`closed: true`): structured facts with host-verifiable lifecycle & source+epoch
 *   - soft-evidence lane (`closed: false`): prose / omitted-subject / metaphor (strictly advisory, Fail-Open)
 *
 * Same-source derived summaries pointing to the same root fold onto ONE canonical root node
 * (no double-voting, and revoking the root blocks every derived summary referencing it).
 */
export function buildGuardedBookFromCandidates(candidates, { nowMs = Date.now(), permit, knownRevokedRoots = [] } = {}) {
  const items = Array.isArray(candidates) ? candidates : [];
  const rootsById = new Map();
  const claims = [];
  const hardMeta = [];
  const softAdvisory = [];
  const retiredEpochsBySource = new Map();
  const retiredDerivedEpochsBySource = new Map();
  const maxLiveEpochByRoot = new Map();
  const foldedSummaryCount = { total: 0, groups: new Map() };

  const recordRetired = (sourceId, idKey, epochNum) => {
    if (!sourceId || !idKey) return;
    if (!retiredEpochsBySource.has(sourceId)) retiredEpochsBySource.set(sourceId, new Map());
    const m = retiredEpochsBySource.get(sourceId);
    const prev = m.get(idKey);
    if (prev === undefined || epochNum > prev) m.set(idKey, epochNum);
  };

  const recordDerivedRetiredExact = (sourceId, idKey, epochNum) => {
    if (!sourceId || !idKey || !Number.isSafeInteger(epochNum) || epochNum <= 0) return;
    if (!retiredDerivedEpochsBySource.has(sourceId)) retiredDerivedEpochsBySource.set(sourceId, new Map());
    const m = retiredDerivedEpochsBySource.get(sourceId);
    if (!m.has(idKey)) m.set(idKey, new Set());
    m.get(idKey).add(epochNum);
  };

  // Seed externally known host-revoked roots (same-source scoped, revision-aware; missing epoch revokes all revisions)
  for (const rev of knownRevokedRoots || []) {
    if (!rev || typeof rev.echoSourceId !== 'string' || typeof rev.key !== 'string') continue;
    const s = rev.echoSourceId.trim();
    const k = rev.key.trim();
    if (!s || !k) continue;
    const hasExplicitRevEpoch = rev.epoch !== undefined && rev.epoch !== null && Number.isSafeInteger(Number(rev.epoch)) && Number(rev.epoch) > 0;
    const revNum = hasExplicitRevEpoch ? Number(rev.epoch) : 1;
    recordRetired(s, k, hasExplicitRevEpoch ? revNum : Infinity);
    const rootId = stableHandle('root', `${s}::${k}`);
    rootsById.set(rootId, { id: rootId, revision: hasExplicitRevEpoch ? revNum : 1, state: 'retired', tokens: 0, externalUnbounded: !hasExplicitRevEpoch });
  }

  // Pass 1: register hard-lane roots (revision-aware lifecycle; newer live revision supersedes older retired revision)
  for (let i = 0; i < items.length; i += 1) {
    const item = items[i];
    if (!isHardEvidenceFact(item, { permit })) {
      const text = String(item?.text ?? item?.snippet ?? '');
      const hasSoftCue = INTERROGATIVE_OR_SOFT_CUE_RE.test(text);
      softAdvisory.push({
        index: i,
        id: item?.ptr ?? item?.key ?? item?.id ?? `soft:${i}`,
        closed: false,
        lane: 'soft',
        action: 'advisory',
        reviewCue: hasSoftCue ? 'ambiguous_or_interrogative_text' : 'unannotated_natural_language',
        gap: hasSoftCue ? 'needs_structured_evidence' : 'unverified_prose',
      });
      continue;
    }

    const sourceId = String(item.echoSourceId ?? item.sourceId).trim();
    const epoch = safePositiveEpoch(item);
    const key = extractStructuredKey(item);
    const rootId = resolveCanonicalSourceRootId(item);
    const lifecycle = classifyHardRootState(item, { nowMs, permit });

    // Record retired keys with their own revision only (NEW-01): NEVER propagate a vetoed
    // descendant's higher epoch back onto its `originRootId` (even when `key === originRootId`);
    // instead track exact derived retired epochs separately so explicit grandchild refs stay vetoed.
    if (lifecycle.state === 'retired' || lifecycle.state === 'denied') {
      if (isKeyAliasingOrigin(item, key)) recordDerivedRetiredExact(sourceId, key, epoch);
      else recordRetired(sourceId, key, epoch);
      if (typeof item.ptr === 'string' && item.ptr.trim()) recordRetired(sourceId, item.ptr.trim(), epoch);
    } else if (lifecycle.state === 'live') {
      const prevLive = maxLiveEpochByRoot.get(rootId) ?? 0;
      if (epoch > prevLive) maxLiveEpochByRoot.set(rootId, epoch);
    }

    const existing = rootsById.get(rootId);
    if (existing) {
      // Fold same-source derived summary into the single canonical root (never double-vote!)
      foldedSummaryCount.total += 1;
      foldedSummaryCount.groups.set(rootId, (foldedSummaryCount.groups.get(rootId) || 1) + 1);
      if (existing.externalUnbounded) {
        // External unbounded revocation dominates all revisions
        existing.state = 'retired';
        existing.tokens = 0;
      } else if (epoch > existing.revision) {
        // Strictly newer revision governs the canonical root state (P2-01)
        existing.revision = epoch;
        existing.state = lifecycle.state;
        existing.tokens = lifecycle.state === 'live' ? 1 : 0;
      } else if (epoch === existing.revision) {
        // Same revision: retired/denied strictly dominates live/pending
        const rank = { retired: 4, denied: 3, pending: 2, live: 1 };
        if (rank[lifecycle.state] > rank[existing.state]) {
          existing.state = lifecycle.state;
          existing.tokens = lifecycle.state === 'live' ? 1 : 0;
        }
      }
      // Older revision (epoch < existing.revision) never overwrites newer live root state!
    } else {
      rootsById.set(rootId, {
        id: rootId,
        revision: epoch,
        state: lifecycle.state,
        tokens: lifecycle.state === 'live' ? 1 : 0,
      });
    }

    hardMeta.push({
      index: i,
      item,
      sourceId,
      key,
      rootId,
      epoch,
      lifecycle,
      isDerived: isDerivedCandidate(item),
    });
  }

  // Fixpoint multi-hop revocation closure per sourceId (catches A retired -> B -> C chains, revision-aware)
  let closureChanged = true;
  let guard = 0;
  while (closureChanged && guard < hardMeta.length + 1) {
    closureChanged = false;
    guard += 1;
    for (const meta of hardMeta) {
      if (!isDerivedFromRetiredRoot(meta.item, retiredEpochsBySource, meta.epoch, retiredDerivedEpochsBySource)) continue;
      const aliasing = isKeyAliasingOrigin(meta.item, meta.key);
      if (aliasing) {
        if (!retiredDerivedEpochsBySource.has(meta.sourceId)) retiredDerivedEpochsBySource.set(meta.sourceId, new Map());
        const dm = retiredDerivedEpochsBySource.get(meta.sourceId);
        if (!dm.has(meta.key)) dm.set(meta.key, new Set());
        if (!dm.get(meta.key).has(meta.epoch)) {
          dm.get(meta.key).add(meta.epoch);
          closureChanged = true;
        }
      }
      if (!retiredEpochsBySource.has(meta.sourceId)) retiredEpochsBySource.set(meta.sourceId, new Map());
      const retiredMap = retiredEpochsBySource.get(meta.sourceId);
      const closureIds = aliasing ? [meta.item?.ptr] : [meta.key, meta.item?.ptr];
      for (const idCandidate of closureIds) {
        if (typeof idCandidate === 'string' && idCandidate.trim()) {
          const clean = idCandidate.trim();
          const prev = retiredMap.get(clean);
          if (prev === undefined || meta.epoch > prev) {
            retiredMap.set(clean, meta.epoch);
            closureChanged = true;
          }
        }
      }
    }
  }

  // Deterministic primary-evidence selection per canonical root (P2-01):
  // highest epoch wins; at equal epoch, authoritative non-derived original beats derived summary.
  const primaryIndexByRoot = new Map();
  for (const meta of hardMeta) {
    if (meta.lifecycle.state === 'retired' || meta.lifecycle.state === 'denied') continue;
    const root = rootsById.get(meta.rootId);
    if (root?.externalUnbounded) continue;
    if (isDerivedFromRetiredRoot(meta.item, retiredEpochsBySource, meta.epoch, retiredDerivedEpochsBySource)) continue;
    const curIdx = primaryIndexByRoot.get(meta.rootId);
    if (curIdx === undefined) {
      primaryIndexByRoot.set(meta.rootId, meta.index);
    } else {
      const cur = hardMeta.find((m) => m.index === curIdx);
      const betterEpoch = meta.epoch > cur.epoch;
      const betterAuthority = meta.epoch === cur.epoch && cur.isDerived && !meta.isDerived;
      if (betterEpoch || betterAuthority) {
        primaryIndexByRoot.set(meta.rootId, meta.index);
      }
    }
  }

  // Pass 2: build claims for hard-lane items, checking revision-aware ancestor/root revocation within same source
  for (const meta of hardMeta) {
    const root = rootsById.get(meta.rootId);
    const parentRevoked = isDerivedFromRetiredRoot(meta.item, retiredEpochsBySource, meta.epoch, retiredDerivedEpochsBySource);
    const isSupersededOlderEpoch = Boolean(root && !root.externalUnbounded && meta.epoch < root.revision && (meta.lifecycle.state === 'retired' || meta.lifecycle.state === 'denied'));
    const claimId = stableHandle('claim', `${meta.sourceId}::${meta.index}::${meta.key}`);
    const ref = { id: meta.rootId, revision: root.revision };

    const isItemRevoked = Boolean(
      meta.lifecycle.state === 'retired' ||
      meta.lifecycle.state === 'denied' ||
      parentRevoked ||
      root.externalUnbounded ||
      isSupersededOlderEpoch
    );
    let negRef = null;
    if (isItemRevoked) {
      const vetoRootId = stableHandle('veto', `${meta.sourceId}::${meta.rootId}::${meta.index}`);
      if (!rootsById.has(vetoRootId)) {
        rootsById.set(vetoRootId, { id: vetoRootId, revision: root.revision, state: 'live', tokens: 1 });
      }
      negRef = { id: vetoRootId, revision: rootsById.get(vetoRootId).revision };
    }

    claims.push({
      id: claimId,
      closed: true,
      positive: [[ref]],
      negative: negRef ? [[negRef]] : [],
    });

    const primaryIdx = primaryIndexByRoot.get(meta.rootId);
    meta.claimId = claimId;
    meta.parentRevoked = parentRevoked;
    meta.isItemRevoked = isItemRevoked;
    meta.foldedDuplicate = !isItemRevoked && primaryIdx !== undefined && meta.index !== primaryIdx;
  }

  // Soft-lane claims are ALWAYS explicitly `closed: false` so they can never be refuted/retired.
  for (const adv of softAdvisory) {
    const softRootId = stableHandle('sroot', `${adv.id}`);
    if (!rootsById.has(softRootId)) {
      rootsById.set(softRootId, { id: softRootId, revision: 1, state: 'pending', tokens: 1 });
    }
    claims.push({
      id: stableHandle('sclaim', `${adv.index}::${adv.id}`),
      closed: false,
      positive: [[{ id: softRootId, revision: 1 }]],
      negative: [],
    });
  }

  return {
    book: {
      roots: Array.from(rootsById.values()),
      claims,
    },
    hardMeta,
    softAdvisory,
    foldedSummaries: foldedSummaryCount.total,
    foldedRootCount: foldedSummaryCount.groups.size,
  };
}

function runWithTimeout(fn, timeoutMs) {
  return new Promise((resolve, reject) => {
    let settled = false;
    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      reject(Object.assign(new Error(`echo-decision timed out after ${timeoutMs}ms`), { code: 'DECISION_TIMEOUT' }));
    }, timeoutMs);
    Promise.resolve()
      .then(fn)
      .then((val) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        resolve(val);
      })
      .catch((err) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        reject(err);
      });
  });
}

/**
 * Mandatory synchronous permission & structured-revocation filter (P1-02).
 * ALWAYS runs before and independently of optional native decision evaluation so timeout,
 * REBUILD_REQUIRED, invalid snapshot, or open circuit NEVER resurrect revoked/denied evidence.
 * Only unannotated soft-lane evidence (that passes caller `permit`) fails open.
 */
export function enforceMandatoryExclusions(candidates, { nowMs = Date.now(), permit, knownRevokedRoots = [] } = {}) {
  const items = Array.isArray(candidates) ? candidates : [];
  const vetoIndices = new Set();
  const vetoed = [];
  const retiredEpochsBySource = new Map();
  const retiredDerivedEpochsBySource = new Map();

  for (const rev of knownRevokedRoots || []) {
    if (!rev || typeof rev.echoSourceId !== 'string' || typeof rev.key !== 'string') continue;
    const s = rev.echoSourceId.trim();
    const k = rev.key.trim();
    if (!s || !k) continue;
    if (!retiredEpochsBySource.has(s)) retiredEpochsBySource.set(s, new Map());
    const hasRevEpoch = rev.epoch !== undefined && rev.epoch !== null && Number.isSafeInteger(Number(rev.epoch)) && Number(rev.epoch) > 0;
    const val = hasRevEpoch ? Number(rev.epoch) : Infinity;
    const prev = retiredEpochsBySource.get(s).get(k);
    if (prev === undefined || val > prev) retiredEpochsBySource.get(s).set(k, val);
  }

  const recordRetiredKeys = (item, fallbackEpoch = Infinity) => {
    const s = String(item?.echoSourceId ?? item?.sourceId ?? '').trim();
    if (!s) return;
    const ep = safePositiveEpoch(item) ?? fallbackEpoch;
    if (!retiredEpochsBySource.has(s)) retiredEpochsBySource.set(s, new Map());
    const m = retiredEpochsBySource.get(s);
    // Track exact derived retired epoch separately so grandchild refs stay vetoed without raising primary max.
    const itemKey = extractStructuredKey(item);
    if (isKeyAliasingOrigin(item, itemKey) && Number.isSafeInteger(ep) && ep > 0) {
      if (!retiredDerivedEpochsBySource.has(s)) retiredDerivedEpochsBySource.set(s, new Map());
      const dm = retiredDerivedEpochsBySource.get(s);
      if (!dm.has(itemKey)) dm.set(itemKey, new Set());
      dm.get(itemKey).add(ep);
    }
    const retiredIds = isKeyAliasingOrigin(item, itemKey) ? [item.ptr] : [itemKey, item.ptr];
    for (const k of retiredIds) {
      if (typeof k === 'string' && k.trim()) {
        const clean = k.trim();
        const prev = m.get(clean);
        if (prev === undefined || ep > prev) m.set(clean, ep);
      }
    }
  };

  for (let i = 0; i < items.length; i += 1) {
    const item = items[i];
    if (!item || typeof item !== 'object') continue;
    if (typeof permit === 'function') {
      let allowed = false;
      try { allowed = permit(item) === true; } catch { allowed = false; }
      if (!allowed) {
        vetoIndices.add(i);
        vetoed.push({ index: i, id: item.ptr ?? item.key ?? `idx:${i}`, reason: 'permit_denied', lane: isHardEvidenceFact(item, { permit }) ? 'hard' : 'soft' });
        // P1-02: Record denied/revoked root BEFORE continuing so derived summaries are also vetoed!
        if (isHardEvidenceFact(item, { permit })) recordRetiredKeys(item, safePositiveEpoch(item) ?? Infinity);
        continue;
      }
    }
    if (item.accessDenied === true || item.readable === false || item.private === true) {
      vetoIndices.add(i);
      vetoed.push({ index: i, id: item.ptr ?? item.key ?? `idx:${i}`, reason: 'access_denied', lane: isHardEvidenceFact(item) ? 'hard' : 'soft' });
      // P1-02: Record access-denied structured root BEFORE continuing!
      if (isHardEvidenceFact(item)) recordRetiredKeys(item, safePositiveEpoch(item) ?? Infinity);
      continue;
    }
    if (isHardEvidenceFact(item, { permit })) {
      const life = classifyHardRootState(item, { nowMs, permit });
      if (life.state === 'retired' || life.state === 'denied') {
        vetoIndices.add(i);
        vetoed.push({ index: i, id: item.ptr ?? extractStructuredKey(item) ?? `idx:${i}`, reason: life.reason, lane: 'hard' });
        recordRetiredKeys(item);
      }
    }
  }

  // Fixpoint transitive revocation closure for hard-lane chains even under degraded evaluation
  let changed = true;
  let guard = 0;
  while (changed && guard < items.length + 1) {
    changed = false;
    guard += 1;
    for (let i = 0; i < items.length; i += 1) {
      if (vetoIndices.has(i)) continue;
      const item = items[i];
      if (!isHardEvidenceFact(item, { permit })) continue;
      if (!isDerivedFromRetiredRoot(item, retiredEpochsBySource, null, retiredDerivedEpochsBySource)) continue;
      vetoIndices.add(i);
      vetoed.push({ index: i, id: item.ptr ?? extractStructuredKey(item) ?? `idx:${i}`, reason: 'ancestor_revoked', lane: 'hard' });
      recordRetiredKeys(item);
      changed = true;
    }
  }

  return {
    items: items.filter((_, idx) => !vetoIndices.has(idx)),
    vetoIndices,
    vetoed,
  };
}

/**
 * Create an Online Zero-False-Reject `echo-decision` Gate with circuit-breaker & mode switch.
 */
export function createDecisionGate(config = {}) {
  const mode = normalizeDecisionGateMode(config?.mode, 'off');
  const erb1Enabled = config?.erb1Enabled === true; // strictly default OFF
  const timeoutMs = Number.isSafeInteger(config?.timeoutMs) && config.timeoutMs >= 1 && config.timeoutMs <= 30_000
    ? config.timeoutMs
    : 500;
  const failureThreshold = Number.isSafeInteger(config?.failureThreshold) && config.failureThreshold >= 1
    ? config.failureThreshold
    : 3;
  const cooldownMs = Number.isSafeInteger(config?.cooldownMs) && config.cooldownMs >= 10
    ? config.cooldownMs
    : 30_000;
  const nowFn = typeof config?.nowFn === 'function' ? config.nowFn : () => Date.now();
  const kernelEvaluate = typeof config?.kernelEvaluate === 'function' ? config.kernelEvaluate : null;

  let consecutiveFailures = 0;
  let openUntilMs = 0;
  let lastErrorCode = null;
  let totalEvaluations = 0;
  let totalVetoed = 0;
  let totalFallbacks = 0;
  let totalAdvisory = 0;

  function isCircuitOpen(now) {
    return openUntilMs > now;
  }

  function recordFailure(code, now) {
    consecutiveFailures += 1;
    totalFallbacks += 1;
    lastErrorCode = String(code || 'DECISION_ERROR');
    if (code === 'REBUILD_REQUIRED' || consecutiveFailures >= failureThreshold) {
      openUntilMs = now + cooldownMs;
    }
  }

  function recordSuccess() {
    consecutiveFailures = 0;
    openUntilMs = 0;
    lastErrorCode = null;
  }

  function stats() {
    return {
      mode,
      erb1Enabled,
      circuitOpen: isCircuitOpen(nowFn()),
      consecutiveFailures,
      lastErrorCode,
      totalEvaluations,
      totalVetoed,
      totalAdvisory,
      totalFallbacks,
    };
  }

  async function apply(candidates, context = {}) {
    const items = Array.isArray(candidates) ? candidates : [];
    const now = nowFn();

    if (mode === 'off' || items.length === 0) {
      return {
        items,
        vetoed: [],
        advisory: [],
        foldedDuplicatesDropped: 0,
        diagnostics: {
          mode,
          erb1Enabled,
          applied: false,
          degraded: false,
          fallback: null,
          reason: mode === 'off' ? 'mode_off' : 'empty_candidates',
        },
      };
    }

    if (isCircuitOpen(now)) {
      totalFallbacks += 1;
      // P1-02: Even when the circuit is open, NEVER fail open on mandatory revocations or denied permits!
      const mandatory = mode === 'live-guarded'
        ? enforceMandatoryExclusions(items, { nowMs: context.nowMs ?? now, permit: context.permit, knownRevokedRoots: context.knownRevokedRoots })
        : { items, vetoed: [] };
      totalVetoed += mandatory.vetoed.length;
      return {
        items: mandatory.items,
        vetoed: mandatory.vetoed,
        advisory: [],
        foldedDuplicatesDropped: 0,
        diagnostics: {
          mode,
          erb1Enabled,
          applied: mode === 'live-guarded' && mandatory.vetoed.length > 0,
          mandatoryExclusionsApplied: mode === 'live-guarded',
          degraded: true,
          fallback: 'mandatory-filter-only',
          reason: 'CIRCUIT_OPEN',
          lastErrorCode,
        },
      };
    }

    totalEvaluations += 1;
    try {
      const built = buildGuardedBookFromCandidates(items, {
        nowMs: context.nowMs ?? now,
        permit: context.permit,
        knownRevokedRoots: context.knownRevokedRoots,
      });

      // Optional native kernel impact verification (bounded by timeoutMs; falls back cleanly on error/REBUILD_REQUIRED).
      // Role: `kernelEvaluate` verifies the sealed Book snapshot integrity against the native Rust
      // `echo-decision` kernel; pure JS `evaluateDecisionBook` drives deterministic local claim evaluation
      // with identical semantics so in-process recalls stay <1ms without spawning per-request subprocesses.
      let kernelReport = null;
      if (kernelEvaluate) {
        kernelReport = await runWithTimeout(
          () => kernelEvaluate({ op: 'impact', book: built.book, stamp: context.stamp ?? null }),
          timeoutMs,
        );
        if (!kernelReport || kernelReport.ok === false) {
          const code = kernelReport?.error || 'REBUILD_REQUIRED';
          throw Object.assign(new Error(`echo-decision kernel returned ${code}`), { code });
        }
      }

      const evalResult = evaluateDecisionBook(built.book);
      const vetoIndices = new Set();
      const vetoed = [];
      const foldedDropIndices = new Set();

      // If caller supplies an explicit host `permit`, honor explicit denial on soft-lane items too
      // (unannotated prose passing permit stays strictly Fail-Open).
      if (typeof context.permit === 'function') {
        for (const adv of built.softAdvisory) {
          const softItem = items[adv.index];
          let allowed = false;
          try { allowed = context.permit(softItem) === true; } catch { allowed = false; }
          if (!allowed) {
            vetoIndices.add(adv.index);
            vetoed.push({
              index: adv.index,
              id: adv.id,
              rootId: null,
              claimState: 'unknown',
              rootState: 'denied',
              reason: 'permit_denied',
              lane: 'soft',
              closed: false,
            });
          }
        }
      }

      for (const meta of built.hardMeta) {
        const state = evalResult.states.get(meta.claimId);
        const root = evalResult.roots.get(meta.rootId);
        const isVeto = (
          state === 'refuted' ||
          meta.isItemRevoked === true ||
          meta.parentRevoked === true
        );
        if (isVeto) {
          vetoIndices.add(meta.index);
          vetoed.push({
            index: meta.index,
            id: meta.item?.ptr ?? meta.key,
            rootId: meta.rootId,
            claimState: state,
            rootState: root?.state ?? null,
            reason: meta.parentRevoked ? 'ancestor_revoked' : meta.lifecycle.reason,
            lane: 'hard',
            closed: true,
          });
        } else if (meta.foldedDuplicate) {
          // Fold same-source derived summary duplicate so one root gets one vote
          foldedDropIndices.add(meta.index);
        }
      }

      const advisory = built.softAdvisory;
      totalVetoed += vetoed.length;
      totalAdvisory += advisory.length;
      recordSuccess();

      const applied = mode === 'live-guarded';
      const filteredItems = applied
        ? items.filter((_, idx) => !vetoIndices.has(idx) && !foldedDropIndices.has(idx))
        : items;

      return {
        items: filteredItems,
        vetoed,
        advisory,
        foldedDuplicatesDropped: applied ? foldedDropIndices.size : 0,
        diagnostics: {
          mode,
          erb1Enabled,
          applied,
          degraded: false,
          fallback: null,
          hardCount: built.hardMeta.length,
          softCount: advisory.length,
          vetoedCount: vetoed.length,
          foldedSummaries: built.foldedSummaries,
          foldedRootCount: built.foldedRootCount,
          kernelVerified: Boolean(kernelReport),
        },
      };
    } catch (err) {
      const code = err?.code || 'INVALID_SNAPSHOT';
      recordFailure(code, now);
      // P1-02: Even on timeout / REBUILD_REQUIRED / INVALID_SNAPSHOT, mandatory revocation & permit
      // exclusions are strictly enforced in live-guarded mode (only advisory evidence fails open).
      const mandatory = mode === 'live-guarded'
        ? enforceMandatoryExclusions(items, { nowMs: context.nowMs ?? now, permit: context.permit, knownRevokedRoots: context.knownRevokedRoots })
        : { items, vetoed: [] };
      totalVetoed += mandatory.vetoed.length;
      return {
        items: mandatory.items,
        vetoed: mandatory.vetoed,
        advisory: [],
        foldedDuplicatesDropped: 0,
        diagnostics: {
          mode,
          erb1Enabled,
          applied: mode === 'live-guarded' && mandatory.vetoed.length > 0,
          mandatoryExclusionsApplied: mode === 'live-guarded',
          degraded: true,
          fallback: 'mandatory-filter-only',
          reason: code,
        },
      };
    }
  }

  return {
    mode,
    erb1Enabled,
    apply,
    stats,
    resetBreaker() {
      recordSuccess();
    },
  };
}
