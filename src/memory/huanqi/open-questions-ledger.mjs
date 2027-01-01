// src/memory/huanqi/open-questions-ledger.mjs
// AgentSoul 4.5.1 — Cross-generation Huanqi Open-Questions Ledger.
//
// Core architectural guarantees:
//   1. Metadata-only handoff: carries anonymous IDs, origin seq+digest pointers, unmet
//      slot keys, watch ticket signatures, logical clock bounds, budget/cost ledger,
//      and unsettled opportunities. NEVER copies raw private chat bodies or credentials.
//   2. Zero authorization inheritance: every generation handoff and every read-path
//      inspection re-verifies every origin frame against live frame integrity (`goodOriginFrame`)
//      and live caller permissions (`permit(frame)`).
//   3. Fault isolation: a revoked/mutated/quarantined open question is downgraded
//      individually (`quarantined` / `reopen`) and NEVER destroys a valid compaction
//      checkpoint summary.
//   4. Three-state separation: `ready-for-review` != `answerable` != `proactive-notify`.
//   5. Bounded daemon memory: MAX_OPEN_QUESTIONS = 128 per session, MAX_BYTES = 64_000,
//      and process registry LRU capped at MAX_TRACKED_SESSIONS = 64 with explicit clear().
//   6. Non-interference: never modifies fidelity 0.75/0.85 thresholds, never lets `force`
//      bypass checks, never consumes `maxRestoreAnchors` conservation anchor slots, and
//      never injects volatile fields into `SUMMARY.text` (preserving Issue #80 prefix cache).

import { createHash } from 'node:crypto';
import { EvidenceView } from './open-questions-watch.mjs';
import { DueIndex } from './open-questions-defer.mjs';
import { stopTable, reconcile } from './open-questions-pursuit.mjs';

export const OPEN_QUESTIONS_SCHEMA_VERSION = 1;
export const MAX_OPEN_QUESTIONS = 128;
export const MAX_OPEN_QUESTIONS_BYTES = 64_000;
export const MAX_TRACKED_SESSIONS = 64;
export const MAX_ORIGIN_REFS_PER_QUESTION = 16;
export const MAX_SLOTS_PER_QUESTION = 32;
export const MAX_UNSETTLED_OPPORTUNITIES = 16;

export const OPEN_QUESTION_STATUSES = Object.freeze([
  'open',
  'sleep',
  'ready-for-review',
  'quarantined',
  'retired',
]);

export const READINESS_BOUNDARY = Object.freeze({
  READY_FOR_REVIEW: 'ready-for-review',
  REQUIRES_LIVE_CHECK: 'requires-source-and-policy-check',
  REOPEN: 'reopen',
  QUARANTINED: 'quarantined',
});

const SAFE_KEY_RE = /^[a-zA-Z0-9._:-]{1,96}$/;

export function isSafeOpenQuestionKey(key) {
  return typeof key === 'string' && SAFE_KEY_RE.test(key);
}

const actorOf = (f) =>
  JSON.stringify([
    f?.actorId ?? f?.userId ?? f?.participantId ?? null,
    f?.echoSourceId ?? f?.sourceId ?? null,
  ]);

const stampOrigin = (type, text, actor) =>
  createHash('sha256').update(JSON.stringify([type, text, actor])).digest('hex');

function canonical(x) {
  if (x === null || typeof x !== 'object') return JSON.stringify(x);
  if (Array.isArray(x)) return '[' + x.map(canonical).join(',') + ']';
  return (
    '{' +
    Object.keys(x)
      .sort()
      .map((k) => JSON.stringify(k) + ':' + canonical(x[k]))
      .join(',') +
    '}'
  );
}

const goodOriginFrame = (f) =>
  Boolean(
    f &&
      (f.type === 'user' || f.type === 'assistant' || f.type === 'tool_result') &&
      !f.deleted &&
      !f.redacted &&
      f.accessDenied !== true &&
      f.readable !== false &&
      f.revoked !== true
  );

function sanitizeNumber(v, fallback = 0, { allowInfinity = false, min = 0 } = {}) {
  if (allowInfinity && (v === Infinity || v === null || v === undefined)) return null;
  const n = Number(v);
  if (!Number.isFinite(n) || n < min) return fallback;
  return n;
}

