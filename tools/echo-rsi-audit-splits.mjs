import fs from 'node:fs';
import { createHash } from 'node:crypto';
import { pathToFileURL } from 'node:url';

const SPLITS = ['dev', 'holdout', 'forward', 'adversarial'];
const THRESHOLD = 0.80;
const SIGNATURE_SIZE = 32;
const sha256 = (text) => createHash('sha256').update(text, 'utf8').digest('hex');
const normalizeText = (text) => text.normalize('NFKC').replace(/\s+/gu, ' ').trim();

function shingles(text) {
  const chars = Array.from(text);
  const grams = new Set();
  for (let i = 0; i + 5 <= chars.length; i += 1) grams.add(chars.slice(i, i + 5).join(''));
  return grams;
}

function minHash(grams) {
  const signature = new Uint32Array(SIGNATURE_SIZE).fill(0xffffffff);
  for (const gram of grams) {
    // Independently seeded 32-bit hashes. Combine UTF-8-derived hashes using double hashing.
    const seed = createHash('sha256').update(gram).digest();
    const a = seed.readUInt32LE(0), b = seed.readUInt32LE(4) | 1;
    for (let i = 0; i < signature.length; i += 1) {
      const value = (a + Math.imul(i, b)) >>> 0;
      if (value < signature[i]) signature[i] = value;
    }
  }
  return signature;
}

function arr(value) {
  return value == null ? [] : Array.isArray(value) ? value : [value];
}

function rowsOf(input, split) {
  if (Array.isArray(input)) return input;
  const rows = input?.[split] ?? input?.samples ?? input?.items ?? input?.records ?? input?.questions;
  if (!Array.isArray(rows)) throw new Error(`${split} must contain an array of records`);
  return rows;
}

function parseDate(value, label) {
  if (value == null) return null;
  if (typeof value === 'string') {
    const iso = /^(\d{4})-(\d{2})-(\d{2})(?:T\d{2}:\d{2}(?::\d{2}(?:\.\d+)?)?(?:Z|[+-]\d{2}:\d{2}))?$/iu.exec(value);
    if (!iso) throw new Error(`${label} must use ISO 8601 with an explicit time zone or epoch milliseconds`);
    const [, year, month, day] = iso.map(Number);
    const leap = year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0);
    const monthLengths = [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if (month < 1 || month > 12 || day < 1 || day > monthLengths[month - 1]) throw new Error(`Invalid date in ${label}`);
  }
  const n = typeof value === 'number' ? value : Date.parse(value);
  if (!Number.isFinite(n) || Math.abs(n) > 8.64e15) throw new Error(`Invalid timestamp in ${label}`);
  return n;
}

function refs(item) {
  const fields = {
    session: ['session', 'sessionId', 'sessionIds', 'parentSessionId', 'sourceSessionId', 'originalSessionId', 'threadId', 'threadIds', 'parentThreadId', 'rootThreadId', 'conversationId', 'parentId'],
    document: ['docId', 'docIds', 'documentId', 'documentIds', 'sourceDocId', 'sourceDocumentId'],
    template: ['templateId', 'templateFamily', 'templateFamilyId'],
    fact: ['factId', 'factIds'],
    group: ['groupId', 'componentId', 'lineageId', 'links'],
  };
  const lineageIds = arr(item.id).filter((id) => ['string', 'number'].includes(typeof id) && String(id).trim());
  return [...lineageIds.map((id) => `session:${String(id).trim()}`), ...Object.entries(fields).flatMap(([domain, keys]) => keys.flatMap((key) => arr(item[key])
    .filter((id) => (typeof id === 'string' || typeof id === 'number') && String(id).trim())
    .map((id) => `${domain}:${String(id).trim()}`)))];
}

function windowRange(item) {
  const ordinal = item.windowIndex ?? item.windowOrd ?? item.wordOrd ?? item.word_ord;
  const start = item.windowStart ?? item.window?.start;
  const end = item.windowEnd ?? item.window?.end;
  if (ordinal != null && (!Number.isInteger(ordinal) || ordinal < 0)) throw new Error('Invalid window index');
  if ((start != null || end != null) && (!Number.isInteger(start) || !Number.isInteger(end) || start < 0 || end < start)) {
    throw new Error('Invalid window range');
  }
  return { ordinal, start, end };
}

function overlap(a, b) {
  return (a.ordinal != null && b.ordinal != null && Math.abs(a.ordinal - b.ordinal) <= 2)
    || (a.start != null && b.start != null && a.start <= b.end && b.start <= a.end);
}

const TEXT_FIELDS = new Set(['text', 'content', 'snippet', 'quote', 'body', 'message', 'messages', 'question', 'questions',
  'query', 'answer', 'answers', 'expectedAnswer', 'evidence', 'contexts', 'context', 'passages', 'documents', 'windows']);
