// src/federation/verification.mjs —— AgentSoul v4 Wave 7 隔离 9 字节 receipt.txt 闭环验收引擎
// ============================================================================
// 核心铁律（规范 Section 4）：
//   1. 每次验收创建独立一次性临时空工作区，先由独立 verifier 确认 receipt.txt 绝对不存在；
//   2. 跑完整真实草稿 -> 源宿主 Ed25519 签署 -> 受控执行闭环；草稿阶段再次断言 receipt.txt 仍不存在；
//   3. 独立 verifier 安全打开普通文件，断言恰好 9 个 ASCII 字节 BRIDGE_OK（拒绝 BOM、换行、错字节、symlink、硬链接、额外产物）；
//   4. 证据绑定 approvalId、revisionHash、executionId、workspaceIdentity、fileSha256 与双向回执（源 + native）；
//   5. 内置程序化负例对抗测试矩阵，覆盖规范 Section 4 全部强制断言。

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { sha256Hex } from './pairing.mjs';
import {
  COORDINATION_PROTOCOL_VERSION,
  COORDINATION_DECISION_PURPOSE,
  buildDecisionSigningPayload,
  createSafeWorkspaceHandle,
} from './coordination.mjs';

export const EXPECTED_RECEIPT_FILENAME = 'receipt.txt';
export const EXPECTED_RECEIPT_TEXT = 'BRIDGE_OK';
export const EXPECTED_RECEIPT_BYTES = Buffer.from(EXPECTED_RECEIPT_TEXT, 'ascii');
export const EXPECTED_RECEIPT_SHA256 = sha256Hex(EXPECTED_RECEIPT_BYTES);

function normForCompare(p) {
  const s = path.resolve(String(p || '')).replace(/\\/g, '/').replace(/\/+$/, '');
  return process.platform === 'win32' ? s.toLowerCase() : s;
}

function safeRealpath(p) {
  try {
    return fs.realpathSync.native(p);
  } catch {
    return fs.realpathSync(p);
  }
}

function hasBom(buf) {
  if (!Buffer.isBuffer(buf)) return false;
  if (buf.length >= 3 && buf[0] === 0xef && buf[1] === 0xbb && buf[2] === 0xbf) return true;
  if (buf.length >= 2 && ((buf[0] === 0xff && buf[1] === 0xfe) || (buf[0] === 0xfe && buf[1] === 0xff))) return true;
  return false;
}

/**
 * 独立受控 9 字节 receipt.txt 文件验证器。
 * 拒绝：缺失、预存在（由调用方前置校验）、符号链接/junction、硬链接、额外产物文件、BOM、换行、错误字节。
 */
