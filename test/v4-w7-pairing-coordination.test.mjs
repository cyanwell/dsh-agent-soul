// test/v4-w7-pairing-coordination.test.mjs
// Wave 7-B 综合对抗测试：原生 Ed25519 配对、跨宿主协调状态机、9 字节 receipt.txt 闭环验收、
// 旧路由硬隔离，以及 GPT-6.3 红队审计全部 5 项 P1（P1-1 / P1-2 / P1-6 / P1-7 / P1-8）回归验证。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { EventEmitter } from 'node:events';

import {
  createPairingRegistry,
  canonicalJson,
} from '../src/federation/pairing.mjs';
import {
  createCoordinationEngine,
  createSafeWorkspaceHandle,
  COORDINATION_PROTOCOL_VERSION,
  COORDINATION_DECISION_PURPOSE,
  buildDecisionSigningPayload,
  computeRevisionSnapshot,
} from '../src/federation/coordination.mjs';
import {
  createVerificationEngine,
  verifyReceiptFile,
  EXPECTED_RECEIPT_FILENAME,
  EXPECTED_RECEIPT_BYTES,
  EXPECTED_RECEIPT_SHA256,
} from '../src/federation/verification.mjs';
import { createFederationMesh } from '../src/federation/mesh.mjs';
import { createSessionRouter } from '../src/federation/session-router.mjs';
import { handleFederationApi, handleWave7CoordinationApi } from '../src/federation/http.mjs';
import { handleFederationMcpTool } from '../src/federation/mcp-tools.mjs';

function makeTempDir(prefix = 'agentsoul-w7-test-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function genEd25519Pair() {
  const { publicKey, privateKey } = crypto.generateKeyPairSync('ed25519');
  return {
    publicKey,
    privateKey,
    publicKeyPem: publicKey.export({ type: 'spki', format: 'pem' }),
  };
}

function signEd25519(privateKey, payload) {
  const buf = Buffer.isBuffer(payload) ? payload : Buffer.from(String(payload), 'utf8');
  return crypto.sign(null, buf, privateKey).toString('base64');
}

function pairHost(registry, platformId, label = platformId) {
  const kp = genEd25519Pair();
  const beg = registry.handlePairAction(platformId, {
    action: 'begin',
    publicKey: kp.publicKeyPem,
    label,
  }, { trustedLocalUi: true });
  assert.equal(beg.ok, true, 'begin should succeed');
  assert.ok(beg.confirmationToken, 'trusted local UI should receive confirmationToken');
  const sig = signEd25519(kp.privateKey, beg.challengePayload);
  const conf = registry.handlePairAction(platformId, {
    action: 'confirm',
    challengeId: beg.challengeId,
    signature: sig,
    confirmationToken: beg.confirmationToken,
  });
  assert.equal(conf.ok, true, 'confirm should succeed');
  return {
    ...kp,
    hostInstanceId: conf.hostInstanceId,
    keyId: conf.keyId,
    platformId,
    fingerprint: conf.fingerprint,
  };
}

function buildSignedDecision(privateKey, keyId, pendingApproval, { choice = 'approve', overrides = {} } = {}) {
  const fields = {
    protocolVersion: COORDINATION_PROTOCOL_VERSION,
    purpose: COORDINATION_DECISION_PURPOSE,
    coreInstanceId: pendingApproval.coreInstanceId,
    originInstanceId: pendingApproval.originInstanceId,
    targetInstanceId: pendingApproval.targetInstanceId,
    targetChannel: pendingApproval.targetChannel,
    keyId,
    jobId: pendingApproval.jobId,
    revisionHash: pendingApproval.revisionHash,
    ref: pendingApproval.ref,
    replyToMessageId: pendingApproval.replyToMessageId,
    approvalId: pendingApproval.approvalId,
    choice,
    expiresAt: pendingApproval.expiresAt,
    ...overrides,
  };
  const payload = buildDecisionSigningPayload(fields);
  return {
    ...fields,
    signature: signEd25519(privateKey, payload),
  };
}

function makeTestDraftRunner() {
  return async ({ job }) => ({
    ok: true,
    plan: {
      workspace: job.execution.workspace,
      operations: job.execution.operations,
      paths: job.execution.scope.paths,
    },
    draft: {
      summary: `Isolated readonly draft for ${job.title || job.jobId}`,
      targetPaths: job.execution.scope.paths,
    },
  });
}

function makeTestDeliveryNotifier() {
  return async () => ({ confirmed: true });
}

function makeTestReceiptExecutor() {
  return async ({ writeSafeFile }) => {
    writeSafeFile(EXPECTED_RECEIPT_FILENAME, EXPECTED_RECEIPT_BYTES, { exclusive: true });
    return { ok: true, summary: 'created 9-byte receipt.txt via verified workspace handle' };
  };
}

function makeTestCapabilityProbes() {
  return {
    probeMcp: async () => ({ passed: true, protocolVersion: '2025-03-26' }),
    probeControl: async () => ({ passed: true, rttMs: 3 }),
    probeEcho: async () => ({ passed: true, committedFrames: 1 }),
  };
}

async function httpJson(baseUrl, method, urlPath, body = null, headers = {}) {
  return new Promise((resolve, reject) => {
    const data = body != null ? JSON.stringify(body) : null;
    const u = new URL(urlPath, baseUrl);
    const req = http.request({
      hostname: u.hostname,
      port: u.port,
      path: u.pathname + u.search,
      method,
      headers: {
        ...(data ? { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(data) } : {}),
        ...headers,
      },
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { json = { raw: text }; }
        resolve({ status: res.statusCode, body: json });
      });
    });
    req.on('error', reject);
    if (data) req.write(data);
    req.end();
  });
}

