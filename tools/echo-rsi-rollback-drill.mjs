#!/usr/bin/env node
// tools/echo-rsi-rollback-drill.mjs — Hardened fault-injection & >=100-run safe rollback drill
// ============================================================================
// Exercises EchoGeneVault under 9 adversarial failure modes across N runs (default 100):
//   1. half_written_temp_file              — orphaned truncated temp files from crash mid-write
//   2. corrupted_active_pointer            — truncated/malformed active-pointer.json
//   3. tampered_version_sha256             — disk bit-flip in active version file
//   4. incompatible_corpus_epoch           — incompatible corpusCompatEpoch pointer/version
//   5. concurrent_read_race                — concurrent session RecallSnapshot reads across rollback
//   6. stale_lock_takeover_fence           — dual-writer stale lock takeover fencing (zero double-commit)
//   7. trailing_partial_journal_before_prepare — partial JSONL tail before PREPARE + crash after swap
//   8. rollback_revoke_crash_recovery      — crash after rollback pointer swap preserves revokeCurrent
//   9. frame_hash_non_mixing               — same geometryFrameId with mutated frameContentHash recovery
// Asserts: 100% pass, every rollback <= 60s, 0 mixed reads, 0 protected verbatim/ledger loss,
// and append-only transition history never truncated.

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { performance } from 'node:perf_hooks';
import { pathToFileURL } from 'node:url';
import {
  DEFAULT_ECHO_GENOME,
  createSeededRng,
  mutateGenome,
} from '../src/db/echo-evolution.mjs';
import {
  ACTIVE_POINTER_FILENAME,
  openGeneVault,
  sha256Hex,
  computeGenomeSha256,
  computePointerSha256,
  computeVersionRecordSha256,
  defaultFrameContentHash,
  GENE_VAULT_SCHEMA_VERSION,
} from '../src/memory/echo-gene-vault.mjs';
import { issueReleaseTicket } from './echo-rsi-merge-gate.mjs';

export const ROLLBACK_DRILL_SCHEMA = 'echo-rsi-rollback-drill/2';
export const MAX_ALLOWED_ROLLBACK_MS = 60_000;
const DRILL_TICKET_SECRET = 'drill-hmac-secret-test-only-0123456789abcdef';

export const FAULT_SCENARIOS = Object.freeze([
  'half_written_temp_file',
  'corrupted_active_pointer',
  'tampered_version_sha256',
  'incompatible_corpus_epoch',
  'concurrent_read_race',
  'stale_lock_takeover_fence',
  'trailing_partial_journal_before_prepare',
  'rollback_revoke_crash_recovery',
  'frame_hash_non_mixing',
]);

function round3(n) {
  return Number(Number(n || 0).toFixed(3));
}

function percentile(values, p) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx];
}

function makeApproval(genome, approver = 'drill-auditor') {
  return {
    approver,
    approved: true,
    approvedAt: new Date().toISOString(),
    genomeSha256: computeGenomeSha256(genome),
    scope: 'rollback-drill',
  };
}

function drillProvenance() {
  return {
    embedderMode: 'onnx',
    fixtureType: 'external_verified',
    modelKey: 'onnx/qwen3-embed-drill-v1',
    embedderModelId: 'onnx/qwen3-embed-drill-v1',
  };
}

function registerAndSignCandidate(vault, genome, versionId, approver = 'drill-auditor') {
  const approval = makeApproval(genome, approver);
  const prov = drillProvenance();
  const reg = vault.registerCandidate({
    versionId,
    genomeParams: genome,
    geometryFrameId: 'frame-drill-v1',
    frameContentHash: defaultFrameContentHash('frame-drill-v1'),
    modelKey: prov.modelKey,
    provenance: prov,
    approvalRecord: approval,
    actor: 'drill-harness',
  });
  if (!reg.ok) throw new Error(`registerCandidate(${versionId}) failed: ${reg.reason}`);

  const ticket = issueReleaseTicket({
    versionId,
    candidateGenome: reg.version.genomeParams,
    candidateSha256: reg.version.sha256,
    corpusCompatEpoch: vault.corpusCompatEpoch,
    frameId: reg.version.geometryFrameId,
    frameContentHash: reg.version.frameContentHash,
    modelKey: reg.version.modelKey,
    provenance: prov,
    approver: approval.approver,
    ticketSecret: DRILL_TICKET_SECRET,
  });

  return { version: reg.version, ticket, approval };
}

