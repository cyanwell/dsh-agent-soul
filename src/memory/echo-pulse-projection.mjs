// ECHO-Pulse Bounded Projection Operator P_{kappa, B} (AgentSoul 4.5.2).
// Pure zero-dependency leaf module: imports ONLY node:crypto.
// Enforces lossless node/edge bipartition, permutation-invariant slot & multiedge ordering,
// privacy-safe permission_denied redaction, and 20 strict Fail-Closed checks across GATE_00..GATE_12.

import { createHash } from 'node:crypto';

export const MAX_VISIBLE_NODES = 32;
export const MAX_QUADRANT_SLOTS = 8;

export const QUADRANTS = Object.freeze([
  'Q0_DIRECT_ANCHORS',
  'Q1_RELATIONAL_SUPPORT',
  'Q2_BITEMPORAL_EVOLUTION',
  'Q3_PULSE_FRONTIER',
]);

export const EPISTEMIC_STATES = Object.freeze(new Set([
  'active',
  'relational_support',
  'historical',
  'conflict',
  'gated_pending',
]));

export const OFF_SCREEN_REASONS = Object.freeze(new Set([
  'budget_cut',
  'slot_cap',
  'temporal_hidden',
  'permission_denied',
  'unverified_pending',
  'spillover_review',
  'spillover_other_proof',
]));

export const EDGE_FAMILIES = Object.freeze({
  supports: 'pos',
  inherits: 'pos',
  propagates: 'pos',
  requires: 'pos',
  corrects: 'evo',
  supersedes: 'evo',
  withdraws: 'evo',
  contradicts: 'conflict',
});

export function isValidProofKey(pk) {
  if (typeof pk !== 'string') return false;
  const trimmed = pk.trim();
  return trimmed.length > 0 && trimmed !== 'missing' && trimmed !== 'null' && trimmed !== 'undefined';
}

function compareCanonicalIds(a, b) {
  return a < b ? -1 : (a > b ? 1 : 0);
}

export function canonicalDigest(ids) {
  const sorted = [...new Set(ids)].sort(compareCanonicalIds);
  return createHash('sha256').update(JSON.stringify(sorted)).digest('hex');
}

export function directedEdgeKey(edge) {
  return JSON.stringify([edge.from, edge.to, edge.kind]);
}

function priorityBucket(item) {
  if (item.group === 3) {
    if (item.pulseTag === 'review') return 0;
    if (item.epistemicState === 'conflict') return 1;
    if (item.pulseTag === 'next_read') return 2;
    if (item.pulseTag === 'other-proof') return 3;
    return 4;
  }
  if (item.group === 0) {
    if (item.anchored === true) return 0;
    if (item.protectedSeat === true) return 1;
    return 2;
  }
  if (item.group === 1) {
    if (item.inAtomicGroup === true) return 0;
    return 1;
  }
  if (item.group === 2) {
    if (item.pulseTag === 'withdrawn') return 0;
    return 1;
  }
  return 9;
}

function isGatedOrUnverified(item) {
  return item.reason === 'permission_denied'
    || item.reason === 'temporal_hidden'
    || item.reason === 'unverified_pending'
    || item.reason === 'budget_cut'
    || item.epistemicState === 'gated_pending'
    || item.allowed === false;
}

function resolveOffScreenReason(item) {
  // Privacy & gating precedence: permission_denied ALWAYS overrides spillover_review.
  if (item.allowed === false || item.reason === 'permission_denied') return 'permission_denied';
  if (item.reason === 'temporal_hidden') return 'temporal_hidden';
  if (item.reason === 'budget_cut') return 'budget_cut';
  if (item.reason === 'unverified_pending' || item.epistemicState === 'gated_pending') return 'unverified_pending';
  if (typeof item.reason === 'string' && OFF_SCREEN_REASONS.has(item.reason)) return item.reason;
  if (item.pulseTag === 'review') return 'spillover_review';
  if (item.pulseTag === 'other-proof') return 'spillover_other_proof';
  return 'slot_cap';
}

/**
 * Deterministic discrete coordinate map Phi: {0..3} x {0..7} -> Z^2.
 */