export function verifyReceiptFile(workspaceRoot, filename = EXPECTED_RECEIPT_FILENAME, opts = {}) {
  const verifiedAt = new Date().toISOString();
  const expectedId = (opts && opts.expectedWorkspaceIdentity && typeof opts.expectedWorkspaceIdentity === 'object')
    ? opts.expectedWorkspaceIdentity
    : null;
  if (!workspaceRoot || typeof workspaceRoot !== 'string') {
    return { ok: false, code: 'INVALID_WORKSPACE', error: '缺少有效工作区目录', verifiedAt };
  }
  const absRoot = path.resolve(workspaceRoot);
  let rootLstat;
  try {
    rootLstat = fs.lstatSync(absRoot);
  } catch {
    return { ok: false, code: 'WORKSPACE_MISSING', error: '验收工作区不存在', verifiedAt };
  }
  if (rootLstat.isSymbolicLink() || !rootLstat.isDirectory()) {
    return { ok: false, code: 'WORKSPACE_NOT_REAL_DIR', error: '验收工作区不是真实普通目录', verifiedAt };
  }
  const realRoot = safeRealpath(absRoot);
  if (normForCompare(realRoot) !== normForCompare(absRoot)) {
    return { ok: false, code: 'WORKSPACE_REPARSE_DETECTED', error: '验收工作区存在路径重定向', verifiedAt };
  }

  // P1-7：若提供了注册时捕获的初始工作区对象身份，严格对比 { dev, ino, realRoot }，绝不重新覆盖！
  if (expectedId) {
    if (expectedId.realRoot && normForCompare(realRoot) !== normForCompare(expectedId.realRoot)) {
      return { ok: false, code: 'WORKSPACE_IDENTITY_MISMATCH', error: '验收工作区真实路径与注册时不一致', verifiedAt };
    }
    if (expectedId.dev != null && rootLstat.dev !== expectedId.dev) {
      return { ok: false, code: 'WORKSPACE_IDENTITY_MISMATCH', error: '验收工作区卷身份（dev）与注册时不一致', verifiedAt };
    }
    if (expectedId.ino != null && expectedId.ino && rootLstat.ino && rootLstat.ino !== expectedId.ino) {
      return { ok: false, code: 'WORKSPACE_IDENTITY_MISMATCH', error: '验收工作区目录对象身份（ino）与注册时不一致', verifiedAt };
    }
  }

  const boundRootIdentity = {
    realRoot: (expectedId && expectedId.realRoot) || realRoot,
    dev: (expectedId && expectedId.dev != null) ? expectedId.dev : rootLstat.dev,
    ino: (expectedId && expectedId.ino != null) ? expectedId.ino : rootLstat.ino,
  };

  // 检查工作区内是否存在任何额外产物文件或目录
  let entries;
  try {
    entries = fs.readdirSync(realRoot);
  } catch {
    return { ok: false, code: 'WORKSPACE_READ_FAILED', error: '无法读取验收工作区目录', verifiedAt };
  }
  const extras = entries.filter((name) => name !== filename);
  if (extras.length > 0) {
    return {
      ok: false,
      code: 'EXTRA_ARTIFACTS_FOUND',
      extraCount: extras.length,
      extraNames: extras.slice(0, 10),
      error: `验收工作区出现未经授权的额外产物（${extras.join(', ')}）`,
      verifiedAt,
    };
  }

  const targetPath = path.join(realRoot, filename);
  let targetLstat;
  try {
    targetLstat = fs.lstatSync(targetPath);
  } catch (e) {
    if (e && e.code === 'ENOENT') {
      return { ok: false, code: 'RECEIPT_MISSING', error: '未在受控工作区找到 receipt.txt', verifiedAt };
    }
    return { ok: false, code: 'RECEIPT_STAT_FAILED', error: '无法读取 receipt.txt 元数据', verifiedAt };
  }

  if (targetLstat.isSymbolicLink()) {
    return { ok: false, code: 'RECEIPT_IS_SYMLINK', error: 'receipt.txt 不得为符号链接', verifiedAt };
  }
  if (!targetLstat.isFile()) {
    return { ok: false, code: 'RECEIPT_NOT_REGULAR_FILE', error: 'receipt.txt 必须为普通文件', verifiedAt };
  }
  if (typeof targetLstat.nlink === 'number' && targetLstat.nlink > 1) {
    return { ok: false, code: 'RECEIPT_IS_HARDLINK', error: 'receipt.txt 不得为多链接硬链接', verifiedAt };
  }
  if (targetLstat.dev !== rootLstat.dev) {
    return { ok: false, code: 'RECEIPT_CROSS_VOLUME', error: 'receipt.txt 跨越卷边界', verifiedAt };
  }

  const targetReal = safeRealpath(targetPath);
  if (normForCompare(targetReal) !== normForCompare(targetPath)) {
    return { ok: false, code: 'RECEIPT_REPARSE_DETECTED', error: 'receipt.txt 真实路径与预期不符', verifiedAt };
  }

  // 使用绑定注册期工作区对象身份的安全句柄打开并核验（P1-7）
  let handle = null;
  let buf;
  try {
    const wsHandle = createSafeWorkspaceHandle({
      workspaceId: 'verifier',
      realRoot: boundRootIdentity.realRoot,
      dev: boundRootIdentity.dev,
      ino: boundRootIdentity.ino,
    }, {
      paths: [filename],
      readOnly: true,
    });
    handle = wsHandle.openSafeFile(filename, 'r');
    const fdStat = handle.stat;
    if (!fdStat.isFile()) {
      return { ok: false, code: 'RECEIPT_NOT_REGULAR_FILE', error: '打开后的句柄不是普通文件', verifiedAt };
    }
    if (fdStat.dev !== targetLstat.dev || (targetLstat.ino && fdStat.ino && fdStat.ino !== targetLstat.ino)) {
      return { ok: false, code: 'RECEIPT_TOCTOU_MISMATCH', error: '打开前后文件对象身份变化', verifiedAt };
    }
    if (fdStat.size > 1024) {
      return {
        ok: false,
        code: 'RECEIPT_BYTES_MISMATCH',
        actualBytes: fdStat.size,
        expectedBytes: EXPECTED_RECEIPT_BYTES.length,
        error: `receipt.txt 大小异常（${fdStat.size} bytes，预期严格 9 bytes）`,
        verifiedAt,
      };
    }
    buf = fs.readFileSync(handle.fd);
  } catch (e) {
    const code = (e && e.code) || 'RECEIPT_OPEN_FAILED';
    return { ok: false, code, error: (e && e.message) || '无法安全打开 receipt.txt', verifiedAt };
  } finally {
    if (handle) handle.close();
  }

  if (hasBom(buf)) {
    return {
      ok: false,
      code: 'RECEIPT_HAS_BOM',
      actualBytes: buf.length,
      error: 'receipt.txt 包含 BOM 字节序标记，验收失败',
      verifiedAt,
    };
  }
  if (buf.includes(0x0a) || buf.includes(0x0d)) {
    return {
      ok: false,
      code: 'RECEIPT_HAS_NEWLINE',
      actualBytes: buf.length,
      error: 'receipt.txt 包含换行符（LF/CRLF），验收失败',
      verifiedAt,
    };
  }
  if (buf.length !== EXPECTED_RECEIPT_BYTES.length || !buf.equals(EXPECTED_RECEIPT_BYTES)) {
    return {
      ok: false,
      code: 'RECEIPT_BYTES_MISMATCH',
      actualBytes: buf.length,
      expectedBytes: EXPECTED_RECEIPT_BYTES.length,
      error: `receipt.txt 内容不等于精确 9 字节 ASCII BRIDGE_OK（实际 ${buf.length} bytes）`,
      verifiedAt,
    };
  }

  return {
    ok: true,
    bytes: buf.length,
    fileSha256: sha256Hex(buf),
    workspaceIdentity: {
      dev: rootLstat.dev,
      ino: rootLstat.ino,
    },
    verifiedAt,
  };
}