function sanitizeSafeInt(v, fallback = 0, { min = 0, max = Number.MAX_SAFE_INTEGER } = {}) {
  const n = Number(v);
  if (!Number.isSafeInteger(n) || n < min || n > max) return fallback;
  return n;
}

function sanitizeSlots(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  const seen = new Set();
  for (const s of raw) {
    if (!isSafeOpenQuestionKey(s) || seen.has(s)) continue;
    seen.add(s);
    out.push(s);
    if (out.length >= MAX_SLOTS_PER_QUESTION) break;
  }
  return out;
}

function sanitizeWatchTicket(raw) {
  if (!raw || typeof raw !== 'object') return null;
  const domain = isSafeOpenQuestionKey(raw.domain) ? raw.domain : null;
  const id = Number.isSafeInteger(raw.id) && raw.id >= 0 ? raw.id : null;
  const version = sanitizeSafeInt(raw.version, 0, { min: 0 });
  const rawSigs = Array.isArray(raw.signatures) ? raw.signatures : [];
  const signatures = [];
  for (const pair of rawSigs.slice(0, MAX_SLOTS_PER_QUESTION)) {
    if (!Array.isArray(pair) || pair.length !== 2) continue;
    const [slot, stamp] = pair;
    if (!Number.isSafeInteger(slot) || slot < 0 || !Number.isFinite(stamp) || stamp < 0) continue;
    signatures.push([slot, stamp]);
  }
  if (id === null && !signatures.length && !domain) return null;
  return {
    ...(domain ? { domain } : {}),
    ...(id !== null ? { id } : {}),
    version,
    signatures,
  };
}

