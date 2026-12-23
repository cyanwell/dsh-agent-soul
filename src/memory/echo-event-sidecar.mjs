import { annotateSidecar } from './echo-event-worlds.mjs';
import { effectEnvelope } from './echo-causal-bounds.mjs';
import { projectionRequest } from './echo-excerpt-projection.mjs';
import { compileDemand } from './echo-demand.mjs';
import { proofKey } from './echo-proof.mjs';
import {
  extractAuthorizedDialogueTurns,
  inspectDialogue,
  mineFrames,
} from './echo-dialogue-constraints.mjs';

const MAX_SAFE_TS_SEC = 1e12;

function copyScopedKey(k) {
  if (!k || typeof k !== 'object' || Array.isArray(k)) return undefined;
  if (typeof k.scope !== 'string' || !k.scope.trim()) return undefined;
  if (typeof k.key !== 'string' || !k.key.trim()) return undefined;
  return { scope: k.scope, key: k.key };
}

function copyOccurred(x) {
  if (!Array.isArray(x) || x.length !== 2) return undefined;
  if (!Number.isSafeInteger(x[0]) || !Number.isSafeInteger(x[1]) || x[0] > x[1]) return undefined;
  return [x[0], x[1]];
}

function normalizeTimestampToSec(raw) {
  if (raw === null || raw === undefined || typeof raw === 'boolean') return null;
  if (typeof raw === 'number') {
    if (!Number.isFinite(raw)) return null;
    const sec = Math.abs(raw) >= 1e11 ? Math.floor(raw / 1000) : Math.floor(raw);
    return Number.isSafeInteger(sec) && Math.abs(sec) <= MAX_SAFE_TS_SEC ? sec : null;
  }
  if (typeof raw === 'string') {
    const trimmed = raw.trim();
    if (!trimmed) return null;
    if (/^-?\d+(?:\.\d+)?$/.test(trimmed)) {
      return normalizeTimestampToSec(Number(trimmed));
    }
    const parsedMs = Date.parse(trimmed);
    if (!Number.isFinite(parsedMs)) return null;
    const sec = Math.floor(parsedMs / 1000);
    return Number.isSafeInteger(sec) && Math.abs(sec) <= MAX_SAFE_TS_SEC ? sec : null;
  }
  return null;
}

function nonEmptyTrimmed(val) {
  if (typeof val !== 'string') return null;
  const s = val.trim();
  return s ? s : null;
}

function isBinaryBit(v) {
  return v === 0 || v === 1;
}

function isNonNegSafeInt(v) {
  return Number.isSafeInteger(v) && v >= 0;
}

function formatCausalEnvelope(env) {
  if (!env || typeof env !== 'object') return null;
  if (Array.isArray(env.range) && env.range.length === 2) {
    return { ...env, lower: env.range[0], upper: env.range[1] };
  }
  return env;
}

function buildDiagonalAllowed(n) {
  return Array.from({ length: n }, (_, i) => Array.from({ length: n }, (_, j) => i === j));
}

function buildCompleteAllowed(n) {
  return Array.from({ length: n }, () => Array.from({ length: n }, () => true));
}

