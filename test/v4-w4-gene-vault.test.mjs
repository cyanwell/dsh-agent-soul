import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  DEFAULT_ECHO_GENOME,
  GENOME_FILENAME,
  createSeededRng,
  mutateGenome,
  validateAndClampGenome,
} from '../src/db/echo-evolution.mjs';
import {
  openGeneVault,
  computeGenomeSha256,
  defaultFrameContentHash,
  MIN_VERIFIED_COMPATIBLE_VERSIONS,
} from '../src/memory/echo-gene-vault.mjs';
import { issueReleaseTicket } from '../tools/echo-rsi-merge-gate.mjs';
import { runRollbackDrill } from '../tools/echo-rsi-rollback-drill.mjs';

const TEST_SECRET = 'test-vault-hmac-secret-0123456789abcdef0123456789';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeApproval(genome, approver = 'maintainer-1') {
  return {
    approver,
    approved: true,
    approvedAt: '2026-12-13T01:00:00Z',
    genomeSha256: computeGenomeSha256(genome),
    scope: 'production-test',
  };
}

function validProvenance(modelKey = 'onnx/qwen3-embed-v1') {
  return {
    embedderMode: 'onnx',
    fixtureType: 'external_verified',
    modelKey,
    embedderModelId: modelKey,
  };
}

function signTicketForRecord(record, { approver, corpusCompatEpoch = 1, secret = TEST_SECRET, extra = {} } = {}) {
  return issueReleaseTicket({
    versionId: record.versionId,
    candidateGenome: record.genomeParams,
    candidateSha256: record.sha256,
    corpusCompatEpoch,
    frameId: record.geometryFrameId,
    frameContentHash: record.frameContentHash,
    modelKey: record.modelKey || 'onnx/qwen3-embed-v1',
    provenance: validProvenance(record.modelKey || 'onnx/qwen3-embed-v1'),
    approver,
    ticketSecret: secret,
    ...extra,
  });
}

