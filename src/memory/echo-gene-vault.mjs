// src/memory/echo-gene-vault.mjs — Append-only immutable GeneVault & hardened A5 transactional RecallSnapshot
// ============================================================================
// Core responsibilities:
//   1. Append-only immutable version repository (never deletes versions or truncates history);
//      bootstraps gen-0 from legacy echo-genome.json when present (read-only import) or DEFAULT_ECHO_GENOME;
//   2. Full RecallSnapshot bundle: versionId, activationEpoch, genomeParams, genomeDigest, geometryFrameId,
//      frameContentHash, modelKey, corpusCompatEpoch, indexEpoch, graphPolicyVersion, fitnessPolicyVersion,
//      schemaVersion, contentSha256;
//   3. Independent append-only transition ledger (vault-transitions.jsonl) with SHA-256 chain,
//      trailing partial-line repair under lock, and strict file fsync error propagation (no swallowed EIO);
//   4. Cross-process fenced single-writer lock + mandatory expectedActiveEpoch CAS +
//      PREPARE (fsync) -> fencing check -> atomic rename -> fencing check -> COMMIT;
//      crash recovery replays both target activation and rollback revokeVersionId atomically;
//   5. Fail-closed ticket verification (requires HMAC secret or external verifier), full canonical binding
//      (ticketId, versionId, genomeDigest, frameId, frameContentHash, modelKey, approver, issuedAt, expiresAt,
//      policyDigest, provenanceDigest), single-use anti-replay, synthetic & known Wave 1 fingerprint rejection;
//   6. Rollback target gate: only gen-0 baseline or previously legitimately promoted versions allowed;
//   7. Cross-instance pointer change detection (stat mtime/size/ino) + frozen per-session RecallSnapshot isolation.

import { createHash, createHmac, randomBytes, timingSafeEqual } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {
  DEFAULT_ECHO_GENOME,
  GENOME_FILENAME,
  validateAndClampGenome,
  serializeGenomeKey,
  isSyntheticEvolutionSource,
  detectKnownSyntheticData,
} from '../db/echo-evolution.mjs';

export const GENE_VAULT_SCHEMA_VERSION = 1;
export const RELEASE_TICKET_SCHEMA = 'echo-rsi-release-ticket/1';
export const ACTIVE_POINTER_FILENAME = 'active-pointer.json';
export const TRANSITIONS_LOG_FILENAME = 'vault-transitions.jsonl';
export const WRITER_LOCK_FILENAME = 'vault-writer.lock';
export const VERSIONS_DIRNAME = 'versions';
export const DEFAULT_VAULT_DIRNAME = 'gene-vault';
export const MIN_VERIFIED_COMPATIBLE_VERSIONS = 2;
export const DEFAULT_GRAPH_POLICY_VERSION = 'graph-policy/1';
export const DEFAULT_FITNESS_POLICY_VERSION = 'fitness-policy/1';
export const DEFAULT_MODEL_KEY = 'onnx/default-unverified';

export const VALID_VERSION_STATUSES = Object.freeze([
  'candidate',
  'shadow',
  'active',
  'retired',
  'revoked',
  'failed',
]);

const APPROVER_RE = /^[a-zA-Z0-9][a-zA-Z0-9_.@:-]{0,127}$/u;
const SAFE_VERSION_ID_RE = /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,95}$/u;
const SHA256_RE = /^[a-f0-9]{64}$/u;
const ALLOWED_NON_SYNTHETIC_EMBEDDER_MODES = new Set(['onnx', 'local_onnx', 'external_verified_onnx']);
const ALLOWED_NON_SYNTHETIC_FIXTURE_TYPES = new Set(['external_verified', 'external_frozen', 'production_verified']);

export function sha256Hex(input) {
  return createHash('sha256').update(typeof input === 'string' ? input : String(input), 'utf8').digest('hex');
}

export function canonicalJson(value) {
  if (value === null || value === undefined) return 'null';
  if (typeof value !== 'object') return JSON.stringify(value);
  if (Array.isArray(value)) {
    return '[' + value.map((item) => (item === undefined ? 'null' : canonicalJson(item))).join(',') + ']';
  }
  const keys = Object.keys(value).filter((k) => value[k] !== undefined).sort();
  return '{' + keys.map((k) => `${JSON.stringify(k)}:${canonicalJson(value[k])}`).join(',') + '}';
}

function deepFreeze(obj) {
  if (!obj || typeof obj !== 'object' || Object.isFrozen(obj)) return obj;
  Object.freeze(obj);
  for (const val of Object.values(obj)) {
    deepFreeze(val);
  }
  return obj;
}

function isDigest(val) {
  return typeof val === 'string' && SHA256_RE.test(val) && !/^0+$/u.test(val);
}

function isValidIsoTimestamp(value) {
  if (typeof value !== 'string' || !value.trim()) return false;
  const parsed = Date.parse(value);
  return Number.isFinite(parsed);
}

function uniqueSuffix() {
  return `${process.pid}.${Date.now()}.${randomBytes(4).toString('hex')}`;
}

function sleepSyncMs(ms) {
  const wait = Math.max(1, Math.trunc(ms));
  try {
    const sab = new SharedArrayBuffer(4);
    Atomics.wait(new Int32Array(sab), 0, 0, wait);
  } catch {
    const end = Date.now() + wait;
    while (Date.now() < end) { /* short fallback */ }
  }
}

/**
 * Strict regular-file fsync: NEVER swallows EIO / ENOSPC / EBADF / EACCES.
 * Only ignores ENOSYS / EROFS where the OS filesystem does not implement fsync.
 */
function fsyncFileStrict(fd, fsyncImpl = fs.fsyncSync) {
  try {
    fsyncImpl(fd);
  } catch (err) {
    if (err && (err.code === 'ENOSYS' || err.code === 'EROFS')) {
      return;
    }
    throw err;
  }
}

export function writeFileAtomicSync(filePath, content, { fsyncImpl = fs.fsyncSync, beforeRenameCheck = null } = {}) {
  const dir = path.dirname(filePath);
  fs.mkdirSync(dir, { recursive: true });
  const tmpPath = `${filePath}.tmp.${uniqueSuffix()}`;
  const fd = fs.openSync(tmpPath, 'w', 0o600);
  let closed = false;
  try {
    fs.writeSync(fd, content, 0, 'utf8');
    fsyncFileStrict(fd, fsyncImpl);
  } catch (err) {
    try { fs.closeSync(fd); closed = true; } catch { /* ignore */ }
    try { fs.unlinkSync(tmpPath); } catch { /* ignore */ }
    throw err;
  } finally {
    if (!closed) {
      try { fs.closeSync(fd); } catch { /* ignore */ }
    }
  }

  // P0-05: Re-verify fencing lock AFTER temp-file write+fsync and IMMEDIATELY BEFORE renameSync
  if (typeof beforeRenameCheck === 'function') {
    try {
      beforeRenameCheck(tmpPath);
    } catch (err) {
      try { fs.unlinkSync(tmpPath); } catch { /* ignore */ }
      throw err;
    }
  }

  let lastErr = null;
  for (let attempt = 0; attempt < 5; attempt += 1) {
    try {
      fs.renameSync(tmpPath, filePath);
      return;
    } catch (err) {
      lastErr = err;
      if (attempt === 4) break;
      sleepSyncMs(5 * (attempt + 1));
    }
  }
  try { fs.unlinkSync(tmpPath); } catch { /* ignore */ }
  throw lastErr;
}

/**
 * Repair any truncated / non-newline-terminated / corrupt trailing partial JSONL line
 * BEFORE appending a new record so a partial crash tail can NEVER swallow the next PREPARE entry.
 */
function repairTrailingPartialJournalLineSync(filePath, { fsyncImpl = fs.fsyncSync } = {}) {
  if (!fs.existsSync(filePath)) return { repaired: false, truncatedBytes: 0 };
  const buf = fs.readFileSync(filePath);
  if (buf.length === 0) return { repaired: false, truncatedBytes: 0 };

  let validOffset = 0;
  let cursor = 0;
  let needsRepair = false;

  while (cursor < buf.length) {
    const nlIdx = buf.indexOf(0x0a, cursor);
    if (nlIdx === -1) {
      // Trailing bytes with no terminating newline -> partial/corrupt fragment
      needsRepair = true;
      break;
    }
    const lineStr = buf.subarray(cursor, nlIdx).toString('utf8').replace(/\r$/, '').trim();
    if (lineStr.length > 0) {
      try {
        const parsed = JSON.parse(lineStr);
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
          needsRepair = true;
          break;
        }
      } catch {
        needsRepair = true;
        break;
      }
    }
    validOffset = nlIdx + 1;
    cursor = nlIdx + 1;
  }

  if (!needsRepair) return { repaired: false, truncatedBytes: 0 };

  const truncatedBytes = buf.length - validOffset;
  const fd = fs.openSync(filePath, 'r+', 0o600);
  try {
    fs.ftruncateSync(fd, validOffset);
    fsyncFileStrict(fd, fsyncImpl);
  } finally {
    fs.closeSync(fd);
  }
  return { repaired: true, truncatedBytes };
}

function appendJsonLineStrictSync(filePath, entry, { fsyncImpl = fs.fsyncSync } = {}) {
  const dir = path.dirname(filePath);
  fs.mkdirSync(dir, { recursive: true });
  repairTrailingPartialJournalLineSync(filePath, { fsyncImpl });
  const line = JSON.stringify(entry) + '\n';
  const fd = fs.openSync(filePath, 'a', 0o600);
  try {
    fs.writeSync(fd, line, null, 'utf8');
    fsyncFileStrict(fd, fsyncImpl);
  } finally {
    fs.closeSync(fd);
  }
}

export function computeGenomeSha256(genome) {
  return sha256Hex(serializeGenomeKey(validateAndClampGenome(genome)));
}

export function defaultFrameContentHash(geometryFrameId) {
  return sha256Hex(`geometry-frame:${String(geometryFrameId || 'frame-default-v1')}`);
}

export function computeVersionRecordSha256(record) {
  const frameId = record.geometryFrameId || 'frame-default-v1';
  const body = {
    schemaVersion: record.schemaVersion,
    versionId: record.versionId,
    parentId: record.parentId ?? null,
    initialStatus: record.initialStatus ?? record.status,
    genomeParams: validateAndClampGenome(record.genomeParams),
    geometryFrameId: frameId,
    frameContentHash: record.frameContentHash || defaultFrameContentHash(frameId),
    modelKey: record.modelKey ?? null,
    corpusCompatEpoch: record.corpusCompatEpoch,
    indexEpoch: record.indexEpoch ?? 1,
    graphPolicyVersion: record.graphPolicyVersion ?? DEFAULT_GRAPH_POLICY_VERSION,
    fitnessPolicyVersion: record.fitnessPolicyVersion ?? DEFAULT_FITNESS_POLICY_VERSION,
    judgeFingerprint: record.judgeFingerprint ?? null,
    splitFingerprints: record.splitFingerprints ?? null,
    seed: record.seed ?? null,
    releaseTicketId: record.releaseTicketId ?? null,
    approvalRecord: record.approvalRecord ?? null,
    createdAt: record.createdAt,
  };
  return sha256Hex(canonicalJson(body));
}

