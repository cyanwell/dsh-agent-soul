// Pure bilingual temporal query parsing and bounded bitemporal ranking helpers.
const DAY = 86_400_000;
const MONTHS = Object.freeze({ january: 0, jan: 0, february: 1, feb: 1, march: 2, mar: 2, april: 3, apr: 3, may: 4, june: 5, jun: 5, july: 6, jul: 6, august: 7, aug: 7, september: 8, sep: 8, sept: 8, october: 9, oct: 9, november: 10, nov: 10, december: 11, dec: 11 });
const MONTH_RE = /\b(january|jan|february|feb|march|mar|april|apr|may|june|jun|july|jul|august|aug|september|sept?|october|oct|november|nov|december|dec)\s+(\d{4})\b/gi;
const ABSOLUTE_RES = [
  /\b(\d{4})-(\d{1,2})-(\d{1,2})\b/g,
  /(?<!\d)(\d{4})\/(\d{1,2})\/(\d{1,2})(?!\d)/g,
  /(\d{4})年(\d{1,2})月(\d{1,2})日?/g,
];
function validDate(y, m, d) { const dt = new Date(Date.UTC(y, m - 1, d)); return dt.getUTCFullYear() === y && dt.getUTCMonth() === m - 1 && dt.getUTCDate() === d ? dt.getTime() : null; }
function dateValue(value) { if (Number.isFinite(Number(value)) && typeof value === 'number') return value; const n = Date.parse(value); return Number.isFinite(n) ? n : null; }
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

export function extractTemporalQuerySpec(query, nowMs = Date.now()) {
  const text = String(query ?? ''); const low = text.toLowerCase(); const now = Number.isFinite(Number(nowMs)) ? Number(nowMs) : Date.now();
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
    : /\b(latest|most recent|newest|current|now)\b|最新|最近|目前|当前/u.test(low) ? 'latest'
    : /\b(earliest|oldest|first|chronological|before)\b|最早|先后|之前/u.test(low) ? 'earliest'
      : null;
  const relative = Boolean(ago || zhAgo || /\b(before|after|between|how long ago)\b|之前|之后|多久以前/u.test(low));
  return { query: text, nowMs: now, window, anchors: dates.map(({ startMs, endMs, text: label }) => ({ startMs, endMs, label })), direction, relative, hasTemporal: Boolean(window || dates.length || relative || direction), bitemporal: true };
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