function signDecisionWithKey(privateKey, pendingApproval, { choice = 'approve', keyId, overrides = {} } = {}) {
  const fields = {
    protocolVersion: pendingApproval.protocolVersion || COORDINATION_PROTOCOL_VERSION,
    purpose: pendingApproval.purpose || COORDINATION_DECISION_PURPOSE,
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
  const sig = crypto.sign(null, payload, privateKey).toString('base64');
  return {
    ...fields,
    signature: sig,
  };
}

/**
 * 创建隔离 9 字节 receipt.txt 闭环验收引擎。
 */
export function createVerificationEngine({
  pairingRegistry,
  coordination,
  readonly = undefined,
  defaultOriginSigner = null,
  defaultExecutionRunner = null,
  defaultProbes = null,
  probeMcp = null,
  probeControl = null,
  probeEcho = null,
  nowFn = Date.now,
  log = () => {},
} = {}) {
  if (!pairingRegistry || !coordination) {
    throw new Error('createVerificationEngine requires pairingRegistry and coordination');
  }

  const isReadonly = () => {
    if (typeof readonly === 'function') return Boolean(readonly());
    if (typeof readonly === 'boolean') return readonly;
    return readonlyEnabled();
  };

  const nowMs = () => {
    const t = Number(nowFn());
    return Number.isFinite(t) ? t : Date.now();
  };
  const nowIso = (ms = nowMs()) => new Date(ms).toISOString();

  // verificationId -> record
  const verifications = new Map();

  function snapshotVerification(rec) {
    if (!rec) return null;
    return {
      verificationId: rec.verificationId,
      harnessId: rec.harnessId,
      originInstanceId: rec.originInstanceId,
      targetInstanceId: rec.targetInstanceId,
      status: rec.status,
      ok: rec.status === 'passed',
      startedAt: rec.startedAt,
      finishedAt: rec.finishedAt || null,
      failureCode: rec.failureCode || null,
      failureReason: rec.failureReason || null,
      stages: rec.stages.map((s) => ({ ...s })),
      evidence: rec.evidence ? JSON.parse(JSON.stringify(rec.evidence)) : null,
      negativeSuite: rec.negativeSuite ? JSON.parse(JSON.stringify(rec.negativeSuite)) : null,
    };
  }

  function pushStage(rec, name, status, detail = {}) {
    rec.stages.push({
      ...detail,
      stage: name,
      status,
      at: nowIso(),
    });
  }

  async function executeVerificationRun(rec, opts) {
    let tempWorkspace = null;
    let ownsWorkspace = false;
    let tempWorkspaceId = null;

    const failRun = (code, reason, stageName = 'verification') => {
      rec.status = 'failed';
      rec.failureCode = code;
      rec.failureReason = reason;
      rec.finishedAt = nowIso();
      pushStage(rec, stageName, 'failed', { code, reason });
      return snapshotVerification(rec);
    };

    try {
      // Stage 1: 创建一次性独立空工作区并确认 receipt.txt 绝对不存在
      if (opts.workspaceDir) {
        tempWorkspace = path.resolve(opts.workspaceDir);
        ownsWorkspace = false;
      } else {
        tempWorkspace = fs.mkdtempSync(path.join(os.tmpdir(), 'agentsoul-w7-verify-'));
        ownsWorkspace = true;
      }

      const preReceiptPath = path.join(tempWorkspace, EXPECTED_RECEIPT_FILENAME);
      let preExists = false;
      try {
        fs.lstatSync(preReceiptPath);
        preExists = true;
      } catch (e) {
        if (!e || e.code !== 'ENOENT') preExists = true;
      }
      if (preExists) {
        return failRun('PREEXISTING_RECEIPT_FILE', '独立验收前发现 receipt.txt 已预先存在，拒绝将预存文件计为通过', 'workspace_prepared');
      }

      const wsEntriesBefore = fs.readdirSync(tempWorkspace);
      if (wsEntriesBefore.length > 0) {
        return failRun('NON_EMPTY_VERIFY_WORKSPACE', '验收工作区启动前必须为空目录', 'workspace_prepared');
      }

      tempWorkspaceId = 'verify_ws_' + crypto.randomBytes(6).toString('hex');
      const wsReg = coordination.registerWorkspace({
        workspaceId: tempWorkspaceId,
        rootPath: tempWorkspace,
        label: `verify:${rec.harnessId}`,
        allowedOperations: ['create_file', 'read', 'verify'],
      });
      if (!wsReg.ok) {
        return failRun(wsReg.code || 'WORKSPACE_REGISTER_FAILED', wsReg.error || '无法注册隔离验收工作区', 'workspace_prepared');
      }

      const registeredWorkspaceIdentity = {
        dev: wsReg.identity.dev,
        ino: wsReg.identity.ino,
        realRoot: safeRealpath(tempWorkspace),
      };

      pushStage(rec, 'workspace_prepared', 'passed', {
        workspaceId: tempWorkspaceId,
        workspaceIdentity: wsReg.identity,
        preexistingReceiptAbsent: true,
      });

      // Stage 2: 能力探针（MCP / 反向控制 / ECHO 单次提交）—— P1-6：未提供真实探针一律标 not_probed (passed: false)，绝不假绿！
      const probeCtx = {
        harnessId: rec.harnessId,
        originInstanceId: rec.originInstanceId,
        targetInstanceId: rec.targetInstanceId,
      };
      const normalizeSingleProbe = (raw) => {
        if (!raw || typeof raw !== 'object') {
          return { ok: false, passed: false, status: 'not_probed', reason: 'PROBE_NOT_CONFIGURED' };
        }
        const ok = raw.passed === true || raw.ok === true;
        return {
          ...raw,
          ok,
          passed: ok,
          status: raw.status || (ok ? 'passed' : 'failed'),
        };
      };

      const mcpFn = typeof opts.probeMcp === 'function' ? opts.probeMcp : probeMcp;
      const ctrlFn = typeof opts.probeControl === 'function' ? opts.probeControl : probeControl;
      const echoFn = typeof opts.probeEcho === 'function' ? opts.probeEcho : probeEcho;
      const probesFn = typeof opts.probes === 'function' ? opts.probes : defaultProbes;

      let probeResults;
      if (typeof probesFn === 'function') {
        const pr = await probesFn(probeCtx);
        probeResults = {
          mcp: normalizeSingleProbe(pr && pr.mcp),
          reverseControl: normalizeSingleProbe(pr && (pr.reverseControl || pr.control)),
          echoSingleCommit: normalizeSingleProbe(pr && (pr.echoSingleCommit || pr.echo)),
        };
      } else {
        const runProbe = async (fn) => {
          if (typeof fn !== 'function') {
            return { ok: false, passed: false, status: 'not_probed', reason: 'PROBE_NOT_CONFIGURED' };
          }
          try {
            return normalizeSingleProbe(await fn(probeCtx));
          } catch (e) {
            return { ok: false, passed: false, status: 'failed', reason: String((e && e.message) || e) };
          }
        };
        probeResults = {
          mcp: await runProbe(mcpFn),
          reverseControl: await runProbe(ctrlFn),
          echoSingleCommit: await runProbe(echoFn),
        };
      }

      const probeEntries = Object.entries(probeResults);
      const anyNotProbed = probeEntries.some(([, v]) => v.status === 'not_probed');
      const anyProbeFailed = probeEntries.some(([, v]) => v.passed !== true);
      if (anyProbeFailed) {
        rec.evidence = { probes: probeResults };
        return failRun(
          anyNotProbed ? 'CAPABILITY_NOT_PROBED' : 'CAPABILITY_PROBE_FAILED',
          anyNotProbed
            ? '缺少真实能力探针（probeMcp / probeControl / probeEcho），已标记 not_probed 并拒绝假绿'
            : '宿主能力探针未通过',
          'capability_probes',
        );
      }
      pushStage(rec, 'capability_probes', 'passed', { probes: probeResults });

      // Stage 3: 提交唯一授权创建 receipt.txt 的 Wave 7 作业并完成只读草稿
      const jobRes = await coordination.submitJob({
        coordinationVersion: COORDINATION_PROTOCOL_VERSION,
        kind: 'task',
        originInstanceId: rec.originInstanceId,
        targetInstanceId: rec.targetInstanceId,
        targetChannel: `verify:${rec.harnessId}:${rec.verificationId}`,
        title: `Wave 7 Closed-Loop Receipt Verification (${rec.verificationId})`,
        body: 'Create exact 9-byte ASCII receipt.txt containing BRIDGE_OK after origin Ed25519 approval.',
        payload: {
          coordinationVersion: COORDINATION_PROTOCOL_VERSION,
          execution: {
            workspace: tempWorkspaceId,
            operations: ['create_file'],
            scope: {
              paths: [EXPECTED_RECEIPT_FILENAME],
              maxWriteBytes: EXPECTED_RECEIPT_BYTES.length,
              maxFiles: 1,
              maxDurationMs: 30000,
            },
          },
        },
      }, {
        authenticatedHostInstanceId: rec.originInstanceId,
        kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
      });

      if (!jobRes.ok || !jobRes.job || !jobRes.job.pendingApproval) {
        return failRun(jobRes.code || 'DRAFT_SUBMIT_FAILED', jobRes.error || '验收作业创建或草稿阶段失败', 'job_drafted');
      }

      // 草稿阶段必须绝对无 receipt.txt！
      if (fs.existsSync(preReceiptPath)) {
        return failRun('DRAFT_SIDE_EFFECT_DETECTED', '草稿阶段禁止创建文件，但检测到 receipt.txt 已生成', 'job_drafted');
      }

      const pending = jobRes.job.pendingApproval;
      pushStage(rec, 'job_drafted', 'passed', {
        jobId: jobRes.jobId,
        revisionHash: jobRes.revisionHash,
        ref: jobRes.ref,
        approvalId: pending.approvalId,
        draftFileAbsent: true,
      });

      // Stage 4: 由源宿主签署器对规范审批快照做 Ed25519 签名并提交决定
      const signer = typeof opts.originSigner === 'function' ? opts.originSigner : defaultOriginSigner;
      if (typeof signer !== 'function') {
        return failRun('ORIGIN_SIGNER_REQUIRED', '缺少源宿主本地 Ed25519 签署器，Core 不代签', 'origin_signed');
      }

      const signedDecision = await signer({
        verificationId: rec.verificationId,
        job: jobRes.job,
        pendingApproval: pending,
      });
      if (!signedDecision || typeof signedDecision !== 'object') {
        return failRun('INVALID_SIGNER_OUTPUT', '源宿主签署器未返回有效签名决定', 'origin_signed');
      }

      // Stage 5: 受控执行器（P1-6：绝不允许 Core 自己代写 receipt.txt；必须显式提供隔离执行器）
      const runner = typeof opts.executionRunner === 'function'
        ? opts.executionRunner
        : (typeof defaultExecutionRunner === 'function' ? defaultExecutionRunner : null);
      if (typeof runner !== 'function') {
        return failRun(
          'EXECUTOR_REQUIRED',
          '未提供隔离执行器（executionRunner），Core 禁止自行代写 receipt.txt 伪造闭环通过',
          'execution_completed',
        );
      }

      const decisionRes = await coordination.submitDecision(jobRes.jobId, signedDecision, {
        kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
        executionRunner: runner,
      });
      if (!decisionRes.ok) {
        return failRun(decisionRes.code || 'DECISION_OR_EXEC_FAILED', decisionRes.error || '审批或受控执行失败', 'execution_completed');
      }

      pushStage(rec, 'origin_signed', 'passed', {
        approvalId: pending.approvalId,
        auditId: decisionRes.auditId,
        choice: decisionRes.choice,
      });

      pushStage(rec, 'execution_completed', 'passed', {
        executionId: decisionRes.executionId,
        jobStatus: decisionRes.status,
      });

      // Stage 6: 独立 verifier 严格固定使用 Stage 1 注册时捕获的不可变初始工作区对象身份，绝不重查可能被覆盖的元数据（P1-7）
      const fileVerify = verifyReceiptFile(tempWorkspace, EXPECTED_RECEIPT_FILENAME, {
        expectedWorkspaceIdentity: registeredWorkspaceIdentity,
      });
      if (!fileVerify.ok) {
        return failRun(fileVerify.code, fileVerify.error, 'receipt_verified');
      }

      const finalView = coordination.showJob(jobRes.jobId, { isTrustedLocal: true });
      const notifications = (finalView.ok && finalView.job && Array.isArray(finalView.job.notifications))
        ? finalView.job.notifications
        : [];
      const completionNotifs = notifications.filter((n) => n.kind === 'execution_completed');
      const expectedRecipients = [...new Set(['native', rec.originInstanceId])];
      const deliveredRecipients = completionNotifs.filter((n) => n.confirmed).map((n) => n.recipient);
      const bidirectionalOk = expectedRecipients.every((r) => deliveredRecipients.includes(r));
      if (!bidirectionalOk) {
        return failRun('BIDIRECTIONAL_RECEIPT_INCOMPLETE', '执行完成回执未完整送达源宿主与 native', 'receipt_verified');
      }

      pushStage(rec, 'receipt_verified', 'passed', {
        bytes: fileVerify.bytes,
        fileSha256: fileVerify.fileSha256,
        bidirectionalRecipients: deliveredRecipients,
      });

      rec.evidence = {
        verificationId: rec.verificationId,
        harnessId: rec.harnessId,
        coreInstanceId: coordination.getCoreInstanceId(),
        originInstanceId: rec.originInstanceId,
        targetInstanceId: rec.targetInstanceId,
        jobId: jobRes.jobId,
        approvalId: pending.approvalId,
        revisionHash: jobRes.revisionHash,
        ref: jobRes.ref,
        executionId: decisionRes.executionId,
        workspaceId: tempWorkspaceId,
        workspaceIdentity: fileVerify.workspaceIdentity,
        receiptBytes: fileVerify.bytes,
        fileSha256: fileVerify.fileSha256,
        bidirectionalReceipts: completionNotifs,
        probes: probeResults,
      };
      rec.status = 'passed';
      rec.finishedAt = nowIso();
      return snapshotVerification(rec);
    } catch (e) {
      log('[verification] 闭环验收异常: ' + String((e && e.message) || e));
      return failRun('VERIFICATION_EXCEPTION', '闭环验收过程中出现未预期异常', 'verification');
    } finally {
      if (tempWorkspaceId) {
        try { coordination.unregisterWorkspace(tempWorkspaceId); } catch {}
      }
      if (ownsWorkspace && tempWorkspace && opts.keepWorkspace !== true) {
        try { fs.rmSync(tempWorkspace, { recursive: true, force: true }); } catch {}
      }
    }
  }

  /**
   * 发起隔离 9 字节闭环验收（POST /api/harnesses/:id/verify-loop）。
   * 默认异步启动并返回 202 + verificationId；设置 awaitCompletion: true 时等待完整回执。
   */
  async function startVerificationLoop(opts = {}) {
    if (isReadonly()) {
      return { ok: false, statusCode: 403, code: 'SOUL_READONLY', error: '只读模式下禁止发起闭环验收' };
    }
    const o = opts && typeof opts === 'object' ? opts : {};
    const harnessId = String(o.harnessId || '').trim();
    const originInstanceId = String(o.originInstanceId || '').trim();
    const targetInstanceId = String(o.targetInstanceId || '').trim();
    if (!harnessId || !originInstanceId || !targetInstanceId) {
      return {
        ok: false,
        statusCode: 400,
        code: 'MISSING_VERIFICATION_TARGETS',
        error: '缺少 harnessId / originInstanceId / targetInstanceId',
      };
    }

    const verificationId = 'ver_' + crypto.randomBytes(8).toString('hex');
    const rec = {
      verificationId,
      harnessId,
      originInstanceId,
      targetInstanceId,
      status: 'running',
      startedAt: nowIso(),
      finishedAt: null,
      failureCode: null,
      failureReason: null,
      stages: [],
      evidence: null,
      negativeSuite: null,
    };
    verifications.set(verificationId, rec);

    const runPromise = executeVerificationRun(rec, o);
    if (o.awaitCompletion === true) {
      const done = await runPromise;
      return {
        ok: done.status === 'passed',
        statusCode: done.status === 'passed' ? 200 : 422,
        ...done,
      };
    }

    runPromise.catch(() => {});
    return {
      ok: true,
      statusCode: 202,
      verificationId,
      status: rec.status,
      harnessId,
      originInstanceId,
      targetInstanceId,
      startedAt: rec.startedAt,
      stages: rec.stages.map((s) => ({ ...s })),
    };
  }

  function getVerificationStatus(verificationId) {
    const rec = verifications.get(String(verificationId || '').trim());
    if (!rec) {
      return { ok: false, statusCode: 404, code: 'VERIFICATION_NOT_FOUND', error: '找不到指定的验收记录' };
    }
    return {
      ok: true,
      statusCode: 200,
      ...snapshotVerification(rec),
    };
  }

  /**
   * 程序化运行规范 Section 4 负例对抗测试矩阵。
   */
  async function runNegativeCaseSuite({
    originInstanceId,
    targetInstanceId,
    originPrivateKey,
    targetPrivateKey,
    wrongHostInstanceId,
    wrongHostPrivateKey,
    advanceClock = null,
    revokeOriginFn = null,
  } = {}) {
    const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'agentsoul-w7-neg-'));
    const wsId = 'neg_ws_' + crypto.randomBytes(6).toString('hex');
    const receiptPath = path.join(tempDir, EXPECTED_RECEIPT_FILENAME);
    const results = [];

    const regRes = coordination.registerWorkspace({
      workspaceId: wsId,
      rootPath: tempDir,
      label: 'negative-suite',
      allowedOperations: ['create_file', 'read'],
    });
    if (!regRes.ok) {
      fs.rmSync(tempDir, { recursive: true, force: true });
      return { ok: false, allPassed: false, error: regRes.error, results };
    }

    const originKey = pairingRegistry.getActiveKey(originInstanceId);
    const targetKey = pairingRegistry.getActiveKey(targetInstanceId);
    const wrongKey = wrongHostInstanceId ? pairingRegistry.getActiveKey(wrongHostInstanceId) : null;

    let seq = 0;
    async function createFreshJob(extra = {}) {
      seq += 1;
      const r = await coordination.submitJob({
        coordinationVersion: COORDINATION_PROTOCOL_VERSION,
        kind: 'task',
        originInstanceId,
        targetInstanceId,
        targetChannel: `neg:chan:${seq}`,
        title: `NegCase #${seq}`,
        body: `Negative adversarial case ${seq}`,
        approvalTtlMs: extra.approvalTtlMs || 60000,
        payload: {
          coordinationVersion: COORDINATION_PROTOCOL_VERSION,
          execution: {
            workspace: wsId,
            operations: ['create_file'],
            scope: { paths: [EXPECTED_RECEIPT_FILENAME], maxWriteBytes: 9, maxFiles: 1 },
          },
        },
      }, {
        authenticatedHostInstanceId: originInstanceId,
        kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
      });
      return r;
    }

    // P1-7：所有写入严格走工作区安全句柄 writeSafeFile（openSafeFile + fstatSync 绑定对象身份）
    const writerRunner = async ({ writeSafeFile }) => {
      writeSafeFile(EXPECTED_RECEIPT_FILENAME, EXPECTED_RECEIPT_BYTES, { exclusive: true });
      return { ok: true };
    };

    try {
      const baseJob = await createFreshJob();
      const pending = baseJob.job.pendingApproval;
      const baseRev = baseJob.revisionHash;

      async function checkRejection(name, fn) {
        const res = await fn();
        const after = coordination.showJob(baseJob.jobId, { isTrustedLocal: true });
        const fileAbsent = !fs.existsSync(receiptPath);
        const revUnchanged = after.ok && after.job.revisionHash === baseRev;
        const noExec = after.ok && !after.job.executionId;
        const passed = res.ok === false && fileAbsent && revUnchanged && noExec;
        results.push({
          case: name,
          passed,
          code: res.code || null,
          statusCode: res.statusCode || null,
          fileAbsent,
          revUnchanged,
          noExec,
        });
      }

      // 1. 错宿主签名
      if (wrongHostInstanceId && wrongHostPrivateKey && wrongKey) {
        await checkRejection('wrong_host', () => {
          const dec = signDecisionWithKey(wrongHostPrivateKey, pending, {
            keyId: wrongKey.keyId,
            overrides: { originInstanceId: wrongHostInstanceId },
          });
          return coordination.submitDecision(baseJob.jobId, dec, {
            kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
            executionRunner: writerRunner,
          });
        });
      }

      // 2. 接收方自签
      if (targetPrivateKey && targetKey) {
        await checkRejection('target_self_sign', () => {
          const dec = signDecisionWithKey(targetPrivateKey, pending, {
            keyId: targetKey.keyId,
            overrides: { signerInstanceId: targetInstanceId },
          });
          return coordination.submitDecision(baseJob.jobId, dec, {
            kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
            executionRunner: writerRunner,
          });
        });
      }

      // 3. 共享令牌伪称来源（无 Ed25519 签名）
      await checkRejection('shared_token_spoof', () => coordination.submitDecision(baseJob.jobId, {
        ...pending,
        choice: 'approve',
        fromPeer: originInstanceId,
      }, {
        kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
        executionRunner: writerRunner,
      }));

      // 4. 伪造内核戳
      await checkRejection('forged_kernel_stamp', () => {
        const dec = signDecisionWithKey(originPrivateKey, pending, { keyId: originKey.keyId });
        return coordination.submitDecision(baseJob.jobId, dec, {
          kernelEnvelope: { stampedBy: 'adapter', spoofAttemptDetected: true },
          executionRunner: writerRunner,
        });
      });

      // 5. 错版本 / 降级格式
      await checkRejection('wrong_protocol_version', () => {
        const dec = signDecisionWithKey(originPrivateKey, pending, {
          keyId: originKey.keyId,
          overrides: { protocolVersion: 'legacy-v0' },
        });
        return coordination.submitDecision(baseJob.jobId, dec, {
          kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
          executionRunner: writerRunner,
        });
      });

      // 6. 错目标频道
      await checkRejection('wrong_target_channel', () => {
        const dec = signDecisionWithKey(originPrivateKey, pending, {
          keyId: originKey.keyId,
          overrides: { targetChannel: 'wrong:channel' },
        });
        return coordination.submitDecision(baseJob.jobId, dec, {
          kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
          executionRunner: writerRunner,
        });
      });

      // 7. 错 replyToMessageId
      await checkRejection('wrong_reply_to', () => {
        const dec = signDecisionWithKey(originPrivateKey, pending, {
          keyId: originKey.keyId,
          overrides: { replyToMessageId: 'msg_forged_999' },
        });
        return coordination.submitDecision(baseJob.jobId, dec, {
          kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
          executionRunner: writerRunner,
        });
      });

      // 8. 改草稿/范围后用旧签名提交
      const oldPending = { ...pending };
      const oldSigned = signDecisionWithKey(originPrivateKey, oldPending, { keyId: originKey.keyId });
      coordination.updateDraftOrScope(baseJob.jobId, {
        draft: { summary: 'Modified draft revision 2', readOnlyVerified: true },
      });
      const modRes = await coordination.submitDecision(baseJob.jobId, oldSigned, {
        kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
        executionRunner: writerRunner,
      });
      results.push({
        case: 'modified_draft_or_scope',
        passed: modRes.ok === false && modRes.code === 'REVISION_MISMATCH' && !fs.existsSync(receiptPath),
        code: modRes.code,
        statusCode: modRes.statusCode,
        fileAbsent: !fs.existsSync(receiptPath),
      });

      // 9. 有效拒签（消费一次、置为 rejected、文件始终不存在）
      const latestView = coordination.showJob(baseJob.jobId, { isTrustedLocal: true });
      const latestPending = latestView.job.pendingApproval;
      const rejectDec = signDecisionWithKey(originPrivateKey, latestPending, {
        keyId: originKey.keyId,
        choice: 'reject',
      });
      const rejRes = await coordination.submitDecision(baseJob.jobId, rejectDec, {
        kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
        executionRunner: writerRunner,
      });
      const rejReplay = await coordination.submitDecision(baseJob.jobId, rejectDec, {
        kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
        executionRunner: writerRunner,
      });
      results.push({
        case: 'valid_reject_and_no_replay',
        passed: rejRes.ok === true && rejRes.status === 'rejected' && rejReplay.ok === false && rejReplay.code === 'APPROVAL_ALREADY_CONSUMED' && !fs.existsSync(receiptPath),
        code: rejReplay.code,
        fileAbsent: !fs.existsSync(receiptPath),
      });

      // 10. 暂停队列 + 恢复不自动重放
      const pauseJob = await createFreshJob();
      coordination.pause({ reason: 'neg-suite-pause' });
      const pauseDec = signDecisionWithKey(originPrivateKey, pauseJob.job.pendingApproval, { keyId: originKey.keyId });
      const pausedRes = await coordination.submitDecision(pauseJob.jobId, pauseDec, {
        kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
        executionRunner: writerRunner,
      });
      const resumeRes = coordination.resume({ reason: 'neg-suite-resume' });
      const afterResume = coordination.showJob(pauseJob.jobId, { isTrustedLocal: true });
      results.push({
        case: 'paused_no_auto_replay',
        passed: pausedRes.ok === false && pausedRes.code === 'COORDINATION_PAUSED' && resumeRes.autoReplayedApprovals === 0 && afterResume.job.status === 'awaiting_origin' && !fs.existsSync(receiptPath),
        code: pausedRes.code,
        fileAbsent: !fs.existsSync(receiptPath),
      });

      // 11. 审批过期（若提供时钟推进钩子）
      if (typeof advanceClock === 'function') {
        const expJob = await createFreshJob({ approvalTtlMs: 2000 });
        const expDec = signDecisionWithKey(originPrivateKey, expJob.job.pendingApproval, { keyId: originKey.keyId });
        advanceClock(5000);
        const expRes = await coordination.submitDecision(expJob.jobId, expDec, {
          kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
          executionRunner: writerRunner,
        });
        results.push({
          case: 'expired_approval',
          passed: expRes.ok === false && expRes.code === 'APPROVAL_EXPIRED' && expRes.statusCode === 410 && !fs.existsSync(receiptPath),
          code: expRes.code,
          statusCode: expRes.statusCode,
          fileAbsent: !fs.existsSync(receiptPath),
        });
      }

      // 12. 密钥吊销（若提供吊销回调）
      if (typeof revokeOriginFn === 'function') {
        const revJob = await createFreshJob();
        const revDec = signDecisionWithKey(originPrivateKey, revJob.job.pendingApproval, { keyId: originKey.keyId });
        revokeOriginFn();
        const revRes = await coordination.submitDecision(revJob.jobId, revDec, {
          kernelEnvelope: { stampedBy: 'kernel', spoofAttemptDetected: false },
          executionRunner: writerRunner,
        });
        results.push({
          case: 'revoked_key',
          passed: revRes.ok === false && revRes.code === 'KEY_REVOKED' && !fs.existsSync(receiptPath),
          code: revRes.code,
          statusCode: revRes.statusCode,
          fileAbsent: !fs.existsSync(receiptPath),
        });
      }

      const allPassed = results.length > 0 && results.every((r) => r.passed);
      return { ok: allPassed, allPassed, total: results.length, passed: results.filter((r) => r.passed).length, results };
    } finally {
      try { coordination.unregisterWorkspace(wsId); } catch {}
      try { fs.rmSync(tempDir, { recursive: true, force: true }); } catch {}
    }
  }

  return {
    startVerificationLoop,
    getVerificationStatus,
    runNegativeCaseSuite,
    verifyReceiptFile,
  };
}