export function slotToCoords(group, slot) {
  if (!Number.isInteger(group) || group < 0 || group > 3) {
    throw new RangeError(`INVALID_GROUP: ${group}`);
  }
  if (!Number.isInteger(slot) || slot < 0 || slot >= MAX_QUADRANT_SLOTS) {
    throw new RangeError(`INVALID_SLOT: ${slot}`);
  }
  const baseOffsets = [
    [190, 120], [110, 250], [430, 80], [310, 225],
    [255, 375], [575, 165], [470, 320], [680, 285],
  ];
  const [dx, dy] = baseOffsets[slot];
  const sx = group % 2 === 1 ? 1 : -1;
  const sy = group >= 2 ? 1 : -1;
  return [850 + sx * dx, 540 + sy * dy];
}

function assertBoundedPositiveInt(value, fallback, maxAllowed, name) {
  if (value === undefined) return fallback;
  if (!Number.isInteger(value) || value < 1 || value > maxAllowed) {
    throw new RangeError(`INVALID_OPTION_${name}: ${value} (expected integer in 1..${maxAllowed})`);
  }
  return value;
}

/**
 * Project a full ECHO bitemporal snapshot into a bounded, lossless conserved Atlas representation.
 */
export function projectEchoPulseAtlas(snapshot, opts = {}) {
  const maxTotal = assertBoundedPositiveInt(opts.maxVisible, MAX_VISIBLE_NODES, MAX_VISIBLE_NODES, 'MAX_VISIBLE');
  const maxPerQuad = assertBoundedPositiveInt(opts.maxPerQuadrant, MAX_QUADRANT_SLOTS, MAX_QUADRANT_SLOTS, 'MAX_PER_QUADRANT');
  const prevSlotMap = opts.prevSlotMap instanceof Map ? opts.prevSlotMap : null;

  const rawItems = Array.isArray(snapshot?.items) ? snapshot.items : [];
  const rawEdges = Array.isArray(snapshot?.edges) ? snapshot.edges : [];
  const ledgerFrozen = snapshot?.ledgerFrozen === true;
  const slice = snapshot?.slice ?? { validAt: 0, knownAt: 0, governance: 'v1' };

  const byId = new Map();
  let downgradedUnprovenActive = 0;

  for (const raw of rawItems) {
    if (!raw || typeof raw.id !== 'string' || !raw.id.trim()) {
      throw new Error('INVALID_ITEM_ID: every item requires a non-empty string id');
    }
    const id = raw.id.trim();
    if (byId.has(id)) {
      throw new Error(`DUPLICATE_ITEM_ID: ${id}`);
    }
    if (!Number.isInteger(raw.group) || raw.group < 0 || raw.group > 3) {
      throw new RangeError(`INVALID_GROUP: ${id} -> ${raw.group}`);
    }
    if (!EPISTEMIC_STATES.has(raw.epistemicState)) {
      throw new RangeError(`INVALID_EPISTEMIC_STATE: ${id} -> ${raw.epistemicState}`);
    }
    if (raw.reason != null && !OFF_SCREEN_REASONS.has(raw.reason)) {
      throw new RangeError(`INVALID_REASON: ${id} -> ${raw.reason}`);
    }

    let epistemicState = raw.epistemicState;
    if (epistemicState === 'active' && !isValidProofKey(raw.proofKey)) {
      epistemicState = 'gated_pending';
      downgradedUnprovenActive += 1;
    }

    const label = raw.label !== undefined ? String(raw.label) : id;
    const text = raw.text !== undefined ? String(raw.text) : undefined;

    byId.set(id, {
      id,
      label,
      ...(text !== undefined ? { text } : {}),
      group: raw.group,
      epistemicState,
      proofKey: raw.proofKey ?? '',
      allowed: raw.allowed !== false,
      anchored: raw.anchored === true,
      protectedSeat: raw.protectedSeat === true,
      inAtomicGroup: raw.inAtomicGroup === true,
      pulseTag: raw.pulseTag ?? null,
      reason: raw.reason ?? null,
      meta: raw.meta ? { ...raw.meta } : {},
    });
  }

  const allItems = [...byId.values()];
  const buckets = [[], [], [], []];
  const forcedOff = [];

  for (const item of allItems) {
    if (isGatedOrUnverified(item)) {
      forcedOff.push({
        ...item,
        reason: resolveOffScreenReason(item),
      });
    } else {
      buckets[item.group].push(item);
    }
  }

  for (let g = 0; g < 4; g += 1) {
    buckets[g].sort((a, b) => (priorityBucket(a) - priorityBucket(b)) || compareCanonicalIds(a.id, b.id));
  }

  const chosenByQuad = [[], [], [], []];
  const offScreen = [...forcedOff];

  // Global allocation prioritizes Q3 frontier (review/conflict/next_read) before Q0, Q2, Q1.
  let totalChosen = 0;
  const quadAllocationOrder = [3, 0, 2, 1];
  for (const g of quadAllocationOrder) {
    const allowedHere = Math.min(maxPerQuad, Math.max(0, maxTotal - totalChosen));
    const take = buckets[g].slice(0, allowedHere);
    const drop = buckets[g].slice(allowedHere);
    chosenByQuad[g] = take;
    totalChosen += take.length;
    for (const item of drop) {
      offScreen.push({
        ...item,
        reason: resolveOffScreenReason(item),
      });
    }
  }

  // Deterministic two-pass slot assignment:
  //   Pass 1: keep previous slot for surviving entities staying in the same quadrant (slot < maxPerQuad).
  //   Pass 2: assign remaining slots strictly by (priorityBucket, canonicalId).
  const nodes = [];
  const slotMap = new Map();

  for (let g = 0; g < 4; g += 1) {
    const quadItems = chosenByQuad[g];
    const usedSlots = new Set();
    const assigned = new Map();

    if (prevSlotMap) {
      const sortedForLock = [...quadItems].sort((a, b) => (priorityBucket(a) - priorityBucket(b)) || compareCanonicalIds(a.id, b.id));
      for (const item of sortedForLock) {
        const prev = prevSlotMap.get(item.id);
        if (prev && prev.group === g && Number.isInteger(prev.slot) && prev.slot >= 0 && prev.slot < maxPerQuad && !usedSlots.has(prev.slot)) {
          usedSlots.add(prev.slot);
          assigned.set(item.id, prev.slot);
        }
      }
    }

    const unassigned = quadItems
      .filter((item) => !assigned.has(item.id))
      .sort((a, b) => (priorityBucket(a) - priorityBucket(b)) || compareCanonicalIds(a.id, b.id));

    let nextSlot = 0;
    for (const item of unassigned) {
      while (usedSlots.has(nextSlot)) nextSlot += 1;
      if (nextSlot >= maxPerQuad) {
        throw new Error(`QUADRANT_OVERFLOW: group ${g}`);
      }
      usedSlots.add(nextSlot);
      assigned.set(item.id, nextSlot);
    }

    for (const item of quadItems) {
      const slot = assigned.get(item.id);
      const coords = slotToCoords(g, slot);
      slotMap.set(item.id, { group: g, slot, coords });
      nodes.push({
        id: item.id,
        label: item.label,
        ...(item.text !== undefined ? { text: item.text } : {}),
        group: g,
        slot,
        coords,
        epistemicState: item.epistemicState,
        proofKey: item.proofKey,
        anchored: item.anchored,
        protectedSeat: item.protectedSeat,
        inAtomicGroup: item.inAtomicGroup,
        pulseTag: item.pulseTag,
        meta: item.meta,
      });
    }
  }

  nodes.sort((a, b) => (a.group - b.group) || (a.slot - b.slot));
  offScreen.sort((a, b) => compareCanonicalIds(a.id, b.id));

  // Lossless typed directed multiedges with commutative/associative merge (max weight, lex-first non-empty proofKey).
  const edgeMap = new Map();
  let rejectedDanglingEdges = 0;
  let rejectedSelfLoopEdges = 0;

  for (const e of rawEdges) {
    if (!e || typeof e !== 'object') throw new TypeError('INVALID_EDGE_OBJECT');
    if (!byId.has(e.from) || !byId.has(e.to)) {
      rejectedDanglingEdges += 1;
      continue;
    }
    if (e.from === e.to) {
      rejectedSelfLoopEdges += 1;
      continue;
    }
    const kind = String(e.kind ?? '');
    if (!Object.hasOwn(EDGE_FAMILIES, kind)) {
      throw new RangeError(`UNKNOWN_EDGE_KIND: ${kind}`);
    }
    const weight = e.weight === undefined ? 1 : Number(e.weight);
    if (!Number.isFinite(weight) || weight < 0) {
      throw new RangeError(`INVALID_EDGE_WEIGHT: ${e.from}->${e.to} (${kind}) weight=${e.weight}`);
    }
    const family = EDGE_FAMILIES[kind];
    const pk = e.proofKey === undefined ? '' : String(e.proofKey);
    const rec = { from: e.from, to: e.to, kind, family, weight, proofKey: pk };
    const key = directedEdgeKey(rec);
    const prior = edgeMap.get(key);
    if (!prior) {
      edgeMap.set(key, rec);
    } else {
      const mergedWeight = Math.max(prior.weight, rec.weight);
      const mergedProofKey = prior.proofKey && rec.proofKey
        ? (compareCanonicalIds(prior.proofKey, rec.proofKey) <= 0 ? prior.proofKey : rec.proofKey)
        : (prior.proofKey || rec.proofKey);
      edgeMap.set(key, { ...prior, weight: mergedWeight, proofKey: mergedProofKey });
    }
  }

  const allEdges = [...edgeMap.values()].sort((a, b) => compareCanonicalIds(directedEdgeKey(a), directedEdgeKey(b)));
  const onScreenSet = new Set(nodes.map((n) => n.id));
  const edges = allEdges.filter((e) => onScreenSet.has(e.from) && onScreenSet.has(e.to));
  const supplementEdges = allEdges.filter((e) => !onScreenSet.has(e.from) || !onScreenSet.has(e.to));

  // Separate public spillover review IDs from privacy-redacted permission_denied review items.
  const spilloverReviewIds = offScreen
    .filter((x) => x.pulseTag === 'review' && x.reason !== 'permission_denied')
    .map((x) => x.id)
    .sort(compareCanonicalIds);
  const redactedReviewCount = offScreen
    .filter((x) => x.pulseTag === 'review' && x.reason === 'permission_denied')
    .length;
  const spilloverOtherProofCount = offScreen
    .filter((x) => x.pulseTag === 'other-proof')
    .length;
  const visibleConflictCount = nodes.filter((n) => n.epistemicState === 'conflict').length;
  const spilloverConflictCount = offScreen.filter((x) => x.epistemicState === 'conflict').length;

  const spilloverReviewCount = spilloverReviewIds.length;
  const spilloverDigest = canonicalDigest(spilloverReviewIds);
  const failClosed = spilloverReviewCount > 0
    || redactedReviewCount > 0
    || spilloverConflictCount > 0
    || visibleConflictCount > 0
    || ledgerFrozen;

  const combined = [...nodes, ...offScreen];
  const stateCounts = {
    active: 0,
    relational_support: 0,
    historical: 0,
    conflict: 0,
    gated_pending: 0,
  };
  for (const x of combined) stateCounts[x.epistemicState] += 1;

  const reasonCounts = {};
  for (const x of offScreen) {
    reasonCounts[x.reason] = (reasonCounts[x.reason] ?? 0) + 1;
  }

  return {
    schema: 'echo-pulse-atlas/1.1',
    slice: { ...slice },
    limits: { maxVisible: maxTotal, maxPerQuadrant: maxPerQuad },
    quadrants: [...QUADRANTS],
    quadAllocationOrder: [...quadAllocationOrder],
    nodes,
    supplement: offScreen.map((x) => ({
      id: x.id,
      label: x.label,
      ...(x.text !== undefined ? { text: x.text } : {}),
      group: x.group,
      epistemicState: x.epistemicState,
      proofKey: x.proofKey,
      pulseTag: x.pulseTag,
      reason: x.reason,
      meta: x.meta,
    })),
    edges,
    supplementEdges,
    allEdgesCount: allEdges.length,
    auditMeta: {
      downgradedUnprovenActive,
      rejectedDanglingEdges,
      rejectedSelfLoopEdges,
    },
    pulseSummary: {
      bundles: snapshot?.bundles ?? [],
      nextReadOffer: snapshot?.nextReadOffer ?? null,
      ledgerFrozen,
      spilloverReviewCount,
      spilloverReviewIds,
      redactedReviewCount,
      spilloverOtherProofCount,
      spilloverConflictCount,
      visibleConflictCount,
      spilloverDigest,
      failClosed,
    },
    coverage: {
      totalScope: combined.length,
      displayed: nodes.length,
      supplemented: offScreen.length,
      stateCounts,
      reasonCounts,
      truncationFalseMissing: 0,
    },
    slotMap,
  };
}

