// AgentSoul 4.5.2 pure leaf module: Durability Lattice Partial Order + 1-Hop Derived Handle Registry.
// Implements Theorem 7 (scoped partial overlay without permanently retiring stable constraints)
// and Theorem 8 (data-permission orthogonality + source-bound 1-hop cascading invalidation).
// Zero internal dependencies (node:crypto only).

import { createHash } from 'node:crypto';

export const DURABILITY_LEVELS = Object.freeze(['temporary', 'stable']);

const VALID_DURABILITY_SET = new Set(DURABILITY_LEVELS);
const VALID_DURABILITY_ACTIONS = new Set(['assert', 'overlay_partly', 'supersede', 'withdraw', 'correct']);
const RETIRING_ACTIONS = new Set(['supersede', 'withdraw', 'correct']);

function sha256RawBytes(text) {
  return createHash('sha256').update(String(text), 'utf8').digest('hex');
}

function deepFreeze(value, seen = new WeakSet()) {
  if (value === null || typeof value !== 'object') return value;
  if (seen.has(value)) return value;
  seen.add(value);
  if (Array.isArray(value)) {
    for (let i = 0; i < value.length; i += 1) {
      deepFreeze(value[i], seen);
    }
  } else {
    for (const k of Object.keys(value)) {
      deepFreeze(value[k], seen);
    }
  }
  return Object.freeze(value);
}

function freezeResult(obj) {
  const out = structuredClone(obj);
  Object.defineProperty(out, 'grantsPermission', {
    value: false,
    writable: false,
    enumerable: true,
    configurable: false,
  });
  return deepFreeze(out);
}

function normalizeId(value) {
  if (typeof value !== 'string') return '';
  return value.trim();
}

function cloneValidatedValue(rawValue) {
  if (typeof rawValue === 'function' || typeof rawValue === 'symbol') {
    return { ok: false, value: null };
  }
  try {
    return { ok: true, value: structuredClone(rawValue) };
  } catch {
    return { ok: false, value: null };
  }
}

/**
 * Theorem 7: Durability Lattice Partial Order (temporary < stable) + Scoped Partial Overlay.
 *   - Normalizes all record IDs (and target/targets/topic/coexistsWith refs) via .trim()
 *   - Rejects illegal combinations: stable + overlay_partly, temporary + assert
 *   - Rejects stable rules with finite/non-null end
 *   - Rejects temporary rules without a valid finite half-open window [start, end)
 *   - Rejects non-string or blank elements in targets[]
 *   - Rejects overlay_partly targeting a missing, cross-topic, or non-stable-assert rule
 *   - Rejects function/symbol/non-structuredClone-able values with frozen status 'invalid_value'
 *   - Rejects cross-topic, plural-target, and correct-action retirement of stable or overlay_partly rules
 *   - Deterministic exact-slice-first base selection with no silent wildcard shadowing
 *   - Returns deeply frozen results with non-writable grantsPermission: false
 */