const NON_TEXT_FIELDS = /^(?:id|ids|.*(?:Id|Ids|_id|_ids)|role|type|kind|category|source|timestamp|asOf|windowIndex|windowOrd|windowStart|windowEnd|wordOrd|word_ord)$/u;

function* textLeaves(value, path = [], inherited = false) {
  if (typeof value === 'string') {
    if (inherited) yield { raw: value, field: path.join('.') };
  } else if (Array.isArray(value)) {
    for (const [i, child] of value.entries()) yield* textLeaves(child, [...path, i], inherited);
  } else if (value && typeof value === 'object') {
    for (const [key, child] of Object.entries(value)) {
      if ((key === 'source' || key === 'window') && child && typeof child === 'object') {
        yield* textLeaves(child, [...path, key], inherited);
        continue;
      }
      if (NON_TEXT_FIELDS.test(key) || temporalKind(key)) continue;
      yield* textLeaves(child, [...path, key], inherited || TEXT_FIELDS.has(key));
    }
  }
}

const EVIDENCE_FIELDS = new Set(['evidence', 'windows', 'documents', 'context', 'contexts', 'passages']);
function* collectParts(value, path = [], evidence = null, inheritedScope = [], startsEvidenceItem = false) {
  if (Array.isArray(value)) {
    for (const [i, child] of value.entries()) yield* collectParts(child, [...path, i], evidence, inheritedScope, startsEvidenceItem);
  } else if (value && typeof value === 'object') {
    if (startsEvidenceItem) evidence = path.join('.');
    const { id: _recordId, ...source } = value;
    const scopes = refs(source).filter((key) => key.startsWith('document:') || key.startsWith('session:'));
    for (const key of ['sourceId', 'sourceIds', 'echoSourceId']) {
      for (const id of arr(value[key])) if (['string','number'].includes(typeof id) && String(id).trim()) scopes.push(`source:${id}`);
    }
    // Merge enclosing and child scopes so adding a docId on a nested object never drops an inherited sessionId.
    const scope = Array.from(new Set([...inheritedScope, ...scopes]));
    yield { value, path: path.join('.'), evidence, scopes: scope };
    for (const [key, child] of Object.entries(value)) {
      if (typeof child === 'object' || EVIDENCE_FIELDS.has(key)) {
        yield* collectParts(child, [...path, key], evidence, scope, EVIDENCE_FIELDS.has(key));
      }
    }
  } else if ((evidence !== null || startsEvidenceItem) && (typeof value === 'string'
    || (startsEvidenceItem && (value != null || typeof path.at(-1) === 'number')))) {
    yield { value: {}, path: path.join('.'), evidence: startsEvidenceItem ? path.join('.') : evidence, scopes: inheritedScope };
  }
}

function temporalKind(key) {
  const field = key.replace(/[_-]/gu, '').toLowerCase();
  if (['sessionstart','sessionstarttime','sessionstartedat','conversationstart','conversationstarttime','conversationstartedat','startedat','starttime'].includes(field)) return 'start';
  if (['asof','asoftime','snapshotat','snapshottime','cutofftime','queryasof'].includes(field)) return 'asOf';
  if (['timestamp','t','createdat','creationtime','eventtime','eventtimestamp','eventat','updatedat','publishedat','recordedat','observedat',
    'availableat','availabletime','visibleat','visibletime','visibilitytime','ingestedat','endedat','sessionendedat','questiontime','querytime','time','date'].includes(field)) return 'event';
  return null;
}