export function computePointerSha256(pointer) {
  const frameId = pointer.geometryFrameId || 'frame-default-v1';
  const body = {
    schemaVersion: pointer.schemaVersion,
    activeVersionId: pointer.activeVersionId,
    activationEpoch: pointer.activationEpoch ?? 1,
    activeSha256: pointer.activeSha256,
    contentSha256: pointer.contentSha256 ?? pointer.activeSha256,
    corpusCompatEpoch: pointer.corpusCompatEpoch,
    indexEpoch: pointer.indexEpoch ?? 1,
    geometryFrameId: frameId,
    frameContentHash: pointer.frameContentHash || defaultFrameContentHash(frameId),
    modelKey: pointer.modelKey ?? null,
    graphPolicyVersion: pointer.graphPolicyVersion ?? DEFAULT_GRAPH_POLICY_VERSION,
    fitnessPolicyVersion: pointer.fitnessPolicyVersion ?? DEFAULT_FITNESS_POLICY_VERSION,
    previousActiveVersionId: pointer.previousActiveVersionId ?? null,
    txId: pointer.txId ?? null,
    updatedAt: pointer.updatedAt,
  };
  return sha256Hex(canonicalJson(body));
}

/**
 * Full canonical release ticket digest binding ALL required fields (P0-02):
 * ticketId, versionId, genomeDigest, candidateSha256, frameId, frameContentHash,
 * modelKey, approver, issuedAt, expiresAt, corpusCompatEpoch, policyDigest,
 * provenanceDigest, embedderMode, fixtureType, gatePassed.
 */
export function computeReleaseTicketSha256(ticket) {
  const ticketId = ticket.ticketId ?? ticket.releaseTicketId;
  const versionId = ticket.versionId ?? ticket.candidateVersionId;
  const genomeDigest = ticket.genomeDigest ?? ticket.genomeSha256;
  const frameId = ticket.frameId ?? ticket.geometryFrameId;
  const modelKey = ticket.modelKey ?? ticket.embedderModelId;
  const body = {
    schema: ticket.schema,
    ticketId,
    releaseTicketId: ticketId,
    singleUse: ticket.singleUse,
    versionId,
    genomeDigest,
    candidateSha256: ticket.candidateSha256,
    frameId,
    frameContentHash: ticket.frameContentHash,
    modelKey,
    approver: ticket.approver,
    issuedAt: ticket.issuedAt,
    expiresAt: ticket.expiresAt,
    corpusCompatEpoch: ticket.corpusCompatEpoch,
    policyDigest: ticket.policyDigest,
    provenanceDigest: ticket.provenanceDigest,
    embedderMode: ticket.embedderMode,
    fixtureType: ticket.fixtureType,
    splitFingerprints: ticket.splitFingerprints ?? null,
    judgeFingerprint: ticket.judgeFingerprint ?? null,
    gatePassed: ticket.gatePassed,
  };
  return sha256Hex(canonicalJson(body));
}

export function detectSyntheticOrigin(meta = {}) {
  if (!meta || typeof meta !== 'object') return null;
  const embedderMode = String(meta.embedderMode || meta.embedderBackend || '').toLowerCase();
  const fixtureType = String(meta.fixtureType || '').toLowerCase();
  if (embedderMode === 'synthetic' || embedderMode === 'deterministic' || embedderMode === 'mock') {
    return `embedderMode=${embedderMode}`;
  }
  if (fixtureType === 'synthetic' || fixtureType === 'builtin-mini' || fixtureType === 'mock' || fixtureType === 'diagnostic') {
    return `fixtureType=${fixtureType}`;
  }
  if (meta.isSyntheticEmbedder === true) return 'isSyntheticEmbedder=true';
  if (meta.isSyntheticFixture === true) return 'isSyntheticFixture=true';
  if (meta.synthetic === true) return 'synthetic=true';
  const modelId = meta.embedderModelId || meta.modelKey || '';
  if (modelId && isSyntheticEvolutionSource(modelId)) {
    return `modelKey=${modelId}`;
  }
  if (meta.source && isSyntheticEvolutionSource(meta.source)) {
    return `source=${meta.source}`;
  }
  if (meta.benchmarkMode && isSyntheticEvolutionSource(meta.benchmarkMode)) {
    return `benchmarkMode=${meta.benchmarkMode}`;
  }
  const knownSynthetic = detectKnownSyntheticData({
    provenance: meta,
    splitFingerprints: meta.splitFingerprints || null,
  });
  if (knownSynthetic) return knownSynthetic;
  return null;
}

export function validateVerifiedProvenance(meta = {}) {
  if (!meta || typeof meta !== 'object' || Array.isArray(meta)) {
    return { ok: false, reason: 'UNVERIFIED_PROVENANCE', detail: 'missing_provenance_object' };
  }
  const syntheticHit = detectSyntheticOrigin(meta);
  if (syntheticHit) {
    return { ok: false, reason: 'SYNTHETIC_NOT_ELIGIBLE', detail: syntheticHit };
  }
  const embedderMode = String(meta.embedderMode || meta.embedderBackend || '').toLowerCase().trim();
  const fixtureType = String(meta.fixtureType || '').toLowerCase().trim();
  const modelKey = String(meta.modelKey || meta.embedderModelId || '').trim();
  if (!ALLOWED_NON_SYNTHETIC_EMBEDDER_MODES.has(embedderMode)) {
    return { ok: false, reason: 'UNVERIFIED_PROVENANCE', detail: `unsupported_embedderMode:${embedderMode || 'missing'}` };
  }
  if (!ALLOWED_NON_SYNTHETIC_FIXTURE_TYPES.has(fixtureType)) {
    return { ok: false, reason: 'UNVERIFIED_PROVENANCE', detail: `unsupported_fixtureType:${fixtureType || 'missing'}` };
  }
  if (!modelKey || isSyntheticEvolutionSource(modelKey)) {
    return { ok: false, reason: 'UNVERIFIED_PROVENANCE', detail: 'missing_or_synthetic_modelKey' };
  }
  return { ok: true, embedderMode, fixtureType, modelKey };
}

export function validateApprovalRecord(approvalRecord, expectedGenomeSha256 = null) {
  if (!approvalRecord || typeof approvalRecord !== 'object' || Array.isArray(approvalRecord)) {
    return { ok: false, reason: 'APPROVAL_REQUIRED' };
  }
  if (approvalRecord.approved !== true) {
    return { ok: false, reason: 'APPROVAL_NOT_GRANTED' };
  }
  if (typeof approvalRecord.approver !== 'string' || !APPROVER_RE.test(approvalRecord.approver)) {
    return { ok: false, reason: 'INVALID_APPROVER' };
  }
  if (!isValidIsoTimestamp(approvalRecord.approvedAt)) {
    return { ok: false, reason: 'INVALID_APPROVAL_TIMESTAMP' };
  }
  if (expectedGenomeSha256 && approvalRecord.genomeSha256 && approvalRecord.genomeSha256 !== expectedGenomeSha256) {
    return { ok: false, reason: 'APPROVAL_GENOME_MISMATCH' };
  }
  return { ok: true };
}

/**
 * Fail-closed release ticket verification (P0-02 & P0-03):
 *   - REQUIRES either HMAC secret (arg or ECHO_RSI_TICKET_SECRET) or explicit verifyTicketFn;
 *   - NEVER accepts unsigned tickets;
 *   - Strictly verifies EVERY bound candidate field & expiration.
 */
export function verifyReleaseTicketIntegrity(ticket, {
  expectedVersionId = null,
  expectedGenomeSha256 = null,
  expectedCandidateSha256 = null,
  expectedFrameId = null,
  expectedFrameContentHash = null,
  expectedModelKey = null,
  expectedApprover = null,
  expectedCompatEpoch = null,
  expectedPolicyDigest = null,
  expectedProvenanceDigest = null,
  ticketSecret = null,
  verifyTicketFn = null,
  nowMs = Date.now(),
} = {}) {
  if (!ticket || typeof ticket !== 'object' || Array.isArray(ticket)) {
    return { ok: false, reason: 'RELEASE_TICKET_REQUIRED' };
  }
  if (ticket.schema !== RELEASE_TICKET_SCHEMA) {
    return { ok: false, reason: 'INVALID_RELEASE_TICKET_SCHEMA' };
  }

  const ticketId = String(ticket.ticketId ?? ticket.releaseTicketId ?? '').trim();
  if (!ticketId) {
    return { ok: false, reason: 'INVALID_RELEASE_TICKET_ID' };
  }
  if (ticket.ticketId && ticket.releaseTicketId && ticket.ticketId !== ticket.releaseTicketId) {
    return { ok: false, reason: 'INVALID_RELEASE_TICKET_ID' };
  }
  if (ticket.singleUse !== true) {
    return { ok: false, reason: 'RELEASE_TICKET_NOT_SINGLE_USE' };
  }
  if (ticket.gatePassed !== true) {
    return { ok: false, reason: 'RELEASE_TICKET_GATE_NOT_PASSED' };
  }

  // Provenance & anti-synthetic hard check
  const provCheck = validateVerifiedProvenance(ticket);
  if (!provCheck.ok) {
    return { ok: false, reason: provCheck.reason, detail: provCheck.detail };
  }

  // Timestamps & expiration
  if (!isValidIsoTimestamp(ticket.issuedAt) || !isValidIsoTimestamp(ticket.expiresAt)) {
    return { ok: false, reason: 'INVALID_RELEASE_TICKET_TIMESTAMP' };
  }
  const issuedMs = Date.parse(ticket.issuedAt);
  const expiresMs = Date.parse(ticket.expiresAt);
  if (expiresMs <= issuedMs) {
    return { ok: false, reason: 'INVALID_RELEASE_TICKET_EXPIRY' };
  }
  if (nowMs > expiresMs) {
    return { ok: false, reason: 'RELEASE_TICKET_EXPIRED' };
  }

  // Required full candidate binding fields
  const versionId = String(ticket.versionId ?? ticket.candidateVersionId ?? '').trim();
  const genomeDigest = String(ticket.genomeDigest ?? ticket.genomeSha256 ?? '').trim();
  const frameId = String(ticket.frameId ?? ticket.geometryFrameId ?? '').trim();
  const frameContentHash = String(ticket.frameContentHash ?? '').trim();
  const modelKey = String(ticket.modelKey ?? ticket.embedderModelId ?? '').trim();
  const approver = String(ticket.approver ?? '').trim();

  if (!versionId || !SAFE_VERSION_ID_RE.test(versionId)) {
    return { ok: false, reason: 'RELEASE_TICKET_VERSION_MISSING' };
  }
  if (!isDigest(genomeDigest)) {
    return { ok: false, reason: 'INVALID_TICKET_GENOME_SHA256' };
  }
  if (!isDigest(ticket.candidateSha256)) {
    return { ok: false, reason: 'RELEASE_TICKET_CANDIDATE_SHA256_MISSING' };
  }
  if (!frameId || !isDigest(frameContentHash)) {
    return { ok: false, reason: 'RELEASE_TICKET_FRAME_BINDING_MISSING' };
  }
  if (!modelKey) {
    return { ok: false, reason: 'RELEASE_TICKET_MODEL_MISSING' };
  }
  if (!APPROVER_RE.test(approver)) {
    return { ok: false, reason: 'RELEASE_TICKET_APPROVER_MISSING' };
  }
  if (!isDigest(ticket.policyDigest)) {
    return { ok: false, reason: 'RELEASE_TICKET_POLICY_DIGEST_MISSING' };
  }
  if (!isDigest(ticket.provenanceDigest)) {
    return { ok: false, reason: 'RELEASE_TICKET_PROVENANCE_DIGEST_MISSING' };
  }

  // Strict field-by-field equality checks
  if (expectedVersionId && versionId !== expectedVersionId) {
    return { ok: false, reason: 'RELEASE_TICKET_VERSION_MISMATCH' };
  }
  if (expectedGenomeSha256 && genomeDigest !== expectedGenomeSha256) {
    return { ok: false, reason: 'RELEASE_TICKET_GENOME_MISMATCH' };
  }
  if (expectedCandidateSha256 && ticket.candidateSha256 !== expectedCandidateSha256) {
    return { ok: false, reason: 'RELEASE_TICKET_CANDIDATE_SHA256_MISMATCH' };
  }
  if (expectedFrameId && frameId !== expectedFrameId) {
    return { ok: false, reason: 'RELEASE_TICKET_FRAME_MISMATCH' };
  }
  if (expectedFrameContentHash && frameContentHash !== expectedFrameContentHash) {
    return { ok: false, reason: 'RELEASE_TICKET_FRAME_HASH_MISMATCH' };
  }
  if (expectedModelKey && modelKey !== expectedModelKey) {
    return { ok: false, reason: 'RELEASE_TICKET_MODEL_MISMATCH' };
  }
  if (expectedApprover && approver !== expectedApprover) {
    return { ok: false, reason: 'RELEASE_TICKET_APPROVER_MISMATCH' };
  }
  if (expectedCompatEpoch !== null && expectedCompatEpoch !== undefined
    && String(ticket.corpusCompatEpoch) !== String(expectedCompatEpoch)) {
    return { ok: false, reason: 'INCOMPATIBLE_CORPUS_EPOCH' };
  }
  if (expectedPolicyDigest && ticket.policyDigest !== expectedPolicyDigest) {
    return { ok: false, reason: 'RELEASE_TICKET_POLICY_MISMATCH' };
  }
  if (expectedProvenanceDigest && ticket.provenanceDigest !== expectedProvenanceDigest) {
    return { ok: false, reason: 'RELEASE_TICKET_PROVENANCE_MISMATCH' };
  }

  const expectedDigest = computeReleaseTicketSha256(ticket);
  if (!isDigest(ticket.ticketSha256) || ticket.ticketSha256 !== expectedDigest) {
    return { ok: false, reason: 'RELEASE_TICKET_SHA256_MISMATCH' };
  }

  // FAIL-CLOSED cryptographic authentication: MUST have either verifyTicketFn OR non-empty HMAC secret
  const secret = (typeof ticketSecret === 'string' && ticketSecret.trim())
    ? ticketSecret.trim()
    : (typeof process.env.ECHO_RSI_TICKET_SECRET === 'string' && process.env.ECHO_RSI_TICKET_SECRET.trim()
      ? process.env.ECHO_RSI_TICKET_SECRET.trim()
      : null);

  if (typeof verifyTicketFn !== 'function' && !secret) {
    return { ok: false, reason: 'TICKET_VERIFIER_REQUIRED' };
  }

  if (typeof verifyTicketFn === 'function') {
    let customOk = false;
    try {
      customOk = verifyTicketFn(ticket, expectedDigest) === true;
    } catch {
      customOk = false;
    }
    if (!customOk) {
      return { ok: false, reason: 'RELEASE_TICKET_VERIFIER_REJECTED' };
    }
  } else {
    if (!isDigest(ticket.signature)) {
      return { ok: false, reason: 'RELEASE_TICKET_SIGNATURE_MISSING' };
    }
    const expectedSig = createHmac('sha256', secret).update(expectedDigest, 'utf8').digest();
    const actualSig = Buffer.from(ticket.signature, 'hex');
    if (actualSig.length !== expectedSig.length || !timingSafeEqual(actualSig, expectedSig)) {
      return { ok: false, reason: 'RELEASE_TICKET_SIGNATURE_INVALID' };
    }
  }

  return { ok: true, ticketId, ticketSha256: expectedDigest };
}