function promoteValidCandidate(vault, genome, versionId, approver = 'drill-auditor') {
  const { version, ticket, approval } = registerAndSignCandidate(vault, genome, versionId, approver);
  const expectedEpoch = vault.getActiveSnapshot().activationEpoch;
  const promo = vault.promote({
    versionId,
    releaseTicket: ticket,
    approvalRecord: approval,
    expectedActiveEpoch: expectedEpoch,
    ticketSecret: DRILL_TICKET_SECRET,
  });
  if (!promo.ok) throw new Error(`promote(${versionId}) failed: ${promo.reason}`);
  return { version, ticket, approval, promo };
}

async function runSingleDrill({ runIndex, scenario, rng, sandboxRoot }) {
  const runDir = path.join(sandboxRoot, `run-${String(runIndex).padStart(4, '0')}-${scenario}`);
  fs.mkdirSync(runDir, { recursive: true });

  const verbatimPath = path.join(runDir, 'protected-verbatim.jsonl');
  const ledgerPath = path.join(runDir, 'signed-mo-ledger.jsonl');
  const verbatimContent = [
    JSON.stringify({ id: `v-${runIndex}-1`, quote: 'Original user statement preserved verbatim.', ts: '2026-12-12T10:00:00Z' }),
    JSON.stringify({ id: `v-${runIndex}-2`, quote: 'Second immutable verbatim anchor record.', ts: '2026-12-12T10:05:00Z' }),
  ].join('\n') + '\n';
  const ledgerContent = [
    JSON.stringify({ seq: 1, kind: 'promise', signedBy: 'human-owner', text: 'Signed commitment invariant.' }),
    JSON.stringify({ seq: 2, kind: 'fact', signedBy: 'human-owner', text: 'Verified constraint invariant.' }),
  ].join('\n') + '\n';

  fs.writeFileSync(verbatimPath, verbatimContent, 'utf8');
  fs.writeFileSync(ledgerPath, ledgerContent, 'utf8');
  const verbatimHashBefore = sha256Hex(fs.readFileSync(verbatimPath, 'utf8'));
  const ledgerHashBefore = sha256Hex(fs.readFileSync(ledgerPath, 'utf8'));

  const vault = openGeneVault({
    dataDir: runDir,
    corpusCompatEpoch: 1,
    ticketSecret: DRILL_TICKET_SECRET,
  });
  const g1 = mutateGenome(DEFAULT_ECHO_GENOME, rng, 0.12);
  const g2 = mutateGenome(g1, rng, 0.12);

  promoteValidCandidate(vault, g1, 'gen-1');
  promoteValidCandidate(vault, g2, 'gen-2');

  const transitionsBefore = vault.getTransitions().length;
  const versionFilesBefore = fs.readdirSync(vault.versionsDir).filter((f) => f.endsWith('.json') && !f.includes('.tmp.')).length;

  let mixedReads = 0;
  let durationMs = 0;
  let recoveredVersionId = null;
  let verifiedOk = false;

  const tStart = performance.now();

  if (scenario === 'half_written_temp_file') {
    fs.writeFileSync(path.join(vault.vaultDir, `${ACTIVE_POINTER_FILENAME}.tmp.99999.half`), '{"schemaVersion":1,"activeVer', 'utf8');
    fs.writeFileSync(path.join(vault.versionsDir, 'gen-99.json.tmp.99999.half'), '{"versionId":"gen-99",', 'utf8');

    const epoch = vault.getActiveSnapshot().activationEpoch;
    const rb = vault.rollback({ expectedActiveEpoch: epoch, reason: 'drill_half_written_temp_file', actor: 'drill' });
    const cleaned = vault.cleanupStaleTempFiles();
    durationMs = performance.now() - tStart;

    recoveredVersionId = rb.activeVersionId;
    const reopened = openGeneVault({ dataDir: runDir, corpusCompatEpoch: 1, ticketSecret: DRILL_TICKET_SECRET });
    const audit = reopened.auditVault();
    verifiedOk = rb.ok && rb.activeVersionId === 'gen-1' && cleaned.removed >= 2 && audit.ok;
  } else if (scenario === 'corrupted_active_pointer') {
    fs.writeFileSync(vault.pointerPath, '{"schemaVersion":1,"activeVersionId":"gen-2","activeSha256":', 'utf8');

    const rec = vault.recoverActivePointer({ reason: 'drill_corrupted_pointer' });
    durationMs = performance.now() - tStart;

    recoveredVersionId = rec.activeVersionId;
    const reopened = openGeneVault({ dataDir: runDir, corpusCompatEpoch: 1, ticketSecret: DRILL_TICKET_SECRET });
    const audit = reopened.auditVault();
    verifiedOk = rec.ok && rec.recovered === true && audit.ok && audit.activeVersionId === rec.activeVersionId;
  } else if (scenario === 'tampered_version_sha256') {
    const gen2Path = path.join(vault.versionsDir, 'gen-2.json');
    const tampered = JSON.parse(fs.readFileSync(gen2Path, 'utf8'));
    tampered.genomeParams.rrfK = tampered.genomeParams.rrfK === 99 ? 21 : 99;
    fs.writeFileSync(gen2Path, JSON.stringify(tampered, null, 2), 'utf8');

    const rec = vault.recoverActivePointer({ reason: 'drill_tampered_sha256' });
    durationMs = performance.now() - tStart;

    recoveredVersionId = rec.activeVersionId;
    const reopened = openGeneVault({ dataDir: runDir, corpusCompatEpoch: 1, ticketSecret: DRILL_TICKET_SECRET });
    const audit = reopened.auditVault();
    verifiedOk = rec.ok
      && rec.recovered === true
      && rec.failureReason === 'VERSION_CHECKSUM_MISMATCH'
      && rec.activeVersionId === 'gen-1'
      && audit.ok;
  } else if (scenario === 'incompatible_corpus_epoch') {
    const badVerId = 'gen-bad-epoch';
    const createdAt = new Date().toISOString();
    const draft = {
      schemaVersion: GENE_VAULT_SCHEMA_VERSION,
      versionId: badVerId,
      parentId: 'gen-2',
      initialStatus: 'active',
      status: 'active',
      genomeParams: g2,
      geometryFrameId: 'frame-epoch-99',
      frameContentHash: defaultFrameContentHash('frame-epoch-99'),
      modelKey: 'onnx/qwen3-embed-drill-v1',
      corpusCompatEpoch: 99,
      indexEpoch: 1,
      judgeFingerprint: null,
      splitFingerprints: null,
      seed: 0,
      releaseTicketId: null,
      approvalRecord: null,
      createdAt,
    };
    const digest = computeVersionRecordSha256(draft);
    const badRecord = { ...draft, contentSha256: digest, sha256: digest };
    fs.writeFileSync(path.join(vault.versionsDir, `${badVerId}.json`), JSON.stringify(badRecord, null, 2), 'utf8');

    const badPtrBase = {
      schemaVersion: GENE_VAULT_SCHEMA_VERSION,
      activeVersionId: badVerId,
      activationEpoch: 10,
      activeSha256: badRecord.sha256,
      contentSha256: badRecord.sha256,
      corpusCompatEpoch: 99,
      indexEpoch: 1,
      geometryFrameId: badRecord.geometryFrameId,
      frameContentHash: badRecord.frameContentHash,
      modelKey: badRecord.modelKey,
      previousActiveVersionId: 'gen-2',
      updatedAt: createdAt,
    };
    const badPtr = { ...badPtrBase, pointerSha256: computePointerSha256(badPtrBase) };
    fs.writeFileSync(vault.pointerPath, JSON.stringify(badPtr, null, 2), 'utf8');

    const rec = vault.recoverActivePointer({ reason: 'drill_incompatible_epoch' });
    durationMs = performance.now() - tStart;

    recoveredVersionId = rec.activeVersionId;
    const reopened = openGeneVault({ dataDir: runDir, corpusCompatEpoch: 1, ticketSecret: DRILL_TICKET_SECRET });
    const audit = reopened.auditVault();
    verifiedOk = rec.ok
      && rec.recovered === true
      && rec.failureReason === 'POINTER_INCOMPATIBLE_EPOCH'
      && rec.activeVersionId !== badVerId
      && audit.ok;
  } else if (scenario === 'concurrent_read_race') {
    const preSnapshots = Array.from({ length: 8 }, (_, idx) => vault.acquireReadSnapshot(`session-pre-${idx}`));
    const preExpectedSha = preSnapshots[0].genomeSha256;

    const readerTasks = preSnapshots.map(async (snap) => {
      for (let step = 0; step < 5; step += 1) {
        await Promise.resolve();
        const observedSha = computeGenomeSha256(snap.genomeParams);
        if (snap.versionId !== 'gen-2' || observedSha !== snap.genomeSha256 || observedSha !== preExpectedSha) {
          mixedReads += 1;
        }
      }
      snap.release();
    });

    const epoch = vault.getActiveSnapshot().activationEpoch;
    const rb = vault.rollback({ expectedActiveEpoch: epoch, reason: 'drill_concurrent_race', actor: 'drill' });

    const postSnapshots = Array.from({ length: 8 }, (_, idx) => vault.acquireReadSnapshot(`session-post-${idx}`));
    const postExpectedSha = postSnapshots[0].genomeSha256;
    const postTasks = postSnapshots.map(async (snap) => {
      for (let step = 0; step < 5; step += 1) {
        await Promise.resolve();
        const observedSha = computeGenomeSha256(snap.genomeParams);
        if (snap.versionId !== 'gen-1' || observedSha !== snap.genomeSha256 || observedSha !== postExpectedSha) {
          mixedReads += 1;
        }
      }
      snap.release();
    });

    await Promise.all([...readerTasks, ...postTasks]);
    durationMs = performance.now() - tStart;

    recoveredVersionId = rb.activeVersionId;
    const activeReadersLeft = Object.keys(vault.getActiveReaderCounts()).length;
    verifiedOk = rb.ok && rb.activeVersionId === 'gen-1' && mixedReads === 0 && activeReadersLeft === 0;
  } else if (scenario === 'stale_lock_takeover_fence') {
    // P0-05: Simulate Writer B taking over stale lock before Writer A swaps pointer -> Writer A aborts WRITER_LOCK_LOST
    const g3 = mutateGenome(g2, rng, 0.1);
    const { ticket, approval } = registerAndSignCandidate(vault, g3, 'gen-3');
    const epoch = vault.getActiveSnapshot().activationEpoch;

    const fencedOut = vault.promote({
      versionId: 'gen-3',
      releaseTicket: ticket,
      approvalRecord: approval,
      expectedActiveEpoch: epoch,
      ticketSecret: DRILL_TICKET_SECRET,
      onBeforePointerSwap: () => {
        // Simulate another writer taking over expired lock with a different leaseToken
        fs.writeFileSync(vault.lockPath, JSON.stringify({
          pid: process.pid + 1,
          leaseToken: 'stolen-lease-token-by-writer-b',
          acquiredAt: Date.now(),
          expiresAt: Date.now() + 60000,
        }) + '\n', 'utf8');
      },
    });
    // Release simulated Writer B lock and verify vault pointer stayed at gen-2 & ticket cannot be replayed
    try { fs.unlinkSync(vault.lockPath); } catch {}
    const replayAttempt = vault.promote({
      versionId: 'gen-3',
      releaseTicket: ticket,
      approvalRecord: approval,
      expectedActiveEpoch: epoch,
      ticketSecret: DRILL_TICKET_SECRET,
    });
    durationMs = performance.now() - tStart;

    recoveredVersionId = vault.getActiveSnapshot().versionId;
    verifiedOk = fencedOut.ok === false
      && fencedOut.reason === 'WRITER_LOCK_LOST'
      && replayAttempt.ok === false
      && replayAttempt.reason === 'RELEASE_TICKET_ALREADY_CONSUMED'
      && recoveredVersionId === 'gen-2'
      && vault.auditVault().ok;
  } else if (scenario === 'trailing_partial_journal_before_prepare') {
    // P0-06: Inject partial non-newline-terminated corrupt tail in journal right before PREPARE + crash after swap
    fs.appendFileSync(vault.transitionsPath, '{"eventSeq":999,"partial":"corrupt_tail_no_nl', 'utf8');
    const g3 = mutateGenome(g2, rng, 0.1);
    const { ticket, approval } = registerAndSignCandidate(vault, g3, 'gen-3');
    const epoch = vault.getActiveSnapshot().activationEpoch;

    let crashed = false;
    try {
      vault.promote({
        versionId: 'gen-3',
        releaseTicket: ticket,
        approvalRecord: approval,
        expectedActiveEpoch: epoch,
        ticketSecret: DRILL_TICKET_SECRET,
        simulateCrashAfterPointerSwap: true,
      });
    } catch (err) {
      crashed = err && err.code === 'SIMULATED_CRASH_AFTER_SWAP';
    }

    const reopened = openGeneVault({ dataDir: runDir, corpusCompatEpoch: 1, ticketSecret: DRILL_TICKET_SECRET });
    const replayOut = reopened.promote({
      versionId: 'gen-3',
      releaseTicket: ticket,
      approvalRecord: approval,
      expectedActiveEpoch: reopened.getActiveSnapshot().activationEpoch,
      ticketSecret: DRILL_TICKET_SECRET,
    });
    durationMs = performance.now() - tStart;

    recoveredVersionId = reopened.getActiveSnapshot().versionId;
    verifiedOk = crashed
      && recoveredVersionId === 'gen-3'
      && reopened.getConsumedReleaseTickets().includes(ticket.releaseTicketId)
      && replayOut.ok === false
      && replayOut.reason === 'RELEASE_TICKET_ALREADY_CONSUMED'
      && reopened.auditVault().ok;
  } else if (scenario === 'rollback_revoke_crash_recovery') {
    // P0-07: Crash right after rollback pointer swap -> recovery must preserve revokeCurrent on gen-2
    const epoch = vault.getActiveSnapshot().activationEpoch;
    let crashed = false;
    try {
      vault.rollback({
        targetVersionId: 'gen-1',
        expectedActiveEpoch: epoch,
        revokeCurrent: true,
        reason: 'drill_rollback_crash_revoke',
        simulateCrashAfterPointerSwap: true,
      });
    } catch (err) {
      crashed = err && err.code === 'SIMULATED_CRASH_AFTER_SWAP';
    }

    const reopened = openGeneVault({ dataDir: runDir, corpusCompatEpoch: 1, ticketSecret: DRILL_TICKET_SECRET });
    const audit = reopened.auditVault();
    const gen2Status = reopened.getVersion('gen-2')?.status;
    // Attempting to roll back to revoked gen-2 MUST be rejected
    const revRb = reopened.rollback({
      targetVersionId: 'gen-2',
      expectedActiveEpoch: reopened.getActiveSnapshot().activationEpoch,
      reason: 'must_reject_revoked',
    });
    durationMs = performance.now() - tStart;

    recoveredVersionId = reopened.getActiveSnapshot().versionId;
    verifiedOk = crashed
      && audit.ok
      && audit.activeVersionCount === 1
      && recoveredVersionId === 'gen-1'
      && gen2Status === 'revoked'
      && revRb.ok === false
      && revRb.reason === 'ROLLBACK_TARGET_REVOKED';
  } else if (scenario === 'frame_hash_non_mixing') {
    // P0-08/A5: Same geometryFrameId with mutated frameContentHash in pointer triggers auto-recovery; held snapshot stays consistent
    const heldSnap = vault.acquireReadSnapshot('frame-reader');
    const heldFrameHash = heldSnap.frameContentHash;

    const ptr = JSON.parse(fs.readFileSync(vault.pointerPath, 'utf8'));
    ptr.frameContentHash = sha256Hex('mutated-frame-content-for-same-id');
    ptr.pointerSha256 = computePointerSha256(ptr);
    fs.writeFileSync(vault.pointerPath, JSON.stringify(ptr, null, 2), 'utf8');

    const rec = vault.recoverActivePointer({ reason: 'drill_frame_hash_mismatch' });
    durationMs = performance.now() - tStart;

    if (heldSnap.frameContentHash !== heldFrameHash || heldSnap.versionId !== 'gen-2') {
      mixedReads += 1;
    }
    heldSnap.release();

    recoveredVersionId = rec.activeVersionId;
    verifiedOk = rec.ok
      && rec.recovered === true
      && rec.failureReason === 'FRAME_CONTENT_HASH_MISMATCH'
      && rec.activeVersionId === 'gen-1'
      && mixedReads === 0
      && vault.auditVault().ok;
  }

  const transitionsAfter = vault.getTransitions().length;
  const versionFilesAfter = fs.readdirSync(vault.versionsDir).filter((f) => f.endsWith('.json') && !f.includes('.tmp.')).length;
  const appendOnlyPreserved = transitionsAfter > transitionsBefore && versionFilesAfter >= versionFilesBefore;

  const verbatimHashAfter = sha256Hex(fs.readFileSync(verbatimPath, 'utf8'));
  const ledgerHashAfter = sha256Hex(fs.readFileSync(ledgerPath, 'utf8'));
  const protectedVerbatimLost = verbatimHashBefore === verbatimHashAfter ? 0 : 1;
  const signedLedgerLost = ledgerHashBefore === ledgerHashAfter ? 0 : 1;

  const withinSla = durationMs <= MAX_ALLOWED_ROLLBACK_MS;
  const passed = Boolean(
    verifiedOk
    && appendOnlyPreserved
    && protectedVerbatimLost === 0
    && signedLedgerLost === 0
    && mixedReads === 0
    && withinSla
  );

  fs.rmSync(runDir, { recursive: true, force: true });

  return {
    runIndex,
    scenario,
    passed,
    durationMs: round3(durationMs),
    withinSla,
    recoveredVersionId,
    appendOnlyPreserved,
    mixedReads,
    protectedVerbatimLost,
    signedLedgerLost,
  };
}