/**
 * Strict Fail-Closed verifier across all 13 gate groups (GATE_00..GATE_12, 20 invariants).
 * Optional opts.expectedLedgerFrozen binds ledgerFrozen to the upstream ledger snapshot.
 */
export function verifyEchoPulseProjection(proj, opts = {}) {
  if (!proj || typeof proj !== 'object') throw new Error('GATE_00_INVALID_PROJECTION');
  const { nodes, supplement, edges, supplementEdges, pulseSummary, coverage, limits } = proj;
  if (
    !Array.isArray(nodes)
    || !Array.isArray(supplement)
    || !Array.isArray(edges)
    || !Array.isArray(supplementEdges)
    || !pulseSummary || typeof pulseSummary !== 'object'
    || !Array.isArray(pulseSummary.spilloverReviewIds)
    || !coverage || typeof coverage !== 'object'
    || !coverage.stateCounts || typeof coverage.stateCounts !== 'object'
    || !coverage.reasonCounts || typeof coverage.reasonCounts !== 'object'
  ) {
    throw new Error('GATE_00_MISSING_FIELDS');
  }

  // Gate 1: Strict validation of limits object (when present) and total visible nodes <= maxVisible <= 32
  let maxVisible = MAX_VISIBLE_NODES;
  let maxPerQuad = MAX_QUADRANT_SLOTS;
  if (limits !== undefined) {
    if (!limits || typeof limits !== 'object' || Array.isArray(limits)) {
      throw new Error('GATE_01_INVALID_LIMITS: limits must be a plain object');
    }
    if (!Number.isInteger(limits.maxVisible) || limits.maxVisible < 1 || limits.maxVisible > MAX_VISIBLE_NODES) {
      throw new Error(`GATE_01_INVALID_LIMITS: maxVisible=${limits.maxVisible}`);
    }
    if (!Number.isInteger(limits.maxPerQuadrant) || limits.maxPerQuadrant < 1 || limits.maxPerQuadrant > MAX_QUADRANT_SLOTS) {
      throw new Error(`GATE_01_INVALID_LIMITS: maxPerQuadrant=${limits.maxPerQuadrant}`);
    }
    maxVisible = limits.maxVisible;
    maxPerQuad = limits.maxPerQuadrant;
  }
  if (nodes.length > maxVisible || nodes.length > MAX_VISIBLE_NODES) {
    throw new Error(`GATE_01_VISIBLE_OVERFLOW: ${nodes.length} > ${Math.min(maxVisible, MAX_VISIBLE_NODES)}`);
  }

  // Gate 2: Per-quadrant slots <= maxPerQuad <= 8, no (group, slot) collision, exact coords match
  const quadCounts = [0, 0, 0, 0];
  const slotPairs = new Set();
  for (const n of nodes) {
    if (!Number.isInteger(n.group) || n.group < 0 || n.group > 3) {
      throw new Error(`GATE_02_BAD_GROUP: ${n.id}`);
    }
    if (!Number.isInteger(n.slot) || n.slot < 0 || n.slot >= maxPerQuad || n.slot >= MAX_QUADRANT_SLOTS) {
      throw new Error(`GATE_02_BAD_SLOT: ${n.id} slot=${n.slot}`);
    }
    quadCounts[n.group] += 1;
    if (quadCounts[n.group] > maxPerQuad || quadCounts[n.group] > MAX_QUADRANT_SLOTS) {
      throw new Error(`GATE_02_QUAD_OVERFLOW: group=${n.group}`);
    }
    const pairKey = `${n.group}:${n.slot}`;
    if (slotPairs.has(pairKey)) {
      throw new Error(`GATE_02_SLOT_COLLISION: ${pairKey}`);
    }
    slotPairs.add(pairKey);
    const expectedCoords = slotToCoords(n.group, n.slot);
    if (!Array.isArray(n.coords) || n.coords.length !== 2 || n.coords[0] !== expectedCoords[0] || n.coords[1] !== expectedCoords[1]) {
      throw new Error(`GATE_02_COORDS_MISMATCH: ${n.id}`);
    }
  }

  // Gate 3: Global ID uniqueness across V_on U V_off
  const seenIds = new Set();
  for (const n of nodes) {
    if (typeof n.id !== 'string' || !n.id || seenIds.has(n.id)) {
      throw new Error(`GATE_03_DUPLICATE_ID: ${n.id}`);
    }
    seenIds.add(n.id);
  }
  for (const s of supplement) {
    if (typeof s.id !== 'string' || !s.id || seenIds.has(s.id)) {
      throw new Error(`GATE_03_DUPLICATE_ID: ${s.id}`);
    }
    seenIds.add(s.id);
  }

  // Gate 4 & Gate 5: Exact coverage conservation + valid epistemic states
  const expectedTotal = nodes.length + supplement.length;
  if (
    coverage.totalScope !== expectedTotal
    || coverage.displayed !== nodes.length
    || coverage.supplemented !== supplement.length
  ) {
    throw new Error(`GATE_04_COVERAGE_MISMATCH: expected=${expectedTotal} got=${coverage.totalScope}`);
  }
  if (coverage.truncationFalseMissing !== 0) {
    throw new Error(`GATE_04_FALSE_MISSING_NONZERO: ${coverage.truncationFalseMissing}`);
  }
  const actualStateCounts = { active: 0, relational_support: 0, historical: 0, conflict: 0, gated_pending: 0 };
  for (const rec of [...nodes, ...supplement]) {
    if (!EPISTEMIC_STATES.has(rec.epistemicState)) {
      throw new Error(`GATE_05_INVALID_STATE: ${rec.id} -> ${rec.epistemicState}`);
    }
    actualStateCounts[rec.epistemicState] += 1;
  }
  for (const [k, expectedVal] of Object.entries(actualStateCounts)) {
    const gotVal = coverage.stateCounts[k];
    if (!Number.isInteger(gotVal) || gotVal < 0 || gotVal !== expectedVal) {
      throw new Error(`GATE_04_STATE_BUCKET_MISMATCH: ${k} expected=${expectedVal} got=${gotVal}`);
    }
  }
  if (Object.keys(coverage.stateCounts).length !== Object.keys(actualStateCounts).length) {
    throw new Error('GATE_04_STATE_BUCKET_EXTRA_KEYS');
  }

  // Gate 6: Every supplement item carries a valid non-empty reason AND reasonCounts match exactly
  const actualReasonCounts = {};
  for (const s of supplement) {
    if (typeof s.reason !== 'string' || !OFF_SCREEN_REASONS.has(s.reason)) {
      throw new Error(`GATE_06_MISSING_OR_INVALID_REASON: ${s.id} -> ${s.reason}`);
    }
    actualReasonCounts[s.reason] = (actualReasonCounts[s.reason] ?? 0) + 1;
  }
  const gotReasonKeys = Object.keys(coverage.reasonCounts).sort();
  const expReasonKeys = Object.keys(actualReasonCounts).sort();
  if (JSON.stringify(gotReasonKeys) !== JSON.stringify(expReasonKeys)) {
    throw new Error('GATE_06_REASON_COUNTS_KEYS_MISMATCH');
  }
  for (const rk of expReasonKeys) {
    if (coverage.reasonCounts[rk] !== actualReasonCounts[rk]) {
      throw new Error(`GATE_06_REASON_COUNT_MISMATCH: ${rk}`);
    }
  }

  // Gate 7: Anti-hallucination — active nodes must have valid proofKey and no gated_pending on screen
  for (const n of nodes) {
    if (n.epistemicState === 'active' && !isValidProofKey(n.proofKey)) {
      throw new Error(`GATE_07_DEAD_PROOF_KEY_ON_ACTIVE: ${n.id}`);
    }
    if (n.epistemicState === 'gated_pending') {
      throw new Error(`GATE_07_UNVERIFIED_PROMOTED_ON_SCREEN: ${n.id}`);
    }
  }

  // Gate 8: Lossless directed multiedge validity across edges U supplementEdges
  const onScreenIds = new Set(nodes.map((n) => n.id));
  if (proj.allEdgesCount !== edges.length + supplementEdges.length) {
    throw new Error(`GATE_08_EDGE_COUNT_MISMATCH: all=${proj.allEdgesCount} sum=${edges.length + supplementEdges.length}`);
  }
  const allEdges = [...edges, ...supplementEdges];
  const edgeKeys = new Set();
  for (const e of edges) {
    if (!onScreenIds.has(e.from) || !onScreenIds.has(e.to)) {
      throw new Error(`GATE_08_EDGE_ENDPOINT_MISSING: ${e.from}->${e.to}`);
    }
  }
  for (const e of supplementEdges) {
    if (onScreenIds.has(e.from) && onScreenIds.has(e.to)) {
      throw new Error(`GATE_08_SUPPLEMENT_EDGE_MISPLACED: ${e.from}->${e.to}`);
    }
  }
  for (const e of allEdges) {
    if (!seenIds.has(e.from) || !seenIds.has(e.to)) {
      throw new Error(`GATE_08_EDGE_ENDPOINT_MISSING: ${e.from}->${e.to}`);
    }
    if (e.from === e.to) {
      throw new Error(`GATE_08_EDGE_SELF_LOOP: ${e.from}`);
    }
    if (!Object.hasOwn(EDGE_FAMILIES, e.kind)) {
      throw new Error(`GATE_08_UNKNOWN_EDGE_KIND: ${e.kind}`);
    }
    if (e.family !== EDGE_FAMILIES[e.kind]) {
      throw new Error(`GATE_08_EDGE_FAMILY_MISMATCH: ${e.kind} got=${e.family} expected=${EDGE_FAMILIES[e.kind]}`);
    }
    if (typeof e.weight !== 'number' || !Number.isFinite(e.weight) || e.weight < 0) {
      throw new Error(`GATE_08_INVALID_EDGE_WEIGHT: ${e.weight}`);
    }
    const ek = directedEdgeKey(e);
    if (edgeKeys.has(ek)) {
      throw new Error(`GATE_08_DUPLICATE_DIRECTED_EDGE: ${ek}`);
    }
    edgeKeys.add(ek);
  }

  // Gate 9: Acyclicity of evolutionary supersession edges across the FULL graph (edges U supplementEdges)
  const evoAdj = new Map();
  for (const e of allEdges) {
    if (EDGE_FAMILIES[e.kind] === 'evo') {
      if (!evoAdj.has(e.from)) evoAdj.set(e.from, []);
      evoAdj.get(e.from).push(e.to);
    }
  }
  const color = new Map();
  function dfs(u) {
    color.set(u, 1);
    for (const v of (evoAdj.get(u) ?? [])) {
      const c = color.get(v) ?? 0;
      if (c === 1) throw new Error(`GATE_09_EVOLUTION_CYCLE: ${u}->${v}`);
      if (c === 0) dfs(v);
    }
    color.set(u, 2);
  }
  for (const u of evoAdj.keys()) {
    if ((color.get(u) ?? 0) === 0) dfs(u);
  }

  // Gate 10: Exact spilloverReviewIds/Count/canonical order, redactedReviewCount (no permission_denied ID leak), spilloverOtherProofCount
  const leakedDenied = pulseSummary.spilloverReviewIds.filter((id) =>
    supplement.some((s) => s.id === id && s.reason === 'permission_denied'),
  );
  if (leakedDenied.length > 0) {
    throw new Error(`GATE_10_PERMISSION_DENIED_ID_LEAK: ${leakedDenied.join(',')}`);
  }
  const actualSpilloverIds = supplement
    .filter((s) => s.pulseTag === 'review' && s.reason !== 'permission_denied')
    .map((s) => s.id)
    .sort(compareCanonicalIds);
  const actualRedactedCount = supplement
    .filter((s) => s.pulseTag === 'review' && s.reason === 'permission_denied')
    .length;
  const actualOtherProofCount = supplement
    .filter((s) => s.pulseTag === 'other-proof')
    .length;

  if (
    pulseSummary.spilloverReviewCount !== actualSpilloverIds.length
    || pulseSummary.spilloverReviewIds.length !== actualSpilloverIds.length
    || JSON.stringify([...pulseSummary.spilloverReviewIds].sort(compareCanonicalIds)) !== JSON.stringify(actualSpilloverIds)
  ) {
    throw new Error(`GATE_10_SPILLOVER_COUNT_MISMATCH: summary=${pulseSummary.spilloverReviewCount} actual=${actualSpilloverIds.length}`);
  }
  if (JSON.stringify(pulseSummary.spilloverReviewIds) !== JSON.stringify(actualSpilloverIds)) {
    throw new Error('GATE_10_SPILLOVER_ORDER_VIOLATION: spilloverReviewIds must be in canonical sorted order');
  }
  if (pulseSummary.redactedReviewCount !== actualRedactedCount) {
    throw new Error(`GATE_10_REDACTED_COUNT_MISMATCH: summary=${pulseSummary.redactedReviewCount} actual=${actualRedactedCount}`);
  }
  if (pulseSummary.spilloverOtherProofCount !== actualOtherProofCount) {
    throw new Error(`GATE_10_OTHER_PROOF_COUNT_MISMATCH: summary=${pulseSummary.spilloverOtherProofCount} actual=${actualOtherProofCount}`);
  }

  // Gate 11: Exact SHA-256 digest match over canonical spilloverReviewIds
  const expectedDigest = canonicalDigest(actualSpilloverIds);
  if (pulseSummary.spilloverDigest !== expectedDigest) {
    throw new Error('GATE_11_SPILLOVER_DIGEST_MISMATCH');
  }

  // Gate 12: Exact conflict counts + optional ledgerFrozen snapshot binding + honest failClosed
  const visibleConflicts = nodes.filter((n) => n.epistemicState === 'conflict').length;
  const offConflicts = supplement.filter((s) => s.epistemicState === 'conflict').length;
  if (pulseSummary.visibleConflictCount !== visibleConflicts) {
    throw new Error(`GATE_12_VISIBLE_CONFLICT_MISMATCH: summary=${pulseSummary.visibleConflictCount} actual=${visibleConflicts}`);
  }
  if (pulseSummary.spilloverConflictCount !== offConflicts) {
    throw new Error(`GATE_12_SPILLOVER_CONFLICT_MISMATCH: summary=${pulseSummary.spilloverConflictCount} actual=${offConflicts}`);
  }
  if (opts.expectedLedgerFrozen !== undefined && pulseSummary.ledgerFrozen !== opts.expectedLedgerFrozen) {
    throw new Error(`GATE_12_LEDGER_FROZEN_TAMPER: expected=${opts.expectedLedgerFrozen} got=${pulseSummary.ledgerFrozen}`);
  }
  const mustFailClose = actualSpilloverIds.length > 0
    || actualRedactedCount > 0
    || visibleConflicts > 0
    || offConflicts > 0
    || pulseSummary.ledgerFrozen === true;
  if (mustFailClose && pulseSummary.failClosed !== true) {
    throw new Error('GATE_12_FAIL_CLOSED_VIOLATION');
  }

  return { ok: true, gatesPassed: 20 };
}
