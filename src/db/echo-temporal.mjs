// Pure bilingual temporal query parsing, four-time bitemporal resolution, and bounded ranking helpers.
import {
  normalizeScope,
  sameSupersessionScope,
  resolveScopedAlias,
  analyzeSupersessionScc,
  normalizeExactPtr,
  buildScopedWordKey,
} from './echo-signed-rerank.mjs';

const DAY = 86_400_000;
export const BITEMPORAL_STATES = Object.freeze({
  ABSTAIN_NO_EVIDENCE: 'ABSTAIN_NO_EVIDENCE',
  CONFLICT_UNRESOLVED: 'CONFLICT_UNRESOLVED',
  EVIDENCE_RESOLVED: 'EVIDENCE_RESOLVED',
});
const MONTHS = Object.freeze({ january: 0, jan: 0, february: 1, feb: 1, march: 2, mar: 2, april: 3, apr: 3, may: 4, june: 5, jun: 5, july: 6, jul: 6, august: 7, aug: 7, september: 8, sep: 8, sept: 8, october: 9, oct: 9, november: 10, nov: 10, december: 11, dec: 11 });
const MONTH_RE = /\b(january|jan|february|feb|march|mar|april|apr|may|june|jun|july|jul|august|aug|september|sept?|october|oct|november|nov|december|dec)\s+(\d{4})\b/gi;
const ABSOLUTE_RES = [
  /\b(\d{4})-(\d{1,2})-(\d{1,2})\b/g,
  /(?<!\d)(\d{4})\/(\d{1,2})\/(\d{1,2})(?!\d)/g,
  /(\d{4})年(\d{1,2})月(\d{1,2})日?/g,
];
function validDate(y, m, d) { const dt = new Date(Date.UTC(y, m - 1, d)); return dt.getUTCFullYear() === y && dt.getUTCMonth() === m - 1 && dt.getUTCDate() === d ? dt.getTime() : null; }
function dateValue(value) { if (Number.isFinite(Number(value)) && typeof value === 'number') return value; const n = Date.parse(value); return Number.isFinite(n) ? n : null; }
function firstDate(...values) { for (const value of values) { const parsed = dateValue(value); if (parsed !== null) return parsed; } return null; }
function candidateId(candidate) { const value = candidate?.id ?? candidate?.key ?? candidate?.rowId ?? candidate?.ptr; return value == null ? null : String(value); }
function sourceId(candidate) { const value = candidate?.echoSourceId ?? candidate?.sourceId; return value == null || String(value).trim() === '' ? null : String(value).trim(); }
function appendOnly(candidate) { return candidate?.mutability === 'append_only' || ['diary', 'experience', 'feeling'].includes(candidate?.ledgerType); }
function listedIds(value) { return (Array.isArray(value) ? value : value == null ? [] : [value]).map(String); }
function shiftMonth(ms, amount) { const d = new Date(ms); const day = d.getUTCDate(); d.setUTCDate(1); d.setUTCMonth(d.getUTCMonth() + amount); const last = new Date(Date.UTC(d.getUTCFullYear(), d.getUTCMonth() + 1, 0)).getUTCDate(); d.setUTCDate(Math.min(day, last)); return d.getTime(); }
function findAbsoluteDates(text, nowMs) {
  const hits = [];
  for (const re of ABSOLUTE_RES) { re.lastIndex = 0; let m; while ((m = re.exec(text))) { const t = validDate(+m[1], +m[2], +m[3]); if (t !== null) hits.push({ start: m.index, end: re.lastIndex, startMs: t, endMs: t + DAY - 1, text: m[0] }); } }
  MONTH_RE.lastIndex = 0; let m; while ((m = MONTH_RE.exec(text))) { const y = +m[2], mo = MONTHS[m[1].toLowerCase()]; const startMs = Date.UTC(y, mo, 1); hits.push({ start: m.index, end: MONTH_RE.lastIndex, startMs, endMs: Date.UTC(y, mo + 1, 1) - 1, text: m[0] }); }
  // Bare “last May” is anchored against now, and occupies the full month.
  const lastMay = /\blast\s+(january|jan|february|feb|march|mar|april|apr|may|june|jun|july|jul|august|aug|september|sept?|october|oct|november|nov|december|dec)\b/gi;
  while ((m = lastMay.exec(text))) { const mo = MONTHS[m[1].toLowerCase()]; let y = new Date(nowMs).getUTCFullYear(); if (mo >= new Date(nowMs).getUTCMonth()) y--; hits.push({ start: m.index, end: lastMay.lastIndex, startMs: Date.UTC(y, mo, 1), endMs: Date.UTC(y, mo + 1, 1) - 1, text: m[0] }); }
  return hits.sort((a, b) => a.start - b.start);
}

const CHINESE_DIGITS = Object.freeze({ 零: 0, 〇: 0, 一: 1, 二: 2, 两: 2, 三: 3, 四: 4, 五: 5, 六: 6, 七: 7, 八: 8, 九: 9 });
const ORDINAL_EN_UNITS = new Set(['chapter', 'turn', 'session', 'round', 'step', 'commit', 'phase', 'episode', 'version']);
const ORDINAL_ZH_UNITS = new Set(['章', '轮', '次', '回', '步', '阶段', '节', '期', '日', '天', '版', '批']);
const ORDINAL_ZH_BARE_UNITS = new Set(['阶段', '章', '回', '节']);

function parseChineseOrdinal(value) {
  const text = String(value ?? '');
  if (!text || !/^[零〇一二两三四五六七八九十百]+$/.test(text)) return null;
  let total = 0;
  let digit = 0;
  for (const char of text) {
    if (Object.hasOwn(CHINESE_DIGITS, char)) {
      digit = CHINESE_DIGITS[char];
      continue;
    }
    if (char === '十') {
      total += (digit || 1) * 10;
      digit = 0;
      continue;
    }
    if (char === '百') {
      total += (digit || 1) * 100;
      digit = 0;
    }
  }
  const result = total + digit;
  return result >= 1 && result <= 999 ? result : null;
}

function parseOrdinalNumber(value) {
  if (/^\d{1,3}$/.test(String(value ?? ''))) {
    const number = Number(value);
    return number >= 1 && number <= 999 ? number : null;
  }
  return parseChineseOrdinal(value);
}