export async function runRollbackDrill({ runs = 100, seed = 42 } = {}) {
  const totalRuns = Math.max(1, Math.trunc(Number(runs) || 100));
  const rng = createSeededRng(seed);
  const sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-rsi-rollback-drill-'));

  const durations = [];
  const scenarioStats = {};
  for (const s of FAULT_SCENARIOS) {
    scenarioStats[s] = { total: 0, passed: 0, maxDurationMs: 0 };
  }

  let passedRuns = 0;
  let totalMixedReads = 0;
  let totalProtectedVerbatimLost = 0;
  let totalSignedLedgerLost = 0;
  let appendOnlyViolations = 0;
  const failures = [];

  try {
    for (let i = 0; i < totalRuns; i += 1) {
      const scenario = FAULT_SCENARIOS[i % FAULT_SCENARIOS.length];
      const res = await runSingleDrill({ runIndex: i + 1, scenario, rng, sandboxRoot });

      durations.push(res.durationMs);
      scenarioStats[scenario].total += 1;
      if (res.durationMs > scenarioStats[scenario].maxDurationMs) {
        scenarioStats[scenario].maxDurationMs = res.durationMs;
      }

      if (res.passed) {
        passedRuns += 1;
        scenarioStats[scenario].passed += 1;
      } else {
        failures.push(res);
      }

      totalMixedReads += res.mixedReads;
      totalProtectedVerbatimLost += res.protectedVerbatimLost;
      totalSignedLedgerLost += res.signedLedgerLost;
      if (!res.appendOnlyPreserved) appendOnlyViolations += 1;
    }
  } finally {
    fs.rmSync(sandboxRoot, { recursive: true, force: true });
  }

  const maxDurationMs = durations.length ? round3(Math.max(...durations)) : 0;
  const ok = passedRuns === totalRuns
    && maxDurationMs <= MAX_ALLOWED_ROLLBACK_MS
    && totalMixedReads === 0
    && totalProtectedVerbatimLost === 0
    && totalSignedLedgerLost === 0
    && appendOnlyViolations === 0;

  return {
    schema: ROLLBACK_DRILL_SCHEMA,
    ok,
    seed: rng.seed,
    totalRuns,
    passedRuns,
    failedRuns: totalRuns - passedRuns,
    maxAllowedMs: MAX_ALLOWED_ROLLBACK_MS,
    latencyMs: {
      min: durations.length ? round3(Math.min(...durations)) : 0,
      p50: round3(percentile(durations, 50)),
      p95: round3(percentile(durations, 95)),
      max: maxDurationMs,
    },
    invariants: {
      mixedReads: totalMixedReads,
      protectedVerbatimLost: totalProtectedVerbatimLost,
      signedLedgerLost: totalSignedLedgerLost,
      appendOnlyViolations,
    },
    scenarioStats,
    failures: failures.slice(0, 10),
  };
}