/**
 * Pure structured-cloneable RecallSnapshot data payload safe for Worker transfer
 * (contains zero functions or non-serializable handles).
 */
export function toRecallSnapshotData(snap) {
  if (!snap || typeof snap !== 'object') return null;
  const genomeParams = validateAndClampGenome(snap.genomeParams);
  const genomeDigest = snap.genomeDigest || snap.genomeSha256 || computeGenomeSha256(genomeParams);
  const frameId = snap.frameId || snap.geometryFrameId || 'frame-default-v1';
  const frameContentHash = snap.frameContentHash || defaultFrameContentHash(frameId);
  return {
    schemaVersion: snap.schemaVersion ?? GENE_VAULT_SCHEMA_VERSION,
    versionId: snap.versionId,
    activationEpoch: snap.activationEpoch ?? 1,
    activeEpoch: snap.activationEpoch ?? 1,
    genomeParams,
    genomeDigest,
    genomeSha256: genomeDigest,
    geometryFrameId: frameId,
    frameId,
    frameContentHash,
    modelKey: snap.modelKey ?? null,
    corpusCompatEpoch: snap.corpusCompatEpoch,
    indexEpoch: snap.indexEpoch ?? 1,
    graphPolicyVersion: snap.graphPolicyVersion ?? DEFAULT_GRAPH_POLICY_VERSION,
    fitnessPolicyVersion: snap.fitnessPolicyVersion ?? DEFAULT_FITNESS_POLICY_VERSION,
    contentSha256: snap.contentSha256 || snap.sha256,
    sha256: snap.sha256 || snap.contentSha256,
  };
}

function resolveVaultDir(options = {}) {
  if (options.vaultDir && typeof options.vaultDir === 'string') {
    return path.resolve(options.vaultDir);
  }
  if (options.dataDir && typeof options.dataDir === 'string') {
    return path.join(path.resolve(options.dataDir), DEFAULT_VAULT_DIRNAME);
  }
  throw new TypeError('openGeneVault requires vaultDir or dataDir');
}

function readLegacyGenome(dataDir) {
  if (!dataDir) return null;
  const legacyPath = path.join(path.resolve(dataDir), GENOME_FILENAME);
  if (!fs.existsSync(legacyPath)) return null;
  try {
    const raw = fs.readFileSync(legacyPath, 'utf8').replace(/^\uFEFF/, '');
    const parsed = JSON.parse(raw);
    if (parsed && typeof parsed === 'object' && parsed.genome) {
      return {
        path: legacyPath,
        genome: validateAndClampGenome(parsed.genome),
        generation: Number.isInteger(parsed.activeGeneration) ? parsed.activeGeneration : 0,
        updatedAt: isValidIsoTimestamp(parsed.updatedAt) ? parsed.updatedAt : null,
      };
    }
  } catch {
    // Ignore malformed legacy genome and fall back to DEFAULT_ECHO_GENOME
  }
  return null;
}

export class EchoGeneVault {
  constructor(options = {}) {
    this.dataDir = options.dataDir ? path.resolve(options.dataDir) : null;
    this.vaultDir = resolveVaultDir(options);
    this.versionsDir = path.join(this.vaultDir, VERSIONS_DIRNAME);
    this.pointerPath = path.join(this.vaultDir, ACTIVE_POINTER_FILENAME);
    this.transitionsPath = path.join(this.vaultDir, TRANSITIONS_LOG_FILENAME);
    this.lockPath = path.join(this.vaultDir, WRITER_LOCK_FILENAME);
    this.corpusCompatEpoch = options.corpusCompatEpoch ?? 1;
    this.indexEpoch = options.indexEpoch ?? 1;
    this.defaultGeometryFrameId = String(options.geometryFrameId || 'frame-default-v1');
    this.defaultFrameContentHash = options.frameContentHash || defaultFrameContentHash(this.defaultGeometryFrameId);
    this.defaultModelKey = options.modelKey ?? null;
    this.graphPolicyVersion = String(options.graphPolicyVersion || DEFAULT_GRAPH_POLICY_VERSION);
    this.fitnessPolicyVersion = String(options.fitnessPolicyVersion || DEFAULT_FITNESS_POLICY_VERSION);
    this.ticketSecret = options.ticketSecret || null;
    this.verifyTicketFn = typeof options.verifyTicketFn === 'function' ? options.verifyTicketFn : null;
    this.lockTimeoutMs = Math.max(200, Math.trunc(Number(options.lockTimeoutMs) || 5000));
    this.staleLockMs = Math.max(50, Math.trunc(Number(options.staleLockMs) || 30000));
    this._fsyncImpl = typeof options._fsyncImpl === 'function' ? options._fsyncImpl : fs.fsyncSync;

    this._activeSnapshot = null;
    this._cachedPointerStamp = null;
    this._activeReaders = new Map(); // versionId -> count
    this._snapshotCounter = 0;

    fs.mkdirSync(this.versionsDir, { recursive: true });
    this._bootstrapAndVerify();
  }

  _readPointerStatStamp() {
    try {
      const st = fs.statSync(this.pointerPath);
      return { mtimeMs: st.mtimeMs, size: st.size, ino: st.ino };
    } catch {
      return null;
    }
  }

  _hasPointerChangedOnDisk() {
    const cur = this._readPointerStatStamp();
    if (!cur && !this._cachedPointerStamp) return false;
    if (!cur || !this._cachedPointerStamp) return true;
    return cur.mtimeMs !== this._cachedPointerStamp.mtimeMs
      || cur.size !== this._cachedPointerStamp.size
      || cur.ino !== this._cachedPointerStamp.ino;
  }

  _readLockFileToken() {
    try {
      const raw = fs.readFileSync(this.lockPath, 'utf8').trim();
      const parsed = JSON.parse(raw);
      return parsed && typeof parsed.leaseToken === 'string' ? parsed : null;
    } catch {
      return null;
    }
  }

  _assertLockStillHeld(leaseToken) {
    const current = this._readLockFileToken();
    if (!current || current.leaseToken !== leaseToken) {
      throw Object.assign(new Error('GeneVault writer lock lease lost before commit'), {
        code: 'WRITER_LOCK_LOST',
      });
    }
  }

  _withWriterLock(fn) {
    fs.mkdirSync(this.vaultDir, { recursive: true });
    const deadline = Date.now() + this.lockTimeoutMs;
    const leaseToken = `${process.pid}:${Date.now()}:${randomBytes(8).toString('hex')}`;
    let acquired = false;

    while (!acquired) {
      try {
        const fd = fs.openSync(this.lockPath, 'wx', 0o600);
        try {
          const payload = JSON.stringify({
            pid: process.pid,
            leaseToken,
            acquiredAt: Date.now(),
            expiresAt: Date.now() + this.staleLockMs,
          }) + '\n';
          fs.writeSync(fd, payload, 0, 'utf8');
          fsyncFileStrict(fd, this._fsyncImpl);
        } catch (writeErr) {
          try { fs.closeSync(fd); } catch { /* ignore */ }
          try { fs.unlinkSync(this.lockPath); } catch { /* ignore */ }
          throw writeErr;
        }
        fs.closeSync(fd);
        acquired = true;
      } catch (err) {
        if (err && err.code === 'EEXIST') {
          try {
            const st = fs.statSync(this.lockPath);
            const info = this._readLockFileToken();
            const isExpired = (info && Number.isFinite(info.expiresAt) && Date.now() > info.expiresAt)
              || (Date.now() - st.mtimeMs > this.staleLockMs);
            if (isExpired) {
              try { fs.unlinkSync(this.lockPath); } catch { /* race */ }
              continue;
            }
          } catch {
            continue;
          }
          if (Date.now() >= deadline) {
            throw Object.assign(new Error('GeneVault single-writer lock acquisition timed out'), {
              code: 'WRITER_LOCK_TIMEOUT',
            });
          }
          sleepSyncMs(10);
          continue;
        }
        throw err;
      }
    }

    try {
      return fn(leaseToken);
    } finally {
      // Only unlink lock file if WE still own the leaseToken (never delete another writer's lock!)
      const current = this._readLockFileToken();
      if (current && current.leaseToken === leaseToken) {
        try { fs.unlinkSync(this.lockPath); } catch { /* ignore */ }
      }
    }
  }