function checkTimes(parts, ref, cutoff, violations) {
  const flag = (reason, field) => violations.push({ kind: 'forward_cutoff', record: ref, reason, ...(field ? { field } : {}) });
  const partsWithDates = parts.map((part) => ({
    ...part,
    dates: Object.entries(part.value).flatMap(([key, value]) => {
      const kind = temporalKind(key);
      if (!kind || value == null) return [];
      const field = part.path ? `${part.path}.${key}` : key;
      try {
        if (!['number','string'].includes(typeof value)) throw new Error('Invalid timestamp');
        return [{ kind, field, at: parseDate(value, field) }];
      } catch { flag('invalid_timestamp', field); return []; }
    }),
  }));
  const questionDates = partsWithDates.filter((part) => !part.evidence).flatMap((part) => part.dates);
  const pick = (dates, kind) => dates.filter((entry) => entry.kind === kind).map((entry) => entry.at);
  const latestStart = Math.max(...pick(questionDates, 'start'));
  const earliestAsOf = Math.min(...pick(questionDates, 'asOf'));
  const latestEvent = Math.max(...pick(questionDates, 'event'));
  const forward = ref.split === 'forward';
  for (const { kind, field, at } of questionDates) {
    if (cutoff !== null && forward && at <= cutoff) flag('forward_timestamp_not_after_t0', field);
    if (cutoff !== null && !forward && at > cutoff) flag('protected_snapshot_after_t0', field);
    if (kind === 'event' && at < latestStart) flag('event_precedes_session_start', field);
    if (kind === 'asOf' && at < Math.max(latestStart, latestEvent)) flag('as_of_precedes_query', field);
  }
  if (forward && questionDates.length === 0) flag('missing_forward_timestamp');
  const querySnapshot = Number.isFinite(earliestAsOf) ? earliestAsOf : latestEvent;
  const limit = forward ? querySnapshot : Math.min(querySnapshot === -Infinity ? Infinity : querySnapshot, cutoff ?? Infinity);
  const hasVisibilityDate = (dates) => dates.some((entry) => entry.kind === 'event' || entry.kind === 'asOf');
  for (const [index, part] of partsWithDates.entries()) {
    if (!part.evidence) continue;
    const prefix = part.path ? part.path + '.' : '';
    // Container-only objects may hold independently timestamped source items.
    const hasEvidencePayload = Object.entries(part.value).some(([key, value]) =>
      (TEXT_FIELDS.has(key) && !EVIDENCE_FIELDS.has(key) && (typeof value === 'string' || Array.isArray(value)))
      || refs(part.value).length > 0 || part.value.windowIndex != null);
    const containsChildren = partsWithDates[index + 1]?.path.startsWith(prefix);
    if (forward && !hasVisibilityDate(part.dates) && (hasEvidencePayload || !containsChildren)) {
      const hasStampedDescendant = partsWithDates.some((candidate) => candidate.evidence === part.evidence && candidate.path
        && candidate.path.startsWith(prefix) && hasVisibilityDate(candidate.dates));
      const ancestorStamped = partsWithDates.some((candidate) => candidate.evidence === part.evidence && candidate.path
        && part.path.startsWith(candidate.path + '.') && hasVisibilityDate(candidate.dates));
      if (!ancestorStamped && !hasStampedDescendant) flag('missing_evidence_timestamp', part.path);
    }
    const partStart = Math.max(...pick(part.dates, 'start'));
    const partEvent = Math.max(...pick(part.dates, 'event'));
    for (const { kind, field, at } of part.dates) {
      if (at > limit) flag('evidence_after_snapshot', field);
      if (kind === 'event' && at < partStart) flag('evidence_event_precedes_session_start', field);
      if (kind === 'asOf' && at < Math.max(partStart, partEvent)) flag('evidence_as_of_precedes_event', field);
    }
  }
}