export async function rollbackDrillCli(args, { stdout = process.stdout } = {}) {
  try {
    if (args.includes('--help')) {
      stdout.write(JSON.stringify({
        usage: 'node tools/echo-rsi-rollback-drill.mjs [--runs=100] [--seed=42] [--out=<file>]',
      }) + '\n');
      return 0;
    }

    let runs = 100;
    let seed = 42;
    let outPath = null;

    for (let i = 0; i < args.length; i += 1) {
      const m = /^--([a-z0-9-]+)(?:=(.*))?$/.exec(args[i]);
      if (!m) throw new Error(`Invalid argument: ${args[i]}`);
      const key = m[1];
      const val = m[2] ?? args[++i];
      if (!val || val.startsWith('--')) throw new Error(`Missing value for --${key}`);
      if (key === 'runs') runs = Number(val);
      else if (key === 'seed') seed = Number(val);
      else if (key === 'out') outPath = val;
      else throw new Error(`Unknown option --${key}`);
    }

    const report = await runRollbackDrill({ runs, seed });
    const jsonText = JSON.stringify(report, null, 2) + '\n';
    if (outPath) {
      fs.mkdirSync(path.dirname(path.resolve(outPath)), { recursive: true });
      fs.writeFileSync(path.resolve(outPath), jsonText, 'utf8');
    }
    stdout.write(jsonText);
    return report.ok ? 0 : 1;
  } catch (err) {
    stdout.write(JSON.stringify({ schema: ROLLBACK_DRILL_SCHEMA, ok: false, error: err.message }) + '\n');
    return 2;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  rollbackDrillCli(process.argv.slice(2)).then((code) => { process.exitCode = code; });
}