// ============================================================================
// 1. 配对生命周期 + P1-2 单次 confirmationToken 强制校验（拒绝裸布尔自报）
// ============================================================================
test('1. Ed25519 Pairing lifecycle + P1-2 server-issued confirmationToken (rejects bare localUserConfirmed:true & cross-challenge reuse)', () => {
  const dataDir = makeTempDir('w7-pair-');
  let fakeNow = Date.parse('2026-12-13T04:00:00.000Z');
  const revokedEvents = [];

  try {
    const reg = createPairingRegistry({
      dataDir,
      readonly: false,
      nowFn: () => fakeNow,
      onRevoke: (ev) => revokedEvents.push(ev),
    });

    // 未知动作 fail-closed 拒绝
    const unknown = reg.handlePairAction('codex', { action: 'trust_blindly' });
    assert.equal(unknown.ok, false);
    assert.equal(unknown.code, 'UNKNOWN_PAIR_ACTION');

    // 严禁提交私钥对象或字段
    const leakedKp = genEd25519Pair();
    const privReject = reg.handlePairAction('codex', {
      action: 'begin',
      publicKey: leakedKp.privateKey,
    });
    assert.equal(privReject.ok, false);
    assert.equal(privReject.code, 'PRIVATE_KEY_FORBIDDEN');

    // 旧 peers.json 导入仅展示，绝不自动信任
    const legacyRes = reg.importLegacyPeers([
      { id: 'codex-legacy', platform: 'codex', label: 'Legacy Codex' },
    ]);
    assert.equal(legacyRes.ok, true);
    assert.equal(legacyRes.autoTrusted, false);
    assert.equal(legacyRes.hosts[0].status, 'imported_unverified');
    assert.equal(legacyRes.hosts[0].trusted, false);
    assert.equal(reg.getActiveKey(legacyRes.hosts[0].hostInstanceId), null);

    // P1-2：非受信通道调用 begin 绝不泄露 confirmationToken
    const kp1 = genEd25519Pair();
    const begUntrusted = reg.handlePairAction('codex', {
      action: 'begin',
      publicKey: kp1.publicKeyPem,
      label: 'Codex Primary',
      ttlMs: 10_000,
    });
    assert.equal(begUntrusted.ok, true);
    assert.equal(begUntrusted.confirmationToken, undefined, 'untrusted begin must NOT return confirmationToken');

    // 非受信通道禁止领取 confirmationToken
    const badIssue = reg.issueUiConfirmationToken(begUntrusted.challengeId, { trustedLocalUi: false });
    assert.equal(badIssue.ok, false);
    assert.equal(badIssue.code, 'TRUSTED_LOCAL_UI_REQUIRED');

    // P1-2 对抗：裸布尔 localUserConfirmed: true 但无 confirmationToken -> 必须拒绝 UI_CONFIRMATION_REQUIRED！
    const bareBoolReject = reg.handlePairAction('codex', {
      action: 'confirm',
      challengeId: begUntrusted.challengeId,
      signature: signEd25519(kp1.privateKey, begUntrusted.challengePayload),
      localUserConfirmed: true,
    });
    assert.equal(bareBoolReject.ok, false);
    assert.equal(bareBoolReject.statusCode, 403);
    assert.equal(bareBoolReject.code, 'UI_CONFIRMATION_REQUIRED');

    // P1-2 对抗：跨挑战借用另一个挑战的 confirmationToken -> 必须拒绝 UI_CONFIRMATION_REQUIRED！
    const kpOther = genEd25519Pair();
    const begOther = reg.handlePairAction('codex', {
      action: 'begin',
      publicKey: kpOther.publicKeyPem,
      ttlMs: 10_000,
    }, { trustedLocalUi: true });
    const crossChallengeReject = reg.handlePairAction('codex', {
      action: 'confirm',
      challengeId: begUntrusted.challengeId,
      signature: signEd25519(kp1.privateKey, begUntrusted.challengePayload),
      confirmationToken: begOther.confirmationToken,
    });
    assert.equal(crossChallengeReject.ok, false);
    assert.equal(crossChallengeReject.code, 'UI_CONFIRMATION_REQUIRED');

    // 经受信本地 UI 领取单次 confirmationToken -> 缺签名仍拒 SIGNATURE_REQUIRED
    const uiIssued = reg.issueUiConfirmationToken(begUntrusted.challengeId, { trustedLocalUi: true });
    assert.equal(uiIssued.ok, true);
    const noSig = reg.handlePairAction('codex', {
      action: 'confirm',
      challengeId: begUntrusted.challengeId,
      confirmationToken: uiIssued.confirmationToken,
    });
    assert.equal(noSig.ok, false);
    assert.equal(noSig.code, 'SIGNATURE_REQUIRED');

    // 正确 confirmationToken + Ed25519 签名 -> confirm 成功
    const conf1 = reg.handlePairAction('codex', {
      action: 'confirm',
      challengeId: begUntrusted.challengeId,
      signature: signEd25519(kp1.privateKey, begUntrusted.challengePayload),
      confirmationToken: uiIssued.confirmationToken,
    });
    assert.equal(conf1.ok, true);
    assert.equal(conf1.status, 'active');
    assert.equal(conf1.trusted, true);
    assert.ok(conf1.shortFingerprint && conf1.shortFingerprint.length === 16);

    // 单次消费：重放挑战或重领 confirmationToken 均拒绝
    const replayConfirm = reg.handlePairAction('codex', {
      action: 'confirm',
      challengeId: begUntrusted.challengeId,
      signature: signEd25519(kp1.privateKey, begUntrusted.challengePayload),
      confirmationToken: uiIssued.confirmationToken,
    });
    assert.equal(replayConfirm.ok, false);
    assert.equal(replayConfirm.code, 'CHALLENGE_ALREADY_CONSUMED');

    // 过期挑战拒绝 (410)
    const expBeg = reg.handlePairAction('claude-code', {
      action: 'begin',
      publicKey: genEd25519Pair().publicKeyPem,
      ttlMs: 2000,
    }, { trustedLocalUi: true });
    fakeNow += 5000;
    const expConf = reg.handlePairAction('claude-code', {
      action: 'confirm',
      challengeId: expBeg.challengeId,
      signature: 'AAAA'.repeat(22),
      confirmationToken: expBeg.confirmationToken,
    });
    assert.equal(expConf.ok, false);
    assert.equal(expConf.statusCode, 410);
    assert.equal(expConf.code, 'CHALLENGE_EXPIRED');

    // rotate：裸布尔 localUserConfirmed: true 无 confirmationToken 必须拒绝 UI_CONFIRMATION_REQUIRED
    const kp2 = genEd25519Pair();
    const rotBeg = reg.handlePairAction('codex', {
      action: 'begin',
      purpose: 'rotate',
      hostInstanceId: conf1.hostInstanceId,
      publicKey: kp2.publicKeyPem,
    }, { trustedLocalUi: true });
    assert.equal(rotBeg.ok, true);
    assert.equal(rotBeg.oldKeyId, conf1.keyId);

    const bareBoolRot = reg.handlePairAction('codex', {
      action: 'rotate',
      challengeId: rotBeg.challengeId,
      oldSignature: signEd25519(kp1.privateKey, rotBeg.challengePayload),
      newSignature: signEd25519(kp2.privateKey, rotBeg.challengePayload),
      localUserConfirmed: true,
    });
    assert.equal(bareBoolRot.ok, false);
    assert.equal(bareBoolRot.code, 'UI_CONFIRMATION_REQUIRED');

    // 仅新钥签、旧钥伪造 -> 拒绝
    const badOldRot = reg.handlePairAction('codex', {
      action: 'rotate',
      challengeId: rotBeg.challengeId,
      oldSignature: signEd25519(kp2.privateKey, rotBeg.challengePayload),
      newSignature: signEd25519(kp2.privateKey, rotBeg.challengePayload),
      confirmationToken: rotBeg.confirmationToken,
    });
    assert.equal(badOldRot.ok, false);
    assert.equal(badOldRot.code, 'INVALID_OLD_KEY_SIGNATURE');

    // 正确双签 + confirmationToken -> rotate 成功
    const rotOk = reg.handlePairAction('codex', {
      action: 'rotate',
      challengeId: rotBeg.challengeId,
      oldSignature: signEd25519(kp1.privateKey, rotBeg.challengePayload),
      newSignature: signEd25519(kp2.privateKey, rotBeg.challengePayload),
      confirmationToken: rotBeg.confirmationToken,
    });
    assert.equal(rotOk.ok, true);
    assert.equal(rotOk.keyId, rotBeg.keyId);
    assert.equal(rotOk.previousKeyId, conf1.keyId);
    assert.equal(reg.getActiveKey(conf1.hostInstanceId, conf1.keyId), null);
    assert.ok(reg.getActiveKey(conf1.hostInstanceId, rotOk.keyId));

    // 落盘绝不含私钥字样，且绝不含明文 confirmationToken
    const persistedText = fs.readFileSync(reg.files.registryFile, 'utf8');
    assert.equal(/PRIVATE\s+KEY/i.test(persistedText), false);
    assert.equal(persistedText.includes(uiIssued.confirmationToken), false);
    assert.equal(persistedText.includes(rotBeg.confirmationToken), false);

    // 重启恢复验证
    const regReloaded = createPairingRegistry({ dataDir, readonly: false, nowFn: () => fakeNow });
    assert.equal(regReloaded.getCoreInstanceId(), reg.getCoreInstanceId());
    assert.ok(regReloaded.getActiveKey(conf1.hostInstanceId, rotOk.keyId));

    // revoke 立即生效并触发回调
    const rev = reg.handlePairAction('codex', {
      action: 'revoke',
      hostInstanceId: conf1.hostInstanceId,
      reason: 'key-compromised',
    });
    assert.equal(rev.ok, true);
    assert.equal(rev.status, 'revoked');
    assert.ok(rev.revokedAt);
    assert.equal(revokedEvents.length, 1);
    assert.equal(revokedEvents[0].hostInstanceId, conf1.hostInstanceId);
    assert.equal(reg.diagnoseHostKey(conf1.hostInstanceId).code, 'KEY_REVOKED');
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

// ============================================================================
// 2. 正例全闭环 + 9 字节 BRIDGE_OK 独立验收 + Wave 6 钩子与状态机分支
// ============================================================================
test('2. Full happy path with isolated 9-byte BRIDGE_OK receipt verification, safe workspace handle, Wave 6 hooks & state transitions', async () => {
  const dataDir = makeTempDir('w7-happy-');
  const taskRunsCreated = [];
  let reviewCalled = false;

  try {
    const pairing = createPairingRegistry({ dataDir, readonly: false });
    const origin = pairHost(pairing, 'native', 'Native Origin');
    const target = pairHost(pairing, 'codex', 'Codex Target');

    const coordination = createCoordinationEngine({
      pairingRegistry: pairing,
      dataDir,
      readonly: false,
      draftRunner: makeTestDraftRunner(),
      deliveryNotifier: makeTestDeliveryNotifier(),
      taskRunManager: {
        startRun(spec) {
          taskRunsCreated.push(spec);
          return { runId: spec.runId, status: 'running' };
        },
      },
      reviewHook: async ({ snapshotHash }) => {
        reviewCalled = true;
        return { passed: true, snapshotHash, grantsSigningAuthority: false };
      },
    });

    // 验证 JCS 规范化哈希确定性
    const r1 = computeRevisionSnapshot({ jobId: 'j1', plan: { b: 2, a: 1 }, draft: { y: true, x: 'ok' } });
    const r2 = computeRevisionSnapshot({ jobId: 'j1', plan: { a: 1, b: 2 }, draft: { x: 'ok', y: true } });
    assert.equal(r1.revisionHash, r2.revisionHash);
    assert.equal(r1.ref, r1.revisionHash.slice(0, 16));
    assert.equal(canonicalJson({ b: 1, a: -0 }), '{"a":0,"b":1}');

    const verifier = createVerificationEngine({
      pairingRegistry: pairing,
      coordination,
      readonly: false,
      ...makeTestCapabilityProbes(),
    });

    const loopRes = await verifier.startVerificationLoop({
      harnessId: 'codex',
      originInstanceId: origin.hostInstanceId,
      targetInstanceId: target.hostInstanceId,
      awaitCompletion: true,
      originSigner: async ({ pendingApproval }) =>
        buildSignedDecision(origin.privateKey, origin.keyId, pendingApproval, { choice: 'approve' }),
      executionRunner: makeTestReceiptExecutor(),
    });

    assert.equal(loopRes.ok, true, `verification failed: ${loopRes.failureCode} ${loopRes.failureReason}`);
    assert.equal(loopRes.status, 'passed');
    assert.equal(loopRes.evidence.receiptBytes, 9);
    assert.equal(loopRes.evidence.fileSha256, EXPECTED_RECEIPT_SHA256);
    assert.ok(loopRes.evidence.approvalId);
    assert.ok(loopRes.evidence.revisionHash);
    assert.ok(loopRes.evidence.executionId);
    assert.ok(loopRes.evidence.workspaceIdentity);
    assert.ok(loopRes.evidence.bidirectionalReceipts.length >= 2);
    assert.equal(taskRunsCreated.length, 1);
    assert.equal(reviewCalled, true);

    const statusQuery = verifier.getVerificationStatus(loopRes.verificationId);
    assert.equal(statusQuery.ok, true);
    assert.equal(statusQuery.stages.length, 6);
    assert.ok(statusQuery.stages.every((s) => s.status === 'passed' && Boolean(s.at)));

    // 额外验证 needs_scope / unpaired_host 状态机分支
    const extraWs = makeTempDir('w7-branch-ws-');
    try {
      assert.equal(coordination.registerWorkspace({ workspaceId: 'ws_branch', rootPath: extraWs }).ok, true);

      const needsScope = await coordination.submitJob({
        coordinationVersion: COORDINATION_PROTOCOL_VERSION,
        kind: 'task',
        originInstanceId: origin.hostInstanceId,
        targetInstanceId: target.hostInstanceId,
        title: 'Needs scope job',
        body: 'Missing scope paths',
        allowNeedsScope: true,
        payload: {
          execution: { workspace: 'ws_branch', operations: ['create_file'], scope: { paths: [] } },
        },
      }, { authenticatedHostInstanceId: origin.hostInstanceId });
      assert.equal(needsScope.ok, true);
      assert.equal(needsScope.status, 'needs_scope');

      const unpaired = await coordination.submitJob({
        coordinationVersion: COORDINATION_PROTOCOL_VERSION,
        kind: 'handoff',
        originInstanceId: origin.hostInstanceId,
        targetInstanceId: 'host_never_paired_999',
        title: 'Unpaired host job',
        body: 'Target not paired',
        payload: {
          execution: { workspace: 'ws_branch', operations: ['read'], scope: { paths: ['notes.md'] } },
        },
      }, { authenticatedHostInstanceId: origin.hostInstanceId });
      assert.equal(unpaired.ok, false);
      assert.equal(unpaired.code, 'UNPAIRED_HOST');
      assert.equal(unpaired.status, 'unpaired_host');
    } finally {
      fs.rmSync(extraWs, { recursive: true, force: true });
    }
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

// ============================================================================
// 3. 规范 Section 4 全部负例对抗矩阵 + 并发双提交 + 重启后重放
// ============================================================================
test('3. Adversarial negative matrix: wrong host, target self-sign, spoof, forged stamp, downgrade, mismatch, expire, revoke, pause, reject, concurrent & post-restart replay', async () => {
  const dataDir = makeTempDir('w7-adv-');
  const wsDir = makeTempDir('w7-adv-ws-');
  let fakeNow = Date.parse('2026-12-13T05:00:00.000Z');

  try {
    const pairing = createPairingRegistry({ dataDir, readonly: false, nowFn: () => fakeNow });
    const origin = pairHost(pairing, 'antigravity', 'AGY Origin');
    const target = pairHost(pairing, 'codex', 'Codex Target');
    const wrongHost = pairHost(pairing, 'claude-code', 'Wrong Host');

    const coordination = createCoordinationEngine({
      pairingRegistry: pairing,
      dataDir,
      readonly: false,
      draftRunner: makeTestDraftRunner(),
      deliveryNotifier: makeTestDeliveryNotifier(),
      maxCreationsPerMin: 30,
      nowFn: () => fakeNow,
    });
    const verifier = createVerificationEngine({ pairingRegistry: pairing, coordination, readonly: false, nowFn: () => fakeNow });

    // 3A. 运行内置负例测试套件（覆盖 12 项核心负例，含过期与吊销）
    const originForRevoke = pairHost(pairing, 'dsh', 'DSH Origin For Suite');
    const suiteRes = await verifier.runNegativeCaseSuite({
      originInstanceId: originForRevoke.hostInstanceId,
      targetInstanceId: target.hostInstanceId,
      originPrivateKey: originForRevoke.privateKey,
      targetPrivateKey: target.privateKey,
      wrongHostInstanceId: wrongHost.hostInstanceId,
      wrongHostPrivateKey: wrongHost.privateKey,
      advanceClock: (ms) => { fakeNow += ms; },
      revokeOriginFn: () => pairing.handlePairAction('dsh', {
        action: 'revoke',
        hostInstanceId: originForRevoke.hostInstanceId,
      }),
    });
    assert.equal(suiteRes.allPassed, true, 'negative suite details: ' + JSON.stringify(suiteRes.results));
    assert.equal(suiteRes.total, 12);

    // 3B. 浏览器共享凭据禁止签署 + 并发双提交 + 重启后重放
    assert.equal(coordination.registerWorkspace({ workspaceId: 'ws_replay', rootPath: wsDir }).ok, true);
    const jobRes = await coordination.submitJob({
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      kind: 'task',
      originInstanceId: origin.hostInstanceId,
      targetInstanceId: target.hostInstanceId,
      title: 'Replay defense job',
      body: 'Write once only',
      payload: {
        execution: {
          workspace: 'ws_replay',
          operations: ['create_file'],
          scope: { paths: ['receipt.txt'], maxWriteBytes: 9 },
        },
      },
    }, {
      authenticatedHostInstanceId: origin.hostInstanceId,
      kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
    });
    assert.equal(jobRes.ok, true);

    const signed = buildSignedDecision(origin.privateKey, origin.keyId, jobRes.job.pendingApproval, { choice: 'approve' });

    // 浏览器共用凭据禁止签署
    const browserBlocked = await coordination.submitDecision(jobRes.jobId, signed, {
      authType: 'browser-shared-token',
      kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
    });
    assert.equal(browserBlocked.ok, false);
    assert.equal(browserBlocked.code, 'BROWSER_CANNOT_SIGN');

    // 并发双提交（Promise.all）-> 精确仅 1 次成功，另 1 次 409 APPROVAL_ALREADY_CONSUMED，无文件覆盖
    let writeCount = 0;
    const execRunner = async ({ writeSafeFile }) => {
      writeCount += 1;
      writeSafeFile('receipt.txt', EXPECTED_RECEIPT_BYTES, { exclusive: true });
      return { ok: true };
    };

    const [c1, c2] = await Promise.all([
      coordination.submitDecision(jobRes.jobId, signed, {
        kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
        executionRunner: execRunner,
      }),
      coordination.submitDecision(jobRes.jobId, signed, {
        kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
        executionRunner: execRunner,
      }),
    ]);

    const okList = [c1, c2].filter((x) => x.ok);
    const failList = [c1, c2].filter((x) => !x.ok);
    assert.equal(okList.length, 1);
    assert.equal(failList.length, 1);
    assert.equal(failList[0].statusCode, 409);
    assert.equal(failList[0].code, 'APPROVAL_ALREADY_CONSUMED');
    assert.equal(writeCount, 1);

    // 模拟 Core 重启：重新实例化 coordination，重放同一 approvalId 仍返回 409 APPROVAL_ALREADY_CONSUMED
    const reloadedCoord = createCoordinationEngine({
      pairingRegistry: pairing,
      dataDir,
      readonly: false,
      draftRunner: makeTestDraftRunner(),
      deliveryNotifier: makeTestDeliveryNotifier(),
      nowFn: () => fakeNow,
    });
    const postRestartReplay = await reloadedCoord.submitDecision(jobRes.jobId, signed, {
      kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
      executionRunner: execRunner,
    });
    assert.equal(postRestartReplay.ok, false);
    assert.equal(postRestartReplay.statusCode, 409);
    assert.equal(postRestartReplay.code, 'APPROVAL_ALREADY_CONSUMED');
    assert.equal(writeCount, 1);
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
    fs.rmSync(wsDir, { recursive: true, force: true });
  }
});

// ============================================================================
// 4. 工作区边界守卫、Symlink/Junction 逃逸、TOCTOU、P1-7 安全句柄与 9 字节拒收
// ============================================================================
test('4. Workspace scope guard, P1-7 safe workspace handle (openSafeFile/writeSafeFile), TOCTOU & strict 9-byte receipt verifier rejections', async () => {
  const dataDir = makeTempDir('w7-sec-');
  const wsDir = makeTempDir('w7-sec-ws-');
  const outsideDir = makeTempDir('w7-sec-out-');

  try {
    const pairing = createPairingRegistry({ dataDir, readonly: false });
    const origin = pairHost(pairing, 'native', 'Origin');
    const target = pairHost(pairing, 'codex', 'Target');
    const coordination = createCoordinationEngine({
      pairingRegistry: pairing,
      dataDir,
      readonly: false,
      draftRunner: makeTestDraftRunner(),
      deliveryNotifier: makeTestDeliveryNotifier(),
      maxCreationsPerMin: 20,
    });

    // 禁止注册 Core dataDir 本身为工作区
    const coreDirReg = coordination.registerWorkspace({ workspaceId: 'ws_core', rootPath: dataDir });
    assert.equal(coreDirReg.ok, false);
    assert.equal(coreDirReg.code, 'PROTECTED_WORKSPACE_FORBIDDEN');

    assert.equal(coordination.registerWorkspace({ workspaceId: 'ws_safe', rootPath: wsDir }).ok, true);

    // 创建指向工作区外部的目录 junction / symlink
    const escapeLink = path.join(wsDir, 'escape-link');
    fs.symlinkSync(outsideDir, escapeLink, process.platform === 'win32' ? 'junction' : 'dir');

    const badPaths = [
      { p: '../outside.txt', expectCode: 'PATH_TRAVERSAL_FORBIDDEN' },
      { p: '/etc/passwd', expectCode: 'ABSOLUTE_PATH_FORBIDDEN' },
      { p: 'CON', expectCode: 'DEVICE_PATH_FORBIDDEN' },
      { p: 'sub/NUL.txt', expectCode: 'DEVICE_PATH_FORBIDDEN' },
      { p: 'COM1', expectCode: 'DEVICE_PATH_FORBIDDEN' },
      { p: '.git/config', expectCode: 'PROTECTED_PATH_FORBIDDEN' },
      { p: '.ssh/id_ed25519', expectCode: 'PROTECTED_PATH_FORBIDDEN' },
      { p: 'escape-link/pwn.txt', expectCode: 'SYMLINK_FORBIDDEN' },
    ];

    for (const { p, expectCode } of badPaths) {
      const r = coordination.validateExecutionContract({
        workspace: 'ws_safe',
        operations: ['create_file'],
        scope: { paths: [p] },
      });
      assert.equal(r.ok, false, `path "${p}" must be rejected`);
      assert.equal(r.statusCode, 422);
      assert.equal(r.code, expectCode, `path "${p}" expected ${expectCode}, got ${r.code}`);
    }

    // P1-7：测试执行器收到的 workspaceHandle.openSafeFile / writeSafeFile 强制白名单、字节上限与 junction 拦截
    const handleJob = await coordination.submitJob({
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      kind: 'task',
      originInstanceId: origin.hostInstanceId,
      targetInstanceId: target.hostInstanceId,
      title: 'Safe handle boundary test',
      body: 'Verify openSafeFile enforces scope and maxWriteBytes',
      payload: {
        execution: {
          workspace: 'ws_safe',
          operations: ['create_file'],
          scope: { paths: ['allowed.txt'], maxWriteBytes: 9 },
        },
      },
    }, { authenticatedHostInstanceId: origin.hostInstanceId });
    assert.equal(handleJob.ok, true);

    const handleSig = buildSignedDecision(origin.privateKey, origin.keyId, handleJob.job.pendingApproval);
    const handleExec = await coordination.submitDecision(handleJob.jobId, handleSig, {
      kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
      executionRunner: async ({ openSafeFile, writeSafeFile }) => {
        assert.throws(() => openSafeFile('unlisted.txt', 'wx'), { code: 'SCOPE_PATH_NOT_AUTHORIZED' });
        assert.throws(() => openSafeFile('escape-link/pwn.txt', 'wx'), { code: 'SYMLINK_FORBIDDEN' });
        assert.throws(() => writeSafeFile('allowed.txt', '0123456789'), { code: 'MAX_WRITE_BYTES_EXCEEDED' });
        const wr = writeSafeFile('allowed.txt', EXPECTED_RECEIPT_BYTES, { exclusive: true });
        assert.equal(wr.bytesWritten, 9);
        return { ok: true };
      },
    });
    assert.equal(handleExec.ok, true);
    assert.equal(fs.readFileSync(path.join(wsDir, 'allowed.txt'), 'ascii'), 'BRIDGE_OK');

    // TOCTOU 测试：审批通过入队后、执行前把目标子目录替换为指向外部的 junction，写前复核必须拦截并置为 blocked
    const subDir = path.join(wsDir, 'stage');
    fs.mkdirSync(subDir, { recursive: true });
    const toctouJob = await coordination.submitJob({
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      kind: 'task',
      originInstanceId: origin.hostInstanceId,
      targetInstanceId: target.hostInstanceId,
      title: 'TOCTOU guard test',
      body: 'Write inside stage',
      payload: {
        execution: {
          workspace: 'ws_safe',
          operations: ['create_file'],
          scope: { paths: ['stage/out.txt'] },
        },
      },
    }, { authenticatedHostInstanceId: origin.hostInstanceId });
    assert.equal(toctouJob.ok, true);

    const toctouSig = buildSignedDecision(origin.privateKey, origin.keyId, toctouJob.job.pendingApproval);
    const queued = await coordination.submitDecision(toctouJob.jobId, toctouSig, {
      kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
      autoExecute: false,
    });
    assert.equal(queued.ok, true);
    assert.equal(queued.status, 'execution_queued');

    fs.rmdirSync(subDir);
    fs.symlinkSync(outsideDir, subDir, process.platform === 'win32' ? 'junction' : 'dir');

    let runnerCalled = false;
    const toctouExec = await coordination.executeQueuedJob(toctouJob.jobId, {
      executionRunner: async () => { runnerCalled = true; return { ok: true }; },
    });
    assert.equal(toctouExec.ok, false);
    assert.equal(toctouExec.code, 'SYMLINK_FORBIDDEN');
    assert.equal(runnerCalled, false);
    assert.equal(coordination.showJob(toctouJob.jobId, { isTrustedLocal: true }).job.status, 'blocked');

    // verifyReceiptFile 严格拒收：BOM / LF / CRLF / 错字节 / 额外产物 / 硬链接
    const testReceiptCase = (fn, expectCode) => {
      const dir = makeTempDir('w7-rcpt-');
      try {
        fn(dir);
        const res = verifyReceiptFile(dir, 'receipt.txt');
        assert.equal(res.ok, false, `expected failure ${expectCode}`);
        assert.equal(res.code, expectCode);
      } finally {
        fs.rmSync(dir, { recursive: true, force: true });
      }
    };

    testReceiptCase((d) => fs.writeFileSync(path.join(d, 'receipt.txt'), Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), EXPECTED_RECEIPT_BYTES])), 'RECEIPT_HAS_BOM');
    testReceiptCase((d) => fs.writeFileSync(path.join(d, 'receipt.txt'), Buffer.from('BRIDGE_OK\n', 'ascii')), 'RECEIPT_HAS_NEWLINE');
    testReceiptCase((d) => fs.writeFileSync(path.join(d, 'receipt.txt'), Buffer.from('BRIDGE_OK\r\n', 'ascii')), 'RECEIPT_HAS_NEWLINE');
    testReceiptCase((d) => fs.writeFileSync(path.join(d, 'receipt.txt'), Buffer.from('BRIDGE_NO', 'ascii')), 'RECEIPT_BYTES_MISMATCH');
    testReceiptCase((d) => {
      fs.writeFileSync(path.join(d, 'receipt.txt'), EXPECTED_RECEIPT_BYTES);
      fs.writeFileSync(path.join(d, 'extra.tmp'), 'noise');
    }, 'EXTRA_ARTIFACTS_FOUND');
    testReceiptCase((d) => {
      const targetFile = path.join(outsideDir, 'hardlink-src.txt');
      fs.writeFileSync(targetFile, EXPECTED_RECEIPT_BYTES);
      fs.linkSync(targetFile, path.join(d, 'receipt.txt'));
    }, 'RECEIPT_IS_HARDLINK');

    // P1-7 Round 2：验证 openSafeFile 绝不把 O_TRUNC 传给 fs.openSync（仅在 fstatSync 验真后调用 ftruncateSync），
    // 且当文件存在硬链接/校验失败时原始文件内容 100% 不被截断！
    {
      const truncDir = makeTempDir('w7-trunc-');
      try {
        const truncReal = fs.realpathSync.native(truncDir);
        const truncRootStat = fs.lstatSync(truncReal);
        const truncHandle = createSafeWorkspaceHandle({
          workspaceId: 'ws_trunc',
          realRoot: truncReal,
          dev: truncRootStat.dev,
          ino: truncRootStat.ino,
        }, {
          paths: ['overwrite.txt', 'hardlink.txt'],
          maxWriteBytes: 64,
        });

        // 1) 硬链接文件调用带 O_TRUNC 的打开：必须拒绝 HARDLINK_FORBIDDEN，且外部源文件数据绝对不能被清空！
        const srcKeep = path.join(outsideDir, 'keep-intact.txt');
        fs.writeFileSync(srcKeep, 'KEEP_INTACT_DATA', 'utf8');
        fs.linkSync(srcKeep, path.join(truncReal, 'hardlink.txt'));
        assert.throws(
          () => truncHandle.openSafeFile('hardlink.txt', fs.constants.O_WRONLY | fs.constants.O_CREAT | fs.constants.O_TRUNC),
          { code: 'HARDLINK_FORBIDDEN' },
        );
        assert.equal(fs.readFileSync(srcKeep, 'utf8'), 'KEEP_INTACT_DATA');

        // 2) 对合法普通文件调用 'w'（非 exclusive）：拦截并检查传给 fs.openSync 的 flags 绝对不含 O_TRUNC，
        //    但在 fstatSync 验真后经 ftruncateSync 成功截断并覆写！
        const targetOverwrite = path.join(truncReal, 'overwrite.txt');
        fs.writeFileSync(targetOverwrite, 'OLD_LONGER_CONTENT_1234567890', 'utf8');
        const origOpenSync = fs.openSync;
        const observedFlags = [];
        fs.openSync = function wrappedOpenSync(p, flags, mode) {
          observedFlags.push(flags);
          return origOpenSync.call(this, p, flags, mode);
        };
        try {
          const wr2 = truncHandle.writeSafeFile('overwrite.txt', EXPECTED_RECEIPT_BYTES, { exclusive: false });
          assert.equal(wr2.bytesWritten, 9);
        } finally {
          fs.openSync = origOpenSync;
        }
        assert.equal(observedFlags.length, 1);
        assert.equal(observedFlags[0] & fs.constants.O_TRUNC, 0, 'O_TRUNC must be stripped before fs.openSync');
        assert.equal(fs.readFileSync(targetOverwrite, 'ascii'), 'BRIDGE_OK');
      } finally {
        fs.rmSync(truncDir, { recursive: true, force: true });
      }
    }

    // P1-7 Round 2：verifyReceiptFile 严格比对初始注册工作区对象身份（dev / ino / realRoot），不匹配必须拒绝 WORKSPACE_IDENTITY_MISMATCH！
    {
      const idDir = makeTempDir('w7-rootid-');
      try {
        fs.writeFileSync(path.join(idDir, 'receipt.txt'), EXPECTED_RECEIPT_BYTES);
        const realIdDir = fs.realpathSync.native(idDir);
        const st = fs.lstatSync(realIdDir);

        const matchOk = verifyReceiptFile(idDir, 'receipt.txt', {
          expectedWorkspaceIdentity: { dev: st.dev, ino: st.ino, realRoot: realIdDir },
        });
        assert.equal(matchOk.ok, true);

        const badDev = verifyReceiptFile(idDir, 'receipt.txt', {
          expectedWorkspaceIdentity: { dev: st.dev + 1, ino: st.ino, realRoot: realIdDir },
        });
        assert.equal(badDev.ok, false);
        assert.equal(badDev.code, 'WORKSPACE_IDENTITY_MISMATCH');

        if (st.ino) {
          const badIno = verifyReceiptFile(idDir, 'receipt.txt', {
            expectedWorkspaceIdentity: { dev: st.dev, ino: st.ino + 123456, realRoot: realIdDir },
          });
          assert.equal(badIno.ok, false);
          assert.equal(badIno.code, 'WORKSPACE_IDENTITY_MISMATCH');
        }
      } finally {
        fs.rmSync(idDir, { recursive: true, force: true });
      }
    }

    // 预存在 receipt.txt 被独立验收前置拦截
    const preDir = makeTempDir('w7-preexist-');
    try {
      fs.writeFileSync(path.join(preDir, 'receipt.txt'), EXPECTED_RECEIPT_BYTES);
      const verifier = createVerificationEngine({
        pairingRegistry: pairing,
        coordination,
        readonly: false,
        ...makeTestCapabilityProbes(),
      });
      const preRes = await verifier.startVerificationLoop({
        harnessId: 'codex',
        originInstanceId: origin.hostInstanceId,
        targetInstanceId: target.hostInstanceId,
        workspaceDir: preDir,
        awaitCompletion: true,
        originSigner: async ({ pendingApproval }) => buildSignedDecision(origin.privateKey, origin.keyId, pendingApproval),
        executionRunner: makeTestReceiptExecutor(),
      });
      assert.equal(preRes.ok, false);
      assert.equal(preRes.failureCode, 'PREEXISTING_RECEIPT_FILE');
    } finally {
      fs.rmSync(preDir, { recursive: true, force: true });
    }
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
    fs.rmSync(wsDir, { recursive: true, force: true });
    fs.rmSync(outsideDir, { recursive: true, force: true });
  }
});

// ============================================================================
// 5. 限流、10 分钟去重、定点取消（不触碰活跃桌面聊天）与回执丢失中断对账
// ============================================================================
test('5. Rate limits, 10-min canonical dedup, targeted cancel isolation (never touches active desktop chat) & receipt-lost interrupted state', async () => {
  const dataDir = makeTempDir('w7-ops-');
  const wsDir = makeTempDir('w7-ops-ws-');
  const cancelCalls = [];

  try {
    const pairing = createPairingRegistry({ dataDir, readonly: false });
    const origin = pairHost(pairing, 'antigravity', 'Origin');
    const target = pairHost(pairing, 'dsh', 'DSH Target');
    const coordination = createCoordinationEngine({
      pairingRegistry: pairing,
      dataDir,
      readonly: false,
      draftRunner: makeTestDraftRunner(),
      deliveryNotifier: makeTestDeliveryNotifier(),
      maxCreationsPerMin: 5,
      targetedCancelHandler: async (spec) => { cancelCalls.push(spec); },
    });
    assert.equal(coordination.registerWorkspace({ workspaceId: 'ws_ops', rootPath: wsDir }).ok, true);

    const mkJob = (n) => coordination.submitJob({
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      kind: 'task',
      originInstanceId: origin.hostInstanceId,
      targetInstanceId: target.hostInstanceId,
      title: `Job ${n}`,
      body: `Body ${n}`,
      payload: {
        execution: { workspace: 'ws_ops', operations: ['create_file'], scope: { paths: [`f${n}.txt`] } },
      },
    }, { authenticatedHostInstanceId: origin.hostInstanceId });

    // 10 分钟规范化去重
    const j1 = await mkJob(1);
    assert.equal(j1.ok, true);
    const j1Dup = await mkJob(1);
    assert.equal(j1Dup.ok, false);
    assert.equal(j1Dup.statusCode, 409);
    assert.equal(j1Dup.code, 'DUPLICATE_JOB_REQUEST');
    assert.equal(j1Dup.existingJobId, j1.jobId);

    // 定点取消校验：错误 runId 拒绝，正确标识取消且 fallbackToActiveDesktopChat === false
    let releaseRunner;
    const runnerStarted = new Promise((res) => { releaseRunner = res; });
    let holdResolve;
    const holdPromise = new Promise((res) => { holdResolve = res; });

    const sig1 = buildSignedDecision(origin.privateKey, origin.keyId, j1.job.pendingApproval);
    const execPromise = coordination.submitDecision(j1.jobId, sig1, {
      kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
      executionRunner: async ({ abortSignal }) => {
        releaseRunner();
        await holdPromise;
        return { ok: !abortSignal.aborted };
      },
    });
    await runnerStarted;

    const activeSnap = coordination.showJob(j1.jobId, { isTrustedLocal: true }).job;
    assert.equal(activeSnap.status, 'executing');

    // P1-1 Round 2：cancelJob 不传 context（omitted/null）必须 fail-closed 返回 403 FORBIDDEN_JOB_CANCEL！
    const noCtxCancel = await coordination.cancelJob(j1.jobId);
    assert.equal(noCtxCancel.ok, false);
    assert.equal(noCtxCancel.statusCode, 403);
    assert.equal(noCtxCancel.code, 'FORBIDDEN_JOB_CANCEL');

    const nullCtxCancel = await coordination.cancelJob(j1.jobId, { runId: activeSnap.runId }, null);
    assert.equal(nullCtxCancel.ok, false);
    assert.equal(nullCtxCancel.statusCode, 403);
    assert.equal(nullCtxCancel.code, 'FORBIDDEN_JOB_CANCEL');

    const wrongCancel = await coordination.cancelJob(
      j1.jobId,
      { runId: 'run_wrong_999' },
      { authenticatedHostInstanceId: origin.hostInstanceId },
    );
    assert.equal(wrongCancel.ok, false);
    assert.equal(wrongCancel.code, 'CANCEL_TARGET_MISMATCH');

    const okCancel = await coordination.cancelJob(j1.jobId, {
      runId: activeSnap.runId,
      isolatedSessionId: activeSnap.isolatedSessionId,
      connectionEpoch: activeSnap.connectionEpoch,
      reason: 'user-stop',
    }, { authenticatedHostInstanceId: origin.hostInstanceId });
    assert.equal(okCancel.ok, true);
    assert.equal(okCancel.status, 'interrupted');
    assert.equal(okCancel.cancelTarget.fallbackToActiveDesktopChat, false);
    assert.equal(cancelCalls.length, 1);
    assert.equal(cancelCalls[0].isolatedSessionId, activeSnap.isolatedSessionId);

    holdResolve();
    await execPromise;

    // 速率限制（5 次/分钟，第 6 次触发 429）
    const results = [];
    for (let i = 2; i <= 7; i += 1) {
      results.push(await mkJob(i));
    }
    assert.ok(results.some((r) => !r.ok && r.statusCode === 429 && r.code === 'RATE_LIMIT_EXCEEDED'));

    // 执行回执丢失 -> interrupted + reconciliationRequired
    const jOk = results.find((r) => r.ok);
    const sigLost = buildSignedDecision(origin.privateKey, origin.keyId, jOk.job.pendingApproval);
    const lostRes = await coordination.submitDecision(jOk.jobId, sigLost, {
      kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
      executionRunner: async () => ({ ok: false, receiptLost: true, code: 'WS_DROPPED_POST_WRITE' }),
    });
    assert.equal(lostRes.ok, false);
    assert.equal(lostRes.code, 'EXECUTION_RECEIPT_LOST');
    const afterLost = coordination.showJob(jOk.jobId, { isTrustedLocal: true }).job;
    assert.equal(afterLost.status, 'interrupted');
    assert.equal(afterLost.reconciliationRequired, true);
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
    fs.rmSync(wsDir, { recursive: true, force: true });
  }
});

// ============================================================================
// 6. P1-6（零假成功能力）+ P1-8（异步预检 await 期间暂停/吊销即时中止执行）回归
// ============================================================================
test('6. P1-6 fail-closed missing capabilities & P1-8 post-await re-verification blocks execution on mid-flight pause or key revocation', async () => {
  const dataDir = makeTempDir('w7-p168-');
  const wsDir = makeTempDir('w7-p168-ws-');

  try {
    const pairing = createPairingRegistry({ dataDir, readonly: false });
    const origin = pairHost(pairing, 'native', 'Origin');
    const target = pairHost(pairing, 'codex', 'Target');

    // ── P1-6A：未注入 draftRunner -> fail-closed DRAFT_RUNNER_UNAVAILABLE（绝不假装 readOnlyVerified）
    const bareCoord = createCoordinationEngine({ pairingRegistry: pairing, dataDir, readonly: false });
    assert.equal(bareCoord.registerWorkspace({ workspaceId: 'ws_bare', rootPath: wsDir }).ok, true);
    const noDraftRes = await bareCoord.submitJob({
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      kind: 'task',
      targetInstanceId: target.hostInstanceId,
      title: 'No draft runner',
      body: 'Should fail-closed',
      payload: {
        execution: { workspace: 'ws_bare', operations: ['create_file'], scope: { paths: ['a.txt'] } },
      },
    }, { authenticatedHostInstanceId: origin.hostInstanceId });
    assert.equal(noDraftRes.ok, false);
    assert.equal(noDraftRes.statusCode, 503);
    assert.equal(noDraftRes.code, 'DRAFT_RUNNER_UNAVAILABLE');

    // ── P1-6B：有 draftRunner 但无 deliveryNotifier -> 必须停在 return_unconfirmed（绝不自动确认送达）
    const noNotifierCoord = createCoordinationEngine({
      pairingRegistry: pairing,
      dataDir: makeTempDir('w7-p16b-'),
      readonly: false,
      draftRunner: makeTestDraftRunner(),
    });
    assert.equal(noNotifierCoord.registerWorkspace({ workspaceId: 'ws_nn', rootPath: wsDir }).ok, true);
    const unconfRes = await noNotifierCoord.submitJob({
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      kind: 'task',
      targetInstanceId: target.hostInstanceId,
      title: 'No delivery notifier',
      body: 'Must stay return_unconfirmed',
      payload: {
        execution: { workspace: 'ws_nn', operations: ['create_file'], scope: { paths: ['b.txt'] } },
      },
    }, { authenticatedHostInstanceId: origin.hostInstanceId });
    assert.equal(unconfRes.ok, true);
    assert.equal(unconfRes.status, 'return_unconfirmed');

    // 显式 confirmDraftReturn 后，若仍未注入 executionRunner -> 审批后执行 fail-closed EXECUTOR_UNAVAILABLE（绝不标记 completed！）
    assert.equal(noNotifierCoord.confirmDraftReturn(unconfRes.jobId).ok, true);
    const noExecSig = buildSignedDecision(origin.privateKey, origin.keyId, unconfRes.job.pendingApproval);
    const noExecRes = await noNotifierCoord.submitDecision(unconfRes.jobId, noExecSig, {
      kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
    });
    assert.equal(noExecRes.ok, false);
    assert.equal(noExecRes.statusCode, 503);
    assert.equal(noExecRes.code, 'EXECUTOR_UNAVAILABLE');
    assert.equal(noNotifierCoord.showJob(unconfRes.jobId, { isTrustedLocal: true }).job.status, 'blocked');

    // ── P1-6C：verification.mjs 缺真实能力探针 -> not_probed (passed: false)；缺显式隔离 executor -> EXECUTOR_REQUIRED（Core 绝不代写 receipt.txt）
    const fullCoord = createCoordinationEngine({
      pairingRegistry: pairing,
      dataDir: makeTempDir('w7-p16c-'),
      readonly: false,
      draftRunner: makeTestDraftRunner(),
      deliveryNotifier: makeTestDeliveryNotifier(),
    });
    const unprobedVerifier = createVerificationEngine({ pairingRegistry: pairing, coordination: fullCoord, readonly: false });
    const unprobedRes = await unprobedVerifier.startVerificationLoop({
      harnessId: 'codex',
      originInstanceId: origin.hostInstanceId,
      targetInstanceId: target.hostInstanceId,
      awaitCompletion: true,
      originSigner: async ({ pendingApproval }) => buildSignedDecision(origin.privateKey, origin.keyId, pendingApproval),
      executionRunner: makeTestReceiptExecutor(),
    });
    assert.equal(unprobedRes.ok, false);
    assert.equal(unprobedRes.failureCode, 'CAPABILITY_NOT_PROBED');
    assert.equal(unprobedRes.evidence.probes.mcp.status, 'not_probed');
    assert.equal(unprobedRes.evidence.probes.mcp.passed, false);

    const probedNoExecVerifier = createVerificationEngine({
      pairingRegistry: pairing,
      coordination: fullCoord,
      readonly: false,
      ...makeTestCapabilityProbes(),
    });
    const noVerExecRes = await probedNoExecVerifier.startVerificationLoop({
      harnessId: 'codex',
      originInstanceId: origin.hostInstanceId,
      targetInstanceId: target.hostInstanceId,
      awaitCompletion: true,
      originSigner: async ({ pendingApproval }) => buildSignedDecision(origin.privateKey, origin.keyId, pendingApproval),
    });
    assert.equal(noVerExecRes.ok, false);
    assert.equal(noVerExecRes.failureCode, 'EXECUTOR_REQUIRED');

    // ── P1-8A：异步 targetOnlineChecker await 期间触发 pause -> 绝不进入 executing，executor 0 次调用！
    let midFlightHook = null;
    const p18Coord = createCoordinationEngine({
      pairingRegistry: pairing,
      dataDir: makeTempDir('w7-p18-'),
      readonly: false,
      draftRunner: makeTestDraftRunner(),
      deliveryNotifier: makeTestDeliveryNotifier(),
      targetOnlineChecker: async () => {
        if (typeof midFlightHook === 'function') {
          const fn = midFlightHook;
          midFlightHook = null;
          await fn();
        }
        return true;
      },
    });
    assert.equal(p18Coord.registerWorkspace({ workspaceId: 'ws_p18', rootPath: wsDir }).ok, true);

    const jobPauseRace = await p18Coord.submitJob({
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      kind: 'task',
      targetInstanceId: target.hostInstanceId,
      title: 'P1-8 pause during async checkOnline',
      body: 'Must abort before executing',
      payload: {
        execution: { workspace: 'ws_p18', operations: ['create_file'], scope: { paths: ['p18a.txt'] } },
      },
    }, { authenticatedHostInstanceId: origin.hostInstanceId });
    assert.equal(jobPauseRace.ok, true);

    let pauseRaceExecCalls = 0;
    midFlightHook = async () => {
      p18Coord.pause({ reason: 'mid-flight-emergency-pause' });
    };
    const pauseRaceRes = await p18Coord.submitDecision(
      jobPauseRace.jobId,
      buildSignedDecision(origin.privateKey, origin.keyId, jobPauseRace.job.pendingApproval),
      {
        kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
        executionRunner: async () => { pauseRaceExecCalls += 1; return { ok: true }; },
      },
    );
    assert.equal(pauseRaceRes.ok, false);
    assert.equal(pauseRaceRes.code, 'COORDINATION_PAUSED');
    assert.equal(pauseRaceExecCalls, 0);
    assert.equal(p18Coord.showJob(jobPauseRace.jobId, { isTrustedLocal: true }).job.status, 'execution_queued');
    p18Coord.resume({ reason: 'clear-pause-for-next-test' });

    // ── P1-8B：异步 targetOnlineChecker await 期间触发密钥吊销 -> 绝不进入 executing，executor 0 次调用！
    const revocableOrigin = pairHost(pairing, 'dsh', 'Revocable Origin');
    const jobRevokeRace = await p18Coord.submitJob({
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      kind: 'task',
      targetInstanceId: target.hostInstanceId,
      title: 'P1-8 revoke during async checkOnline',
      body: 'Must abort before executing',
      payload: {
        execution: { workspace: 'ws_p18', operations: ['create_file'], scope: { paths: ['p18b.txt'] } },
      },
    }, { authenticatedHostInstanceId: revocableOrigin.hostInstanceId });
    assert.equal(jobRevokeRace.ok, true);

    let revokeRaceExecCalls = 0;
    midFlightHook = async () => {
      pairing.handlePairAction('dsh', {
        action: 'revoke',
        hostInstanceId: revocableOrigin.hostInstanceId,
        reason: 'mid-flight-revocation',
      });
    };
    const revokeRaceRes = await p18Coord.submitDecision(
      jobRevokeRace.jobId,
      buildSignedDecision(revocableOrigin.privateKey, revocableOrigin.keyId, jobRevokeRace.job.pendingApproval),
      {
        kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
        executionRunner: async () => { revokeRaceExecCalls += 1; return { ok: true }; },
      },
    );
    assert.equal(revokeRaceRes.ok, false);
    assert.equal(revokeRaceExecCalls, 0);
    const revAfter = p18Coord.showJob(jobRevokeRace.jobId, { isTrustedLocal: true }).job;
    assert.notEqual(revAfter.status, 'executing');
    assert.notEqual(revAfter.status, 'completed');
    assert.equal(revAfter.status, 'blocked');
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
    fs.rmSync(wsDir, { recursive: true, force: true });
  }
});

// ============================================================================
// 7. 联邦硬分流、旧路由隔离 + P1-1 HTTP 严格同源/Loopback/防伪造/归属授权端到端
// ============================================================================
test('7. Federation Wave 7 shunting, legacy isolation & P1-1 HTTP strict origin/loopback/no-body-stamp/ownership enforcement', async () => {
  const dataDir = makeTempDir('w7-http-');
  const wsDir = makeTempDir('w7-http-ws-');

  let legacySessionDeliverCalls = 0;
  const fakeControl = {
    snapshot: () => [{ id: 'agy-1', host: 'antigravity', caps: ['agy-session', 'federation'] }],
    exec: async () => {
      legacySessionDeliverCalls += 1;
      return { ok: true, delivered: true, resolvedSessionId: 'legacy-sid-1' };
    },
  };

  let server = null;
  try {
    const pairing = createPairingRegistry({ dataDir, readonly: false });
    const origin = pairHost(pairing, 'native', 'Native');
    const target = pairHost(pairing, 'codex', 'Codex');
    const bystander = pairHost(pairing, 'opencode', 'Bystander');

    const coordination = createCoordinationEngine({
      pairingRegistry: pairing,
      dataDir,
      readonly: false,
      draftRunner: makeTestDraftRunner(),
      deliveryNotifier: makeTestDeliveryNotifier(),
      executionRunner: makeTestReceiptExecutor(),
    });
    assert.equal(coordination.registerWorkspace({ workspaceId: 'ws_http', rootPath: wsDir }).ok, true);

    const verification = createVerificationEngine({
      pairingRegistry: pairing,
      coordination,
      readonly: false,
      ...makeTestCapabilityProbes(),
      defaultOriginSigner: async ({ pendingApproval }) =>
        buildSignedDecision(origin.privateKey, origin.keyId, pendingApproval, { choice: 'approve' }),
      defaultExecutionRunner: makeTestReceiptExecutor(),
    });

    const sessionRouter = createSessionRouter({ dataDir, control: fakeControl, readonly: false });
    const mesh = createFederationMesh({ dataDir, control: fakeControl, sessionRouter, coordination });

    // 7A. P1-1：coordination.submitJob 缺 authenticatedHostInstanceId 绝不回退自报 originInstanceId/fromPeer
    const unauthOriginJob = await coordination.submitJob({
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      kind: 'task',
      fromPeer: origin.hostInstanceId,
      originInstanceId: origin.hostInstanceId,
      targetInstanceId: target.hostInstanceId,
      title: 'Unauthenticated origin',
      body: 'Must fail ORIGIN_AUTH_REQUIRED',
      payload: {
        execution: { workspace: 'ws_http', operations: ['create_file'], scope: { paths: ['x.txt'] } },
      },
    }, {});
    assert.equal(unauthOriginJob.ok, false);
    assert.equal(unauthOriginJob.statusCode, 401);
    assert.equal(unauthOriginJob.code, 'ORIGIN_AUTH_REQUIRED');

    // 7B. session-router 直接拒绝 Wave 7 载荷
    const directLeak = await sessionRouter.deliverToHostSession({
      host: 'antigravity',
      message: 'Should be blocked',
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      payload: { execution: { workspace: 'ws_http', operations: ['create_file'], scope: { paths: ['a.txt'] } } },
    });
    assert.equal(directLeak.ok, false);
    assert.equal(directLeak.code, 'WAVE7_SESSION_ROUTE_FORBIDDEN');
    assert.equal(legacySessionDeliverCalls, 0);

    // 7C. mesh.sendMessage 与 MCP 收到非法 Wave 7 意图均 fail-closed 拒绝，绝不降级走 session-router
    const invalidWave7Mesh = await mesh.sendMessage({
      fromPeer: origin.hostInstanceId,
      toPeer: 'antigravity',
      kind: 'task',
      title: 'Invalid Wave 7 intent',
      body: 'Bad scope should never fall back to legacy session delivery',
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      deliverToSession: true,
      payload: {
        execution: { workspace: 'ws_http', operations: ['create_file'], scope: { paths: ['../escape.txt'] } },
      },
    }, { authenticatedHostInstanceId: origin.hostInstanceId });
    assert.equal(invalidWave7Mesh.ok, false);
    assert.equal(invalidWave7Mesh.code, 'PATH_TRAVERSAL_FORBIDDEN');
    assert.equal(legacySessionDeliverCalls, 0);

    const mcpResText = await handleFederationMcpTool('soul_federation_send', {
      fromPeer: origin.hostInstanceId,
      toPeer: 'broadcast',
      kind: 'task',
      title: 'Broadcast Wave 7 forbidden',
      body: 'Must fail-closed',
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      payload: {
        execution: { workspace: 'ws_http', operations: ['read'], scope: { paths: ['a.txt'] } },
      },
    }, {
      mesh,
      sessionRouter,
      coordination,
      readonly: false,
      authContext: { authenticatedHostInstanceId: origin.hostInstanceId },
    });
    const mcpRes = JSON.parse(mcpResText);
    assert.equal(mcpRes.ok, false);
    assert.equal(mcpRes.code, 'BROADCAST_FORBIDDEN');
    assert.equal(legacySessionDeliverCalls, 0);

    // 7D. 模拟非 loopback 远端 IP 请求敏感 GET 路由 -> 必须拒绝 403 FORBIDDEN_NON_LOOPBACK
    {
      const fakeReq = Object.assign(new EventEmitter(), {
        method: 'GET',
        url: '/api/federation/jobs',
        headers: { host: '127.0.0.1:7310' },
        socket: { remoteAddress: '192.168.1.99' },
      });
      let status = 0;
      let rawBody = '';
      const fakeRes = {
        writeHead(code) { status = code; },
        end(chunk) { rawBody = String(chunk || ''); },
      };
      await handleWave7CoordinationApi(fakeReq, fakeRes, '/api/federation/jobs', {
        coordination,
        authContext: { isTrustedLocal: true },
      });
      assert.equal(status, 403);
      assert.equal(JSON.parse(rawBody).code, 'FORBIDDEN_NON_LOOPBACK');
    }

    // 7E. 启动真实 HTTP 服务测试 P1-1 & P1-2 全量门禁
    const testToken = 'mock-wave7-session-token';
    let isRo = false;
    let currentAuthContext = {
      authenticatedHostInstanceId: origin.hostInstanceId,
      isTrustedLocal: false,
      trustedLocalUi: false,
    };

    server = http.createServer(async (req, res) => {
      const u = new URL(req.url, 'http://127.0.0.1');
      const handled = await handleFederationApi(req, res, u.pathname, {
        mesh,
        sessionRouter,
        pairing,
        coordination,
        verification,
        auth: testToken,
        requireAuthForWave7: true,
        readonly: isRo,
        authContext: currentAuthContext,
      });
      if (!handled) {
        res.writeHead(404);
        res.end('not-found');
      }
    });
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const port = server.address().port;
    const baseUrl = `http://127.0.0.1:${port}`;
    const authHeaders = { 'x-soul-token': testToken };

    // 未带 token -> 401
    const unauth = await httpJson(baseUrl, 'POST', '/api/harnesses/codex/pair', { action: 'begin' });
    assert.equal(unauth.status, 401);

    // P1-1：同 loopback hostname 但不同端口的 Origin -> 必须拒绝 403 FORBIDDEN_ORIGIN！
    const wrongPortOrigin = await httpJson(baseUrl, 'POST', '/api/harnesses/codex/pair', { action: 'begin' }, {
      ...authHeaders,
      origin: `http://127.0.0.1:${port === 65534 ? 65533 : port + 1}`,
    });
    assert.equal(wrongPortOrigin.status, 403);
    assert.equal(wrongPortOrigin.body.code, 'FORBIDDEN_ORIGIN');

    // P1-1：同 hostname + 同端口但不同 scheme (https vs http) -> 必须拒绝 403 FORBIDDEN_ORIGIN！
    const wrongSchemeOrigin = await httpJson(baseUrl, 'POST', '/api/harnesses/codex/pair', { action: 'begin' }, {
      ...authHeaders,
      origin: `https://127.0.0.1:${port}`,
    });
    assert.equal(wrongSchemeOrigin.status, 403);
    assert.equal(wrongSchemeOrigin.body.code, 'FORBIDDEN_ORIGIN');

    // P1-1：敏感 GET 携带跨端口 Origin -> 必须拒绝 403 FORBIDDEN_ORIGIN！
    const badGetOrigin = await httpJson(baseUrl, 'GET', '/api/federation/jobs', null, {
      ...authHeaders,
      origin: 'http://127.0.0.1:9999',
    });
    assert.equal(badGetOrigin.status, 403);
    assert.equal(badGetOrigin.body.code, 'FORBIDDEN_ORIGIN');

    // P1-1：非 trustedLocal 调用 pause（即便伪造 x-soul-trusted-local: 1 请求头）-> 必须拒绝 403 TRUSTED_LOCAL_REQUIRED！
    const unauthPause = await httpJson(baseUrl, 'POST', '/api/federation/coordination/pause', { paused: true }, {
      ...authHeaders,
      'x-soul-trusted-local': '1',
    });
    assert.equal(unauthPause.status, 403);
    assert.equal(unauthPause.body.code, 'TRUSTED_LOCAL_REQUIRED');

    // 只读模式 -> 403 SOUL_READONLY
    isRo = true;
    currentAuthContext = { isTrustedLocal: true, trustedLocalUi: true, authenticatedHostInstanceId: origin.hostInstanceId };
    const roRes = await httpJson(baseUrl, 'POST', '/api/federation/coordination/pause', { paused: true }, authHeaders);
    assert.equal(roRes.status, 403);
    assert.equal(roRes.body.code, 'SOUL_READONLY');
    isRo = false;

    // P1-2：HTTP 配对流程（受信本地 UI 拿单次 confirmationToken；裸布尔拒绝）
    const kpHttp = genEd25519Pair();
    const pairBeg = await httpJson(baseUrl, 'POST', '/api/harnesses/opencode/pair', {
      action: 'begin',
      publicKey: kpHttp.publicKeyPem,
      label: 'OpenCode HTTP',
    }, { ...authHeaders, origin: baseUrl });
    assert.equal(pairBeg.status, 200);
    assert.ok(pairBeg.body.confirmationToken);

    const pairBareFail = await httpJson(baseUrl, 'POST', '/api/harnesses/opencode/pair', {
      action: 'confirm',
      challengeId: pairBeg.body.challengeId,
      signature: signEd25519(kpHttp.privateKey, pairBeg.body.challengePayload),
      localUserConfirmed: true,
    }, { ...authHeaders, origin: baseUrl });
    assert.equal(pairBareFail.status, 403);
    assert.equal(pairBareFail.body.code, 'UI_CONFIRMATION_REQUIRED');

    const pairConf = await httpJson(baseUrl, 'POST', '/api/harnesses/opencode/pair', {
      action: 'confirm',
      challengeId: pairBeg.body.challengeId,
      signature: signEd25519(kpHttp.privateKey, pairBeg.body.challengePayload),
      confirmationToken: pairBeg.body.confirmationToken,
    }, { ...authHeaders, origin: baseUrl });
    assert.equal(pairConf.status, 200);
    assert.equal(pairConf.body.status, 'active');

    // HTTP 创建作业、检查请求体伪造 kernelStamp 被拒、检查旁观者 cancel 被拒
    currentAuthContext = { authenticatedHostInstanceId: origin.hostInstanceId, isTrustedLocal: false, trustedLocalUi: false };
    const jobPost = await httpJson(baseUrl, 'POST', '/api/federation/jobs', {
      coordinationVersion: COORDINATION_PROTOCOL_VERSION,
      kind: 'task',
      targetInstanceId: target.hostInstanceId,
      title: 'HTTP coord job',
      body: 'Approve via HTTP',
      payload: {
        execution: { workspace: 'ws_http', operations: ['create_file'], scope: { paths: ['receipt.txt'], maxWriteBytes: 9 } },
      },
    }, authHeaders);
    assert.equal(jobPost.status, 201);
    assert.equal(jobPost.body.status, 'awaiting_origin');

    const jobGet = await httpJson(baseUrl, 'GET', `/api/federation/jobs/${jobPost.body.jobId}`, null, authHeaders);
    assert.equal(jobGet.status, 200);
    assert.equal(jobGet.body.job.revisionHash, jobPost.body.revisionHash);

    // 旁观者实例查看 & 取消他人作业 -> 均 403
    currentAuthContext = { authenticatedHostInstanceId: bystander.hostInstanceId, isTrustedLocal: false, trustedLocalUi: false };
    const forbiddenGet = await httpJson(baseUrl, 'GET', `/api/federation/jobs/${jobPost.body.jobId}`, null, authHeaders);
    assert.equal(forbiddenGet.status, 403);
    const forbiddenCancel = await httpJson(baseUrl, 'POST', `/api/federation/jobs/${jobPost.body.jobId}/cancel`, { reason: 'hijack' }, authHeaders);
    assert.equal(forbiddenCancel.status, 403);
    assert.equal(forbiddenCancel.body.code, 'FORBIDDEN_JOB_CANCEL');

    // P1-1：POST /decision 请求体携带自报 kernelStamp -> 必须拒绝 403 FORGED_KERNEL_STAMP！
    currentAuthContext = { authenticatedHostInstanceId: origin.hostInstanceId, isTrustedLocal: false, trustedLocalUi: false };
    const decPayload = buildSignedDecision(origin.privateKey, origin.keyId, jobGet.body.job.pendingApproval);
    const forgedStampPost = await httpJson(baseUrl, 'POST', `/api/federation/jobs/${jobPost.body.jobId}/decision`, {
      ...decPayload,
      kernelStamp: { stampedBy: 'kernel', spoofAttemptDetected: false },
    }, authHeaders);
    assert.equal(forgedStampPost.status, 403);
    assert.equal(forgedStampPost.body.code, 'FORGED_KERNEL_STAMP');

    // 合法审批执行
    const decPost = await httpJson(baseUrl, 'POST', `/api/federation/jobs/${jobPost.body.jobId}/decision`, decPayload, authHeaders);
    assert.equal(decPost.status, 200);
    assert.equal(decPost.body.status, 'completed');

    // 受信本地控制面紧急暂停 & 恢复
    currentAuthContext = { isTrustedLocal: true, trustedLocalUi: true, authenticatedHostInstanceId: origin.hostInstanceId };
    const pauseRes = await httpJson(baseUrl, 'POST', '/api/federation/coordination/pause', { paused: true, reason: 'drill' }, authHeaders);
    assert.equal(pauseRes.status, 200);
    assert.equal(pauseRes.body.paused, true);
    const resumeRes = await httpJson(baseUrl, 'POST', '/api/federation/coordination/pause', { paused: false, reason: 'done' }, authHeaders);
    assert.equal(resumeRes.status, 200);
    assert.equal(resumeRes.body.paused, false);
    assert.equal(resumeRes.body.autoReplayedApprovals, 0);

    // 发起隔离 9 字节闭环验收 POST /api/harnesses/:id/verify-loop (202) + GET status
    const verStart = await httpJson(baseUrl, 'POST', '/api/harnesses/codex/verify-loop', {
      originInstanceId: origin.hostInstanceId,
      targetInstanceId: target.hostInstanceId,
    }, authHeaders);
    assert.equal(verStart.status, 202);
    assert.ok(verStart.body.verificationId);

    let verStatus = null;
    for (let i = 0; i < 40; i += 1) {
      const poll = await httpJson(baseUrl, 'GET', `/api/harnesses/codex/verify-loop/${verStart.body.verificationId}`, null, authHeaders);
      assert.equal(poll.status, 200);
      verStatus = poll.body;
      if (verStatus.status === 'passed' || verStatus.status === 'failed') break;
      await new Promise((r) => setTimeout(r, 25));
    }
    assert.equal(verStatus.status, 'passed', JSON.stringify(verStatus));
    assert.equal(verStatus.evidence.receiptBytes, 9);
    assert.equal(verStatus.evidence.fileSha256, EXPECTED_RECEIPT_SHA256);
  } finally {
    if (server) await new Promise((resolve) => server.close(resolve));
    fs.rmSync(dataDir, { recursive: true, force: true });
    fs.rmSync(wsDir, { recursive: true, force: true });
  }
});
