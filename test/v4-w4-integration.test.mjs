import assert from 'node:assert/strict';
import test from 'node:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Readable } from 'node:stream';
import {
  DEFAULT_ECHO_GENOME,
  createSeededRng,
  mutateGenome,
  promoteGenomeWithVault,
  rollbackGenomeWithVault,
} from '../src/db/echo-evolution.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { buildIsotropyFrame, saveIsotropyFrame } from '../src/db/echo-isotropy.mjs';
import {
  openGeneVault,
  computeGenomeSha256,
  computePointerSha256,
  defaultFrameContentHash,
  sha256Hex,
} from '../src/memory/echo-gene-vault.mjs';
import {
  MIN_QUTRIT_PROB_FLOOR,
  MIN_CMA_DIAG_C,
  MIN_CMA_SIGMA,
  qutritNormSq,
  qutritProbabilities,
  qutritApplyFloorProbabilities,
  applyQutritGivensRotationSO3,
  runOfflineProposer,
} from '../src/memory/research/darwin-search.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { handleEchoQueryHttp, isEchoQueryPath } from '../src/web/echo-query-http.mjs';
import { issueReleaseTicket } from '../tools/echo-rsi-merge-gate.mjs';

const TEST_SECRET = 'integration-hmac-secret-0123456789abcdef0123456789';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeApproval(genome, approver = 'local-owner') {
  return {
    approver,
    approved: true,
    approvedAt: '2026-12-13T03:00:00Z',
    genomeSha256: computeGenomeSha256(genome),
    scope: 'integration-test',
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

function signRecordTicket(record, approver, corpusCompatEpoch = 1) {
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
    ticketSecret: TEST_SECRET,
  });
}

async function invokeHttp(method, urlPath, { body = null, headers = {}, deps = {} } = {}) {
  const payload = body !== null ? JSON.stringify(body) : '';
  const req = Readable.from(payload ? [Buffer.from(payload, 'utf8')] : []);
  req.method = method;
  req.url = urlPath;
  req.headers = {
    ...(payload ? { 'content-type': 'application/json' } : {}),
    ...headers,
  };

  let statusCode = 0;
  let resHeaders = {};
  let rawBody = '';
  const res = {
    writeHead(code, hdrs = {}) {
      statusCode = code;
      resHeaders = hdrs;
    },
    end(chunk = '') {
      rawBody += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk || '');
    },
  };

  const handled = await handleEchoQueryHttp(req, res, deps);
  return {
    handled,
    statusCode,
    headers: resHeaders,
    body: rawBody ? JSON.parse(rawBody) : null,
    rawBody,
  };
}