function computeCausalBounds(options, authorizedCausalRows, hasDenied) {
  const cc = options && options.causalCounts && typeof options.causalCounts === 'object' && !Array.isArray(options.causalCounts)
    ? options.causalCounts
    : null;
  const limit = Number.isSafeInteger(options?.causalLimit) && options.causalLimit > 0
    ? options.causalLimit
    : 128;

  if (hasDenied) {
    if (cc || authorizedCausalRows.length > 0) {
      return formatCausalEnvelope({ state: 'incomplete', range: [-1, 1] });
    }
    return null;
  }

  if (cc) {
    try {
      // Shape 1: direct exposures / results / allowed matrix
      if (Array.isArray(cc.exposures) && Array.isArray(cc.results)) {
        const n = cc.exposures.length;
        const allowed = Array.isArray(cc.allowed)
          ? cc.allowed
          : (n > 0 && cc.results.length === n
            ? (cc.paired === true ? buildDiagonalAllowed(n) : buildCompleteAllowed(n))
            : []);
        return formatCausalEnvelope(effectEnvelope({
          exposures: cc.exposures,
          results: cc.results,
          allowed,
          truncated: Boolean(cc.truncated),
        }, { limit }));
      }

      // Shape 2: marginal / 2x2 unit counts (explicitly separating missing/null from 0)
      const n00 = cc.n00 ?? cc.unexposedOutcome0 ?? 0;
      const n01 = cc.n01 ?? cc.unexposedOutcome1 ?? 0;
      const n10 = cc.n10 ?? cc.exposedOutcome0 ?? 0;
      const n11 = cc.n11 ?? cc.exposedOutcome1 ?? 0;
      const n0Missing = cc.n0Missing ?? cc.unexposedMissing ?? 0;
      const n1Missing = cc.n1Missing ?? cc.exposedMissing ?? 0;
      const hasAnyCountKey = [
        'n00', 'n01', 'n10', 'n11', 'n0Missing', 'n1Missing',
        'unexposedOutcome0', 'unexposedOutcome1', 'exposedOutcome0', 'exposedOutcome1',
        'unexposedMissing', 'exposedMissing',
      ].some((k) => Object.hasOwn(cc, k));
      if (hasAnyCountKey) {
        const counts = [n00, n01, n10, n11, n0Missing, n1Missing];
        if (!counts.every(isNonNegSafeInt)) {
          return formatCausalEnvelope({ state: 'incomplete', range: [-1, 1] });
        }
        const total = counts.reduce((a, b) => a + b, 0);
        if (total === 0 || total > limit || cc.truncated) {
          return formatCausalEnvelope({ state: 'incomplete', range: [-1, 1] });
        }
        const exposures = [];
        const results = [];
        const pushPairs = (x, y, cnt) => {
          for (let i = 0; i < cnt; i++) {
            exposures.push(x);
            results.push(y);
          }
        };
        pushPairs(0, 0, n00);
        pushPairs(0, 1, n01);
        pushPairs(0, null, n0Missing);
        pushPairs(1, 0, n10);
        pushPairs(1, 1, n11);
        pushPairs(1, null, n1Missing);
        const allowed = Array.isArray(cc.allowed)
          ? cc.allowed
          : (cc.unlinked === true ? buildCompleteAllowed(total) : buildDiagonalAllowed(total));
        return formatCausalEnvelope(effectEnvelope({
          exposures,
          results,
          allowed,
          truncated: Boolean(cc.truncated),
        }, { limit }));
      }
      return formatCausalEnvelope({ state: 'incomplete', range: [-1, 1] });
    } catch {
      return formatCausalEnvelope({ state: 'incomplete', range: [-1, 1] });
    }
  }

  // Shape 3: derived directly from authorized records that carry binary exposure & outcome (0|1|null)
  if (authorizedCausalRows.length > 0) {
    try {
      const n = authorizedCausalRows.length;
      const exposures = authorizedCausalRows.map((r) => r.exposure);
      const results = authorizedCausalRows.map((r) => r.outcome);
      const allowed = options?.causalUnlinked === true ? buildCompleteAllowed(n) : buildDiagonalAllowed(n);
      return formatCausalEnvelope(effectEnvelope({ exposures, results, allowed }, { limit }));
    } catch {
      return formatCausalEnvelope({ state: 'incomplete', range: [-1, 1] });
    }
  }

  return null;
}

function uniqueMentionId(row, usedIds, fallbackIndex) {
  const raw = String(row.id ?? row.ptr ?? row.key ?? '').trim();
  if (raw && !usedIds.has(raw)) {
    usedIds.add(raw);
    return raw;
  }
  if (raw) {
    const src = String(row.echoSourceId ?? row.sourceId ?? '').trim();
    const rev = row.revision != null ? String(row.revision).trim() : '';
    const disambiguated = [src, raw, rev].filter(Boolean).join(':');
    if (disambiguated && !usedIds.has(disambiguated)) {
      usedIds.add(disambiguated);
      return disambiguated;
    }
    let n = 2;
    while (usedIds.has(`${raw}#${n}`)) n++;
    const next = `${raw}#${n}`;
    usedIds.add(next);
    return next;
  }
  let n = fallbackIndex;
  while (usedIds.has(`mention:${n}`)) n++;
  const synthetic = `mention:${n}`;
  usedIds.add(synthetic);
  return synthetic;
}