export function auditSplits(input, { t0 = input?.T0 ?? input?.t0 } = {}) {
  const dataset = input?.splits || input;
  if (!dataset || typeof dataset !== 'object' || Array.isArray(dataset)
    || !SPLITS.some((split) => Object.hasOwn(dataset, split))) throw new Error('Expected named dataset splits');
  const cutoff = parseDate(t0, 'T0');
  const violations = [];
  let nearDuplicateCount = 0;
  const records = [];
  const parent = [];
  const root = (i) => {
    while (parent[i] !== i) { parent[i] = parent[parent[i]]; i = parent[i]; }
    return i;
  };
  const join = (a, b) => { parent[root(a)] = root(b); };
  const firstRef = new Map();
  const texts = [];
  const windows = new Map();
  const splitCounts = {};

  for (const split of SPLITS) {
    const items = dataset[split] === undefined ? [] : rowsOf(dataset[split], split);
    splitCounts[split] = items.length;
    if (split === 'forward' && items.length && cutoff === null) throw new Error('T0 is required for forward records');
    for (const [index, item] of items.entries()) {
      if (!item || typeof item !== 'object' || Array.isArray(item)) throw new Error(`Invalid ${split} record at index ${index}`);
      const ref = { split, index, id: item.id == null ? null : String(item.id) };
      const i = records.push(ref) - 1;
      parent[i] = i;
      const parts = [...collectParts(item)];
      for (const part of parts) {
        for (const key of refs(part.value)) {
          if (firstRef.has(key)) join(i, firstRef.get(key));
          else firstRef.set(key, i);
        }

        const range = windowRange(part.value);
        if (range.ordinal == null && range.start == null) continue;
        if (!part.scopes.length) throw new Error('Window coordinates require a document, session or source ID');
        const reported = new Set();
        for (const key of new Set(part.scopes)) {
          const previous = windows.get(key) || [];
          for (const old of previous) {
            const crossSplit = records[old.i].split !== split;
            if ((!crossSplit && Boolean(old.evidence) === Boolean(part.evidence)) || !overlap(old, range)) continue;
            const pair = `${old.i}:${old.path}`;
            if (!reported.has(pair)) {
              violations.push({ kind: 'overlapping_window', left: records[old.i], right: ref,
                leftField: old.path, rightField: part.path, source: sha256(key) });
              reported.add(pair);
            }
          }
          previous.push({ ...range, i, evidence: part.evidence, path: part.path });
          windows.set(key, previous);
        }
      }

      const seenTexts = new Set();
      for (const { raw, field } of textLeaves(item)) {
        const text = normalizeText(raw);
        if (!text || seenTexts.has(text)) continue;
        seenTexts.add(text);
        texts.push({ i, field, fingerprint: sha256(text), rawFingerprint: sha256(raw), grams: shingles(text) });
      }
      checkTimes(parts, ref, cutoff, violations);
    }
  }

  const exact = new Map();
  const index = new Map();
  const describe = (t) => ({ ...records[t.i], field: t.field, fingerprint: t.fingerprint, rawFingerprint: t.rawFingerprint });
  for (const [at, text] of texts.entries()) {
    const duplicates = exact.get(text.fingerprint) || [];
    for (const other of duplicates) {
      if (records[other.i].split === records[text.i].split) continue;
      join(other.i, text.i);
      violations.push({ kind: 'exact_duplicate', left: describe(other), right: describe(text) });
    }
    duplicates.push(text);
    exact.set(text.fingerprint, duplicates);
    if (text.grams.size === 0) continue;
    text.signature = minHash(text.grams);
    const counts = new Map();
    for (const gram of text.grams) {
      const hits = index.get(gram) || [];
      for (const other of hits) {
        if (records[texts[other].i].split !== records[text.i].split) counts.set(other, (counts.get(other) || 0) + 1);
      }
      hits.push(at);
      index.set(gram, hits);
    }
    // Exact Jaccard confirmation over the inverted index prevents MinHash sampling misses at 0.80.
    for (const [otherIdx, intersection] of counts) {
      const other = texts[otherIdx];
      if (text.fingerprint === other.fingerprint) continue;
      const jaccard = intersection / (text.grams.size + other.grams.size - intersection);
      if (jaccard < THRESHOLD) continue;
      const estimate = text.signature.reduce((hits, hash, k) => hits + Number(hash === other.signature[k]), 0) / SIGNATURE_SIZE;
      const match = { kind: 'near_duplicate', left: describe(other), right: describe(text), jaccard, minHashJaccard: estimate };
      nearDuplicateCount += 1;
      violations.push(match);
      join(other.i, text.i);
    }
  }

  const components = new Map();
  for (const [index, ref] of records.entries()) {
    const component = components.get(root(index)) || [];
    component.push(ref);
    components.set(root(index), component);
  }
  for (const members of components.values()) {
    const splits = [...new Set(members.map((member) => member.split))];
    if (splits.length > 1) violations.push({ kind: 'cross_split_component', splits, members });
  }
  return {
    schema: 'echo-rsi-split-audit/1',
    ok: violations.length === 0,
    t0: cutoff === null ? null : new Date(cutoff).toISOString(),
    splitCounts, recordCount: records.length,
    nearDuplicateThreshold: THRESHOLD, minHashSize: SIGNATURE_SIZE,
    violationCount: violations.length, violations, nearDuplicateCount,
  };
}

export function splitAuditCli(args, { stdout = process.stdout } = {}) {
  let input, t0;
  const splits = {};
  const read = (file) => JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(fs.readFileSync(file)));
  try {
    if (args.includes('--help')) {
      stdout.write(JSON.stringify({ usage: 'node tools/echo-rsi-audit-splits.mjs --input=<file> or --dev=<file> --holdout=<file> --forward=<file> --adversarial=<file> [--t0=<ISO-8601>]' }) + '\n');
      return 0;
    }
    for (let i = 0; i < args.length; i += 1) {
      const match = /^--([a-z0-9-]+)(?:=(.*))?$/.exec(args[i]);
      if (!match) throw new Error('Invalid argument');
      const key = match[1];
      const value = match[2] ?? args[++i];
      if (!value || value.startsWith('--')) throw new Error(`Missing --${key} value`);
      if (key === 'input') input = value;
      else if (key === 't0') t0 = value;
      else if (SPLITS.includes(key)) splits[key] = rowsOf(read(value), key);
      else throw new Error(`Unknown option --${key}`);
    }
    if (input && Object.keys(splits).length) throw new Error('Choose --input or individual split paths');
    const report = auditSplits(input ? read(input) : splits, { t0: t0 ?? undefined });
    stdout.write(JSON.stringify(report, null, 2) + '\n');
    return report.ok ? 0 : 1;
  } catch (error) {
    stdout.write(JSON.stringify({ schema: 'echo-rsi-split-audit/1', ok: false, error: error.message }) + '\n');
    return 2;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = splitAuditCli(process.argv.slice(2));
}