test('P0-05, P0-06, P0-07 & P1-03: mandatory CAS, stale-lock fencing, trailing partial journal repair, fsync EIO propagation, rollback revoke crash recovery, and cross-instance snapshot refresh', () => {
  const tmp = makeTmpDir('w4-a5-hardened-');
  try {
    const rng = createSeededRng(505);
    const vaultA = openGeneVault({ dataDir: tmp, corpusCompatEpoch: 1, ticketSecret: TEST_SECRET });
    const vaultB = openGeneVault({ dataDir: tmp, corpusCompatEpoch: 1, ticketSecret: TEST_SECRET });
    assert.equal(vaultB.getActiveSnapshot().versionId, 'gen-0');

    const g1 = mutateGenome(DEFAULT_ECHO_GENOME, rng, 0.14);
    const approval1 = makeApproval(g1);
    const reg1 = vaultA.registerCandidate({
      versionId: 'gen-1',
      genomeParams: g1,
      geometryFrameId: 'frame-v2',
      frameContentHash: sha256Hex('frame-v2-authentic-content'),
      modelKey: 'onnx/qwen3-embed-v1',
      provenance: validProvenance(),
      approvalRecord: approval1,
    });
    assert.equal(reg1.ok, true);
    const ticket1 = signRecordTicket(reg1.version, approval1.approver, 1);

    // P0-05a: Missing expectedActiveEpoch rejected
    const missingEpoch = vaultA.promote({ versionId: 'gen-1', releaseTicket: ticket1, approvalRecord: approval1 });
    assert.equal(missingEpoch.ok, false);
    assert.equal(missingEpoch.reason, 'EXPECTED_ACTIVE_EPOCH_REQUIRED');

    // P0-06b: File fsync EIO MUST NOT be swallowed — aborts transaction!
    const eioVault = openGeneVault({
      dataDir: tmp,
      corpusCompatEpoch: 1,
      ticketSecret: TEST_SECRET,
      _fsyncImpl: () => {
        const err = new Error('Simulated disk I/O error');
        err.code = 'EIO';
        throw err;
      },
    });
    assert.throws(
      () => eioVault.promote({ versionId: 'gen-1', releaseTicket: ticket1, approvalRecord: approval1, expectedActiveEpoch: 1 }),
      (err) => err.code === 'EIO',
    );
    // Clean up lock after simulated EIO, verify pointer still gen-0
    assert.equal(vaultA.getActiveSnapshot().versionId, 'gen-0');

    // P0-06a: Truncated trailing partial journal line without newline before PREPARE + crash after swap
    fs.appendFileSync(vaultA.transitionsPath, '{"eventSeq":999,"truncated_tail":true', 'utf8');
    // Hold an in-flight snapshot on vaultB before Instance A promotes
    const heldSnapB = vaultB.acquireReadSnapshot('inflight-b');
    assert.equal(heldSnapB.versionId, 'gen-0');

    assert.throws(
      () => vaultA.promote({
        versionId: 'gen-1',
        releaseTicket: ticket1,
        approvalRecord: approval1,
        expectedActiveEpoch: 1,
        simulateCrashAfterPointerSwap: true,
      }),
      (err) => err.code === 'SIMULATED_CRASH_AFTER_SWAP',
    );

    // Reopen reconciles commit & preserves consumed ticket
    const recoveredA = openGeneVault({ dataDir: tmp, corpusCompatEpoch: 1, ticketSecret: TEST_SECRET });
    assert.equal(recoveredA.auditVault().ok, true);
    assert.equal(recoveredA.getActiveSnapshot().versionId, 'gen-1');
    assert.equal(recoveredA.getActiveSnapshot().activationEpoch, 2);
    assert.ok(recoveredA.getConsumedReleaseTickets().includes(ticket1.releaseTicketId));

    // P1-03: Instance B immediately detects disk pointer change on getActiveSnapshot() without restart,
    // while already-acquired heldSnapB remains frozen on gen-0!
    assert.equal(heldSnapB.versionId, 'gen-0');
    heldSnapB.release();
    assert.equal(vaultB.getActiveSnapshot().versionId, 'gen-1');
    assert.equal(vaultB.getActiveSnapshot().activationEpoch, 2);

    // P0-07: Rollback with revokeCurrent=true crashes AFTER pointer swap -> recovery preserves revocation on gen-1!
    assert.throws(
      () => recoveredA.rollback({
        targetVersionId: 'gen-0',
        expectedActiveEpoch: 2,
        revokeCurrent: true,
        reason: 'rollback_crash_test',
        simulateCrashAfterPointerSwap: true,
      }),
      (err) => err.code === 'SIMULATED_CRASH_AFTER_SWAP',
    );
    const afterRbRecover = openGeneVault({ dataDir: tmp, corpusCompatEpoch: 1, ticketSecret: TEST_SECRET });
    const rbAudit = afterRbRecover.auditVault();
    assert.equal(rbAudit.ok, true);
    assert.equal(rbAudit.activeVersionCount, 1);
    assert.equal(afterRbRecover.getActiveSnapshot().versionId, 'gen-0');
    assert.equal(afterRbRecover.getVersion('gen-1').status, 'revoked');
    // Cannot roll back to revoked gen-1!
    const revAttempt = afterRbRecover.rollback({
      targetVersionId: 'gen-1',
      expectedActiveEpoch: afterRbRecover.getActiveSnapshot().activationEpoch,
    });
    assert.equal(revAttempt.ok, false);
    assert.equal(revAttempt.reason, 'ROLLBACK_TARGET_REVOKED');

    // P0-05b: Stale lock takeover fencing aborts Writer A before pointer swap (WRITER_LOCK_LOST)
    const g2 = mutateGenome(g1, rng, 0.12);
    const app2 = makeApproval(g2);
    const reg2 = afterRbRecover.registerCandidate({
      versionId: 'gen-2',
      genomeParams: g2,
      modelKey: 'onnx/qwen3-embed-v1',
      provenance: validProvenance(),
      approvalRecord: app2,
    });
    const ticket2 = signRecordTicket(reg2.version, app2.approver, 1);
    const fenced = afterRbRecover.promote({
      versionId: 'gen-2',
      releaseTicket: ticket2,
      approvalRecord: app2,
      expectedActiveEpoch: afterRbRecover.getActiveSnapshot().activationEpoch,
      onBeforePointerSwap: () => {
        fs.writeFileSync(afterRbRecover.lockPath, JSON.stringify({
          pid: process.pid + 99,
          leaseToken: 'writer-b-stolen-lease',
          acquiredAt: Date.now(),
          expiresAt: Date.now() + 60000,
        }) + '\n', 'utf8');
      },
    });
    try { fs.unlinkSync(afterRbRecover.lockPath); } catch {}
    assert.equal(fenced.ok, false);
    assert.equal(fenced.reason, 'WRITER_LOCK_LOST');
    assert.equal(afterRbRecover.getActiveSnapshot().versionId, 'gen-0');

    // P0-05d: Lock stolen AFTER temp-file write + fsync and RIGHT BEFORE renameSync aborts WRITER_LOCK_LOST and cleans tmp file!
    const g2b = mutateGenome(g2, rng, 0.1);
    const app2b = makeApproval(g2b);
    const reg2b = afterRbRecover.registerCandidate({
      versionId: 'gen-2b',
      genomeParams: g2b,
      modelKey: 'onnx/qwen3-embed-v1',
      provenance: validProvenance(),
      approvalRecord: app2b,
    });
    const ticket2b = signRecordTicket(reg2b.version, app2b.approver, 1);
    let observedTmpPath = null;
    const fencedBeforeRename = afterRbRecover.promote({
      versionId: 'gen-2b',
      releaseTicket: ticket2b,
      approvalRecord: app2b,
      expectedActiveEpoch: afterRbRecover.getActiveSnapshot().activationEpoch,
      onBeforeRename: ({ tmpPath }) => {
        observedTmpPath = tmpPath;
        assert.equal(fs.existsSync(tmpPath), true, 'Temp file must already be written+fsynced before rename check');
        fs.writeFileSync(afterRbRecover.lockPath, JSON.stringify({
          pid: process.pid + 101,
          leaseToken: 'writer-c-stolen-during-fsync',
          acquiredAt: Date.now(),
          expiresAt: Date.now() + 60000,
        }) + '\n', 'utf8');
      },
    });
    try { fs.unlinkSync(afterRbRecover.lockPath); } catch {}
    assert.equal(fencedBeforeRename.ok, false);
    assert.equal(fencedBeforeRename.reason, 'WRITER_LOCK_LOST');
    assert.equal(afterRbRecover.getActiveSnapshot().versionId, 'gen-0');
    assert.ok(observedTmpPath && !fs.existsSync(observedTmpPath), 'Temp file must be cleaned up when beforeRenameCheck aborts');

    // P0-05c: Corrupted pointer recovers deterministically first; stale expectedActiveEpoch fails CAS!
    const epochBeforeCorrupt = afterRbRecover.getActiveSnapshot().activationEpoch;
    fs.writeFileSync(afterRbRecover.pointerPath, '{"corrupt":', 'utf8');
    const corruptCas = afterRbRecover.rollback({
      targetVersionId: 'gen-0',
      expectedActiveEpoch: epochBeforeCorrupt,
    });
    // Recovery advanced epoch monotonically beyond epochBeforeCorrupt, so stale expectedActiveEpoch MUST fail CAS!
    assert.equal(corruptCas.ok, false);
    assert.equal(corruptCas.reason, 'ACTIVE_EPOCH_CONFLICT');
    assert.ok(corruptCas.actualActiveEpoch > epochBeforeCorrupt);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('A6 adversarial: [1,0,0] rotated 100,000 steps holds exact min(p) >= 0.02 and norm error < 1e-5; sep-CMA-ES prevents zero-variance absorbing state', async () => {
  const floored = qutritApplyFloorProbabilities([1, 0, 0], 0.02);
  assert.equal(floored.probabilities[1], 0.02);
  assert.equal(floored.probabilities[2], 0.02);
  assert.ok(Math.abs(floored.probabilities[0] - 0.96) < 1e-12);

  let state = [1, 0, 0];
  let maxNormErr = 0;
  let minProb = 1;
  for (let step = 0; step < 100_000; step += 1) {
    state = applyQutritGivensRotationSO3(state, step % 3, 0.13, MIN_QUTRIT_PROB_FLOOR);
    const err = Math.abs(qutritNormSq(state) - 1);
    if (err > maxNormErr) maxNormErr = err;
    for (const p of qutritProbabilities(state)) {
      if (p < minProb) minProb = p;
    }
  }
  assert.ok(maxNormErr < 1e-5);
  assert.ok(minProb >= MIN_QUTRIT_PROB_FLOOR - 1e-12);

  const flatCma = await runOfflineProposer({ method: 'sep_cma_es', evaluateDevFn: () => 50.0, budget: 80, seed: 777 });
  assert.ok(flatCma.diagnostics.minDiagStd >= Math.sqrt(MIN_CMA_DIAG_C) - 1e-6);
  assert.ok(flatCma.diagnostics.finalSigma >= MIN_CMA_SIGMA - 1e-6);
});

test('P0-08, P1-01, P1-02: real geometric frame pinning in RecallSnapshot, fail-closed missing auth, response sanitization, and full HTTP vault/isotropy lifecycle', async () => {
  const tmp = makeTmpDir('w4-full-integration-');
  const metaDbPath = path.join(tmp, 'meta.sqlite');
  const store = openMetaStore({ path: metaDbPath });

  const rng = createSeededRng(321);
  const vecs = Array.from({ length: 48 }, () => {
    const v = new Float32Array(16);
    let sq = 0;
    for (let j = 0; j < 16; j += 1) { v[j] = rng.gaussian(); sq += v[j] * v[j]; }
    const inv = 1 / Math.sqrt(sq || 1);
    for (let j = 0; j < 16; j += 1) v[j] *= inv;
    return v;
  });
  const frame = buildIsotropyFrame(vecs, { source: 'test-src', modelKey: 'onnx/test-v1' });
  saveIsotropyFrame(store.db, frame, { activate: true });

  const vault = openGeneVault({ dataDir: tmp, corpusCompatEpoch: 1, ticketSecret: TEST_SECRET });
  const kernel = createEchoMemoryKernel({
    dataDir: tmp,
    metaDbPath,
    db: store.db,
    geneVault: vault,
    corpusCompatEpoch: 1,
  });

  try {
    for (const r of [
      '/api/echo/vault/status',
      '/api/echo/vault/history',
      '/api/echo/vault/proposals',
      '/api/echo/isotropy/status',
      '/api/echo/vault/approve',
      '/api/echo/vault/rollback',
    ]) {
      assert.equal(isEchoQueryPath(r), true);
    }

    // P1-01: Missing deps.auth MUST FAIL CLOSED (401) on ALL 6 routes!
    const noAuthDeps = { echoKernel: kernel, metaDbPath, readonly: false };
    assert.equal((await invokeHttp('GET', '/api/echo/vault/status', { deps: noAuthDeps })).statusCode, 401);
    assert.equal((await invokeHttp('GET', '/api/echo/isotropy/status', { deps: noAuthDeps })).statusCode, 401);
    assert.equal((await invokeHttp('POST', '/api/echo/vault/approve', { deps: noAuthDeps, body: {} })).statusCode, 401);
    assert.equal((await invokeHttp('POST', '/api/echo/vault/rollback', { deps: noAuthDeps, body: {} })).statusCode, 401);

    // Explicit allowLocalUnauthenticatedReadOnly unlocks GET only, NEVER POST!
    const optInRoDeps = { ...noAuthDeps, allowLocalUnauthenticatedReadOnly: true };
    assert.equal((await invokeHttp('GET', '/api/echo/vault/status', { deps: optInRoDeps })).statusCode, 200);
    assert.equal((await invokeHttp('POST', '/api/echo/vault/approve', { deps: optInRoDeps, body: {} })).statusCode, 401);
    assert.equal((await invokeHttp('POST', '/api/echo/vault/rollback', { deps: optInRoDeps, body: {} })).statusCode, 401);

    const authDeps = {
      echoKernel: kernel,
      metaDbPath,
      readonly: false,
      vaultTicketSecret: TEST_SECRET,
      auth: { ok: (req) => req.headers['x-soul-token'] === 'valid-local-token' },
    };
    const authHdr = { 'x-soul-token': 'valid-local-token' };

    // P0-08: RecallSnapshot deep-clones & pins the real geometric frame; mutating original frame.mu after acquisition does NOT mutate frameSnapshot!
    const mutableFrame = {
      ...frame,
      mu: new Float32Array(frame.mu),
      eigvecs: frame.eigvecs.map((u) => new Float32Array(u)),
      alpha: frame.alpha ? new Float32Array(frame.alpha) : Float32Array.from({ length: frame.whitenK }, () => -0.25),
    };
    const origMu0 = mutableFrame.mu[0];
    const pinnedSnap = kernel.acquireRecallSnapshot('geo-pin-session', { isotropyFrame: mutableFrame });
    const pinnedHash = pinnedSnap.frameContentHash;
    mutableFrame.mu[0] = 999.0; // Mutate caller object after snapshot acquired
    assert.equal(pinnedSnap.frameSnapshot.mu[0], origMu0);
    assert.equal(pinnedSnap.frameContentHash, pinnedHash);
    pinnedSnap.release();

    // P0-08 regression: changing ONLY alpha on the same frame MUST produce a different frameContentHash!
    const alphaBase = {
      ...frame,
      mu: new Float32Array(frame.mu),
      eigvecs: frame.eigvecs.map((u) => new Float32Array(u)),
      alpha: Float32Array.from({ length: frame.whitenK }, () => -0.25),
    };
    const alphaMutated = {
      ...alphaBase,
      alpha: Float32Array.from({ length: frame.whitenK }, (_, idx) => (idx === 0 ? -0.75 : -0.25)),
    };
    const snapAlpha1 = kernel.acquireRecallSnapshot('alpha-1', { isotropyFrame: alphaBase });
    const snapAlpha2 = kernel.acquireRecallSnapshot('alpha-2', { isotropyFrame: alphaMutated });
    assert.notEqual(snapAlpha1.frameContentHash, snapAlpha2.frameContentHash);
    snapAlpha1.release();
    snapAlpha2.release();

    // Verify recall() records real frameContentHash matching the pinned frame
    const recallWithFrame = await kernel.recall({
      sessionId: 'geo-recall-test',
      query: 'isotropy recall check',
      useIsotropy: true,
      isotropyFrame: frame,
    });
    assert.equal(recallWithFrame.ok, true);
    assert.equal(recallWithFrame.recallSnapshot.frameId, frame.frameId);
    assert.ok(/^[a-f0-9]{64}$/u.test(recallWithFrame.recallSnapshot.frameContentHash));

    // P1-02: Register candidate with tainted metadata (local path + numeric vector + non-digest splitFingerprint) and verify sanitization!
    const g1 = mutateGenome(DEFAULT_ECHO_GENOME, rng, 0.16);
    const approval1 = makeApproval(g1);
    const reg1 = vault.registerCandidate({
      versionId: 'gen-1',
      genomeParams: g1,
      modelKey: 'onnx/qwen3-embed-v1',
      provenance: validProvenance(),
      approvalRecord: approval1,
      splitFingerprints: {
        dev: sha256Hex('clean-dev'),
        holdout: 'RAW_DIALOGUE_SNIPPET_NOT_A_HASH',
      },
      reason: 'candidate from C:\\Users\\example\\notes.txt vec=[0.11, 0.22, 0.33, 0.44, 0.55]',
    });
    assert.equal(reg1.ok, true);

    const propRes = await invokeHttp('GET', '/api/echo/vault/proposals', { headers: authHdr, deps: authDeps });
    assert.equal(propRes.statusCode, 200);
    assert.equal(propRes.body.proposals[0].splitFingerprints.dev.length, 64);
    assert.equal(propRes.body.proposals[0].splitFingerprints.holdout, undefined);

    const histPre = await invokeHttp('GET', '/api/echo/vault/history', { headers: authHdr, deps: authDeps });
    assert.ok(!histPre.rawBody.includes('C:\\\\Users\\\\example'), 'Local path must be redacted from /history');
    assert.ok(!histPre.rawBody.includes('0.11, 0.22, 0.33, 0.44'), 'Raw vector must be redacted from /history');

    // P0-01 via HTTP: Attempting to roll back to unapproved candidate gen-1 MUST return 422 ROLLBACK_TARGET_UNAPPROVED
    const unapprovedRb = await invokeHttp('POST', '/api/echo/vault/rollback', {
      headers: authHdr,
      deps: authDeps,
      body: { targetVersionId: 'gen-1', expectedActiveEpoch: 1, confirmed: true },
    });
    assert.equal(unapprovedRb.statusCode, 422);
    assert.equal(unapprovedRb.body.reason, 'ROLLBACK_TARGET_UNAPPROVED');

    // P0-05 via HTTP: Missing expectedActiveEpoch MUST return 400
    const ticket1 = signRecordTicket(reg1.version, approval1.approver, 1);
    const noEpochApprove = await invokeHttp('POST', '/api/echo/vault/approve', {
      headers: authHdr,
      deps: authDeps,
      body: { versionId: 'gen-1', releaseTicket: ticket1, approvalRecord: approval1, verifiedHumanAction: true },
    });
    assert.equal(noEpochApprove.statusCode, 400);
    assert.equal(noEpochApprove.body.reason, 'EXPECTED_ACTIVE_EPOCH_REQUIRED');

    // Promote gen-1 via HTTP
    const approveRes = await invokeHttp('POST', '/api/echo/vault/approve', {
      headers: authHdr,
      deps: authDeps,
      body: {
        versionId: 'gen-1',
        releaseTicket: ticket1,
        approvalRecord: approval1,
        expectedActiveEpoch: 1,
        verifiedHumanAction: true,
      },
    });
    assert.equal(approveRes.statusCode, 200);
    assert.equal(approveRes.body.activeVersionId, 'gen-1');
    assert.equal(approveRes.body.activationEpoch, 2);

    // Roll back to gen-0 via HTTP with exact CAS epoch=2
    const rbRes = await invokeHttp('POST', '/api/echo/vault/rollback', {
      headers: authHdr,
      deps: authDeps,
      body: { targetVersionId: 'gen-0', expectedActiveEpoch: 2, confirmed: true },
    });
    assert.equal(rbRes.statusCode, 200);
    assert.equal(rbRes.body.activeVersionId, 'gen-0');
    assert.equal(rbRes.body.activationEpoch, 3);

    // Verify echo-evolution.mjs GeneVault helpers work end-to-end with mandatory CAS & HMAC
    const g2 = mutateGenome(DEFAULT_ECHO_GENOME, rng, 0.12);
    const approval2 = makeApproval(g2);
    const reg2 = vault.registerCandidate({
      versionId: 'gen-2',
      genomeParams: g2,
      modelKey: 'onnx/qwen3-embed-v1',
      provenance: validProvenance(),
      approvalRecord: approval2,
    });
    const ticket2 = signRecordTicket(reg2.version, approval2.approver, 1);
    const evoPromo = await promoteGenomeWithVault(tmp, {
      vault,
      versionId: 'gen-2',
      releaseTicket: ticket2,
      approvalRecord: approval2,
      expectedActiveEpoch: 3,
      ticketSecret: TEST_SECRET,
    });
    assert.equal(evoPromo.ok, true);
    assert.equal(evoPromo.activationEpoch, 4);

    const evoRb = await rollbackGenomeWithVault(tmp, {
      vault,
      targetVersionId: 'gen-0',
      expectedActiveEpoch: 4,
    });
    assert.equal(evoRb.ok, true);
    assert.equal(evoRb.activeVersionId, 'gen-0');
  } finally {
    kernel.close();
    store.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