function extractOrdinalAnchor(text) {
  const english = /\b(at|by|before|after|until|through|up\s+to|as\s+of)\s+(chapter|turn|sessions?|round|steps?|commits?|phases?|episodes?|versions?)\s+(\d{1,3})\b/iu.exec(text);
  if (english) {
    const value = parseOrdinalNumber(english[3]);
    if (value !== null) {
      const unit = english[2].toLowerCase().replace(/s$/, '');
      const rawOp = english[1].toLowerCase().replace(/\s+/g, ' ');
      const operator = (rawOp === 'until' || rawOp === 'through' || rawOp === 'up to' || rawOp === 'as of') ? 'by' : rawOp;
      if (ORDINAL_EN_UNITS.has(unit)) return { value, operator, unit, raw: english[0] };
    }
  }

  const zhRe = /(?:(截至|截止至|截止到|截止|直到|到|在|于|至|自)\s*)?第\s*(\d{1,3}|[零〇一二两三四五六七八九十百]+)\s*(阶段|章|轮|次|回|步|节|期|日|天|版|批)(?:\s*(提交|记录|变更|修改|更新|版本|会议|对话))?(?:\s*(之前|以前|前|之后|以后|后|为止|结束前|结束时|起|时))?/gu;
  for (const chinese of text.matchAll(zhRe)) {
    const prefix = chinese[1] || '';
    const unit = chinese[3];
    const eventNoun = chinese[4] || '';
    const suffix = chinese[5] || '';
    if (!ORDINAL_ZH_UNITS.has(unit)) continue;
    if (!prefix && !suffix && !eventNoun && !ORDINAL_ZH_BARE_UNITS.has(unit)) continue;
    const value = parseOrdinalNumber(chinese[2]);
    if (value === null) continue;
    let operator = 'at';
    if (/^(?:之前|以前|前|结束前)$/.test(suffix)) operator = 'before';
    else if (/^(?:之后|以后|后|起)$/.test(suffix)) operator = 'after';
    else if (/^(?:截至|截止至|截止到|截止|直到|到|至)$/.test(prefix) || /^(?:为止|结束时)$/.test(suffix)) operator = 'by';
    return { value, operator, unit, raw: chinese[0] };
  }
  return null;
}

export function extractTemporalQuerySpec(query, nowMs = Date.now()) {
  const text = String(query ?? ''); const low = text.toLowerCase(); const now = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
  const ordinalAnchor = extractOrdinalAnchor(text);
  const dates = findAbsoluteDates(text, now); let window = dates.length ? { startMs: dates[0].startMs, endMs: dates[0].endMs } : null;
  if (dates.length >= 2 && /\bbetween\b|介于|从.{0,12}到/u.test(low)) {
    window = { startMs: Math.min(dates[0].startMs, dates[1].startMs), endMs: Math.max(dates[0].endMs, dates[1].endMs) };
  }
  const beforeAfter = /\b(before|after)\s+(.+?)(?:[?.!,]|$)/i.exec(text) || /(之前|之后)\s*(.+?)(?:[。！？]|$)/u.exec(text);
  if (beforeAfter && dates.length) {
    const isBefore = /before|之前/i.test(beforeAfter[1]); const anchor = dates[0];
    window = isBefore ? { startMs: -8.64e15, endMs: anchor.startMs - 1 } : { startMs: anchor.endMs + 1, endMs: 8.64e15 };
  }
  const ago = /\b(yesterday|last week|last month|last year|(?:\w+)\s+(?:days?|weeks?|months?|years?)\s+ago)\b/i.exec(low);
  const zhAgo = /(昨天|前天|上周|上个月|去年|前(\d+)(天|周|个月|月|年))/u.exec(text);
  if (!window && (ago || zhAgo)) {
    let amount = DAY; const token = ago?.[1]?.toLowerCase() || zhAgo?.[1];
    if (token === 'yesterday' || token === '昨天') { const start = Math.floor(now / DAY) * DAY - DAY; window = { startMs: start, endMs: start + DAY - 1 }; }
    else if (token === '前天') { const start = Math.floor(now / DAY) * DAY - 2 * DAY; window = { startMs: start, endMs: start + DAY - 1 }; }
    else if (/^(?:last week|上周)$/u.test(token)) { const d = new Date(now); const monday = Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate()) - ((d.getUTCDay() + 6) % 7) * DAY; const s = monday - 7 * DAY; window = { startMs: s, endMs: s + 7 * DAY - 1 }; }
    else if (/^(?:last month|上个月)$/u.test(token)) { const d = new Date(now); const start = Date.UTC(d.getUTCFullYear(), d.getUTCMonth() - 1, 1); window = { startMs: start, endMs: Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), 1) - 1 }; }
    else if (/^(?:last year|去年)$/u.test(token)) { const y = new Date(now).getUTCFullYear() - 1; window = { startMs: Date.UTC(y, 0, 1), endMs: Date.UTC(y + 1, 0, 1) - 1 }; }
    else {
      const numWords = { one: 1, two: 2, three: 3, four: 4, five: 5, six: 6, seven: 7, eight: 8, nine: 9, ten: 10 };
      const firstTok = token.split(/\s+/)[0];
      const n = Number(zhAgo?.[2]) || Number(firstTok) || numWords[firstTok] || 1; const unit = zhAgo?.[3] || token.match(/days?|weeks?|months?|years?/i)?.[0] || 'day';
      amount = /week|周/u.test(unit) ? 7 * DAY : /month|月/u.test(unit) ? 30 * DAY : /year|年/u.test(unit) ? 365 * DAY : DAY;
      window = { startMs: now - n * amount, endMs: now };
    }
  }
  if (beforeAfter && window && dates.length === 0) {
    const isBefore = /before|之前/i.test(beforeAfter[1]);
    window = isBefore
      ? { startMs: -8.64e15, endMs: window.startMs - 1 }
      : { startMs: window.endMs + 1, endMs: now };
  }
  const direction = /\b(?:chronological(?:ly)?|order|first and last)\b|排序|先后/u.test(low) ? 'chronological'
    : /\b(latest|most recent|newest|current|now)\b|最新|最近|目前|当前|现值/u.test(low) ? 'latest'
    : /\b(earliest|oldest|first|initial|original|chronological|before)\b|最早|最先|起初|一开始|当初|第一[笔次版任个条]|初版|先后|之前|最初|原先/u.test(low) ? 'earliest'
      : null;
  const isEvolutionChain = /(?:变更|演变|演进|历次|历程|改过几次|每次变更|先后变化|变化过程|变更链|\b(?:change history|evolution|timeline|all changes|revision history)\b)/iu.test(text);
  const temporalMode = ordinalAnchor
    ? 'as_of'
    : (isEvolutionChain ? 'chain' : (direction === 'latest' ? 'latest' : (direction === 'earliest' ? 'earliest' : null)));
  const bitemporalCut = ordinalAnchor
    ? {
        ordinal: ordinalAnchor.value,
        ordinalOperator: ordinalAnchor.operator,
        unit: ordinalAnchor.unit,
        validAt: window ? window.endMs : Infinity,
        knownAt: Infinity,
        governanceVersion: Infinity,
      }
    : (window ? { validAt: window.endMs, knownAt: Infinity, governanceVersion: Infinity } : null);
  const relative = Boolean(ago || zhAgo || ordinalAnchor || isEvolutionChain || /\b(before|after|between|how long ago)\b|之前|之后|多久以前/u.test(low));
  return {
    query: text,
    nowMs: now,
    window,
    anchors: dates.map(({ startMs, endMs, text: label }) => ({ startMs, endMs, label })),
    ordinalAnchor,
    direction,
    temporalMode,
    bitemporalCut,
    relative,
    hasTemporal: Boolean(window || dates.length || relative || direction),
    bitemporal: true,
  };
}