  _versionFilePath(versionId) {
    if (typeof versionId !== 'string' || !SAFE_VERSION_ID_RE.test(versionId)) {
      throw new TypeError(`Invalid versionId: ${String(versionId)}`);
    }
    return path.join(this.versionsDir, `${versionId}.json`);
  }

  _readTransitionLog() {
    if (!fs.existsSync(this.transitionsPath)) return [];
    const raw = fs.readFileSync(this.transitionsPath, 'utf8');
    const lines = raw.split(/\r?\n/).filter((l) => l.trim().length > 0);
    const entries = [];
    for (const line of lines) {
      try {
        const parsed = JSON.parse(line);
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
          entries.push(parsed);
        }
      } catch {
        // Incomplete/corrupt trailing line ignored on read and truncated under writer lock
      }
    }
    return entries;
  }

  _appendTransition(payload) {
    repairTrailingPartialJournalLineSync(this.transitionsPath, { fsyncImpl: this._fsyncImpl });
    const existing = this._readTransitionLog();
    const prev = existing.length > 0 ? existing[existing.length - 1] : null;
    const eventSeq = prev && Number.isInteger(prev.eventSeq) ? prev.eventSeq + 1 : existing.length + 1;
    const prevHash = prev && typeof prev.entryHash === 'string' ? prev.entryHash : '0'.repeat(64);
    const timestamp = payload.timestamp || new Date().toISOString();
    const base = {
      schemaVersion: GENE_VAULT_SCHEMA_VERSION,
      eventSeq,
      timestamp,
      eventType: payload.eventType,
      txId: payload.txId ?? null,
      txPhase: payload.txPhase ?? null,
      activationEpoch: payload.activationEpoch ?? null,
      versionId: payload.versionId ?? null,
      fromStatus: payload.fromStatus ?? null,
      toStatus: payload.toStatus ?? null,
      previousActiveVersionId: payload.previousActiveVersionId ?? null,
      nextActiveVersionId: payload.nextActiveVersionId ?? null,
      revokeCurrent: payload.revokeCurrent ?? null,
      revokeVersionId: payload.revokeVersionId ?? null,
      releaseTicketId: payload.releaseTicketId ?? null,
      actor: payload.actor ?? 'system',
      reason: payload.reason ?? null,
      prevHash,
    };
    const entryHash = sha256Hex(canonicalJson(base));
    const entry = { ...base, entryHash };
    appendJsonLineStrictSync(this.transitionsPath, entry, { fsyncImpl: this._fsyncImpl });
    return entry;
  }

  _deriveStateFromTransitions() {
    const log = this._readTransitionLog();
    const statusByVersion = new Map();
    const consumedTickets = new Set();
    const revokedVersions = new Set();
    const approvedPromotedVersions = new Set(); // ONLY gen-0/static seeds or genuinely promoted versions!
    const activatedOrder = [];
    const pendingPrepares = new Map(); // txId -> prepare event
    let maxActivationEpoch = 0;

    for (const ev of log) {
      if (Number.isInteger(ev.activationEpoch) && ev.activationEpoch > maxActivationEpoch) {
        maxActivationEpoch = ev.activationEpoch;
      }

      // Ticket is consumed permanently as soon as PREPARE is fsync'd
      if (typeof ev.releaseTicketId === 'string' && ev.releaseTicketId.trim()) {
        consumedTickets.add(ev.releaseTicketId.trim());
      }

      if (ev.txPhase === 'prepare' && ev.txId) {
        pendingPrepares.set(ev.txId, ev);
        continue;
      }
      if ((ev.txPhase === 'commit' || ev.txPhase === 'abort') && ev.txId) {
        pendingPrepares.delete(ev.txId);
      }

      if (ev.eventType === 'seed' && ev.versionId) {
        approvedPromotedVersions.add(ev.versionId);
      }
      if (ev.eventType === 'promote' && ev.versionId && typeof ev.releaseTicketId === 'string' && ev.releaseTicketId.trim()) {
        approvedPromotedVersions.add(ev.versionId);
      }

      if (ev.versionId && ev.toStatus && VALID_VERSION_STATUSES.includes(ev.toStatus)) {
        statusByVersion.set(ev.versionId, ev.toStatus);
        if (ev.toStatus === 'revoked') revokedVersions.add(ev.versionId);
      }
      if (ev.previousActiveVersionId && ev.eventType === 'promote') {
        if (!revokedVersions.has(ev.previousActiveVersionId)) {
          statusByVersion.set(ev.previousActiveVersionId, 'retired');
        }
      }
      if (ev.eventType === 'rollback' && ev.previousActiveVersionId && ev.previousActiveVersionId !== ev.nextActiveVersionId) {
        if (ev.revokeVersionId === ev.previousActiveVersionId || ev.revokeCurrent === true) {
          statusByVersion.set(ev.previousActiveVersionId, 'revoked');
          revokedVersions.add(ev.previousActiveVersionId);
        } else if (!revokedVersions.has(ev.previousActiveVersionId)) {
          statusByVersion.set(ev.previousActiveVersionId, 'retired');
        }
      }
      if (ev.eventType === 'recovery_rollback') {
        if (ev.previousActiveVersionId && ev.previousActiveVersionId !== ev.nextActiveVersionId) {
          statusByVersion.set(ev.previousActiveVersionId, 'revoked');
          revokedVersions.add(ev.previousActiveVersionId);
        }
        for (const [vid, st] of statusByVersion.entries()) {
          if (st === 'active' && vid !== ev.nextActiveVersionId) {
            statusByVersion.set(vid, 'retired');
          }
        }
      }
      if (ev.nextActiveVersionId && (ev.eventType === 'promote' || ev.eventType === 'rollback' || ev.eventType === 'recovery_rollback' || ev.eventType === 'seed')) {
        for (const [vid, st] of statusByVersion.entries()) {
          if (st === 'active' && vid !== ev.nextActiveVersionId) {
            statusByVersion.set(vid, revokedVersions.has(vid) ? 'revoked' : 'retired');
          }
        }
        statusByVersion.set(ev.nextActiveVersionId, 'active');
        activatedOrder.push(ev.nextActiveVersionId);
      }
    }

    return {
      log,
      statusByVersion,
      consumedTickets,
      revokedVersions,
      approvedPromotedVersions,
      activatedOrder,
      pendingPrepares,
      maxActivationEpoch,
    };
  }

  _readRawVersionFile(versionId) {
    const fp = this._versionFilePath(versionId);
    if (!fs.existsSync(fp)) return { ok: false, reason: 'VERSION_NOT_FOUND', path: fp };
    try {
      const raw = fs.readFileSync(fp, 'utf8').replace(/^\uFEFF/, '');
      const parsed = JSON.parse(raw);
      return { ok: true, record: parsed, path: fp };
    } catch (err) {
      return { ok: false, reason: 'VERSION_PARSE_ERROR', error: err.message, path: fp };
    }
  }

  verifyVersionRecord(record, { requireCompatEpoch = false } = {}) {
    if (!record || typeof record !== 'object' || Array.isArray(record)) {
      return { ok: false, reason: 'INVALID_VERSION_RECORD' };
    }
    if (record.schemaVersion !== GENE_VAULT_SCHEMA_VERSION) {
      return { ok: false, reason: 'INCOMPATIBLE_SCHEMA_VERSION' };
    }
    if (typeof record.versionId !== 'string' || !SAFE_VERSION_ID_RE.test(record.versionId)) {
      return { ok: false, reason: 'INVALID_VERSION_ID' };
    }
    const storedSha = record.contentSha256 || record.sha256;
    if (!isDigest(storedSha)) {
      return { ok: false, reason: 'INVALID_VERSION_SHA256' };
    }
    if (record.contentSha256 && record.sha256 && record.contentSha256 !== record.sha256) {
      return { ok: false, reason: 'VERSION_CHECKSUM_MISMATCH' };
    }
    const recomputed = computeVersionRecordSha256(record);
    if (recomputed !== storedSha) {
      return { ok: false, reason: 'VERSION_CHECKSUM_MISMATCH', expected: storedSha, actual: recomputed };
    }
    if (requireCompatEpoch && String(record.corpusCompatEpoch) !== String(this.corpusCompatEpoch)) {
      return {
        ok: false,
        reason: 'INCOMPATIBLE_CORPUS_EPOCH',
        expected: this.corpusCompatEpoch,
        actual: record.corpusCompatEpoch,
      };
    }
    return { ok: true, sha256: recomputed };
  }

  _writeImmutableVersion(record) {
    const fp = this._versionFilePath(record.versionId);
    if (fs.existsSync(fp)) {
      throw Object.assign(new Error(`Version ${record.versionId} already exists (append-only vault)`), {
        code: 'VERSION_ALREADY_EXISTS',
      });
    }
    writeFileAtomicSync(fp, JSON.stringify(record, null, 2) + '\n', { fsyncImpl: this._fsyncImpl });
    return fp;
  }

  _writeActivePointer({
    versionId,
    activationEpoch,
    sha256,
    corpusCompatEpoch,
    indexEpoch,
    geometryFrameId,
    frameContentHash,
    modelKey,
    graphPolicyVersion,
    fitnessPolicyVersion,
    previousActiveVersionId = null,
    txId = null,
    beforeRenameCheck = null,
  }) {
    const updatedAt = new Date().toISOString();
    const resolvedFrame = geometryFrameId || this.defaultGeometryFrameId;
    const resolvedFrameHash = frameContentHash || defaultFrameContentHash(resolvedFrame);
    const base = {
      schemaVersion: GENE_VAULT_SCHEMA_VERSION,
      activeVersionId: versionId,
      activationEpoch: Number.isInteger(activationEpoch) ? activationEpoch : 1,
      activeSha256: sha256,
      contentSha256: sha256,
      corpusCompatEpoch,
      indexEpoch: indexEpoch ?? this.indexEpoch,
      geometryFrameId: resolvedFrame,
      frameContentHash: resolvedFrameHash,
      modelKey: modelKey ?? null,
      graphPolicyVersion: graphPolicyVersion ?? this.graphPolicyVersion,
      fitnessPolicyVersion: fitnessPolicyVersion ?? this.fitnessPolicyVersion,
      previousActiveVersionId,
      txId,
      updatedAt,
    };
    const pointerSha256 = computePointerSha256(base);
    const payload = { ...base, pointerSha256 };
    writeFileAtomicSync(this.pointerPath, JSON.stringify(payload, null, 2) + '\n', {
      fsyncImpl: this._fsyncImpl,
      beforeRenameCheck,
    });
    return payload;
  }

  _readAndVerifyPointer() {
    if (!fs.existsSync(this.pointerPath)) {
      return { ok: false, reason: 'POINTER_MISSING' };
    }
    let parsed;
    try {
      const raw = fs.readFileSync(this.pointerPath, 'utf8').replace(/^\uFEFF/, '');
      parsed = JSON.parse(raw);
    } catch (err) {
      return { ok: false, reason: 'POINTER_CORRUPTED', error: err.message };
    }
    if (!parsed || typeof parsed !== 'object' || parsed.schemaVersion !== GENE_VAULT_SCHEMA_VERSION) {
      return { ok: false, reason: 'POINTER_SCHEMA_INVALID' };
    }
    if (!isDigest(parsed.pointerSha256) || computePointerSha256(parsed) !== parsed.pointerSha256) {
      return { ok: false, reason: 'POINTER_CHECKSUM_MISMATCH' };
    }
    if (String(parsed.corpusCompatEpoch) !== String(this.corpusCompatEpoch)) {
      return { ok: false, reason: 'POINTER_INCOMPATIBLE_EPOCH', pointer: parsed };
    }
    const ver = this._readRawVersionFile(parsed.activeVersionId);
    if (!ver.ok) {
      return { ok: false, reason: ver.reason, pointer: parsed };
    }
    const check = this.verifyVersionRecord(ver.record, { requireCompatEpoch: true });
    if (!check.ok) {
      return { ok: false, reason: check.reason, pointer: parsed };
    }
    if (ver.record.sha256 !== parsed.activeSha256) {
      return { ok: false, reason: 'POINTER_VERSION_SHA256_MISMATCH', pointer: parsed };
    }
    const expectedFrameHash = ver.record.frameContentHash || defaultFrameContentHash(ver.record.geometryFrameId);
    const pointerFrameHash = parsed.frameContentHash || defaultFrameContentHash(parsed.geometryFrameId);
    if (pointerFrameHash !== expectedFrameHash) {
      return { ok: false, reason: 'FRAME_CONTENT_HASH_MISMATCH', pointer: parsed };
    }
    const { revokedVersions } = this._deriveStateFromTransitions();
    if (revokedVersions.has(parsed.activeVersionId)) {
      return { ok: false, reason: 'POINTER_TARGET_REVOKED', pointer: parsed };
    }
    return { ok: true, pointer: parsed, record: ver.record };
  }

  _buildFrozenActiveSnapshot(record, activationEpoch = 1) {
    const clamped = validateAndClampGenome(record.genomeParams);
    const genomeDigest = computeGenomeSha256(clamped);
    const frameId = record.geometryFrameId || this.defaultGeometryFrameId;
    const frameHash = record.frameContentHash || defaultFrameContentHash(frameId);
    return deepFreeze({
      schemaVersion: record.schemaVersion ?? GENE_VAULT_SCHEMA_VERSION,
      versionId: record.versionId,
      activationEpoch: Number.isInteger(activationEpoch) ? activationEpoch : 1,
      activeEpoch: Number.isInteger(activationEpoch) ? activationEpoch : 1,
      parentId: record.parentId ?? null,
      status: 'active',
      genomeParams: clamped,
      genomeDigest,
      genomeSha256: genomeDigest,
      geometryFrameId: frameId,
      frameId,
      frameContentHash: frameHash,
      modelKey: record.modelKey ?? this.defaultModelKey,
      corpusCompatEpoch: record.corpusCompatEpoch,
      indexEpoch: record.indexEpoch ?? this.indexEpoch,
      graphPolicyVersion: record.graphPolicyVersion ?? this.graphPolicyVersion,
      fitnessPolicyVersion: record.fitnessPolicyVersion ?? this.fitnessPolicyVersion,
      contentSha256: record.contentSha256 || record.sha256,
      sha256: record.sha256,
      releaseTicketId: record.releaseTicketId ?? null,
      createdAt: record.createdAt,
    });
  }

  _setActiveSnapshot(record, activationEpoch) {
    this._activeSnapshot = this._buildFrozenActiveSnapshot(record, activationEpoch);
    this._cachedPointerStamp = this._readPointerStatStamp();
    return this._activeSnapshot;
  }

  _nextActivationEpoch(pointer = null) {
    const { maxActivationEpoch } = this._deriveStateFromTransitions();
    const ptrEpoch = Number.isInteger(pointer?.activationEpoch) ? pointer.activationEpoch : 0;
    return Math.max(maxActivationEpoch, ptrEpoch, 0) + 1;
  }

  /**
   * Reconcile uncommitted PREPARE records (P0-07: preserves revokeVersionId & revokeCurrent semantics!).
   */
  _reconcilePendingTransactions(pointerCheck) {
    const { pendingPrepares } = this._deriveStateFromTransitions();
    if (pendingPrepares.size === 0) return;

    for (const [txId, prep] of pendingPrepares.entries()) {
      if (pointerCheck.ok && pointerCheck.pointer.txId === txId
        && pointerCheck.pointer.activeVersionId === prep.versionId) {
        const isRollback = prep.eventType === 'rollback_prepare';
        if (isRollback && prep.previousActiveVersionId && prep.previousActiveVersionId !== prep.versionId) {
          const shouldRevoke = Boolean(prep.revokeCurrent === true || prep.revokeVersionId === prep.previousActiveVersionId);
          this._appendTransition({
            eventType: shouldRevoke ? 'revoke' : 'retire',
            txId,
            txPhase: 'commit',
            activationEpoch: pointerCheck.pointer.activationEpoch,
            versionId: prep.previousActiveVersionId,
            fromStatus: 'active',
            toStatus: shouldRevoke ? 'revoked' : 'retired',
            previousActiveVersionId: prep.previousActiveVersionId,
            nextActiveVersionId: prep.versionId,
            revokeCurrent: shouldRevoke,
            revokeVersionId: shouldRevoke ? prep.previousActiveVersionId : null,
            actor: prep.actor || 'vault-recovery',
            reason: `recovered_revoke_after_pointer_swap:${prep.reason || 'rollback'}`,
          });
        }
        const commitEventType = isRollback ? 'rollback' : 'promote';
        this._appendTransition({
          eventType: commitEventType,
          txId,
          txPhase: 'commit',
          activationEpoch: pointerCheck.pointer.activationEpoch,
          versionId: prep.versionId,
          fromStatus: prep.fromStatus,
          toStatus: 'active',
          previousActiveVersionId: prep.previousActiveVersionId,
          nextActiveVersionId: prep.versionId,
          revokeCurrent: isRollback ? Boolean(prep.revokeCurrent) : null,
          revokeVersionId: isRollback ? (prep.revokeVersionId ?? null) : null,
          releaseTicketId: prep.releaseTicketId,
          actor: prep.actor || 'vault-recovery',
          reason: `recovered_commit_after_pointer_swap:${prep.reason || commitEventType}`,
        });
      } else {
        this._appendTransition({
          eventType: 'tx_aborted',
          txId,
          txPhase: 'abort',
          activationEpoch: prep.activationEpoch,
          versionId: prep.versionId,
          fromStatus: prep.fromStatus,
          toStatus: prep.fromStatus,
          previousActiveVersionId: prep.previousActiveVersionId,
          nextActiveVersionId: null,
          releaseTicketId: prep.releaseTicketId,
          actor: 'vault-recovery',
          reason: 'aborted_uncommitted_prepare_without_pointer_swap',
        });
      }
    }
  }

  _ensureSeedGen0() {
    const gen0Path = path.join(this.versionsDir, 'gen-0.json');
    if (fs.existsSync(gen0Path)) {
      const read = this._readRawVersionFile('gen-0');
      if (read.ok && this.verifyVersionRecord(read.record, { requireCompatEpoch: false }).ok) {
        return read.record;
      }
      const fallbackId = `gen-static-fallback-${Date.now()}`;
      return this._createSeedVersion(fallbackId, validateAndClampGenome(DEFAULT_ECHO_GENOME), 'static_fallback_after_gen0_tamper', 1);
    }

    const legacy = readLegacyGenome(this.dataDir);
    const seedGenome = legacy ? legacy.genome : validateAndClampGenome(DEFAULT_ECHO_GENOME);
    const reason = legacy ? 'imported_legacy_echo_genome_as_gen0' : 'initialized_default_gen0';
    return this._createSeedVersion('gen-0', seedGenome, reason, 1);
  }

  _createSeedVersion(versionId, genomeParams, reason, activationEpoch = 1) {
    const createdAt = new Date().toISOString();
    const clamped = validateAndClampGenome(genomeParams);
    const draft = {
      schemaVersion: GENE_VAULT_SCHEMA_VERSION,
      versionId,
      parentId: null,
      initialStatus: 'active',
      status: 'active',
      genomeParams: clamped,
      geometryFrameId: this.defaultGeometryFrameId,
      frameContentHash: this.defaultFrameContentHash,
      modelKey: this.defaultModelKey,
      corpusCompatEpoch: this.corpusCompatEpoch,
      indexEpoch: this.indexEpoch,
      graphPolicyVersion: this.graphPolicyVersion,
      fitnessPolicyVersion: this.fitnessPolicyVersion,
      judgeFingerprint: 'frozen-baseline',
      splitFingerprints: null,
      seed: 0,
      releaseTicketId: null,
      approvalRecord: {
        approver: 'system-baseline',
        approved: true,
        approvedAt: createdAt,
        scope: 'seed-baseline',
      },
      createdAt,
    };
    const digest = computeVersionRecordSha256(draft);
    const record = { ...draft, contentSha256: digest, sha256: digest };
    this._writeImmutableVersion(record);
    this._appendTransition({
      eventType: 'seed',
      txPhase: 'commit',
      activationEpoch,
      versionId,
      fromStatus: null,
      toStatus: 'active',
      previousActiveVersionId: null,
      nextActiveVersionId: versionId,
      actor: 'system',
      reason,
    });
    return record;
  }

  _recoverUnderLock({ reason = 'startup_verification_failed', actor = 'vault-recovery', leaseToken = null } = {}) {
    const startMs = Date.now();
    repairTrailingPartialJournalLineSync(this.transitionsPath, { fsyncImpl: this._fsyncImpl });
    const pointerCheck = this._readAndVerifyPointer();
    if (pointerCheck.ok) {
      this._reconcilePendingTransactions(pointerCheck);
      this._setActiveSnapshot(pointerCheck.record, pointerCheck.pointer.activationEpoch);
      return {
        ok: true,
        recovered: false,
        activationEpoch: pointerCheck.pointer.activationEpoch,
        activeVersionId: pointerCheck.record.versionId,
        durationMs: Date.now() - startMs,
      };
    }

    this._reconcilePendingTransactions(pointerCheck);

    const failedVersionId = pointerCheck.pointer?.activeVersionId || null;
    const candidates = this.listVerifiedCompatibleVersions()
      .filter((v) => v.versionId !== failedVersionId);

    const nextEpoch = this._nextActivationEpoch(pointerCheck.pointer);
    let chosen = null;
    if (candidates.length > 0) {
      chosen = this._readRawVersionFile(candidates[0].versionId).record;
    } else {
      const gen0 = this._readRawVersionFile('gen-0');
      if (gen0.ok && this.verifyVersionRecord(gen0.record, { requireCompatEpoch: true }).ok) {
        chosen = gen0.record;
      } else {
        chosen = this._createSeedVersion(
          `gen-recovery-${Date.now()}-${randomBytes(2).toString('hex')}`,
          validateAndClampGenome(DEFAULT_ECHO_GENOME),
          `emergency_static_recovery:${pointerCheck.reason}`,
          nextEpoch,
        );
      }
    }

    if (leaseToken) this._assertLockStillHeld(leaseToken);
    const txId = `tx-recover-${nextEpoch}-${randomBytes(4).toString('hex')}`;
    const pointer = this._writeActivePointer({
      versionId: chosen.versionId,
      activationEpoch: nextEpoch,
      sha256: chosen.sha256,
      corpusCompatEpoch: chosen.corpusCompatEpoch,
      indexEpoch: chosen.indexEpoch,
      geometryFrameId: chosen.geometryFrameId,
      frameContentHash: chosen.frameContentHash,
      modelKey: chosen.modelKey,
      graphPolicyVersion: chosen.graphPolicyVersion,
      fitnessPolicyVersion: chosen.fitnessPolicyVersion,
      previousActiveVersionId: failedVersionId,
      txId,
      beforeRenameCheck: leaseToken ? () => this._assertLockStillHeld(leaseToken) : null,
    });

    if (leaseToken) this._assertLockStillHeld(leaseToken);
    const transition = this._appendTransition({
      eventType: 'recovery_rollback',
      txId,
      txPhase: 'commit',
      activationEpoch: nextEpoch,
      versionId: chosen.versionId,
      fromStatus: this.getVersion(chosen.versionId)?.status || 'retired',
      toStatus: 'active',
      previousActiveVersionId: failedVersionId,
      nextActiveVersionId: chosen.versionId,
      actor,
      reason: `${reason}:${pointerCheck.reason}`,
    });

    this._setActiveSnapshot(chosen, nextEpoch);

    return {
      ok: true,
      recovered: true,
      txId,
      activationEpoch: nextEpoch,
      failureReason: pointerCheck.reason,
      failedVersionId,
      activeVersionId: chosen.versionId,
      durationMs: Date.now() - startMs,
      pointer,
      transition,
      snapshot: this._activeSnapshot,
    };
  }

  _bootstrapAndVerify() {
    const existingFiles = fs.readdirSync(this.versionsDir).filter((f) => f.endsWith('.json') && !f.includes('.tmp.'));
    if (existingFiles.length === 0) {
      this._withWriterLock((leaseToken) => {
        const recheck = fs.readdirSync(this.versionsDir).filter((f) => f.endsWith('.json') && !f.includes('.tmp.'));
        if (recheck.length === 0) {
          const seed = this._ensureSeedGen0();
          this._assertLockStillHeld(leaseToken);
          this._writeActivePointer({
            versionId: seed.versionId,
            activationEpoch: 1,
            sha256: seed.sha256,
            corpusCompatEpoch: seed.corpusCompatEpoch,
            indexEpoch: seed.indexEpoch,
            geometryFrameId: seed.geometryFrameId,
            frameContentHash: seed.frameContentHash,
            modelKey: seed.modelKey,
            graphPolicyVersion: seed.graphPolicyVersion,
            fitnessPolicyVersion: seed.fitnessPolicyVersion,
          });
          this._setActiveSnapshot(seed, 1);
          return;
        }
        this._recoverUnderLock({ reason: 'bootstrap_recheck', leaseToken });
      });
      return;
    }

    const pointerCheck = this._readAndVerifyPointer();
    if (pointerCheck.ok) {
      const { pendingPrepares } = this._deriveStateFromTransitions();
      if (pendingPrepares.size > 0) {
        this._withWriterLock((leaseToken) => {
          repairTrailingPartialJournalLineSync(this.transitionsPath, { fsyncImpl: this._fsyncImpl });
          this._reconcilePendingTransactions(this._readAndVerifyPointer());
          this._assertLockStillHeld(leaseToken);
        });
      }
      this._setActiveSnapshot(pointerCheck.record, pointerCheck.pointer.activationEpoch);
      return;
    }

    this.recoverActivePointer({ reason: pointerCheck.reason });
  }

  listVersions({ includeCorrupted = false } = {}) {
    const { statusByVersion, approvedPromotedVersions } = this._deriveStateFromTransitions();
    const files = fs.readdirSync(this.versionsDir)
      .filter((f) => f.endsWith('.json') && !f.includes('.tmp.'))
      .sort();

    const out = [];
    for (const f of files) {
      const versionId = f.slice(0, -5);
      const read = this._readRawVersionFile(versionId);
      if (!read.ok) {
        if (includeCorrupted) {
          out.push({ versionId, integrityOk: false, integrityReason: read.reason });
        }
        continue;
      }
      const check = this.verifyVersionRecord(read.record, { requireCompatEpoch: false });
      // A5: Derive effective status strictly from append-only transition log; never trust injected disk 'active' without log entry
      const loggedStatus = statusByVersion.get(versionId);
      const fallbackStatus = read.record.initialStatus === 'active' ? 'candidate' : (read.record.initialStatus || 'candidate');
      const effectiveStatus = loggedStatus || fallbackStatus;
      const compatible = String(read.record.corpusCompatEpoch) === String(this.corpusCompatEpoch);
      if (!check.ok && !includeCorrupted) continue;
      out.push({
        ...read.record,
        status: effectiveStatus,
        wasLegitimatelyPromoted: approvedPromotedVersions.has(versionId),
        integrityOk: check.ok,
        integrityReason: check.ok ? null : check.reason,
        compatible,
      });
    }
    return out.sort((a, b) => String(a.createdAt || '').localeCompare(String(b.createdAt || ''))
      || String(a.versionId).localeCompare(String(b.versionId)));
  }

  getVersion(versionId) {
    const read = this._readRawVersionFile(versionId);
    if (!read.ok) return null;
    const check = this.verifyVersionRecord(read.record, { requireCompatEpoch: false });
    const { statusByVersion, approvedPromotedVersions } = this._deriveStateFromTransitions();
    const fallbackStatus = read.record.initialStatus === 'active' ? 'candidate' : (read.record.initialStatus || 'candidate');
    const status = statusByVersion.get(versionId) || fallbackStatus;
    return {
      ...read.record,
      status,
      wasLegitimatelyPromoted: approvedPromotedVersions.has(versionId),
      integrityOk: check.ok,
      integrityReason: check.ok ? null : check.reason,
      compatible: String(read.record.corpusCompatEpoch) === String(this.corpusCompatEpoch),
    };
  }

  /**
   * P0-01: Only return versions that are verified gen-0 baseline OR previously legitimately promoted
   * (NEVER candidate, shadow, failed, or revoked versions).
   */
  listVerifiedCompatibleVersions() {
    const { activatedOrder, revokedVersions, approvedPromotedVersions } = this._deriveStateFromTransitions();
    const orderRank = new Map();
    activatedOrder.forEach((id, idx) => orderRank.set(id, idx));

    return this.listVersions({ includeCorrupted: false })
      .filter((v) => v.integrityOk
        && v.compatible
        && !revokedVersions.has(v.versionId)
        && (v.versionId === 'gen-0' || approvedPromotedVersions.has(v.versionId))
        && (v.status === 'active' || v.status === 'retired' || v.versionId === 'gen-0'))
      .sort((a, b) => (orderRank.get(b.versionId) ?? -1) - (orderRank.get(a.versionId) ?? -1));
  }

  getTransitions() {
    return this._readTransitionLog();
  }

  getConsumedReleaseTickets() {
    return Array.from(this._deriveStateFromTransitions().consumedTickets);
  }

  getActivePointer() {
    const check = this._readAndVerifyPointer();
    if (!check.ok) {
      return { ok: false, reason: check.reason, pointer: check.pointer || null };
    }
    return { ok: true, pointer: check.pointer, version: this.getVersion(check.pointer.activeVersionId) };
  }

  /**
   * P1-03: Automatically detects external pointer file updates (cross-instance staleness)
   * via lightweight stat check and refreshes _activeSnapshot atomically.
   */
  getActiveSnapshot() {
    if (!this._activeSnapshot || this._hasPointerChangedOnDisk()) {
      const check = this._readAndVerifyPointer();
      if (check.ok) {
        this._setActiveSnapshot(check.record, check.pointer.activationEpoch);
      } else {
        this.recoverActivePointer({ reason: check.reason });
      }
    }
    return this._activeSnapshot;
  }

  reloadActiveSnapshot() {
    const check = this._readAndVerifyPointer();
    if (!check.ok) {
      return this.recoverActivePointer({ reason: check.reason });
    }
    this._setActiveSnapshot(check.record, check.pointer.activationEpoch);
    return { ok: true, snapshot: this._activeSnapshot };
  }

  /**
   * Session-level RecallSnapshot binding: checks cross-instance pointer freshness on acquisition,
   * then binds an immutable frozen snapshot so in-flight recalls never suffer mixed reads.
   */
  acquireReadSnapshot(sessionId = null) {
    const snap = this.getActiveSnapshot();
    const versionId = snap.versionId;
    this._snapshotCounter += 1;
    const snapshotId = `snap-${this._snapshotCounter}-${randomBytes(4).toString('hex')}`;
    this._activeReaders.set(versionId, (this._activeReaders.get(versionId) || 0) + 1);
    let released = false;

    const release = () => {
      if (released) return;
      released = true;
      const cur = this._activeReaders.get(versionId) || 0;
      if (cur <= 1) this._activeReaders.delete(versionId);
      else this._activeReaders.set(versionId, cur - 1);
    };

    return Object.freeze({
      snapshotId,
      sessionId: sessionId ? String(sessionId) : null,
      schemaVersion: snap.schemaVersion,
      versionId: snap.versionId,
      activationEpoch: snap.activationEpoch,
      activeEpoch: snap.activationEpoch,
      parentId: snap.parentId,
      contentSha256: snap.contentSha256,
      sha256: snap.sha256,
      genomeDigest: snap.genomeDigest,
      genomeSha256: snap.genomeSha256,
      corpusCompatEpoch: snap.corpusCompatEpoch,
      indexEpoch: snap.indexEpoch,
      geometryFrameId: snap.geometryFrameId,
      frameId: snap.frameId,
      frameContentHash: snap.frameContentHash,
      modelKey: snap.modelKey,
      graphPolicyVersion: snap.graphPolicyVersion,
      fitnessPolicyVersion: snap.fitnessPolicyVersion,
      genomeParams: snap.genomeParams, // deeply frozen
      acquiredAt: new Date().toISOString(),
      toWorkerData: () => toRecallSnapshotData(snap),
      isReleased: () => released,
      release,
    });
  }

  getActiveReaderCounts() {
    return Object.fromEntries(this._activeReaders.entries());
  }

  /**
   * Append an immutable candidate version record (does NOT touch active-pointer.json).
   */
  registerCandidate({
    versionId = null,
    parentId = null,
    status = 'candidate',
    genomeParams,
    geometryFrameId = null,
    frameContentHash = null,
    modelKey = null,
    corpusCompatEpoch = null,
    indexEpoch = null,
    graphPolicyVersion = null,
    fitnessPolicyVersion = null,
    judgeFingerprint = null,
    splitFingerprints = null,
    seed = null,
    releaseTicketId = null,
    approvalRecord = null,
    provenance = null,
    actor = 'offline-search',
    reason = 'candidate_registered',
  } = {}) {
    if (!genomeParams || typeof genomeParams !== 'object') {
      return { ok: false, reason: 'GENOME_PARAMS_REQUIRED' };
    }
    const syntheticHit = detectSyntheticOrigin({ ...(provenance || {}), splitFingerprints });
    if (syntheticHit) {
      return { ok: false, reason: 'SYNTHETIC_NOT_ELIGIBLE', detail: syntheticHit };
    }
    if (!['candidate', 'shadow', 'failed'].includes(status)) {
      return { ok: false, reason: 'INVALID_INITIAL_STATUS' };
    }

    const clamped = validateAndClampGenome(genomeParams);
    const createdAt = new Date().toISOString();
    const resolvedEpoch = corpusCompatEpoch ?? this.corpusCompatEpoch;
    const resolvedIndexEpoch = indexEpoch ?? this.indexEpoch;
    const resolvedFrame = String(geometryFrameId || this.defaultGeometryFrameId);
    const resolvedFrameHash = frameContentHash || defaultFrameContentHash(resolvedFrame);
    const resolvedModelKey = modelKey || provenance?.modelKey || provenance?.embedderModelId || this.defaultModelKey;

    return this._withWriterLock((leaseToken) => {
      const currentPtr = this._readAndVerifyPointer();
      const resolvedParent = parentId ?? (currentPtr.ok ? currentPtr.pointer.activeVersionId : 'gen-0');
      const existingCount = this.listVersions({ includeCorrupted: true }).length;
      const gHash = computeGenomeSha256(clamped).slice(0, 8);
      const resolvedId = versionId || `gen-${existingCount}-${gHash}-${randomBytes(2).toString('hex')}`;
      if (!SAFE_VERSION_ID_RE.test(resolvedId)) {
        return { ok: false, reason: 'INVALID_VERSION_ID' };
      }

      const draft = {
        schemaVersion: GENE_VAULT_SCHEMA_VERSION,
        versionId: resolvedId,
        parentId: resolvedParent,
        initialStatus: status,
        status,
        genomeParams: clamped,
        geometryFrameId: resolvedFrame,
        frameContentHash: resolvedFrameHash,
        modelKey: resolvedModelKey,
        corpusCompatEpoch: resolvedEpoch,
        indexEpoch: resolvedIndexEpoch,
        graphPolicyVersion: String(graphPolicyVersion || this.graphPolicyVersion),
        fitnessPolicyVersion: String(fitnessPolicyVersion || this.fitnessPolicyVersion),
        judgeFingerprint: judgeFingerprint ?? null,
        splitFingerprints: splitFingerprints ?? null,
        seed: seed ?? null,
        releaseTicketId: releaseTicketId ?? null,
        approvalRecord: approvalRecord ?? null,
        createdAt,
      };
      const digest = computeVersionRecordSha256(draft);
      const record = { ...draft, contentSha256: digest, sha256: digest };

      this._assertLockStillHeld(leaseToken);
      try {
        this._writeImmutableVersion(record);
      } catch (err) {
        return { ok: false, reason: err.code || 'WRITE_FAILED', error: err.message };
      }

      const transition = this._appendTransition({
        eventType: 'register',
        versionId: resolvedId,
        fromStatus: null,
        toStatus: status,
        actor,
        reason,
      });

      return { ok: true, version: record, transition };
    });
  }

  transitionStatus(versionId, toStatus, { actor = 'operator', reason = null } = {}) {
    if (!['shadow', 'failed', 'revoked', 'retired'].includes(toStatus)) {
      return { ok: false, reason: 'INVALID_TARGET_STATUS' };
    }
    return this._withWriterLock((leaseToken) => {
      const ver = this.getVersion(versionId);
      if (!ver) return { ok: false, reason: 'VERSION_NOT_FOUND' };
      if (ver.status === 'active' && toStatus !== 'revoked') {
        return { ok: false, reason: 'USE_ROLLBACK_FOR_ACTIVE_VERSION' };
      }
      this._assertLockStillHeld(leaseToken);
      const transition = this._appendTransition({
        eventType: 'status_change',
        versionId,
        fromStatus: ver.status,
        toStatus,
        actor,
        reason,
      });
      return { ok: true, versionId, fromStatus: ver.status, toStatus, transition };
    });
  }

  /**
   * Hardened transactional promote (P0-02, P0-03, P0-05, P0-06):
   *   - Mandatory integer expectedActiveEpoch CAS (no optional bypass);
   *   - Re-reads pointer & journal from disk under lock (never uses stale memory epoch);
   *   - Fail-closed cryptographic ticket verification & full candidate field binding;
   *   - PREPARE (fsync) -> fencing check -> atomic pointer swap -> fencing check -> COMMIT (fsync).
   */
  promote({
    versionId,
    releaseTicket,
    approvalRecord,
    expectedActiveEpoch,
    actor = null,
    reason = 'gate_approved_promotion',
    verifyTicketFn = null,
    ticketSecret = null,
    simulateCrashAfterPointerSwap = false,
    onBeforePointerSwap = null,
    onBeforeRename = null,
  } = {}) {
    if (!Number.isInteger(expectedActiveEpoch) || expectedActiveEpoch < 1) {
      return { ok: false, reason: 'EXPECTED_ACTIVE_EPOCH_REQUIRED' };
    }

    try {
      return this._withWriterLock((leaseToken) => {
        // Always repair any partial trailing journal fragment & reconcile before reading state
        repairTrailingPartialJournalLineSync(this.transitionsPath, { fsyncImpl: this._fsyncImpl });
        let currentPtrCheck = this._readAndVerifyPointer();
        if (!currentPtrCheck.ok) {
          this._recoverUnderLock({ reason: 'pre_promote_pointer_recovery', leaseToken });
          currentPtrCheck = this._readAndVerifyPointer();
          if (!currentPtrCheck.ok) {
            return { ok: false, reason: currentPtrCheck.reason };
          }
        } else {
          this._reconcilePendingTransactions(currentPtrCheck);
        }

        const currentPointer = currentPtrCheck.pointer;
        const currentEpoch = currentPointer.activationEpoch ?? 1;
        const prevActive = currentPointer.activeVersionId;

        if (expectedActiveEpoch !== currentEpoch) {
          return {
            ok: false,
            reason: 'ACTIVE_EPOCH_CONFLICT',
            expectedActiveEpoch,
            actualActiveEpoch: currentEpoch,
          };
        }

        // Validate candidate version exists, integrity holds, and epoch is compatible
        const rawRead = this._readRawVersionFile(versionId);
        if (!rawRead.ok) {
          return { ok: false, reason: rawRead.reason };
        }
        const record = rawRead.record;
        const integrity = this.verifyVersionRecord(record, { requireCompatEpoch: true });
        if (!integrity.ok) {
          return { ok: false, reason: integrity.reason, detail: integrity };
        }

        const { statusByVersion, consumedTickets, revokedVersions } = this._deriveStateFromTransitions();
        const currentStatus = statusByVersion.get(versionId) || record.status;
        if (revokedVersions.has(versionId) || currentStatus === 'revoked' || currentStatus === 'failed') {
          return { ok: false, reason: 'VERSION_NOT_PROMOTABLE', status: currentStatus };
        }

        // Validate subject approvalRecord
        const genomeSha256 = computeGenomeSha256(record.genomeParams);
        const approvalCheck = validateApprovalRecord(approvalRecord || record.approvalRecord, genomeSha256);
        if (!approvalCheck.ok) {
          return { ok: false, reason: approvalCheck.reason };
        }
        const effectiveApproval = approvalRecord || record.approvalRecord;

        // Check known synthetic data in record/ticket
        const syntheticHit = detectKnownSyntheticData({
          provenance: releaseTicket,
          splitFingerprints: record.splitFingerprints || releaseTicket?.splitFingerprints,
        });
        if (syntheticHit) {
          return { ok: false, reason: 'SYNTHETIC_NOT_ELIGIBLE', detail: syntheticHit };
        }

        // Fail-closed cryptographic ticket verification + full candidate binding equality
        const recordFrameHash = record.frameContentHash || defaultFrameContentHash(record.geometryFrameId);
        const ticketCheck = verifyReleaseTicketIntegrity(releaseTicket, {
          expectedVersionId: record.versionId,
          expectedGenomeSha256: genomeSha256,
          expectedCandidateSha256: record.sha256,
          expectedFrameId: record.geometryFrameId,
          expectedFrameContentHash: recordFrameHash,
          expectedModelKey: record.modelKey || null,
          expectedApprover: effectiveApproval.approver,
          expectedCompatEpoch: this.corpusCompatEpoch,
          ticketSecret: ticketSecret ?? this.ticketSecret,
          verifyTicketFn: verifyTicketFn ?? this.verifyTicketFn,
        });
        if (!ticketCheck.ok) {
          return { ok: false, reason: ticketCheck.reason, detail: ticketCheck.detail || null };
        }

        const ticketId = ticketCheck.ticketId;
        if (consumedTickets.has(ticketId)) {
          return { ok: false, reason: 'RELEASE_TICKET_ALREADY_CONSUMED', releaseTicketId: ticketId };
        }

        if (prevActive === versionId) {
          return { ok: false, reason: 'VERSION_ALREADY_ACTIVE', versionId };
        }

        const nextEpoch = this._nextActivationEpoch(currentPointer);
        const txId = `tx-promote-${nextEpoch}-${randomBytes(4).toString('hex')}`;
        const effectiveActor = actor || effectiveApproval.approver;

        // Phase 1: PREPARE (fsync'd before pointer swap — locks txId & consumes releaseTicketId permanently)
        this._assertLockStillHeld(leaseToken);
        const prepareTransition = this._appendTransition({
          eventType: 'promote_prepare',
          txId,
          txPhase: 'prepare',
          activationEpoch: nextEpoch,
          versionId,
          fromStatus: currentStatus,
          toStatus: 'active',
          previousActiveVersionId: prevActive,
          nextActiveVersionId: versionId,
          releaseTicketId: ticketId,
          actor: effectiveActor,
          reason,
        });

        if (typeof onBeforePointerSwap === 'function') {
          onBeforePointerSwap({ txId, leaseToken, nextEpoch });
        }

        // Fencing check right before atomic pointer swap (blocks stale-lock takeover double commit!)
        this._assertLockStillHeld(leaseToken);

        // Phase 2: Atomic pointer swap (temp -> strict fsync -> beforeRenameCheck fencing -> rename)
        const pointer = this._writeActivePointer({
          versionId: record.versionId,
          activationEpoch: nextEpoch,
          sha256: record.sha256,
          corpusCompatEpoch: record.corpusCompatEpoch,
          indexEpoch: record.indexEpoch,
          geometryFrameId: record.geometryFrameId,
          frameContentHash: recordFrameHash,
          modelKey: record.modelKey || releaseTicket.modelKey || null,
          graphPolicyVersion: record.graphPolicyVersion,
          fitnessPolicyVersion: record.fitnessPolicyVersion,
          previousActiveVersionId: prevActive,
          txId,
          beforeRenameCheck: (tmpPath) => {
            if (typeof onBeforeRename === 'function') onBeforeRename({ tmpPath, txId, leaseToken, nextEpoch });
            this._assertLockStillHeld(leaseToken);
          },
        });

        if (simulateCrashAfterPointerSwap === true) {
          throw Object.assign(new Error('Simulated crash after pointer swap before commit log'), {
            code: 'SIMULATED_CRASH_AFTER_SWAP',
            txId,
          });
        }

        // Fencing check right before commit log append
        this._assertLockStillHeld(leaseToken);

        // Phase 3: COMMIT (strict fsync)
        const transition = this._appendTransition({
          eventType: 'promote',
          txId,
          txPhase: 'commit',
          activationEpoch: nextEpoch,
          versionId,
          fromStatus: currentStatus,
          toStatus: 'active',
          previousActiveVersionId: prevActive,
          nextActiveVersionId: versionId,
          releaseTicketId: ticketId,
          actor: effectiveActor,
          reason,
        });

        this._setActiveSnapshot(record, nextEpoch);

        return {
          ok: true,
          txId,
          activationEpoch: nextEpoch,
          activeVersionId: record.versionId,
          previousActiveVersionId: prevActive,
          releaseTicketId: ticketId,
          pointer,
          prepareTransition,
          transition,
          snapshot: this._activeSnapshot,
        };
      });
    } catch (err) {
      if (err && err.code === 'WRITER_LOCK_LOST') {
        return { ok: false, reason: 'WRITER_LOCK_LOST', error: err.message };
      }
      throw err;
    }
  }

  /**
   * Hardened append-only transactional rollback (P0-01, P0-05, P0-06, P0-07):
   *   - Mandatory integer expectedActiveEpoch CAS;
   *   - Explicit targetVersionId MUST be gen-0 baseline OR previously legitimately promoted (NEVER candidate/failed/revoked);
   *   - Persists revokeCurrent & revokeVersionId in PREPARE so crash recovery never loses revocation semantics.
   */
  rollback({
    targetVersionId = null,
    expectedActiveEpoch,
    revokeCurrent = true,
    actor = 'operator',
    reason = 'manual_or_auto_rollback',
    simulateCrashAfterPointerSwap = false,
    onBeforePointerSwap = null,
    onBeforeRename = null,
  } = {}) {
    if (!Number.isInteger(expectedActiveEpoch) || expectedActiveEpoch < 1) {
      return { ok: false, reason: 'EXPECTED_ACTIVE_EPOCH_REQUIRED' };
    }

    try {
      return this._withWriterLock((leaseToken) => {
        const startMs = Date.now();
        repairTrailingPartialJournalLineSync(this.transitionsPath, { fsyncImpl: this._fsyncImpl });
        let currentPtrCheck = this._readAndVerifyPointer();
        if (!currentPtrCheck.ok) {
          this._recoverUnderLock({ reason: 'pre_rollback_pointer_recovery', leaseToken });
          currentPtrCheck = this._readAndVerifyPointer();
          if (!currentPtrCheck.ok) {
            return { ok: false, reason: currentPtrCheck.reason };
          }
        } else {
          this._reconcilePendingTransactions(currentPtrCheck);
        }

        const currentPointer = currentPtrCheck.pointer;
        const currentEpoch = currentPointer.activationEpoch ?? 1;
        const prevActiveId = currentPointer.activeVersionId;

        if (expectedActiveEpoch !== currentEpoch) {
          return {
            ok: false,
            reason: 'ACTIVE_EPOCH_CONFLICT',
            expectedActiveEpoch,
            actualActiveEpoch: currentEpoch,
          };
        }

        const { statusByVersion, revokedVersions, approvedPromotedVersions } = this._deriveStateFromTransitions();

        let targetRecord = null;
        if (targetVersionId) {
          const read = this._readRawVersionFile(targetVersionId);
          if (!read.ok) {
            return { ok: false, reason: read.reason, targetVersionId };
          }
          const check = this.verifyVersionRecord(read.record, { requireCompatEpoch: true });
          if (!check.ok) {
            return { ok: false, reason: check.reason, targetVersionId };
          }
          const targetStatus = statusByVersion.get(targetVersionId) || read.record.status;
          if (revokedVersions.has(targetVersionId) || targetStatus === 'revoked') {
            return { ok: false, reason: 'ROLLBACK_TARGET_REVOKED', targetVersionId };
          }
          // P0-01: Hard-block rollback to failed, candidate, shadow, or never-promoted versions!
          const isBaselineSeed = targetVersionId === 'gen-0' || approvedPromotedVersions.has(targetVersionId);
          if (!isBaselineSeed || targetStatus === 'failed' || targetStatus === 'candidate' || targetStatus === 'shadow') {
            return {
              ok: false,
              reason: 'ROLLBACK_TARGET_UNAPPROVED',
              targetVersionId,
              targetStatus,
            };
          }
          targetRecord = read.record;
        } else {
          const verified = this.listVerifiedCompatibleVersions()
            .filter((v) => v.versionId !== prevActiveId);
          if (verified.length > 0) {
            targetRecord = this._readRawVersionFile(verified[0].versionId).record;
          } else {
            const gen0 = this._readRawVersionFile('gen-0');
            if (gen0.ok && this.verifyVersionRecord(gen0.record, { requireCompatEpoch: true }).ok) {
              targetRecord = gen0.record;
            } else {
              targetRecord = this._createSeedVersion(
                `gen-static-recovery-${Date.now()}-${randomBytes(2).toString('hex')}`,
                validateAndClampGenome(DEFAULT_ECHO_GENOME),
                'emergency_static_fallback',
                this._nextActivationEpoch(currentPointer),
              );
            }
          }
        }

        const nextEpoch = this._nextActivationEpoch(currentPointer);
        const txId = `tx-rollback-${nextEpoch}-${randomBytes(4).toString('hex')}`;
        const targetFromStatus = statusByVersion.get(targetRecord.versionId) || targetRecord.status || 'retired';
        const revokeVersionId = (revokeCurrent && prevActiveId && prevActiveId !== targetRecord.versionId)
          ? prevActiveId
          : null;

        // Phase 1: PREPARE (persists revokeCurrent + revokeVersionId for P0-07 crash recovery!)
        this._assertLockStillHeld(leaseToken);
        this._appendTransition({
          eventType: 'rollback_prepare',
          txId,
          txPhase: 'prepare',
          activationEpoch: nextEpoch,
          versionId: targetRecord.versionId,
          fromStatus: targetFromStatus,
          toStatus: 'active',
          previousActiveVersionId: prevActiveId,
          nextActiveVersionId: targetRecord.versionId,
          revokeCurrent: Boolean(revokeCurrent),
          revokeVersionId,
          actor,
          reason,
        });

        if (typeof onBeforePointerSwap === 'function') {
          onBeforePointerSwap({ txId, leaseToken, nextEpoch });
        }

        this._assertLockStillHeld(leaseToken);

        // Phase 2: Atomic pointer swap (temp -> strict fsync -> beforeRenameCheck fencing -> rename)
        const pointer = this._writeActivePointer({
          versionId: targetRecord.versionId,
          activationEpoch: nextEpoch,
          sha256: targetRecord.sha256,
          corpusCompatEpoch: targetRecord.corpusCompatEpoch,
          indexEpoch: targetRecord.indexEpoch,
          geometryFrameId: targetRecord.geometryFrameId,
          frameContentHash: targetRecord.frameContentHash,
          modelKey: targetRecord.modelKey,
          graphPolicyVersion: targetRecord.graphPolicyVersion,
          fitnessPolicyVersion: targetRecord.fitnessPolicyVersion,
          previousActiveVersionId: prevActiveId,
          txId,
          beforeRenameCheck: (tmpPath) => {
            if (typeof onBeforeRename === 'function') onBeforeRename({ tmpPath, txId, leaseToken, nextEpoch });
            this._assertLockStillHeld(leaseToken);
          },
        });

        if (simulateCrashAfterPointerSwap === true) {
          throw Object.assign(new Error('Simulated crash after rollback pointer swap before commit log'), {
            code: 'SIMULATED_CRASH_AFTER_SWAP',
            txId,
          });
        }

        this._assertLockStillHeld(leaseToken);

        // Phase 3: COMMIT (revoke/retire previous active + commit rollback)
        if (prevActiveId && prevActiveId !== targetRecord.versionId) {
          this._appendTransition({
            eventType: revokeCurrent ? 'revoke' : 'retire',
            txId,
            txPhase: 'commit',
            activationEpoch: nextEpoch,
            versionId: prevActiveId,
            fromStatus: 'active',
            toStatus: revokeCurrent ? 'revoked' : 'retired',
            previousActiveVersionId: prevActiveId,
            nextActiveVersionId: targetRecord.versionId,
            revokeCurrent: Boolean(revokeCurrent),
            revokeVersionId,
            actor,
            reason,
          });
        }

        const transition = this._appendTransition({
          eventType: 'rollback',
          txId,
          txPhase: 'commit',
          activationEpoch: nextEpoch,
          versionId: targetRecord.versionId,
          fromStatus: targetFromStatus,
          toStatus: 'active',
          previousActiveVersionId: prevActiveId,
          nextActiveVersionId: targetRecord.versionId,
          revokeCurrent: Boolean(revokeCurrent),
          revokeVersionId,
          actor,
          reason,
        });

        this._setActiveSnapshot(targetRecord, nextEpoch);

        return {
          ok: true,
          txId,
          activationEpoch: nextEpoch,
          rolledBackFrom: prevActiveId,
          revokedVersionId: revokeVersionId,
          activeVersionId: targetRecord.versionId,
          durationMs: Date.now() - startMs,
          pointer,
          transition,
          snapshot: this._activeSnapshot,
        };
      });
    } catch (err) {
      if (err && err.code === 'WRITER_LOCK_LOST') {
        return { ok: false, reason: 'WRITER_LOCK_LOST', error: err.message };
      }
      throw err;
    }
  }

  recoverActivePointer({ reason = 'startup_verification_failed', actor = 'vault-recovery' } = {}) {
    return this._withWriterLock((leaseToken) => this._recoverUnderLock({ reason, actor, leaseToken }));
  }

  cleanupStaleTempFiles() {
    let removed = 0;
    for (const dir of [this.vaultDir, this.versionsDir]) {
      if (!fs.existsSync(dir)) continue;
      for (const name of fs.readdirSync(dir)) {
        if (name.includes('.tmp.')) {
          try {
            fs.unlinkSync(path.join(dir, name));
            removed += 1;
          } catch {
            // Ignore locked temp files
          }
        }
      }
    }
    return { removed };
  }

  auditVault() {
    const pointerCheck = this._readAndVerifyPointer();
    const allVersions = this.listVersions({ includeCorrupted: true });
    const verifiedCompatible = this.listVerifiedCompatibleVersions();
    const transitions = this._readTransitionLog();

    let chainValid = true;
    let prevHash = '0'.repeat(64);
    for (const ev of transitions) {
      if (ev.prevHash !== prevHash) {
        chainValid = false;
        break;
      }
      const { entryHash, ...base } = ev;
      if (sha256Hex(canonicalJson(base)) !== entryHash) {
        chainValid = false;
        break;
      }
      prevHash = entryHash;
    }

    // Verify at most one version is currently marked active
    const activeVersions = allVersions.filter((v) => v.status === 'active');

    return {
      ok: pointerCheck.ok && chainValid && activeVersions.length === 1,
      pointerOk: pointerCheck.ok,
      pointerReason: pointerCheck.ok ? null : pointerCheck.reason,
      activeVersionId: pointerCheck.ok ? pointerCheck.pointer.activeVersionId : null,
      activeVersionCount: activeVersions.length,
      activationEpoch: pointerCheck.ok ? (pointerCheck.pointer.activationEpoch ?? 1) : null,
      transitionCount: transitions.length,
      transitionChainValid: chainValid,
      totalVersions: allVersions.length,
      verifiedCompatibleCount: verifiedCompatible.length,
      meetsMinRetention: verifiedCompatible.length >= Math.min(MIN_VERIFIED_COMPATIBLE_VERSIONS, allVersions.length),
      hasAtLeastTwoVerified: verifiedCompatible.length >= MIN_VERIFIED_COMPATIBLE_VERSIONS,
      activeReaders: this.getActiveReaderCounts(),
    };
  }
}

export function openGeneVault(options = {}) {
  return new EchoGeneVault(options);
}

export default {
  GENE_VAULT_SCHEMA_VERSION,
  RELEASE_TICKET_SCHEMA,
  MIN_VERIFIED_COMPATIBLE_VERSIONS,
  EchoGeneVault,
  openGeneVault,
  sha256Hex,
  canonicalJson,
  computeGenomeSha256,
  defaultFrameContentHash,
  computeVersionRecordSha256,
  computePointerSha256,
  computeReleaseTicketSha256,
  detectSyntheticOrigin,
  validateVerifiedProvenance,
  validateApprovalRecord,
  verifyReleaseTicketIntegrity,
  toRecallSnapshotData,
};
