import { annotateSidecar } from './echo-event-worlds.mjs';
import { projectionRequest } from './echo-excerpt-projection.mjs';
import { compileDemand } from './echo-demand.mjs';
import { proofKey } from './echo-proof.mjs';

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

// Diagnostic-only projection. It never receives or mutates delivery candidates.
export function diagnoseEventSidecar(records, requests = [], options = {}) {
  const safe = [];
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
    const episode = copyScopedKey(row.episode);
    if (episode) mention.episode = episode;
    if (typeof row.clock === 'string' && row.clock.trim()) mention.clock = row.clock;
    const occurred = copyOccurred(row.occurred);
    if (occurred) mention.occurred = occurred;
    if (typeof row.timeBasis === 'string' && row.timeBasis.trim()) mention.timeBasis = row.timeBasis;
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
  return { ...base, demand, readOnly: true, affectsRecall: false };
}

export function eventDiagnosticsForRecall(result, requests = [], options = {}) {
  const records = Array.isArray(result?.results) ? result.results : [];
  return { eventDiagnostics: diagnoseEventSidecar(records, requests, options) };
}

export { projectionRequest };