/** Apply a logical sequence cut and retain the highest ranked visible items. */
export function filterByOrdinalVisibility(items, spec, opts = {}) {
  const list = Array.isArray(items) ? items : [];
  const anchor = spec?.ordinalAnchor;
  if (!anchor || !Number.isFinite(Number(anchor.value))) return list;
  const topK = Number.isFinite(Number(opts.topK)) ? Math.max(0, Math.floor(Number(opts.topK))) : 6;
  const keepUnknown = opts.keepUnknown === true;
  const getSeq = typeof opts.getSeq === 'function' ? opts.getSeq : (item) => {
    const direct = item?.seq ?? item?.ordinal ?? item?.sequence;
    if (direct !== undefined && direct !== null && String(direct).trim() !== '' && Number.isFinite(Number(direct))) return Number(direct);
    const match = /(?:#|\b)seq[=:](\d+)/i.exec(String(item?.ptr ?? item?.id ?? item?.key ?? ''));
    return match ? Number(match[1]) : null;
  };
  const boundary = Number(anchor.value);
  const visible = list.filter((item) => {
    const rawSeq = getSeq(item);
    const seq = Number(rawSeq);
    if (rawSeq == null || String(rawSeq).trim() === '' || !Number.isFinite(seq)) return keepUnknown;
    if (anchor.operator === 'before') return seq < boundary;
    if (anchor.operator === 'after') return seq > boundary;
    return seq <= boundary;
  });
  return topK === 0 ? [] : visible.slice(0, topK);
}

export function computeBitemporalBoost(candidate, spec) {
  if (!candidate || !spec?.hasTemporal) return 0;
  const eventMs = dateValue(candidate.validAt ?? candidate.eventTs ?? candidate.eventTime ?? candidate.t);
  const recordMs = dateValue(candidate.createdAt ?? candidate.ts ?? candidate.recordedAt);
  const target = spec.window || spec.anchors?.[0] || null;
  // Missing timestamps do not penalize the candidate.
  if (eventMs === null && recordMs === null) return 0;
  const eventHit = target && eventMs !== null && eventMs >= target.startMs && eventMs <= target.endMs;
  const recordHit = target && recordMs !== null && recordMs >= target.startMs && recordMs <= target.endMs;
  let boost = eventHit ? 0.12 : recordHit ? 0.035 : 0;
  if (spec.direction === 'latest' && eventMs !== null && spec.window) boost += eventHit ? 0.035 : 0;
  if (spec.direction === 'earliest' && eventMs !== null && spec.anchors?.length > 1) boost += eventMs === Math.min(...spec.anchors.map(a => a.startMs)) ? 0.05 : 0;
  return Math.max(-0.08, Math.min(0.18, boost));
}

/**
 * Build deterministic, bounded temporal ranking diagnostics for one candidate list.
 * Supersede relationships are accepted only when both endpoints resolve uniquely
 * inside this list, share a source, and are mutable. The function never mutates input.
 */
export function computeBitemporalConflictProvenance(candidates, temporalSpec, opts = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  const maxBoost = Math.max(0, Math.min(0.12, Number.isFinite(Number(opts.maxBoost)) ? Number(opts.maxBoost) : 0.04));
  const maxPenalty = Math.max(0, Math.min(0.12, Number.isFinite(Number(opts.maxPenalty)) ? Number(opts.maxPenalty) : 0.08));
  const window = temporalSpec?.window ?? temporalSpec?.anchors?.[0] ?? null;
  const recordsById = new Map();
  list.forEach((candidate, index) => {
    for (const raw of new Set([candidateId(candidate), candidate?.rowId == null ? null : String(candidate.rowId)])) {
      if (raw == null) continue;
      const key = `${sourceId(candidate) ?? ''}\u0000${raw}`;
      const bucket = recordsById.get(key) || [];
      bucket.push(index);
      recordsById.set(key, bucket);
    }
  });
  const supersederFor = new Map();
  const conflictPeers = new Map();
  const link = (newerIndex, oldId) => {
    const newer = list[newerIndex];
    const source = sourceId(newer);
    if (!source || appendOnly(newer)) return;
    const matches = recordsById.get(`${source}\u0000${oldId}`) || [];
    if (matches.length !== 1) return;
    const olderIndex = matches[0];
    if (olderIndex === newerIndex || appendOnly(list[olderIndex])) return;
    const newerRecorded = firstDate(newer?.recordedAt, newer?.ts, newer?.createdAt);
    const older = list[olderIndex];
    const olderRecorded = firstDate(older?.recordedAt, older?.ts, older?.createdAt);
    if (newerRecorded !== null && olderRecorded !== null && newerRecorded <= olderRecorded) return;
    const owners = supersederFor.get(olderIndex) || new Set();
    owners.add(newerIndex);
    supersederFor.set(olderIndex, owners);
    const oldPeers = conflictPeers.get(olderIndex) || new Set();
    oldPeers.add(newerIndex);
    conflictPeers.set(olderIndex, oldPeers);
    const newPeers = conflictPeers.get(newerIndex) || new Set();
    newPeers.add(olderIndex);
    conflictPeers.set(newerIndex, newPeers);
  };
  list.forEach((candidate, index) => {
    for (const id of [...listedIds(candidate?.supersedesId), ...listedIds(candidate?.supersedesIds)]) link(index, id);
    if (candidate?.supersededBy != null) {
      const source = sourceId(candidate);
      const matches = source ? recordsById.get(`${source}\u0000${String(candidate.supersededBy)}`) || [] : [];
      if (matches.length === 1) link(matches[0], candidateId(candidate));
    }
  });

  return list.map((candidate, index) => {
    const eventTime = firstDate(candidate?.eventAt, candidate?.validAt, candidate?.eventTs, candidate?.eventTime, candidate?.t, candidate?.validFrom);
    const recordedTime = firstDate(candidate?.recordedAt, candidate?.ts, candidate?.createdAt);
    const from = firstDate(candidate?.validFrom, candidate?.eventAt, candidate?.validAt, candidate?.eventTs, candidate?.eventTime, candidate?.t);
    const to = firstDate(candidate?.validTo, candidate?.validUntil);
    const recordWindow = temporalSpec?.recordedWindow ?? window;
    const eventMatchedWindow = Boolean(window && ((from !== null && from <= window.endMs && (to === null || to >= window.startMs))
      || (from === null && eventTime !== null && eventTime >= window.startMs && eventTime <= window.endMs)));
    const matchedWindow = eventMatchedWindow || Boolean(from === null && recordWindow && recordedTime !== null
      && recordedTime >= recordWindow.startMs && recordedTime <= recordWindow.endMs);
    const superseders = [...(supersederFor.get(index) || [])].sort((a, b) => String(candidateId(list[a])).localeCompare(String(candidateId(list[b]))));
    const supersededBy = superseders.length === 1 ? candidateId(list[superseders[0]]) : null;
    const ambiguousSupersede = superseders.length > 1;
    const conflictCandidateIds = [...(conflictPeers.get(index) || [])]
      .map(peerIndex => candidateId(list[peerIndex]))
      .filter((id) => id !== null)
      .sort((a, b) => a.localeCompare(b));
    let delta = 0;
    let reason = 'neutral';
    const hasTime = eventTime !== null || recordedTime !== null || from !== null || to !== null;
    if (temporalSpec?.hasTemporal && window && hasTime) {
      if (supersededBy && matchedWindow) {
        delta = -maxPenalty;
        reason = 'superseded_in_window';
      } else if (!matchedWindow && (eventTime !== null || (from === null && recordedTime !== null))) {
        delta = -Math.min(maxPenalty, 0.04);
        reason = 'event_outside_window';
      } else if (matchedWindow && !ambiguousSupersede && superseders.length === 0) {
        delta = maxBoost;
        reason = 'valid_in_window';
      } else if (ambiguousSupersede) {
        reason = 'ambiguous_supersede';
      }
    } else if (temporalSpec?.hasTemporal && temporalSpec.direction === 'latest' && hasTime) {
      if (supersededBy) {
        delta = -maxPenalty;
        reason = 'superseded_current';
      } else if (!ambiguousSupersede && superseders.length === 0) {
        delta = maxBoost;
        reason = 'current_version';
      } else if (ambiguousSupersede) {
        reason = 'ambiguous_supersede';
      }
    } else if (!hasTime) {
      reason = 'missing_timestamps';
    }
    return {
      eventTime,
      recordedTime,
      matchedWindow,
      supersededBy,
      conflictCandidateIds: [...new Set(conflictCandidateIds)],
      delta,
      reason,
    };
  });
}

// ============================================================================
// RFC v4.3 §1.2 Four-Time Bitemporal Visibility & Resolution
// Dimensions:
//   - eventTime (validFrom / validUntil): real-world validity interval [validFrom, validUntil)
//   - utteredAt: utterance origin timestamp (provenance/ordering only; NEVER replaces eventTime or knownAt)
//   - knownAt (recordedAt): transaction time when system recorded the evidence
//   - governanceVersion: governance policy/rule version
// ============================================================================

function parseBoundTimestamp(value, fallback) {
  if (value === undefined || value === null || value === '') return fallback;
  if (value === Infinity || value === -Infinity) return value;
  if (typeof value === 'number') return Number.isFinite(value) ? value : fallback;
  const parsed = Date.parse(String(value));
  return Number.isFinite(parsed) ? parsed : fallback;
}

function parseGovernanceVersion(value, fallback) {
  if (value === undefined || value === null || value === '') return fallback;
  if (value === Infinity || value === -Infinity) return value;
  const num = Number(value);
  return Number.isFinite(num) ? num : fallback;
}

function extractFourTimeFields(row) {
  if (!row || typeof row !== 'object') {
    return {
      validFrom: -Infinity,
      validUntil: Infinity,
      eventTime: null,
      utteredAt: null,
      knownAt: -Infinity,
      governanceVersion: 0,
    };
  }
  const eventTime = firstDate(row.eventTime, row.eventAt, row.validAt, row.eventTs, row.t);
  const validFrom = parseBoundTimestamp(
    row.validFrom ?? row.valid_from_ms ?? row.eventTime ?? row.eventAt ?? row.validAt ?? row.eventTs ?? row.t,
    -Infinity,
  );
  const validUntil = parseBoundTimestamp(
    row.validUntil ?? row.valid_until_ms ?? row.validTo,
    Infinity,
  );
  // utteredAt is strictly for provenance/audit and NEVER substitutes for eventTime or knownAt
  const utteredAt = firstDate(row.utteredAt, row.uttered_at_ms);
  const knownAt = parseBoundTimestamp(
    row.knownAt ?? row.recordedAt ?? row.recorded_at_ms ?? row.ts ?? row.createdAt,
    -Infinity,
  );
  const governanceVersion = parseGovernanceVersion(
    row.governanceVersion ?? row.governance_version,
    0,
  );
  return {
    validFrom,
    validUntil,
    eventTime: eventTime ?? (Number.isFinite(validFrom) ? validFrom : null),
    utteredAt,
    knownAt,
    governanceVersion,
  };
}

function extractRowOrdinalSeq(row) {
  const direct = row?.seq ?? row?.ordinal ?? row?.sequence;
  if (direct !== undefined && direct !== null && String(direct).trim() !== '' && Number.isFinite(Number(direct))) {
    return Number(direct);
  }
  const match = /(?:#|\b)seq[=:](\d+)/i.exec(String(row?.ptr ?? row?.id ?? row?.key ?? ''));
  return match ? Number(match[1]) : null;
}

function normalizeBitemporalCut(cut = {}) {
  const hasExplicitOrdinal = cut.ordinal !== undefined && cut.ordinal !== null && Number.isFinite(Number(cut.ordinal));
  const hasExplicitValidAt = (cut.validAt ?? cut.v ?? cut.validTime) !== undefined;
  const validAt = parseBoundTimestamp(
    cut.validAt ?? cut.v ?? cut.validTime,
    hasExplicitOrdinal && !hasExplicitValidAt ? Infinity : Date.now(),
  );
  const knownAt = parseBoundTimestamp(cut.knownAt ?? cut.tau ?? cut.recordedAt ?? cut.asOf, Infinity);
  const governanceVersion = parseGovernanceVersion(cut.governanceVersion ?? cut.g ?? cut.govVersion, Infinity);
  return {
    validAt,
    knownAt,
    governanceVersion,
    ordinal: hasExplicitOrdinal ? Number(cut.ordinal) : null,
    ordinalOperator: hasExplicitOrdinal ? String(cut.ordinalOperator || cut.operator || 'by') : null,
  };
}

/**
 * Evaluate whether an evidence or edge row is visible at slice (v, tau, g):
 *   row.knownAt <= tau && row.governanceVersion <= g && row.validFrom <= v && v < row.validUntil
 *   (and logical ordinal cut when cut.ordinal is specified).
 *
 * Strictly enforces half-open validity interval [validFrom, validUntil) and never uses `utteredAt`
 * as a substitute for `eventTime` or `knownAt`.
 *
 * @param {object} row
 * @param {{ validAt?: number|string, knownAt?: number|string, governanceVersion?: number, ordinal?: number, ordinalOperator?: string }} [cut]
 * @returns {boolean}
 */
export function visibleAt(row, cut = {}) {
  if (!row || typeof row !== 'object') return false;
  const { validAt: v, knownAt: tau, governanceVersion: g, ordinal, ordinalOperator } = normalizeBitemporalCut(cut);
  const times = extractFourTimeFields(row);
  if (times.validUntil <= times.validFrom) return false;
  const withinValidUntil = v === Infinity ? times.validUntil === Infinity : v < times.validUntil;
  if (!(times.knownAt <= tau && times.governanceVersion <= g && times.validFrom <= v && withinValidUntil)) {
    return false;
  }
  if (ordinal !== null) {
    const seq = extractRowOrdinalSeq(row);
    if (seq !== null) {
      if (ordinalOperator === 'before') return seq < ordinal;
      if (ordinalOperator === 'after') return seq > ordinal;
      return seq <= ordinal;
    }
  }
  return true;
}

const SCOPED_RENAME_ZH_RE = /([\u4e00-\u9fffA-Za-z0-9_·-]{2,20}?)\s*(?:自第\s*\d+\s*[次回章期轮阶段步日][^\s，。；]{0,6}|此后|后来|现已|已经|正式|随后)?\s*(?:改名为|更名为|改称为?|重命名为)\s*[「“"]?([\u4e00-\u9fffA-Za-z0-9_·-]{2,20})[」”"]?/gu;
const SCOPED_PAREN_OLDNAME_RE = /([\u4e00-\u9fffA-Za-z0-9_·-]{2,20})\s*[（(]\s*(?:原名|曾用名|旧称|原称)\s*[:：]?\s*([\u4e00-\u9fffA-Za-z0-9_·-]{2,20})\s*[）)]/gu;
const SCOPED_RENAME_EN_RE = /\b([A-Za-z][A-Za-z0-9_-]{2,24})\s+(?:was\s+)?renamed\s+to\s+([A-Za-z][A-Za-z0-9_-]{2,24})\b/giu;
const ALIAS_STOP_RE = /^(?:该|此|本|其|原|新|旧|项目|系统|服务|模块|名称|代号|记录|提交|状态|取值|这个|那个)$/;

function cleanAliasToken(raw) {
  const s = String(raw ?? '').trim().replace(/^[「“"（(【\s]+|[」”"）)】\s，。；：:]+$/gu, '').trim();
  if (s.length < 2 || s.length > 24 || ALIAS_STOP_RE.test(s)) return null;
  return s;
}

/**
 * Extract strictly source-scoped rename / alias pairs from candidate texts.
 * Aliases NEVER cross echoSourceId / scope boundaries.
 *
 * @param {Array<object>} candidates
 * @returns {Map<string, Map<string, Set<string>>>}
 */
export function extractScopedAliases(candidates) {
  const bySource = new Map();
  const list = Array.isArray(candidates) ? candidates : [];
  const addLink = (srcKey, aRaw, bRaw) => {
    const a = cleanAliasToken(aRaw);
    const b = cleanAliasToken(bRaw);
    if (!a || !b || a.toLowerCase() === b.toLowerCase()) return;
    if (!bySource.has(srcKey)) bySource.set(srcKey, new Map());
    const map = bySource.get(srcKey);
    const aLow = a.toLowerCase();
    const bLow = b.toLowerCase();
    if (!map.has(aLow)) map.set(aLow, new Set([a]));
    if (!map.has(bLow)) map.set(bLow, new Set([b]));
    map.get(aLow).add(b);
    map.get(bLow).add(a);
    // Transitive closure within the same source (bounded)
    for (const peer of Array.from(map.get(aLow))) {
      const pLow = peer.toLowerCase();
      if (!map.has(pLow)) map.set(pLow, new Set([peer]));
      map.get(pLow).add(b);
      map.get(bLow).add(peer);
    }
  };
  for (const row of list) {
    if (!row || typeof row !== 'object') continue;
    const srcKey = sourceId(row) ?? normalizeScope(row) ?? (row.session ? `session:${String(row.session)}` : '__default__');
    const text = String(row.text ?? row.snippet ?? row.hitWindowText ?? '').slice(0, 8192);
    if (!text) continue;
    for (const sent of text.split(/[。；;\n!?！？]+/u)) {
      if (!/(?:改名|更名|改称|重命名|原名|曾用名|旧称|原称|renamed\s+to)/iu.test(sent)) continue;
      for (const m of sent.matchAll(SCOPED_RENAME_ZH_RE)) addLink(srcKey, m[1], m[2]);
      for (const m of sent.matchAll(SCOPED_PAREN_OLDNAME_RE)) addLink(srcKey, m[2], m[1]);
      for (const m of sent.matchAll(SCOPED_RENAME_EN_RE)) addLink(srcKey, m[1], m[2]);
    }
  }
  return bySource;
}

function normalizeClaimValue(row) {
  const raw = row?.claimValue ?? row?.value ?? row?.object ?? row?.answer ?? row?.text;
  if (raw === undefined || raw === null) return '';
  return String(raw).trim().toLowerCase();
}

function normalizeClaimKey(row) {
  const raw = row?.claimKey ?? row?.factKey ?? row?.subjectKey ?? row?.slotKey;
  if (raw === undefined || raw === null) return null;
  const s = String(raw).trim().toLowerCase();
  return s || null;
}

function summarizeConflictItem(row, idx) {
  const times = extractFourTimeFields(row);
  const normScope = normalizeScope(row);
  const rawSource = sourceId(row);
  return {
    id: candidateId(row) ?? String(idx),
    ptr: row?.ptr ?? row?.ref ?? null,
    scope: normScope,
    echoSourceId: rawSource ?? normScope,
    sourceId: normScope,
    claimKey: normalizeClaimKey(row),
    claimValue: row?.claimValue ?? row?.value ?? row?.object ?? null,
    eventTime: times.eventTime,
    validFrom: Number.isFinite(times.validFrom) ? times.validFrom : null,
    validUntil: Number.isFinite(times.validUntil) ? times.validUntil : null,
    utteredAt: times.utteredAt,
    knownAt: Number.isFinite(times.knownAt) ? times.knownAt : null,
    governanceVersion: times.governanceVersion,
  };
}

function canReach(start, target, adj) {
  if (start === target) return true;
  const visited = new Set([start]);
  const stack = [start];
  while (stack.length > 0) {
    const cur = stack.pop();
    const nexts = adj[cur] || [];
    for (const nxt of nexts) {
      if (nxt === target) return true;
      if (!visited.has(nxt)) {
        visited.add(nxt);
        stack.push(nxt);
      }
    }
  }
  return false;
}

/**
 * Four-time bitemporal evidence resolution under slice (v, tau, g) (RFC v4.3 §1.2).
 * Never mutates input arrays or records.
 *
 * Returns one of:
 *   - `{ state: 'ABSTAIN_NO_EVIDENCE', evidence: [], conflicts: [] }`
 *   - `{ state: 'CONFLICT_UNRESOLVED', evidence: visible, conflicts: unresolved }`
 *   - `{ state: 'EVIDENCE_RESOLVED', evidence: selectedValidVersions, conflicts: [] }`
 *
 * @param {Array<object>} candidates
 * @param {Array<object>} [edges=[]]
 * @param {{ validAt?: number|string, knownAt?: number|string, governanceVersion?: number }} [cut={}]
 * @returns {object}
 */
export function resolveBitemporal(candidates, edges = [], cut = {}) {
  const list = Array.isArray(candidates) ? candidates : [];
  const edgeList = Array.isArray(edges) ? edges : [];
  const normalizedCut = normalizeBitemporalCut(cut);

  // P0-03: Build explicit originalIndex -> visibleIndex map during visibility filtering so edges
  // referencing filtered-out original indices are strictly dropped instead of remapping onto wrong visible rows.
  const visible = [];
  const originalToVisible = new Map();
  for (let i = 0; i < list.length; i += 1) {
    const row = list[i];
    if (visibleAt(row, normalizedCut)) {
      originalToVisible.set(i, visible.length);
      visible.push(row);
    }
  }

  if (visible.length === 0) {
    return {
      state: BITEMPORAL_STATES.ABSTAIN_NO_EVIDENCE,
      evidence: [],
      conflicts: [],
      activeEdges: [],
      cut: normalizedCut,
    };
  }

  // Build scope-qualified index over visible candidates aligned with buildExactSupersedeEdges aliases (P0-04)
  const scopedIndex = new Map();
  const pushScoped = (scope, alias, idx) => {
    if (!scope || !alias) return;
    const key = `${scope}\u0000${alias}`;
    let bucket = scopedIndex.get(key);
    if (!bucket) {
      bucket = [];
      scopedIndex.set(key, bucket);
    }
    if (!bucket.includes(idx)) bucket.push(idx);
  };

  for (let i = 0; i < visible.length; i += 1) {
    const row = visible[i];
    const scope = normalizeScope(row);
    if (!scope) continue;
    const idAliases = [candidateId(row), row?.key, row?.rowId, row?.moId];
    for (const alias of idAliases) {
      if (alias == null) continue;
      const s = String(alias).trim();
      if (!s) continue;
      pushScoped(scope, s, i);
      if (/^\d+$/.test(s)) {
        pushScoped(scope, `mo:${s}`, i);
        pushScoped(scope, `墨:${s}`, i);
      }
      const normPtr = normalizeExactPtr(s);
      if (normPtr && normPtr !== s) pushScoped(scope, normPtr, i);
    }
    for (const rawP of [row?.ptr, row?.ref]) {
      if (rawP == null) continue;
      const s = String(rawP).trim();
      if (s) pushScoped(scope, s, i);
      const normPtr = normalizeExactPtr(rawP);
      if (normPtr) pushScoped(scope, normPtr, i);
    }
    const scopedWord = buildScopedWordKey(row);
    if (scopedWord) pushScoped(scope, scopedWord, i);
  }

  const resolveEdgeEndpoint = (rawIdx, rawKey, expectedScope) => {
    if (rawIdx !== undefined && rawIdx !== null && Number.isInteger(Number(rawIdx))) {
      const origIdx = Number(rawIdx);
      const visIdx = originalToVisible.get(origIdx);
      if (visIdx === undefined) return null;
      const sc = normalizeScope(visible[visIdx]);
      if (!sc || (expectedScope && sc !== expectedScope)) return null;
      return visIdx;
    }
    if (rawKey === undefined || rawKey === null) return null;
    const res = resolveScopedAlias(rawKey, expectedScope, scopedIndex);
    return res.status === 'ok' ? res.candidate : null;
  };

  const rawSupersedeMap = new Map();
  const explicitConflictPairs = new Map();

  const addConflictPair = (i, j, reason, claimKey = null) => {
    if (i === j) return;
    const lo = i < j ? i : j;
    const hi = i < j ? j : i;
    const key = `${lo}<->${hi}`;
    if (!explicitConflictPairs.has(key)) {
      explicitConflictPairs.set(key, { aIdx: lo, bIdx: hi, reason, claimKey });
    }
  };

  const tryAcceptSupersede = (edgeObj, newIdx, oldIdx) => {
    if (newIdx === null || oldIdx === null) return;
    const newer = visible[newIdx];
    const older = visible[oldIdx];
    if (!sameSupersessionScope(edgeObj, newer, older)) return;
    if (appendOnly(older)) return;
    const pairKey = `${newIdx}->${oldIdx}`;
    if (!rawSupersedeMap.has(pairKey)) {
      rawSupersedeMap.set(pairKey, {
        newIdx,
        oldIdx,
        newId: candidateId(newer) ?? String(newIdx),
        oldId: candidateId(older) ?? String(oldIdx),
        sourceId: normalizeScope(newer),
      });
    }
  };

  // 1. Filter explicit edges by four-time visibility AND unified sameSupersessionScope
  for (let k = 0; k < edgeList.length; k += 1) {
    const e = edgeList[k];
    if (!e || typeof e !== 'object') continue;
    if (!visibleAt(e, normalizedCut)) continue;

    const kind = e.kind != null ? String(e.kind).trim().toLowerCase() : null;
    const edgeScope = normalizeScope(e);
    const newScope = normalizeScope({ sourceId: e.newEchoSourceId ?? e.newSourceId }) ?? edgeScope;
    const oldScope = normalizeScope({ sourceId: e.oldEchoSourceId ?? e.oldSourceId }) ?? edgeScope;

    if (kind === 'conflict' || kind === 'contradicts' || kind === 'mutual_exclusion') {
      const aIdx = resolveEdgeEndpoint(e.aIdx ?? e.fromIdx ?? e.newIdx, e.aId ?? e.fromId ?? e.newId ?? e.a, newScope);
      const bIdx = resolveEdgeEndpoint(e.bIdx ?? e.toIdx ?? e.oldIdx, e.bId ?? e.toId ?? e.oldId ?? e.b, oldScope);
      if (aIdx !== null && bIdx !== null && sameSupersessionScope(e, visible[aIdx], visible[bIdx])) {
        addConflictPair(aIdx, bIdx, kind, e.claimKey ?? null);
      }
      continue;
    }

    const isSupersede = kind === 'supersedes'
      || kind === 'conflict_supersede'
      || e.polarity === -1
      || (kind === null && e.polarity === undefined && (e.newId !== undefined || e.oldId !== undefined || e.new !== undefined || e.old !== undefined));
    if (!isSupersede || e.polarity === 1) continue;

    const newIdx = resolveEdgeEndpoint(e.newIdx ?? e.fromIdx, e.newId ?? e.new ?? e.fromId ?? e.newKey, newScope);
    const oldIdx = resolveEdgeEndpoint(e.oldIdx ?? e.toIdx, e.oldId ?? e.old ?? e.toId ?? e.oldKey, oldScope);
    tryAcceptSupersede(e, newIdx, oldIdx);
  }

  // 2. Also inspect inline candidate supersede/conflict pointers (strictly same-scope & both visible; P0-04)
  //    Preserves target scope declarations (`supersedesEchoSourceId`, `supersededByEchoSourceId`, `conflictsWithEchoSourceId`),
  //    supports singular/plural pointer & ID aliases identically to `buildExactSupersedeEdges`, and enforces `sameSupersessionScope`.
  for (let i = 0; i < visible.length; i += 1) {
    const row = visible[i];
    const scope = normalizeScope(row);
    if (!scope) continue;

    const declaredTargetScope = normalizeScope({ sourceId: row.supersedesEchoSourceId });
    const targetScope = declaredTargetScope ?? scope;
    const forwardEdgeObj = declaredTargetScope
      ? { echoSourceId: scope, newEchoSourceId: scope, oldEchoSourceId: declaredTargetScope }
      : { echoSourceId: scope };

    const targetPtrs = [
      ...listedIds(row.supersedesPtr),
      ...listedIds(row.supersedesPtrs),
    ];
    for (const rawPtr of targetPtrs) {
      if (declaredTargetScope && declaredTargetScope !== scope) continue;
      const normPtr = normalizeExactPtr(rawPtr);
      if (!normPtr) continue;
      const res = resolveScopedAlias(normPtr, targetScope, scopedIndex);
      if (res.status === 'ok') tryAcceptSupersede(forwardEdgeObj, i, res.candidate);
    }

    const targetIds = [
      ...listedIds(row.supersedesId),
      ...listedIds(row.supersedesIds),
      ...listedIds(row.supersedes),
    ];
    for (const oldAlias of targetIds) {
      if (declaredTargetScope && declaredTargetScope !== scope) continue;
      const res = resolveScopedAlias(oldAlias, targetScope, scopedIndex);
      if (res.status === 'ok') tryAcceptSupersede(forwardEdgeObj, i, res.candidate);
    }

    const declaredNewerScope = normalizeScope({ sourceId: row.supersededByEchoSourceId });
    const reverseEdgeObj = declaredNewerScope
      ? { echoSourceId: scope, newEchoSourceId: declaredNewerScope, oldEchoSourceId: scope }
      : { echoSourceId: scope };
    for (const newAlias of listedIds(row.supersededBy)) {
      if (declaredNewerScope && declaredNewerScope !== scope) continue;
      const res = resolveScopedAlias(newAlias, scope, scopedIndex);
      if (res.status === 'ok') tryAcceptSupersede(reverseEdgeObj, res.candidate, i);
    }

    const declaredConflictScope = normalizeScope({ sourceId: row.conflictsWithEchoSourceId });
    const conflictEdgeObj = declaredConflictScope
      ? { echoSourceId: scope, newEchoSourceId: scope, oldEchoSourceId: declaredConflictScope }
      : { echoSourceId: scope };
    for (const confAlias of listedIds(row.conflictsWith)) {
      if (declaredConflictScope && declaredConflictScope !== scope) continue;
      const res = resolveScopedAlias(confAlias, scope, scopedIndex);
      if (res.status === 'ok' && sameSupersessionScope(conflictEdgeObj, visible[i], visible[res.candidate])) {
        addConflictPair(i, res.candidate, 'explicit_conflict_with', normalizeClaimKey(row));
      }
    }
  }

  // 3. Isolate cyclic supersession SCCs via Tarjan SCC: cycles are unresolved conflicts!
  const allActiveEdges = Array.from(rawSupersedeMap.values()).sort((a, b) => a.newIdx - b.newIdx || a.oldIdx - b.oldIdx);
  const scc = analyzeSupersessionScc(visible.length, allActiveEdges, visible);
  const acyclicEdges = scc.acyclicEdges;

  // Build reachability adjacency from acyclic same-scope supersession edges
  const adj = Array.from({ length: visible.length }, () => []);
  for (const e of acyclicEdges) {
    adj[e.newIdx].push(e.oldIdx);
  }

  // 4. Find mutually exclusive claims within the same scope & visible slice
  const byScopeClaim = new Map();
  for (let i = 0; i < visible.length; i += 1) {
    const row = visible[i];
    const ck = normalizeClaimKey(row);
    if (!ck) continue;
    const scope = normalizeScope(row) ?? '__unscoped__';
    const key = `${scope}\u0000${ck}`;
    let bucket = byScopeClaim.get(key);
    if (!bucket) {
      bucket = [];
      byScopeClaim.set(key, bucket);
    }
    bucket.push(i);
  }
  for (const indices of byScopeClaim.values()) {
    if (indices.length < 2) continue;
    for (let p = 0; p < indices.length; p += 1) {
      for (let q = p + 1; q < indices.length; q += 1) {
        const i = indices[p];
        const j = indices[q];
        if (normalizeClaimValue(visible[i]) !== normalizeClaimValue(visible[j])) {
          addConflictPair(i, j, 'mutually_exclusive_claim', normalizeClaimKey(visible[i]));
        }
      }
    }
  }

  // 5. Check whether each mutually exclusive pair is uniquely resolved by acyclic activeEdges
  //    P1-07: Emit standardized `left`/`right`/`a`/`b` + `ptrA`/`ptrB`/`idA`/`idB`/`echoSourceId`/`sccId`
  //    alongside `items` so downstream CRAG reads complete four-time & pointer metadata with zero nulls.
  const unresolved = [];
  for (let cIdx = 0; cIdx < scc.unresolvedConflictCycles.length; cIdx += 1) {
    const cyc = scc.unresolvedConflictCycles[cIdx];
    const cycItems = cyc.nodeIndices.map((idx) => summarizeConflictItem(visible[idx], idx));
    const leftItem = cycItems[0] ?? null;
    const rightItem = cycItems[1] ?? cycItems[0] ?? null;
    unresolved.push({
      sccId: cyc.sccId ?? `scc-${cIdx}`,
      reason: cyc.kind,
      state: BITEMPORAL_STATES.CONFLICT_UNRESOLVED,
      items: cycItems,
      left: leftItem,
      right: rightItem,
      a: leftItem,
      b: rightItem,
      ptrA: leftItem?.ptr ?? null,
      ptrB: rightItem?.ptr ?? null,
      idA: leftItem?.id ?? null,
      idB: rightItem?.id ?? null,
      echoSourceId: leftItem?.echoSourceId ?? rightItem?.echoSourceId ?? null,
      edges: cyc.edges,
    });
  }
  for (const pair of explicitConflictPairs.values()) {
    const aResolvesB = canReach(pair.aIdx, pair.bIdx, adj);
    const bResolvesA = canReach(pair.bIdx, pair.aIdx, adj);
    const uniquelyResolved = (aResolvesB && !bResolvesA) || (bResolvesA && !aResolvesB);
    if (!uniquelyResolved) {
      const leftItem = summarizeConflictItem(visible[pair.aIdx], pair.aIdx);
      const rightItem = summarizeConflictItem(visible[pair.bIdx], pair.bIdx);
      unresolved.push({
        sccId: null,
        reason: pair.reason,
        claimKey: pair.claimKey,
        state: BITEMPORAL_STATES.CONFLICT_UNRESOLVED,
        items: [leftItem, rightItem],
        left: leftItem,
        right: rightItem,
        a: leftItem,
        b: rightItem,
        ptrA: leftItem.ptr,
        ptrB: rightItem.ptr,
        idA: leftItem.id,
        idB: rightItem.id,
        echoSourceId: leftItem.echoSourceId ?? rightItem.echoSourceId ?? null,
      });
    }
  }

  if (unresolved.length > 0) {
    return {
      state: BITEMPORAL_STATES.CONFLICT_UNRESOLVED,
      evidence: visible.map((row) => ({ ...row })),
      conflicts: unresolved,
      activeEdges: acyclicEdges,
      cut: normalizedCut,
    };
  }

  // 6. Select valid non-superseded versions (keep append_only entries intact)
  const supersededSet = new Set();
  for (const e of acyclicEdges) {
    if (!appendOnly(visible[e.oldIdx])) {
      supersededSet.add(e.oldIdx);
    }
  }

  const validVersions = [];
  const retiredVersions = [];
  for (let i = 0; i < visible.length; i += 1) {
    const copy = { ...visible[i] };
    if (supersededSet.has(i)) retiredVersions.push(copy);
    else validVersions.push(copy);
  }

  return {
    state: BITEMPORAL_STATES.EVIDENCE_RESOLVED,
    evidence: validVersions,
    superseded: retiredVersions,
    conflicts: [],
    activeEdges: acyclicEdges,
    cut: normalizedCut,
  };
}