function computeDialogueConstraints(records, options, hasDenied) {
  if (hasDenied) return null;
  let turns = null;
  if (Array.isArray(options?.dialogueTurns) && options.dialogueTurns.length >= 2) {
    turns = options.dialogueTurns;
  } else {
    turns = extractAuthorizedDialogueTurns(records);
  }
  if (!Array.isArray(turns) || turns.length < 2) return null;
  try {
    const frames = mineFrames(turns);
    const inspected = inspectDialogue(turns, options?.dialoguePair ? { pair: options.dialoguePair } : {});
    const hasSignal = inspected.state === 'conditional'
      || inspected.state === 'review'
      || inspected.state === 'scope-or-revision-conflict'
      || frames.length > 0;
    if (!hasSignal) return null;
    return {
      state: inspected.state,
      comparison: inspected.comparison
        ? {
          state: inspected.comparison.state,
          minSame: inspected.comparison.minSame,
          minApart: inspected.comparison.minApart,
          minAny: inspected.comparison.minAny,
        }
        : null,
      scenarios: inspected.scenarios ?? null,
      requiredSpeechDayGap: inspected.requiredSpeechDayGap ?? null,
      assumptions: inspected.assumptions ?? [],
      suspended: inspected.parsed?.suspended ?? [],
      frames: frames.map((f) => ({
        left: f.left,
        word: f.word,
        right: f.right,
        valueCount: Array.isArray(f.values) ? f.values.length : 0,
        sources: f.sources,
        status: f.status,
      })),
      realWorld: 'unverified',
      write: false,
    };
  } catch {
    return null;
  }
}

// Diagnostic-only projection. It never receives or mutates delivery candidates.
export function diagnoseEventSidecar(records, requests = [], options = {}) {
  const safe = [];
  const causalRows = [];
  const proofs = new Set();
  const usedIds = new Set();
  let hasDenied = false;
  const rows = Array.isArray(records) ? records : [];
  for (let i = 0; i < rows.length; i++) {
    const row = rows[i];
    if (!row || typeof row !== 'object') continue;
    if (row.allowed === false) {
      hasDenied = true;
      continue;
    }
    const key = proofKey(row);
    if (proofs.has(key)) continue;
    proofs.add(key);
    const mention = { id: uniqueMentionId(row, usedIds, i) };
    if (row.allowed === true) mention.allowed = true;
    const atom = copyScopedKey(row.atom);
    if (atom) mention.atom = atom;
    const phase = copyScopedKey(row.phase);
    if (phase) mention.phase = phase;
    const explicitEpisode = copyScopedKey(row.episode);
    if (explicitEpisode) {
      mention.episode = explicitEpisode;
    } else {
      const sid = nonEmptyTrimmed(row.sessionId) ?? nonEmptyTrimmed(row.session);
      if (sid) mention.episode = { scope: 'session', key: sid };
    }

    const explicitClock = nonEmptyTrimmed(row.clock);
    if (explicitClock) {
      mention.clock = explicitClock;
    } else {
      const srcClock = nonEmptyTrimmed(row.echoSourceId) ?? nonEmptyTrimmed(row.sourceId);
      if (srcClock) mention.clock = srcClock;
    }

    const explicitTimeBasis = nonEmptyTrimmed(row.timeBasis);
    const explicitOccurred = copyOccurred(row.occurred);
    if (explicitOccurred) {
      mention.occurred = explicitOccurred;
      if (explicitTimeBasis) mention.timeBasis = explicitTimeBasis;
    } else {
      if (explicitTimeBasis) mention.timeBasis = explicitTimeBasis;
      if (!explicitTimeBasis || explicitTimeBasis === 'recorded_ts') {
        const tsSec = normalizeTimestampToSec(row.ts ?? row.t ?? row.createdAt ?? row.created_at);
        if (tsSec !== null) {
          mention.occurred = [tsSec, tsSec];
          mention.timeBasis = 'recorded_ts';
        }
      }
    }

    if (isBinaryBit(row.exposure) && (row.outcome === null || isBinaryBit(row.outcome))) {
      causalRows.push({ exposure: row.exposure, outcome: row.outcome });
    }
    safe.push(mention);
  }
  const worldOpts = (options && options.worldOptions && typeof options.worldOptions === 'object')
    ? options.worldOptions
    : {};
  const mentions = hasDenied ? [{ id: '__denied__', allowed: false }] : safe;
  const pairs = Array.isArray(requests) && requests.length
    ? requests
    : (!hasDenied && safe.length <= 96
      ? safe.flatMap((left, i) => safe.slice(i + 1).map(right => ({ left: left.id, right: right.id })))
      : []);
  const base = annotateSidecar({ ...worldOpts, mentions }, pairs, worldOpts);
  const demand = typeof options.question === 'string' ? compileDemand(options.question) : null;
  const causalBounds = computeCausalBounds(options, causalRows, hasDenied);
  const dialogueConstraints = computeDialogueConstraints(rows, options, hasDenied);
  return { ...base, demand, causalBounds, dialogueConstraints, readOnly: true, affectsRecall: false };
}

export function eventDiagnosticsForRecall(result, requests = [], options = {}) {
  const records = Array.isArray(result?.results) ? result.results : [];
  return { eventDiagnostics: diagnoseEventSidecar(records, requests, options) };
}

export { projectionRequest };