export function resolveDurabilityOverlay(records, opts = {}) {
  const safeOpts = opts && typeof opts === 'object' ? opts : null;
  if (!safeOpts) {
    return freezeResult({ status: 'denied', value: null, ruleId: null, overlaysApplied: [] });
  }
  const { topic, at, slice = 'default' } = safeOpts;
  const cleanTopic = normalizeId(topic);
  if (!cleanTopic || !Number.isSafeInteger(at) || typeof slice !== 'string') {
    return freezeResult({ status: 'denied', value: null, ruleId: null, overlaysApplied: [] });
  }
  if (!Array.isArray(records)) {
    return freezeResult({ status: 'invalid', value: null, ruleId: null, overlaysApplied: [] });
  }

  // Validate ALL records globally first (prevents cross-topic attacks and ID whitespace spoofing).
  const allById = new Map();
  for (const r of records) {
    if (!r || typeof r !== 'object') {
      return freezeResult({ status: 'invalid', value: null, ruleId: null, overlaysApplied: [] });
    }
    const id = normalizeId(r.id);
    if (!id || allById.has(id)) {
      return freezeResult({ status: 'invalid', value: null, ruleId: null, overlaysApplied: [] });
    }
    const durability = r.durability;
    const action = r.action;
    if (!VALID_DURABILITY_SET.has(durability) || !VALID_DURABILITY_ACTIONS.has(action)) {
      return freezeResult({ status: 'invalid', value: null, ruleId: null, overlaysApplied: [] });
    }
    if ((durability === 'stable' && action === 'overlay_partly')
      || (durability === 'temporary' && action === 'assert')) {
      return freezeResult({
        status: 'invalid_durability_action',
        value: null,
        ruleId: null,
        overlaysApplied: [],
        violatingRuleId: id,
      });
    }
    const start = r.start;
    const end = r.end;
    if (durability === 'stable') {
      if (end !== null && end !== undefined) {
        return freezeResult({
          status: 'invalid_stable_expiry',
          value: null,
          ruleId: null,
          overlaysApplied: [],
          violatingRuleId: id,
        });
      }
    } else if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || end <= start) {
      return freezeResult({
        status: 'invalid_temp_window',
        value: null,
        ruleId: null,
        overlaysApplied: [],
        violatingRuleId: id,
      });
    }

    const cloned = cloneValidatedValue(r.value);
    if (!cloned.ok) {
      return freezeResult({
        status: 'invalid_value',
        value: null,
        ruleId: null,
        overlaysApplied: [],
        violatingRuleId: id,
      });
    }

    const rawTargets = r.targets;
    let normTargets = [];
    if (rawTargets !== undefined && rawTargets !== null) {
      if (!Array.isArray(rawTargets)) {
        return freezeResult({
          status: 'invalid_retire_target',
          value: null,
          ruleId: null,
          overlaysApplied: [],
          violatingRuleId: id,
        });
      }
      normTargets = new Array(rawTargets.length);
      for (let i = 0; i < rawTargets.length; i += 1) {
        if (!(i in rawTargets)) {
          return freezeResult({
            status: 'invalid_retire_target',
            value: null,
            ruleId: null,
            overlaysApplied: [],
            violatingRuleId: id,
          });
        }
        const entry = rawTargets[i];
        if (typeof entry !== 'string' || !entry.trim()) {
          return freezeResult({
            status: 'invalid_retire_target',
            value: null,
            ruleId: null,
            overlaysApplied: [],
            violatingRuleId: id,
          });
        }
        normTargets[i] = entry.trim();
      }
    }

    const rawTarget = r.target;
    let normTarget = null;
    if (rawTarget !== undefined && rawTarget !== null) {
      if (typeof rawTarget !== 'string' || !rawTarget.trim()) {
        return freezeResult({
          status: action === 'overlay_partly' ? 'invalid_overlay_target' : 'invalid_retire_target',
          value: null,
          ruleId: null,
          overlaysApplied: [],
          violatingRuleId: id,
        });
      }
      normTarget = rawTarget.trim();
    }

    allById.set(id, {
      id,
      topic: normalizeId(r.topic),
      durability,
      action,
      target: normTarget,
      targets: normTargets,
      slice: r.slice,
      start,
      end,
      coexistsWith: r.coexistsWith,
      value: cloned.value,
    });
  }

  // Validate ALL overlay_partly and retiring mutations globally across ALL topics.
  for (const r of allById.values()) {
    if (r.action === 'overlay_partly') {
      const tgt = r.target ? allById.get(r.target) : null;
      if (!tgt || tgt.durability !== 'stable' || tgt.action !== 'assert' || tgt.topic !== r.topic) {
        return freezeResult({
          status: 'invalid_overlay_target',
          value: null,
          ruleId: null,
          overlaysApplied: [],
          violatingRuleId: r.id,
        });
      }
      if (typeof r.slice !== 'string' || !r.slice.trim()) {
        return freezeResult({
          status: 'invalid_overlay_slice',
          value: null,
          ruleId: null,
          overlaysApplied: [],
          violatingRuleId: r.id,
        });
      }
      continue;
    }

    if (RETIRING_ACTIONS.has(r.action)) {
      const targetIds = [
        ...(r.target ? [r.target] : []),
        ...r.targets,
      ];
      if (targetIds.length === 0) {
        return freezeResult({
          status: 'invalid_retire_target',
          value: null,
          ruleId: null,
          overlaysApplied: [],
          violatingRuleId: r.id,
        });
      }
      for (const tid of targetIds) {
        const tgt = allById.get(tid);
        if (!tgt) {
          return freezeResult({
            status: 'invalid_retire_target',
            value: null,
            ruleId: null,
            overlaysApplied: [],
            violatingRuleId: r.id,
          });
        }
        if (r.durability === 'temporary' && tgt.durability === 'stable') {
          return freezeResult({
            status: 'rejected_durability_violation',
            value: null,
            ruleId: null,
            overlaysApplied: [],
            violatingRuleId: r.id,
          });
        }
        if (r.durability === 'temporary' && tgt.action === 'overlay_partly') {
          return freezeResult({
            status: 'rejected_overlay_retirement',
            value: null,
            ruleId: null,
            overlaysApplied: [],
            violatingRuleId: r.id,
          });
        }
        if (r.durability === 'stable' && tgt.durability === 'stable') {
          return freezeResult({
            status: 'rejected_unhandled_stable_retirement',
            value: null,
            ruleId: null,
            overlaysApplied: [],
            violatingRuleId: r.id,
          });
        }
      }
    }
  }

  const scoped = [...allById.values()].filter((r) => r.topic === cleanTopic);
  const stables = scoped.filter((r) => r.durability === 'stable' && r.action === 'assert');
  if (stables.length === 0) {
    return freezeResult({ status: 'unavailable', value: null, ruleId: null, overlaysApplied: [] });
  }

  // Require valid symmetric coexistence declarations (no self-ref, no non-string/missing/cross-topic ref).
  if (stables.length > 1) {
    const stableIds = new Set(stables.map((s) => s.id));
    const normalizedCo = new Map();
    for (const s of stables) {
      const rawList = Array.isArray(s.coexistsWith) ? s.coexistsWith : [];
      const coSet = new Set();
      for (const entry of rawList) {
        if (typeof entry !== 'string' || !entry.trim()) {
          return freezeResult({ status: 'conflict_invalid_coexistence', value: null, ruleId: null, overlaysApplied: [] });
        }
        const cid = entry.trim();
        if (cid === s.id || !stableIds.has(cid)) {
          return freezeResult({ status: 'conflict_invalid_coexistence', value: null, ruleId: null, overlaysApplied: [] });
        }
        coSet.add(cid);
      }
      normalizedCo.set(s.id, coSet);
    }
    for (let i = 0; i < stables.length; i += 1) {
      const co = normalizedCo.get(stables[i].id);
      for (let j = i + 1; j < stables.length; j += 1) {
        const coOther = normalizedCo.get(stables[j].id);
        if (!co.has(stables[j].id) || !coOther.has(stables[i].id)) {
          return freezeResult({ status: 'conflict_undeclared_coexistence', value: null, ruleId: null, overlaysApplied: [] });
        }
      }
    }
  }

  // Deterministic exact-slice-first base selection (no silent fallback or wildcard shadowing).
  const exactStables = stables.filter((r) => r.slice === slice);
  const wildcardStables = stables.filter((r) => r.slice === undefined || r.slice === null || r.slice === '');
  let baseStable = null;
  if (exactStables.length === 1) {
    baseStable = exactStables[0];
  } else if (exactStables.length > 1) {
    return freezeResult({ status: 'conflict_ambiguous_stable', value: null, ruleId: null, overlaysApplied: [] });
  } else if (wildcardStables.length === 1) {
    baseStable = wildcardStables[0];
  } else if (wildcardStables.length > 1) {
    return freezeResult({ status: 'conflict_ambiguous_stable', value: null, ruleId: null, overlaysApplied: [] });
  } else {
    return freezeResult({ status: 'unavailable', value: null, ruleId: null, overlaysApplied: [] });
  }

  // Collect overlays strictly scoped to this baseStable and slice within half-open [start, end).
  const activeOverlays = scoped.filter((r) =>
    r.durability === 'temporary'
    && r.action === 'overlay_partly'
    && r.target === baseStable.id
    && r.slice === slice
    && at >= r.start
    && at < r.end,
  );
  if (activeOverlays.length > 1) {
    return freezeResult({
      status: 'conflict_overlapping_overlay',
      value: null,
      ruleId: baseStable.id,
      overlaysApplied: [],
    });
  }
  if (activeOverlays.length === 1) {
    const ov = activeOverlays[0];
    return freezeResult({
      status: 'active_overlay',
      value: ov.value,
      ruleId: ov.id,
      baseStableId: baseStable.id,
      overlaysApplied: [ov.id],
    });
  }
  return freezeResult({
    status: 'active_stable',
    value: baseStable.value,
    ruleId: baseStable.id,
    baseStableId: baseStable.id,
    overlaysApplied: [],
  });
}

