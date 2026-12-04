// Committee event envelope: immutable record, stable SHA-256 hash, explicit or content dedup key.
import { createHash } from 'node:crypto';

export function stableStringify(value) {
  const walk = (v) => {
    if (v === null || typeof v !== 'object') return v;
    if (Array.isArray(v)) return v.map(walk);
    const out = {};
    for (const k of Object.keys(v).sort()) out[k] = walk(v[k]);
    return out;
  };
  return JSON.stringify(walk(value));
}

export function sha256hex(text) {
  return createHash('sha256').update(String(text), 'utf8').digest('hex');
}

export function payloadHashOf(payload) {
  return sha256hex(stableStringify(payload)).slice(0, 40);
}

export function buildEnvelope(input) {
  const source = String(input.source || '');
  const type = String(input.type || '');
  const payload = input.payload;
  if (!source) throw new Error('buildEnvelope: source required');
  if (!type) throw new Error('buildEnvelope: type required');
  if (payload === undefined) throw new Error('buildEnvelope: payload required');
  const payload_hash = payloadHashOf(payload);
  const dedup_key = input.dedupKey
    ? String(input.dedupKey)
    : 'ev:' + source + ':' + type + ':' + payload_hash;
  const event_id = 'ev_' + sha256hex(source + '|' + type + '|' + dedup_key).slice(0, 16);
  return {
    v: 1,
    event_id,
    source,
    type,
    payload_hash,
    dedup_key,
    created_at: new Date().toISOString(),
    payload,
  };
}