function sanitizeUnsettledOpportunities(raw) {
  if (!Array.isArray(raw)) return [];
  const out = [];
  const seen = new Set();
  for (const opp of raw) {
    if (!opp || !isSafeOpenQuestionKey(opp.unit)) continue;
    const rev = sanitizeSafeInt(opp.rev, 0, { min: 1 });
    if (rev < 1) continue;
    const key = `${opp.unit}@${rev}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ unit: opp.unit, rev });
    if (out.length >= MAX_UNSETTLED_OPPORTUNITIES) break;
  }
  return out;
}

function sanitizeClock(raw) {
  const src = raw && typeof raw === 'object' ? raw : {};
  return {
    due: src.due === null || src.due === undefined || src.due === Infinity
      ? null
      : sanitizeSafeInt(src.due, 0, { min: 0 }),
    deadline: src.deadline === null || src.deadline === undefined || src.deadline === Infinity
      ? null
      : sanitizeSafeInt(src.deadline, 0, { min: 0 }),
    maxRise: sanitizeSafeInt(src.maxRise, 0, { min: 0 }),
  };
}

function sanitizeBudget(raw) {
  const src = raw && typeof raw === 'object' ? raw : {};
  return {
    remaining: sanitizeNumber(src.remaining, 0, { min: 0 }),
    spent: sanitizeNumber(src.spent, 0, { min: 0 }),
  };
}

function itemConflictPayload(item) {
  return canonical({
    id: item.id,
    rev: item.rev,
    originRefs: item.originRefs,
    competingHypothesesCount: item.competingHypothesesCount,
    unmetSlots: item.unmetSlots,
    watchTicket: item.watchTicket,
    clock: item.clock,
    budget: item.budget,
    unsettledOpportunities: item.unsettledOpportunities,
    status: item.status,
  });
}

function normalizeOriginRefsFromFrames(originSeqList, frameBySeq, clean, permit) {
  const seqs = Array.isArray(originSeqList)
    ? [...new Set(originSeqList.filter((s) => Number.isSafeInteger(s) && s >= 0))].sort((a, b) => a - b)
    : [];
  if (!seqs.length || seqs.length > MAX_ORIGIN_REFS_PER_QUESTION) {
    return { ok: false, reason: 'invalid_origin_refs', refs: [] };
  }
  const refs = [];
  for (const seq of seqs) {
    const f = frameBySeq.get(seq);
    if (!goodOriginFrame(f) || (permit && !permit(f))) {
      return { ok: false, reason: 'origin_unavailable', refs: [] };
    }
    const text = typeof clean === 'function' ? clean(f.text ?? f.content) : String(f.text ?? f.content ?? '');
    if (!text) {
      return { ok: false, reason: 'origin_unavailable', refs: [] };
    }
    refs.push({
      seq,
      type: f.type,
      digest: stampOrigin(f.type, text, actorOf(f)),
    });
  }
  return { ok: true, reason: null, refs };
}

/**
 * Extract the bounded set of origin frame sequence numbers referenced by
 * `checkpoint.compactionFidelity.openQuestions` so paged frame reads keep
 * ancestor frames available for live re-verification across generations.
 */
export function openQuestionOriginSeqs(checkpoint) {
  const out = new Set();
  const items = checkpoint?.compactionFidelity?.openQuestions?.items;
  if (!Array.isArray(items)) return out;
  for (const item of items.slice(0, MAX_OPEN_QUESTIONS)) {
    const refs = Array.isArray(item?.originRefs) ? item.originRefs : [];
    for (const ref of refs.slice(0, MAX_ORIGIN_REFS_PER_QUESTION)) {
      if (Number.isSafeInteger(ref?.seq) && ref.seq >= 0) out.add(ref.seq);
    }
  }
  return out;
}

/**
 * Re-verify a carried-over Open-Questions manifest against live frames and
 * current authorization (`permit(frame)`).
 *
 * Guarantees:
 *   - NEVER inherits prior-generation authorization;
 *   - Fault isolation: revoking or mutating one question's origin frame quarantines
 *     ONLY that question, never throwing away unrelated valid questions or the
 *     checkpoint summary itself;
 *   - Always returns `proactiveNotify: false` and marks `ready-for-review` items as
 *     requiring live source + policy verification (`answerable: false`).
 */
export function verifyOpenQuestionsHandoff(manifest, frames, sid, clean, permit, opts = {}) {
  const baseResult = {
    ok: true,
    manifestInvalid: false,
    reason: null,
    sid: String(sid || ''),
    generation: 0,
    items: [],
    quarantinedIds: [],
    reopenedIds: [],
    retiredIds: [],
    readyForReviewIds: [],
    proactiveNotify: false,
  };
  if (!manifest) return baseResult;
  if (
    typeof manifest !== 'object' ||
    manifest.version !== OPEN_QUESTIONS_SCHEMA_VERSION ||
    manifest.sid !== sid ||
    !Array.isArray(manifest.items) ||
    manifest.items.length > MAX_OPEN_QUESTIONS
  ) {
    return { ...baseResult, ok: false, manifestInvalid: true, reason: 'invalid_open_questions_manifest' };
  }
  const serializedBytes = Buffer.byteLength(JSON.stringify(manifest), 'utf8');
  if (serializedBytes > MAX_OPEN_QUESTIONS_BYTES) {
    return { ...baseResult, ok: false, manifestInvalid: true, reason: 'open_questions_budget_exceeded' };
  }

  const needed = new Set();
  for (const item of manifest.items) {
    if (!Array.isArray(item?.originRefs)) continue;
    for (const ref of item.originRefs.slice(0, MAX_ORIGIN_REFS_PER_QUESTION)) {
      if (Number.isSafeInteger(ref?.seq) && ref.seq >= 0) needed.add(ref.seq);
    }
  }

  const bySeq = new Map();
  const ambiguousSeqs = new Set();
  for (const f of frames || []) {
    if (!f || !needed.has(f.seq)) continue;
    if (bySeq.has(f.seq) && bySeq.get(f.seq) !== f) {
      ambiguousSeqs.add(f.seq);
    } else {
      bySeq.set(f.seq, f);
    }
  }

  const evidenceView = opts?.evidenceView instanceof EvidenceView ? opts.evidenceView : null;
  const nowTick = Number.isSafeInteger(opts?.nowTick) && opts.nowTick >= 0 ? opts.nowTick : null;
  const seenIds = new Set();
  const items = [];
  const quarantinedIds = [];
  const reopenedIds = [];
  const retiredIds = [];
  const readyForReviewIds = [];

  for (const raw of manifest.items) {
    if (!raw || !isSafeOpenQuestionKey(raw.id) || seenIds.has(raw.id)) continue;
    seenIds.add(raw.id);
    const rev = sanitizeSafeInt(raw.rev, 1, { min: 1 });
    const rawStatus = OPEN_QUESTION_STATUSES.includes(raw.status) ? raw.status : 'open';
    const originRefs = Array.isArray(raw.originRefs)
      ? raw.originRefs
          .slice(0, MAX_ORIGIN_REFS_PER_QUESTION)
          .filter(
            (r) =>
              r &&
              Number.isSafeInteger(r.seq) &&
              r.seq >= 0 &&
              typeof r.type === 'string' &&
              typeof r.digest === 'string' &&
              r.digest.length >= 16
          )
      : [];

    let status = rawStatus;
    let quarantineReason = typeof raw.quarantineReason === 'string' ? raw.quarantineReason : null;
    let ticketState = null;

    if (status === 'retired') {
      retiredIds.push(raw.id);
    } else if (status === 'quarantined') {
      // Quarantined records remain fail-closed until explicitly resolved by a higher revision.
      quarantineReason = quarantineReason || 'prior_quarantine';
      quarantinedIds.push(raw.id);
    } else if (!originRefs.length) {
      status = 'quarantined';
      quarantineReason = 'missing_origin_refs';
      quarantinedIds.push(raw.id);
    } else {
      let originFailure = null;
      for (const ref of originRefs) {
        if (ambiguousSeqs.has(ref.seq)) {
          originFailure = 'ambiguous_origin';
          break;
        }
        const f = bySeq.get(ref.seq);
        if (!goodOriginFrame(f) || f.type !== ref.type || (permit && !permit(f))) {
          originFailure = 'origin_unavailable';
          break;
        }
        const text = typeof clean === 'function' ? clean(f.text ?? f.content) : String(f.text ?? f.content ?? '');
        if (!text || stampOrigin(f.type, text, actorOf(f)) !== ref.digest) {
          originFailure = 'origin_changed';
          break;
        }
      }
      if (originFailure) {
        status = 'quarantined';
        quarantineReason = originFailure;
        quarantinedIds.push(raw.id);
      } else {
        // Live ticket re-check against EvidenceView if attached.
        const watchTicket = sanitizeWatchTicket(raw.watchTicket);
        if (evidenceView && watchTicket && watchTicket.id !== undefined) {
          ticketState = evidenceView.status(watchTicket);
          if (ticketState === 'reopen' && (status === 'ready-for-review' || status === 'sleep')) {
            status = 'open';
            reopenedIds.push(raw.id);
          }
        }
        // Deadline / due wakeup check for sleeping items (preempts sleep without pushing to user).
        const clock = sanitizeClock(raw.clock);
        if (
          status === 'sleep' &&
          nowTick !== null &&
          ((clock.due !== null && clock.due <= nowTick) ||
            (clock.deadline !== null && clock.deadline <= nowTick))
        ) {
          status = 'open';
          reopenedIds.push(raw.id);
        }
        if (status === 'ready-for-review') {
          readyForReviewIds.push(raw.id);
        }
      }
    }

    items.push({
      id: raw.id,
      rev,
      originRefs,
      competingHypothesesCount: sanitizeSafeInt(raw.competingHypothesesCount, 1, { min: 1, max: 64 }),
      unmetSlots: sanitizeSlots(raw.unmetSlots),
      watchTicket: sanitizeWatchTicket(raw.watchTicket),
      clock: sanitizeClock(raw.clock),
      budget: sanitizeBudget(raw.budget),
      unsettledOpportunities: sanitizeUnsettledOpportunities(raw.unsettledOpportunities),
      status,
      ...(quarantineReason ? { quarantineReason } : {}),
      // Explicitly separate readiness from authorization/answerability/notification:
      authorityVerified: status !== 'quarantined',
      answerable: false,
      proactiveNotify: false,
      readinessBoundary:
        status === 'quarantined'
          ? READINESS_BOUNDARY.QUARANTINED
          : ticketState === 'reopen'
            ? READINESS_BOUNDARY.REOPEN
            : status === 'ready-for-review'
              ? READINESS_BOUNDARY.REQUIRES_LIVE_CHECK
              : status,
    });
  }

  return {
    ok: true,
    manifestInvalid: false,
    reason: null,
    sid,
    generation: sanitizeSafeInt(manifest.generation, 1, { min: 0 }),
    items,
    quarantinedIds,
    reopenedIds,
    retiredIds,
    readyForReviewIds,
    proactiveNotify: false,
  };
}

/**
 * Prepare the next-generation compact, metadata-only Open-Questions handoff manifest
 * during Huanqi compaction.
 *
 * - Re-verifies prior generation manifest under current permissions (`permit`);
 * - Merges validated `incomingQuestions` (same-rev conflicting payload -> `quarantined`;
 *   stale rev -> ignored; quarantined at same/lower rev -> stays `quarantined`);
 * - Enforces MAX_OPEN_QUESTIONS (128) & MAX_OPEN_QUESTIONS_BYTES (64KB);
 * - Never touches `SUMMARY.text`, `restoredItems`, or `maxRestoreAnchors`.
 */
export function prepareOpenQuestionsHandoff({
  frames = [],
  available = null,
  previousManifest = null,
  incomingQuestions = [],
  sid = '',
  clean = (s) => String(s ?? '').trim(),
  permit = null,
  evidenceView = null,
  nowTick = null,
} = {}) {
  const sessionId = String(sid || '').trim();
  if (!sessionId) {
    return { ok: false, reason: 'missing_session_id', manifest: null };
  }

  const prevSummaryManifest =
    previousManifest ??
    (Array.isArray(frames)
      ? frames.find((f) => f?.type === 'summary' && f.kind !== 'dejavu-continuity')
          ?.compactionFidelity?.openQuestions ?? null
      : null);

  const pool = Array.isArray(available) && available.length ? available : frames;
  const frameBySeq = new Map();
  for (const f of pool || []) {
    if (f && Number.isSafeInteger(f.seq) && f.seq >= 0 && !frameBySeq.has(f.seq)) {
      frameBySeq.set(f.seq, f);
    }
  }
  for (const f of frames || []) {
    if (f && Number.isSafeInteger(f.seq) && f.seq >= 0 && !frameBySeq.has(f.seq)) {
      frameBySeq.set(f.seq, f);
    }
  }

  const priorChecked = verifyOpenQuestionsHandoff(prevSummaryManifest, pool, sessionId, clean, permit, {
    evidenceView,
    nowTick,
  });

  if (priorChecked.manifestInvalid) {
    return {
      ok: false,
      reason: priorChecked.reason || 'invalid_open_questions_manifest',
      manifest: null,
    };
  }

  const byId = new Map();
  for (const item of priorChecked.items) {
    // Strip transient read-only decorations before persisting compact handoff record.
    const compact = {
      id: item.id,
      rev: item.rev,
      originRefs: item.originRefs,
      competingHypothesesCount: item.competingHypothesesCount,
      unmetSlots: item.unmetSlots,
      watchTicket: item.watchTicket,
      clock: item.clock,
      budget: item.budget,
      unsettledOpportunities: item.unsettledOpportunities,
      status: item.status,
      ...(item.quarantineReason ? { quarantineReason: item.quarantineReason } : {}),
    };
    byId.set(compact.id, compact);
  }

  const quarantinedIds = new Set(priorChecked.quarantinedIds);
  const reopenedIds = new Set(priorChecked.reopenedIds);

  if (Array.isArray(incomingQuestions)) {
    for (const raw of incomingQuestions) {
      if (!raw || !isSafeOpenQuestionKey(raw.id)) continue;
      const rev = sanitizeSafeInt(raw.rev, 1, { min: 1 });
      const existing = byId.get(raw.id);

      // Stale revision can never overwrite or resurrect a newer/quarantined entry.
      if (existing && rev < existing.rev) continue;
      if (existing && rev === existing.rev && existing.status === 'quarantined') continue;

      const requestedStatus = OPEN_QUESTION_STATUSES.includes(raw.status) ? raw.status : 'open';
      const seqInput = Array.isArray(raw.originSeqs)
        ? raw.originSeqs
        : Array.isArray(raw.originRefs)
          ? raw.originRefs.map((r) => r?.seq)
          : [];

      let originRefs = [];
      let status = requestedStatus;
      let quarantineReason = null;

      if (status !== 'retired') {
        const refCheck = normalizeOriginRefsFromFrames(seqInput, frameBySeq, clean, permit);
        if (!refCheck.ok) {
          status = 'quarantined';
          quarantineReason = refCheck.reason;
          quarantinedIds.add(raw.id);
        } else {
          originRefs = refCheck.refs;
        }
      } else if (existing?.originRefs?.length) {
        originRefs = existing.originRefs;
      }

      const candidate = {
        id: raw.id,
        rev,
        originRefs,
        competingHypothesesCount: sanitizeSafeInt(raw.competingHypothesesCount, 1, { min: 1, max: 64 }),
        unmetSlots: sanitizeSlots(raw.unmetSlots),
        watchTicket: sanitizeWatchTicket(raw.watchTicket),
        clock: sanitizeClock(raw.clock),
        budget: sanitizeBudget(raw.budget),
        unsettledOpportunities: sanitizeUnsettledOpportunities(raw.unsettledOpportunities),
        status,
        ...(quarantineReason ? { quarantineReason } : {}),
      };

      // Same-revision payload mismatch fails closed into quarantined.
      if (existing && existing.rev === candidate.rev) {
        if (itemConflictPayload(existing) !== itemConflictPayload(candidate)) {
          const quarantined = {
            ...existing,
            status: 'quarantined',
            quarantineReason: 'same_rev_conflict',
            watchTicket: null,
          };
          byId.set(raw.id, quarantined);
          quarantinedIds.add(raw.id);
        }
        continue;
      }

      byId.set(raw.id, candidate);
    }
  }

  let items = [...byId.values()].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));

  // If over count cap, prune retired records first; never silently drop active/quarantined items.
  if (items.length > MAX_OPEN_QUESTIONS) {
    const active = items.filter((x) => x.status !== 'retired');
    if (active.length > MAX_OPEN_QUESTIONS) {
      return { ok: false, reason: 'open_questions_capacity', manifest: null };
    }
    const retiredRoom = MAX_OPEN_QUESTIONS - active.length;
    const retired = items.filter((x) => x.status === 'retired').slice(-retiredRoom);
    items = [...active, ...retired].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  }

  if (!items.length) {
    return {
      ok: true,
      manifest: null,
      quarantinedIds: [],
      reopenedIds: [],
      activeCount: 0,
      totalCount: 0,
    };
  }

  const manifest = {
    version: OPEN_QUESTIONS_SCHEMA_VERSION,
    sid: sessionId,
    generation: (prevSummaryManifest?.generation || 0) + 1,
    items,
  };

  if (Buffer.byteLength(JSON.stringify(manifest), 'utf8') > MAX_OPEN_QUESTIONS_BYTES) {
    return { ok: false, reason: 'open_questions_budget_exceeded', manifest: null };
  }

  return {
    ok: true,
    manifest,
    quarantinedIds: [...quarantinedIds],
    reopenedIds: [...reopenedIds],
    activeCount: items.filter((x) => x.status !== 'retired').length,
    totalCount: items.length,
  };
}

/**
 * Process-safe bounded LRU registry for live daemon sessions:
 *   - Enforces <= MAX_TRACKED_SESSIONS (64) active sessions;
 *   - Enforces <= MAX_OPEN_QUESTIONS (128) tracked entries per session;
 *   - Calls clear() on evicted/archived sessions to prevent unbounded heap growth.
 */
export function createOpenQuestionsSessionRegistry({
  maxSessions = MAX_TRACKED_SESSIONS,
  maxQuestionsPerSession = MAX_OPEN_QUESTIONS,
  defaultEvidenceSlots = 256,
} = {}) {
  const capSessions = sanitizeSafeInt(maxSessions, MAX_TRACKED_SESSIONS, { min: 1, max: 256 });
  const capQuestions = sanitizeSafeInt(maxQuestionsPerSession, MAX_OPEN_QUESTIONS, { min: 1, max: 512 });
  const slotCount = sanitizeSafeInt(defaultEvidenceSlots, 256, { min: 1, max: 4096 });
  const sessions = new Map();

  function evictIfNeeded() {
    while (sessions.size > capSessions) {
      const oldestKey = sessions.keys().next().value;
      const entry = sessions.get(oldestKey);
      if (entry) {
        entry.evidenceView.clear();
        entry.dueIndex.clear();
        entry.questions.clear();
      }
      sessions.delete(oldestKey);
    }
  }

  function getOrCreate(sid) {
    if (!isSafeOpenQuestionKey(sid)) throw new Error('invalid session id');
    if (sessions.has(sid)) {
      const existing = sessions.get(sid);
      sessions.delete(sid);
      sessions.set(sid, existing);
      return existing;
    }
    const created = {
      sid,
      maxQuestions: capQuestions,
      evidenceView: new EvidenceView(slotCount, sid),
      dueIndex: new DueIndex({ maxItems: capQuestions }),
      questions: new Map(),
    };
    sessions.set(sid, created);
    evictIfNeeded();
    return created;
  }

  function clear(sid) {
    const entry = sessions.get(sid);
    if (!entry) return false;
    entry.evidenceView.clear();
    entry.dueIndex.clear();
    entry.questions.clear();
    sessions.delete(sid);
    return true;
  }

  function clearAll() {
    for (const sid of [...sessions.keys()]) clear(sid);
  }

  function stats() {
    return {
      sessionCount: sessions.size,
      maxSessions: capSessions,
      maxQuestionsPerSession: capQuestions,
    };
  }

  return { getOrCreate, clear, clearAll, has: (sid) => sessions.has(sid), stats };
}

/**
 * Read-only optional ranking & anti-farming reconciliation advisory powered by
 * open-questions-pursuit.mjs (`stopTable` / `reconcile`).
 * NEVER mutates `manifest` and NEVER writes into `SUMMARY.text` (preserving Issue #80 stable prefix).
 */
export function buildOpenQuestionsPursuitAdvice(manifest, { gamma = 1 } = {}) {
  const items = Array.isArray(manifest?.items) ? manifest.items : [];
  const safeGamma = Number.isFinite(gamma) && gamma >= 0 && gamma <= 1 ? gamma : 1;
  const recommendations = [];

  for (const item of items.slice(0, MAX_OPEN_QUESTIONS)) {
    if (!item || item.status === 'retired' || item.status === 'quarantined') continue;
    let stopAdvice = null;
    if (Array.isArray(item.pursuitPeriods) && item.pursuitPeriods.length > 0) {
      try {
        const rows = stopTable(item.pursuitPeriods, safeGamma);
        stopAdvice = rows[0] || null;
      } catch {
        stopAdvice = null;
      }
    } else {
      const rem = Number(item?.budget?.remaining);
      const spent = Number(item?.budget?.spent);
      const cost = Number.isFinite(spent) && spent > 0 ? Math.min(1, spent / (spent + 1)) : 0.1;
      const saved = Number.isFinite(rem) && rem > 0 ? Math.min(10, 1 + Math.log1p(rem)) : 1.0;
      try {
        const rows = stopTable([{ need: 0.5, natural: 0.1, expire: 0.1, success: 0.7, saved, cost }], safeGamma);
        stopAdvice = rows[0] || null;
      } catch {
        stopAdvice = null;
      }
    }

    let reconciliation = null;
    const hist = item.potentialHistory;
    if (hist && Array.isArray(hist.D) && Array.isArray(hist.costs)) {
      try {
        reconciliation = reconcile(hist.D, hist.costs, hist.verified === undefined ? null : hist.verified);
      } catch {
        reconciliation = null;
      }
    }

    recommendations.push({
      id: item.id,
      status: item.status,
      decision: stopAdvice ? stopAdvice.decision : 'wait',
      net: stopAdvice ? stopAdvice.net : 0,
      option: stopAdvice ? stopAdvice.option : 0,
      act: stopAdvice ? stopAdvice.act : 0,
      wait: stopAdvice ? stopAdvice.wait : 0,
      ...(reconciliation ? { reconciliation } : {}),
    });
  }

  recommendations.sort((a, b) => {
    if (a.decision !== b.decision) return a.decision === 'pursue' ? -1 : 1;
    if (Math.abs(b.net - a.net) > 1e-12) return b.net - a.net;
    return a.id < b.id ? -1 : (a.id > b.id ? 1 : 0);
  });

  return {
    advisoryOnly: true,
    modifiesSummary: false,
    grantsPermission: false,
    recommendations,
  };
}

/**
 * r2front Theorem B — Interval-window truncation budget check.
 * Ensures a compaction/retention window `[windowStart, windowEnd)` never exceeds
 * `maxBudget` and never silently truncates any required origin frame outside the window.
 */
export function checkIntervalWindowBudget({
  totalFrames = 0,
  windowStart = 0,
  windowEnd = 0,
  maxBudget = MAX_OPEN_QUESTIONS,
  requiredOriginSeqs = [],
} = {}) {
  const total = Math.max(0, Math.trunc(Number(totalFrames) || 0));
  const start = Math.trunc(Number(windowStart) || 0);
  const end = Math.trunc(Number(windowEnd) || 0);
  const budget = Math.trunc(Number(maxBudget) || 0);

  if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || start < 0 || end < start || end > total) {
    return {
      ok: false,
      code: 'INVALID_INTERVAL_WINDOW',
      windowSize: 0,
      maxBudget: budget,
      truncatedSeqs: [],
    };
  }
  const windowSize = end - start;
  if (!Number.isSafeInteger(budget) || budget < 0 || windowSize > budget) {
    return {
      ok: false,
      code: 'INTERVAL_WINDOW_BUDGET_VIOLATION',
      windowSize,
      maxBudget: budget,
      truncatedSeqs: [],
    };
  }
  const truncatedSeqs = [];
  for (const seq of requiredOriginSeqs || []) {
    if (!Number.isSafeInteger(seq) || seq < 0) continue;
    if (seq < start || seq >= end) {
      truncatedSeqs.push(seq);
    }
  }
  truncatedSeqs.sort((a, b) => a - b);
  if (truncatedSeqs.length > 0) {
    return {
      ok: false,
      code: 'ORIGIN_TRUNCATED_OUTSIDE_WINDOW',
      windowSize,
      maxBudget: budget,
      truncatedSeqs,
    };
  }
  return {
    ok: true,
    code: null,
    windowSize,
    maxBudget: budget,
    truncatedSeqs: [],
  };
}

/**
 * Align `ledger.enabled === false` semantics strictly across Huanqi & ECHO.
 * Explicitly disabled (`false`) NEVER silently falls back to enabled.
 */
export function isLedgerActive(config) {
  if (config === false) return false;
  if (config && typeof config === 'object') {
    if (config.enabled === false) return false;
    if (config.ledger && typeof config.ledger === 'object' && config.ledger.enabled === false) return false;
  }
  return true;
}

/**
 * Physically separate `mute`, `pause_search`, and `revoke_read` control planes.
 * - `mute`: silences proactive notifications only; search & read permits/epoch stay intact.
 * - `pause_search`: pauses background recall/search only; mute & read permits/epoch stay intact.
 * - `revoke_read`: increments epoch, revokes read authority & invalidates scope permit immediately.
 */
export function createControlChannelState({ epoch = 1, permitId = null } = {}) {
  const safeEpoch = Number.isSafeInteger(epoch) && epoch > 0 ? epoch : 1;
  return {
    muted: false,
    searchPaused: false,
    readRevoked: false,
    epoch: safeEpoch,
    permitId: typeof permitId === 'string' && permitId.trim() ? permitId.trim() : null,
    revokedScopes: [],
  };
}

export function applyControlAction(state, action, { revokedScopeId = null } = {}) {
  const cur = state && typeof state === 'object' ? state : createControlChannelState();
  const next = {
    muted: Boolean(cur.muted),
    searchPaused: Boolean(cur.searchPaused),
    readRevoked: Boolean(cur.readRevoked),
    epoch: Number.isSafeInteger(cur.epoch) && cur.epoch > 0 ? cur.epoch : 1,
    permitId: cur.permitId ?? null,
    revokedScopes: Array.isArray(cur.revokedScopes) ? cur.revokedScopes.slice() : [],
  };

  switch (action) {
    case 'mute':
      next.muted = true;
      break;
    case 'unmute':
      next.muted = false;
      break;
    case 'pause_search':
      next.searchPaused = true;
      break;
    case 'resume_search':
      next.searchPaused = false;
      break;
    case 'revoke_read':
      next.readRevoked = true;
      next.epoch += 1;
      next.permitId = null;
      if (typeof revokedScopeId === 'string' && revokedScopeId.trim() && !next.revokedScopes.includes(revokedScopeId.trim())) {
        next.revokedScopes.push(revokedScopeId.trim());
      }
      break;
    default:
      throw Object.assign(new Error(`Unknown control action: ${String(action)}`), { code: 'UNKNOWN_CONTROL_ACTION' });
  }
  return next;
}