/**
 * Theorem 8: Source-bound 1-Hop Derived Handle Registry.
 *   - Normalizes sourceId via .trim() consistently across putSource/withdrawSource/derive/read
 *   - Byte-exact SHA-256 (CRLF != LF)
 *   - Monotone rev + irreversible withdrawn state (zero same-rev resurrection)
 *   - Records issuedAt on each handle; read() with now < issuedAt returns frozen 'not_yet_valid' WITHOUT deleting handle
 *   - Wrong scope or invalid `now` rejects WITHOUT deleting the legitimate handle (DoS-safe)
 *   - Strictly rejects 2-hop derivation and fails closed on missing opts or throwing transform
 *   - Optional test-only tamper injector passed via callback, never exposed on the returned registry
 *   - All returned objects are deeply frozen with non-writable, non-configurable grantsPermission: false
 */
export function createDerivedHandleRegistry(opts = {}) {
  const safeInit = opts && typeof opts === 'object' ? opts : {};
  const { bindTestTamper = null } = safeInit;
  const sources = new Map();
  const handles = new Map();
  let seq = 0;

  function putSource(sourceId, body, meta = {}) {
    const cleanId = normalizeId(sourceId);
    const { rev, withdrawn = false } = meta && typeof meta === 'object' ? meta : {};
    if (!cleanId || typeof body !== 'string' || !Number.isSafeInteger(rev) || rev < 1) {
      throw new Error('INVALID_SOURCE');
    }
    const existing = sources.get(cleanId);
    if (existing) {
      if (existing.withdrawn) {
        throw new Error('SOURCE_ALREADY_WITHDRAWN');
      }
      if (rev <= existing.rev) {
        throw new Error('SOURCE_REV_NOT_MONOTONE');
      }
    }
    sources.set(cleanId, {
      sourceId: cleanId,
      body,
      rev,
      digest: sha256RawBytes(body),
      withdrawn: withdrawn === true,
    });
  }

  function withdrawSource(sourceId) {
    const cleanId = normalizeId(sourceId);
    const src = sources.get(cleanId);
    if (!src) throw new Error('SOURCE_NOT_FOUND');
    if (src.withdrawn) return;
    sources.set(cleanId, { ...src, withdrawn: true, rev: src.rev + 1 });
  }

  if (typeof bindTestTamper === 'function') {
    bindTestTamper((sourceId, newBody) => {
      const cleanId = normalizeId(sourceId);
      const src = sources.get(cleanId);
      if (!src) throw new Error('SOURCE_NOT_FOUND');
      src.body = String(newBody);
    });
  }

  function derive(deriveOpts = {}) {
    if (!deriveOpts || typeof deriveOpts !== 'object') {
      return freezeResult({ status: 'denied', handleId: null });
    }
    const { fromSourceId = null, fromHandleId = null, targetScope, now, until, transform } = deriveOpts;
    if (fromHandleId !== null && fromHandleId !== undefined) {
      if (typeof fromHandleId === 'string' && fromHandleId.trim()) {
        return freezeResult({ status: 'rejected_second_hop', handleId: null });
      }
      return freezeResult({ status: 'denied', handleId: null });
    }
    const cleanSourceId = normalizeId(fromSourceId);
    if (
      !cleanSourceId || !sources.has(cleanSourceId)
      || typeof targetScope !== 'string' || !targetScope.trim()
      || !Number.isSafeInteger(now) || !Number.isSafeInteger(until) || until <= now
    ) {
      return freezeResult({ status: 'denied', handleId: null });
    }
    const src = sources.get(cleanSourceId);
    if (src.withdrawn) return freezeResult({ status: 'source_withdrawn', handleId: null });

    let derivedText = src.body;
    if (transform !== undefined) {
      if (typeof transform !== 'function') {
        return freezeResult({ status: 'invalid_transform', handleId: null });
      }
      try {
        const res = transform(src.body);
        if (typeof res !== 'string') {
          return freezeResult({ status: 'invalid_transform_output', handleId: null });
        }
        derivedText = res;
      } catch {
        return freezeResult({ status: 'transform_error', handleId: null });
      }
    }

    seq += 1;
    const handleId = `dh_${seq}_${src.rev}`;
    handles.set(handleId, {
      handleId,
      sourceId: src.sourceId,
      boundRev: src.rev,
      boundDigest: src.digest,
      targetScope,
      issuedAt: now,
      until,
      depth: 1,
      derivedText,
    });
    return freezeResult({ status: 'issued', handleId, depth: 1 });
  }

  function read(handleId, readOpts = {}) {
    if (typeof handleId !== 'string' || !readOpts || typeof readOpts !== 'object') {
      return freezeResult({ status: 'denied', text: '' });
    }
    const { targetScope, now } = readOpts;
    if (typeof targetScope !== 'string' || !targetScope.trim() || !Number.isSafeInteger(now)) {
      return freezeResult({ status: 'denied', text: '' });
    }
    if (!handles.has(handleId)) {
      return freezeResult({ status: 'invalidated', text: '' });
    }
    const h = handles.get(handleId);
    // Do NOT delete the handle on wrong targetScope probe (prevents DoS invalidation).
    if (h.targetScope !== targetScope) {
      return freezeResult({ status: 'wrong_scope', text: '' });
    }
    // Do NOT delete the handle on time rollback probe (prevents clock-rollback DoS).
    if (now < h.issuedAt) {
      return freezeResult({ status: 'not_yet_valid', text: '' });
    }
    if (now >= h.until) {
      handles.delete(handleId);
      return freezeResult({ status: 'expired', text: '' });
    }
    const src = sources.get(h.sourceId);
    if (!src || src.withdrawn || src.rev !== h.boundRev || sha256RawBytes(src.body) !== h.boundDigest) {
      handles.delete(handleId);
      return freezeResult({
        status: !src ? 'source_missing' : src.withdrawn ? 'source_withdrawn' : src.rev !== h.boundRev ? 'source_superseded' : 'source_hash_drift',
        text: '',
      });
    }
    return freezeResult({
      status: 'ok',
      text: h.derivedText,
      sourceId: h.sourceId,
      boundRev: h.boundRev,
      boundDigest: h.boundDigest,
    });
  }

  function diagnoseTransportSignal(signal) {
    return freezeResult({
      signal: String(signal ?? 'unknown'),
      automaticRetry: false,
      reissueDerivedHandle: false,
    });
  }

  return Object.freeze({ putSource, withdrawSource, derive, read, diagnoseTransportSignal });
}