test('GeneVault imports legacy echo-genome.json as gen-0 without modifying legacy file', () => {
  const tmp = makeTmpDir('w4-vault-legacy-');
  try {
    const legacyGenome = validateAndClampGenome({ ...DEFAULT_ECHO_GENOME, rrfK: 72 });
    const legacyPath = path.join(tmp, GENOME_FILENAME);
    const legacyPayload = JSON.stringify({
      schemaVersion: 1,
      activeGeneration: 3,
      updatedAt: '2026-12-10T00:00:00Z',
      genome: legacyGenome,
      history: [],
    }, null, 2);
    fs.writeFileSync(legacyPath, legacyPayload, 'utf8');

    const vault = openGeneVault({ dataDir: tmp, corpusCompatEpoch: 1, ticketSecret: TEST_SECRET });
    const snap = vault.getActiveSnapshot();
    assert.equal(snap.versionId, 'gen-0');
    assert.equal(snap.genomeParams.rrfK, 72);
    assert.equal(fs.readFileSync(legacyPath, 'utf8'), legacyPayload);
    assert.equal(vault.auditVault().ok, true);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('P0-01: GeneVault enforces append-only history, retains >= 2 verified versions, and hard-blocks rollback to candidate or failed versions', () => {
  const tmp = makeTmpDir('w4-vault-append-');
  try {
    const rng = createSeededRng(7);
    const vault = openGeneVault({ dataDir: tmp, corpusCompatEpoch: 1, ticketSecret: TEST_SECRET });
    const g1 = mutateGenome(DEFAULT_ECHO_GENOME, rng, 0.15);
    const g2 = mutateGenome(g1, rng, 0.15);

    for (const [id, genome] of [['gen-1', g1], ['gen-2', g2]]) {
      const approval = makeApproval(genome);
      const reg = vault.registerCandidate({
        versionId: id,
        genomeParams: genome,
        modelKey: 'onnx/qwen3-embed-v1',
        provenance: validProvenance(),
        approvalRecord: approval,
      });
      assert.equal(reg.ok, true);
      const ticket = signTicketForRecord(reg.version, { approver: approval.approver });
      const promo = vault.promote({
        versionId: id,
        releaseTicket: ticket,
        approvalRecord: approval,
        expectedActiveEpoch: vault.getActiveSnapshot().activationEpoch,
      });
      assert.equal(promo.ok, true);
    }

    // Register a never-promoted candidate AND a failed version
    const gCand = mutateGenome(g2, rng, 0.12);
    assert.equal(vault.registerCandidate({ versionId: 'gen-cand-unapproved', status: 'candidate', genomeParams: gCand, provenance: validProvenance() }).ok, true);
    assert.equal(vault.registerCandidate({ versionId: 'gen-failed-ver', status: 'failed', genomeParams: mutateGenome(g2, rng, 0.12), provenance: validProvenance() }).ok, true);

    const epochNow = vault.getActiveSnapshot().activationEpoch;
    // P0-01: Rolling back to candidate or failed MUST be rejected!
    const rbCand = vault.rollback({ targetVersionId: 'gen-cand-unapproved', expectedActiveEpoch: epochNow });
    assert.equal(rbCand.ok, false);
    assert.equal(rbCand.reason, 'ROLLBACK_TARGET_UNAPPROVED');

    const rbFailed = vault.rollback({ targetVersionId: 'gen-failed-ver', expectedActiveEpoch: epochNow });
    assert.equal(rbFailed.ok, false);
    assert.equal(rbFailed.reason, 'ROLLBACK_TARGET_UNAPPROVED');

    const transitionsBefore = vault.getTransitions().length;
    const versionsBefore = vault.listVersions().length;

    const rb = vault.rollback({ expectedActiveEpoch: epochNow, reason: 'incident_test', actor: 'maintainer-1' });
    assert.equal(rb.ok, true);
    assert.equal(rb.rolledBackFrom, 'gen-2');
    assert.equal(rb.activeVersionId, 'gen-1');

    // Append-only: transition log grows (never truncated) and gen-2 file still exists as revoked
    assert.ok(vault.getTransitions().length > transitionsBefore);
    assert.equal(vault.listVersions().length, versionsBefore);
    assert.equal(vault.getVersion('gen-2').status, 'revoked');
    assert.ok(vault.listVerifiedCompatibleVersions().length >= MIN_VERIFIED_COMPATIBLE_VERSIONS);
    assert.equal(vault.auditVault().transitionChainValid, true);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('P0-02 & P0-03: Fail-closed ticket verification, full candidate/frame/approver/expiry binding, anti-replay, and synthetic rejection', () => {
  const tmp = makeTmpDir('w4-vault-guards-');
  try {
    const rng = createSeededRng(99);
    const g1 = mutateGenome(DEFAULT_ECHO_GENOME, rng, 0.15);

    // 0. Vault WITHOUT secret or verifier MUST FAIL CLOSED on promote()!
    const unsignedVault = openGeneVault({ dataDir: path.join(tmp, 'no-secret'), corpusCompatEpoch: 2 });
    const regNoSec = unsignedVault.registerCandidate({
      versionId: 'gen-1',
      genomeParams: g1,
      modelKey: 'onnx/qwen3-embed-v1',
      provenance: validProvenance(),
    });
    const appNoSec = makeApproval(regNoSec.version.genomeParams);
    const signedTk = signTicketForRecord(regNoSec.version, { approver: appNoSec.approver, corpusCompatEpoch: 2 });
    const failClosed = unsignedVault.promote({
      versionId: 'gen-1',
      releaseTicket: signedTk,
      approvalRecord: appNoSec,
      expectedActiveEpoch: 1,
    });
    assert.equal(failClosed.ok, false);
    assert.equal(failClosed.reason, 'TICKET_VERIFIER_REQUIRED');

    const vault = openGeneVault({ dataDir: path.join(tmp, 'with-secret'), corpusCompatEpoch: 2, ticketSecret: TEST_SECRET });

    // 1. Synthetic embedder / fixture / known Wave 1 synthetic query fingerprint rejected
    const synReg = vault.registerCandidate({
      versionId: 'gen-syn',
      genomeParams: g1,
      provenance: { embedderMode: 'synthetic', fixtureType: 'external_verified', modelKey: 'onnx/qwen3-embed-v1' },
    });
    assert.equal(synReg.ok, false);
    assert.equal(synReg.reason, 'SYNTHETIC_NOT_ELIGIBLE');

    const synWave1Fp = vault.registerCandidate({
      versionId: 'gen-syn-w1',
      genomeParams: g1,
      provenance: {
        ...validProvenance(),
        querySetSha256: 'd9d8a762ced1f62ed1ce9f84ca27b079006763896bef0993c1e43f9af2cb18a7',
      },
    });
    assert.equal(synWave1Fp.ok, false);
    assert.equal(synWave1Fp.reason, 'SYNTHETIC_NOT_ELIGIBLE');

    // Register candidate A (frameA, Alice) and candidate B (same genome, frameB, Bob)
    const regA = vault.registerCandidate({
      versionId: 'gen-cand-a',
      genomeParams: g1,
      geometryFrameId: 'frame-A',
      frameContentHash: defaultFrameContentHash('frame-A'),
      modelKey: 'onnx/qwen3-embed-v1',
      provenance: validProvenance(),
    });
    const regB = vault.registerCandidate({
      versionId: 'gen-cand-b',
      genomeParams: g1,
      geometryFrameId: 'frame-B',
      frameContentHash: defaultFrameContentHash('frame-B'),
      modelKey: 'onnx/qwen3-embed-v1',
      provenance: validProvenance(),
    });
    assert.equal(regA.ok, true);
    assert.equal(regB.ok, true);

    const approvalAlice = makeApproval(regA.version.genomeParams, 'Alice');
    const approvalBob = makeApproval(regB.version.genomeParams, 'Bob');
    const ticketAliceA = signTicketForRecord(regA.version, { approver: 'Alice', corpusCompatEpoch: 2 });

    // P0-02: Ticket signed for (gen-cand-a, frame-A, Alice) MUST fail on (gen-cand-b, frame-B, Bob) even with same genome!
    const crossCand = vault.promote({
      versionId: 'gen-cand-b',
      releaseTicket: ticketAliceA,
      approvalRecord: approvalBob,
      expectedActiveEpoch: 1,
    });
    assert.equal(crossCand.ok, false);
    assert.equal(crossCand.reason, 'RELEASE_TICKET_VERSION_MISMATCH');

    // Ticket signed for Alice MUST fail when approvalRecord is Bob
    const wrongApprover = vault.promote({
      versionId: 'gen-cand-a',
      releaseTicket: ticketAliceA,
      approvalRecord: approvalBob,
      expectedActiveEpoch: 1,
    });
    assert.equal(wrongApprover.ok, false);
    assert.equal(wrongApprover.reason, 'RELEASE_TICKET_APPROVER_MISMATCH');

    // Expired ticket MUST fail
    const expiredTicket = signTicketForRecord(regA.version, {
      approver: 'Alice',
      corpusCompatEpoch: 2,
      extra: {
        issuedAt: '2020-01-01T00:00:00Z',
        expiresAt: '2020-01-02T00:00:00Z',
      },
    });
    const expiredRes = vault.promote({
      versionId: 'gen-cand-a',
      releaseTicket: expiredTicket,
      approvalRecord: approvalAlice,
      expectedActiveEpoch: 1,
    });
    assert.equal(expiredRes.ok, false);
    assert.equal(expiredRes.reason, 'RELEASE_TICKET_EXPIRED');

    // Valid promote succeeds once
    const firstPromote = vault.promote({
      versionId: 'gen-cand-a',
      releaseTicket: ticketAliceA,
      approvalRecord: approvalAlice,
      expectedActiveEpoch: 1,
    });
    assert.equal(firstPromote.ok, true);

    // Roll back and attempt to replay the exact same ticket
    vault.rollback({ expectedActiveEpoch: 2, revokeCurrent: false, reason: 'test_replay' });
    const replay = vault.promote({
      versionId: 'gen-cand-a',
      releaseTicket: ticketAliceA,
      approvalRecord: approvalAlice,
      expectedActiveEpoch: 3,
    });
    assert.equal(replay.ok, false);
    assert.equal(replay.reason, 'RELEASE_TICKET_ALREADY_CONSUMED');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('GeneVault session read snapshot isolation guarantees zero mixed reads and passes >= 27 fault-injection rollback runs covering all 9 scenarios', async () => {
  const drillReport = await runRollbackDrill({ runs: 27, seed: 2026 });
  assert.equal(drillReport.ok, true);
  assert.equal(drillReport.passedRuns, 27);
  assert.equal(drillReport.failedRuns, 0);
  assert.equal(drillReport.invariants.mixedReads, 0);
  assert.equal(drillReport.invariants.protectedVerbatimLost, 0);
  assert.equal(drillReport.invariants.signedLedgerLost, 0);
  assert.equal(drillReport.invariants.appendOnlyViolations, 0);
  assert.ok(drillReport.latencyMs.max <= 60_000);
});
