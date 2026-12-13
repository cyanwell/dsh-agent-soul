// src/federation/coordination.mjs —— AgentSoul v4 Wave 7 Core 原生跨宿主协调引擎
// ============================================================================
// 核心保障：
//   1. RFC 8785 兼容 JCS 规范化快照：revisionHash = sha256(JCS([jobId, plan, draft]))，16 位 ref 仅作显示/查询；
//   2. 严格 Ed25519 审批验签（coord-v1 唯一规范数组，绝不接受接收方自签、共享令牌、伪造内核戳或降级格式）；
//   3. 24h 最大审批 TTL + 持久化原子单次 approvalId 消费账本（抗并发双提交 + 抗重启重放）；
//   4. 注册工作区 ID 守卫 + 相对路径/设备路径/穿越/符号链接/junction/受保护目录阻断 + 执行前 TOCTOU 复核；
//   5. 速率限制、10 分钟规范化去重、持久化 drafts.paused 紧急暂停（恢复不自动重放）与定点取消（不触碰活跃桌面聊天）；
//   6. 可选注入 Wave 6 TaskRun / ReviewEngine 适配钩子，零侵入修改 Wave 6 模块。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { redactBody } from '../organs/guard.mjs';
import { redactHome } from '../util/redact-home.mjs';
import {
  canonicalJson,
  sha256Hex,
  verifyEd25519Signature,
} from './pairing.mjs';

export const COORDINATION_PROTOCOL_VERSION = 'coord-v1';
export const COORDINATION_DECISION_PURPOSE = 'host-decision';

export const ALLOWED_JOB_KINDS = Object.freeze(['task', 'handoff']);
const ALLOWED_JOB_KIND_SET = new Set(ALLOWED_JOB_KINDS);

export const ALLOWED_OPERATIONS = Object.freeze([
  'read',
  'create_file',
  'write_file',
  'edit_file',
  'patch',
  'analyze',
  'test',
  'verify',
]);
const ALLOWED_OPERATION_SET = new Set(ALLOWED_OPERATIONS);

export const JOB_STATES = Object.freeze({
  ACCEPTED: 'accepted',
  DRAFTING: 'drafting',
  AWAITING_ORIGIN: 'awaiting_origin',
  NEEDS_SCOPE: 'needs_scope',
  UNPAIRED_HOST: 'unpaired_host',
  RETURN_UNCONFIRMED: 'return_unconfirmed',
  EXECUTION_QUEUED: 'execution_queued',
  EXECUTING: 'executing',
  COMPLETED: 'completed',
  BLOCKED: 'blocked',
  REJECTED: 'rejected',
  INTERRUPTED: 'interrupted',
});

export const MAX_APPROVAL_TTL_MS = 24 * 60 * 60 * 1000;
export const DEFAULT_APPROVAL_TTL_MS = 60 * 60 * 1000;
export const DEFAULT_DEDUP_WINDOW_MS = 10 * 60 * 1000;
export const DEFAULT_RATE_WINDOW_MS = 60 * 1000;
export const DEFAULT_MAX_CREATIONS_PER_MIN = 5;
export const DEFAULT_MAX_QUEUED_PER_TARGET = 10;
export const DEFAULT_MAX_CONCURRENT_PER_TARGET = 1;

const WINDOWS_DEVICE_RE = /^(?:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\..*)?$/i;

const PROTECTED_PATH_SEGMENTS = new Set([
  '.git',
  '.ssh',
  '.gnupg',
  '.aws',
  '.kube',
  '.agent-soul',
  '.codex',
  '.claude',
  '.gemini',
  '.opencode',
  '.dsh',
  '.zcode',
  '.workbuddy',
  'token.txt',
  'auth.json',
  'credentials.json',
  'pairing-registry.json',
]);

const PROTECTED_ROOT_PATTERNS = [
  /^[a-z]:\/windows(?:\/|$)/i,
  /^[a-z]:\/programdata(?:\/|$)/i,
  /^[a-z]:\/program files(?: \(x86\))?(?:\/|$)/i,
  /\/appdata(?:\/(?:roaming|locallow)(?:\/|$)|$)/i,
  /\/appdata\/local(?:\/(?!temp\/[^/]+(?:\/|$)).*)?$/i,
  /^\/(?:etc|proc|sys|dev|boot|sbin|usr\/sbin|var\/run)(?:\/|$)/i,
  /\/(?:\.ssh|\.gnupg|\.aws|\.kube|\.config\/agent-soul|\.codex|\.claude|\.gemini|\.opencode)(?:\/|$)/i,
];

function normForCompare(p) {
  const s = path.resolve(String(p || '')).replace(/\\/g, '/').replace(/\/+$/, '');
  return process.platform === 'win32' ? s.toLowerCase() : s;
}

function isInsideRoot(candidatePath, realRootPath) {
  const rootNorm = normForCompare(realRootPath);
  const candNorm = normForCompare(candidatePath);
  if (!rootNorm || !candNorm) return false;
  return candNorm === rootNorm || candNorm.startsWith(rootNorm + '/');
}

function isProtectedRootPath(absPath, forbiddenRoots = []) {
  const norm = normForCompare(absPath);
  if (!norm || norm === '/' || /^[a-z]:$/i.test(norm)) return true;
  for (const re of PROTECTED_ROOT_PATTERNS) {
    if (re.test(norm)) return true;
  }
  for (const fRoot of forbiddenRoots) {
    if (!fRoot) continue;
    if (isInsideRoot(absPath, fRoot) || isInsideRoot(fRoot, absPath)) return true;
  }
  return false;
}

function safeRealpath(targetPath) {
  try {
    return fs.realpathSync.native(targetPath);
  } catch {
    return fs.realpathSync(targetPath);
  }
}

function atomicWriteJson(filePath, data) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  const tmp = filePath + '.tmp-' + process.pid + '-' + crypto.randomBytes(4).toString('hex');
  fs.writeFileSync(tmp, JSON.stringify(data, null, 2) + '\n', 'utf8');
  fs.renameSync(tmp, filePath);
}

function appendAuditLine(filePath, rec) {
  if (!filePath) return;
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.appendFileSync(filePath, JSON.stringify(rec) + '\n', 'utf8');
}

function sanitizeText(raw, maxLen = 4000) {
  if (raw == null) return '';
  let out;
  try { out = String(redactBody(String(raw))); } catch { out = '[redacted]'; }
  out = redactHome(out);
  return maxLen > 0 && out.length > maxLen ? out.slice(0, maxLen) + '…' : out;
}

/**
 * 确定性计算修订摘要：revisionHash = sha256(JCS([jobId, plan, draft]))，16 位小写十六进制 ref。
 */
export function computeRevisionSnapshot({ jobId, plan, draft }) {
  const canonicalPayload = canonicalJson([
    String(jobId || ''),
    plan === undefined ? null : plan,
    draft === undefined ? null : draft,
  ]);
  const revisionHash = sha256Hex(Buffer.from(canonicalPayload, 'utf8'));
  const ref = revisionHash.slice(0, 16);
  return {
    canonicalPayload,
    revisionHash,
    ref,
  };
}

/**
 * 构造 coord-v1 唯一决策签署字节载荷。
 * 严格按规范数组绑定：
 * [protocolVersion, purpose, coreInstanceId, originInstanceId, targetInstanceId,
 *  targetChannel, keyId, jobId, revisionHash, ref, replyToMessageId, approvalId, choice, expiresAt]
 */
export function buildDecisionSigningPayload({
  protocolVersion = COORDINATION_PROTOCOL_VERSION,
  purpose = COORDINATION_DECISION_PURPOSE,
  coreInstanceId,
  originInstanceId,
  targetInstanceId,
  targetChannel,
  keyId,
  jobId,
  revisionHash,
  ref,
  replyToMessageId,
  approvalId,
  choice,
  expiresAt,
}) {
  const arr = [
    String(protocolVersion || ''),
    String(purpose || ''),
    String(coreInstanceId || ''),
    String(originInstanceId || ''),
    String(targetInstanceId || ''),
    String(targetChannel || ''),
    String(keyId || ''),
    String(jobId || ''),
    String(revisionHash || ''),
    String(ref || ''),
    String(replyToMessageId || ''),
    String(approvalId || ''),
    String(choice || ''),
    String(expiresAt || ''),
  ];
  return Buffer.from(canonicalJson(arr), 'utf8');
}

/**
 * 校验单条相对路径是否严格安全且位于 workspaceRealRoot 内（零穿越、零设备路径、零 symlink/junction/hardlink）。
 */
export function validateRelativeScopePath(relPath, workspaceRealRoot, workspaceIdentity = null) {
  if (typeof relPath !== 'string') {
    return { ok: false, statusCode: 422, code: 'INVALID_SCOPE_PATH', error: 'scope 路径必须为非空字符串' };
  }
  const raw = relPath.trim();
  if (!raw) {
    return { ok: false, statusCode: 422, code: 'INVALID_SCOPE_PATH', error: 'scope 路径不能为空' };
  }
  if (/[\x00-\x1f\x7f]/.test(raw)) {
    return { ok: false, statusCode: 422, code: 'INVALID_SCOPE_PATH', error: 'scope 路径包含非法控制字符' };
  }
  if (
    raw.startsWith('/')
    || raw.startsWith('\\')
    || /^[a-zA-Z]:/.test(raw)
    || raw.startsWith('\\\\')
    || raw.startsWith('//')
    || path.isAbsolute(raw)
  ) {
    return { ok: false, statusCode: 422, code: 'ABSOLUTE_PATH_FORBIDDEN', error: 'scope 禁止绝对路径或 UNC 路径' };
  }

  const normalized = raw.replace(/\\/g, '/');
  const segments = normalized.split('/');
  const cleanSegments = [];
  for (const seg of segments) {
    if (!seg || seg === '.') {
      return { ok: false, statusCode: 422, code: 'INVALID_SCOPE_PATH', error: 'scope 路径不得包含空段或相对点段' };
    }
    if (seg === '..') {
      return { ok: false, statusCode: 422, code: 'PATH_TRAVERSAL_FORBIDDEN', error: 'scope 禁止使用 .. 父目录穿越' };
    }
    if (WINDOWS_DEVICE_RE.test(seg)) {
      return { ok: false, statusCode: 422, code: 'DEVICE_PATH_FORBIDDEN', error: 'scope 禁止使用设备保留路径名' };
    }
    if (PROTECTED_PATH_SEGMENTS.has(seg.toLowerCase())) {
      return { ok: false, statusCode: 422, code: 'PROTECTED_PATH_FORBIDDEN', error: 'scope 禁止访问受保护目录或敏感凭据文件' };
    }
    cleanSegments.push(seg);
  }

  const resolvedTarget = path.resolve(workspaceRealRoot, ...cleanSegments);
  if (!isInsideRoot(resolvedTarget, workspaceRealRoot)) {
    return { ok: false, statusCode: 422, code: 'PATH_OUTSIDE_WORKSPACE', error: '目标路径越出授权工作区边界' };
  }

  // 逐段检查每一级已存在的目录/文件，阻断符号链接、Windows junction/reparse point 及硬链接
  let cursor = workspaceRealRoot;
  for (let i = 0; i < cleanSegments.length; i += 1) {
    cursor = path.join(cursor, cleanSegments[i]);
    let lst = null;
    try {
      lst = fs.lstatSync(cursor);
    } catch (e) {
      if (e && e.code === 'ENOENT') {
        break;
      }
      return { ok: false, statusCode: 422, code: 'SCOPE_STAT_FAILED', error: '无法安全核验目标路径元数据' };
    }
    if (lst.isSymbolicLink()) {
      return { ok: false, statusCode: 422, code: 'SYMLINK_FORBIDDEN', error: 'scope 禁止穿越符号链接或 junction' };
    }
    let realCur;
    try {
      realCur = safeRealpath(cursor);
    } catch {
      return { ok: false, statusCode: 422, code: 'REALPATH_FAILED', error: '无法解析目标路径真实位置' };
    }
    if (!isInsideRoot(realCur, workspaceRealRoot)) {
      return { ok: false, statusCode: 422, code: 'SYMLINK_ESCAPE_FORBIDDEN', error: '目标路径真实位置越出工作区边界' };
    }
    if (normForCompare(realCur) !== normForCompare(cursor)) {
      return { ok: false, statusCode: 422, code: 'REPARSE_POINT_FORBIDDEN', error: '检测到路径重定向或重解析点，已拒绝' };
    }
    if (workspaceIdentity && workspaceIdentity.dev != null && lst.dev !== workspaceIdentity.dev) {
      return { ok: false, statusCode: 422, code: 'CROSS_VOLUME_FORBIDDEN', error: '目标路径跨越文件系统卷边界' };
    }
    if (lst.isFile() && typeof lst.nlink === 'number' && lst.nlink > 1) {
      return { ok: false, statusCode: 422, code: 'HARDLINK_FORBIDDEN', error: 'scope 禁止操作多链接数硬链接文件' };
    }
  }

  return {
    ok: true,
    relativePath: cleanSegments.join('/'),
    resolvedPath: resolvedTarget,
  };
}

function makeGuardError(code, message, statusCode = 422) {
  const err = new Error(message);
  err.code = code;
  err.statusCode = statusCode;
  return err;
}

function normalizeOpenFlags(flags) {
  const noFollow = typeof fs.constants.O_NOFOLLOW === 'number' ? fs.constants.O_NOFOLLOW : 0;
  const truncFlag = typeof fs.constants.O_TRUNC === 'number' ? fs.constants.O_TRUNC : 0;
  if (typeof flags === 'number') {
    const shouldTruncate = Boolean(truncFlag && (flags & truncFlag));
    return {
      openFlags: (flags & ~truncFlag) | noFollow,
      shouldTruncate,
    };
  }
  const s = String(flags || 'wx').trim().toLowerCase();
  if (s === 'r') return { openFlags: fs.constants.O_RDONLY | noFollow, shouldTruncate: false };
  if (s === 'wx') return { openFlags: fs.constants.O_WRONLY | fs.constants.O_CREAT | fs.constants.O_EXCL | noFollow, shouldTruncate: false };
  // P1-7：严禁把 O_TRUNC 传入 openSync，先剥离 O_TRUNC，待 fstatSync 身份核验全过后再 ftruncateSync(fd, 0)
  if (s === 'w') return { openFlags: fs.constants.O_WRONLY | fs.constants.O_CREAT | noFollow, shouldTruncate: true };
  if (s === 'ax') return { openFlags: fs.constants.O_WRONLY | fs.constants.O_CREAT | fs.constants.O_EXCL | fs.constants.O_APPEND | noFollow, shouldTruncate: false };
  throw makeGuardError('UNSUPPORTED_OPEN_FLAGS', `不支持的安全打开标志：${s}`, 422);
}

/**
 * 绑定到已验真工作区对象身份的安全文件句柄辅助器（P1-7）。
 * 每次打开前逐段 lstat 检查、核验工作区根 { dev, ino }、使用 O_NOFOLLOW/排他标志打开，
 * 打开后立刻校验 fstatSync(fd) 与父目录/卷/对象身份一致才允许读写。
 */
export function createSafeWorkspaceHandle(workspaceRec, scope = {}) {
  if (!workspaceRec || !workspaceRec.realRoot) {
    throw makeGuardError('INVALID_WORKSPACE_HANDLE', '缺少合法的工作区绑定记录', 422);
  }
  const allowedPaths = new Set(Array.isArray(scope.paths) ? scope.paths.map((p) => String(p).replace(/\\/g, '/')) : []);
  const maxWriteBytes = Number.isFinite(Number(scope.maxWriteBytes)) && Number(scope.maxWriteBytes) > 0
    ? Math.floor(Number(scope.maxWriteBytes))
    : 64 * 1024;
  const wsIdentity = { dev: workspaceRec.dev, ino: workspaceRec.ino };

  function verifyRootIdentity() {
    let rootLstat;
    try {
      rootLstat = fs.lstatSync(workspaceRec.realRoot);
    } catch {
      throw makeGuardError('WORKSPACE_UNAVAILABLE', '工作区根目录不可访问', 422);
    }
    if (rootLstat.isSymbolicLink() || !rootLstat.isDirectory()) {
      throw makeGuardError('WORKSPACE_REPLACED', '工作区根目录已被替换为非普通目录', 422);
    }
    const realNow = safeRealpath(workspaceRec.realRoot);
    if (normForCompare(realNow) !== normForCompare(workspaceRec.realRoot)) {
      throw makeGuardError('WORKSPACE_REPLACED', '工作区真实路径已偏移', 422);
    }
    if (rootLstat.dev !== workspaceRec.dev || (workspaceRec.ino && rootLstat.ino && rootLstat.ino !== workspaceRec.ino)) {
      throw makeGuardError('WORKSPACE_IDENTITY_CHANGED', '工作区根对象身份发生变化（TOCTOU 拦截）', 422);
    }
    return rootLstat;
  }

  function openSafeFile(relPath, flags = 'wx', mode = 0o600) {
    verifyRootIdentity();

    const check = validateRelativeScopePath(relPath, workspaceRec.realRoot, wsIdentity);
    if (!check.ok) {
      throw makeGuardError(check.code, check.error, check.statusCode || 422);
    }
    if (allowedPaths.size > 0 && !allowedPaths.has(check.relativePath)) {
      throw makeGuardError('SCOPE_PATH_NOT_AUTHORIZED', '目标相对路径不在当前审批授权的 scope 白名单内', 422);
    }

    const parentDir = path.dirname(check.resolvedPath);
    let parentLstat;
    try {
      parentLstat = fs.lstatSync(parentDir);
    } catch {
      throw makeGuardError('PARENT_DIR_MISSING', '目标父目录不存在，禁止隐式跨目录创建', 422);
    }
    if (parentLstat.isSymbolicLink() || !parentLstat.isDirectory()) {
      throw makeGuardError('SYMLINK_FORBIDDEN', '目标父目录为符号链接或非普通目录', 422);
    }
    if (parentLstat.dev !== workspaceRec.dev) {
      throw makeGuardError('CROSS_VOLUME_FORBIDDEN', '目标父目录跨越卷边界', 422);
    }
    const parentReal = safeRealpath(parentDir);
    if (!isInsideRoot(parentReal, workspaceRec.realRoot) || normForCompare(parentReal) !== normForCompare(parentDir)) {
      throw makeGuardError('REPARSE_POINT_FORBIDDEN', '目标父目录存在重解析点或越界', 422);
    }

    const { openFlags: effectiveFlags, shouldTruncate } = normalizeOpenFlags(flags);
    let fd = null;
    try {
      fd = fs.openSync(check.resolvedPath, effectiveFlags, mode);
      let fdStat = fs.fstatSync(fd);
      if (!fdStat.isFile()) {
        throw makeGuardError('NOT_REGULAR_FILE', '打开的文件描述符不是普通文件', 422);
      }
      if (fdStat.dev !== workspaceRec.dev || fdStat.dev !== parentLstat.dev) {
        throw makeGuardError('CROSS_VOLUME_FORBIDDEN', '打开后的文件描述符跨越卷边界', 422);
      }
      if (typeof fdStat.nlink === 'number' && fdStat.nlink > 1) {
        throw makeGuardError('HARDLINK_FORBIDDEN', '打开后的文件存在多个硬链接', 422);
      }

      // 打开后二次核验目标路径与工作区根对象身份（闭环防 TOCTOU）
      const afterLstat = fs.lstatSync(check.resolvedPath);
      if (afterLstat.isSymbolicLink() || !afterLstat.isFile()) {
        throw makeGuardError('SYMLINK_FORBIDDEN', '打开后检测到符号链接替换', 422);
      }
      if (afterLstat.dev !== fdStat.dev || (afterLstat.ino && fdStat.ino && afterLstat.ino !== fdStat.ino)) {
        throw makeGuardError('TOCTOU_FD_MISMATCH', '文件句柄与目录项对象身份不一致', 422);
      }
      const afterParentLstat = fs.lstatSync(parentDir);
      if (afterParentLstat.isSymbolicLink() || afterParentLstat.dev !== parentLstat.dev || (parentLstat.ino && afterParentLstat.ino && afterParentLstat.ino !== parentLstat.ino)) {
        throw makeGuardError('PARENT_TOCTOU_MISMATCH', '父目录在打开期间发生变化', 422);
      }
      verifyRootIdentity();

      // P1-7：仅在全部 fstat / lstat / 父目录 / 工作区根身份核验通过之后才执行截断！
      if (shouldTruncate) {
        fs.ftruncateSync(fd, 0);
        fdStat = fs.fstatSync(fd);
      }

      let closed = false;
      const close = () => {
        if (!closed) {
          closed = true;
          try { fs.closeSync(fd); } catch {}
        }
      };
      return {
        fd,
        relativePath: check.relativePath,
        stat: fdStat,
        workspaceIdentity: { ...wsIdentity },
        close,
      };
    } catch (e) {
      if (fd !== null) {
        try { fs.closeSync(fd); } catch {}
      }
      throw e;
    }
  }

  function writeSafeFile(relPath, data, { exclusive = true, mode = 0o600 } = {}) {
    if (scope.readOnly === true) {
      throw makeGuardError('READONLY_SCOPE', '当前 scope 为只读，禁止写入文件', 403);
    }
    const buf = Buffer.isBuffer(data) ? data : Buffer.from(String(data), 'utf8');
    if (buf.length > maxWriteBytes) {
      throw makeGuardError('MAX_WRITE_BYTES_EXCEEDED', `写入字节数（${buf.length}）超过授权上限（${maxWriteBytes}）`, 422);
    }
    const handle = openSafeFile(relPath, exclusive ? 'wx' : 'w', mode);
    try {
      let written = 0;
      while (written < buf.length) {
        written += fs.writeSync(handle.fd, buf, written, buf.length - written);
      }
      try { fs.fsyncSync(handle.fd); } catch {}
      const postStat = fs.fstatSync(handle.fd);
      return {
        ok: true,
        relativePath: handle.relativePath,
        bytesWritten: written,
        stat: { dev: postStat.dev, ino: postStat.ino, size: postStat.size },
        workspaceIdentity: handle.workspaceIdentity,
      };
    } finally {
      handle.close();
    }
  }

  return Object.freeze({
    workspaceId: workspaceRec.workspaceId,
    identity: Object.freeze({ ...wsIdentity }),
    allowedPaths: Object.freeze([...allowedPaths]),
    maxWriteBytes,
    openSafeFile,
    writeSafeFile,
  });
}

/**
 * 创建 Core 原生跨宿主协调引擎。
 */
export function createCoordinationEngine({
  pairingRegistry,
  dataDir = null,
  coreInstanceId = null,
  readonly = undefined,
  forbiddenRoots = [],
  draftRunner = null,
  executionRunner = null,
  deliveryNotifier = null,
  targetOnlineChecker = null,
  targetedCancelHandler = null,
  taskRunManager = null,
  reviewHook = null,
  maxCreationsPerMin = DEFAULT_MAX_CREATIONS_PER_MIN,
  maxQueuedPerTarget = DEFAULT_MAX_QUEUED_PER_TARGET,
  maxConcurrentPerTarget = DEFAULT_MAX_CONCURRENT_PER_TARGET,
  dedupWindowMs = DEFAULT_DEDUP_WINDOW_MS,
  defaultApprovalTtlMs = DEFAULT_APPROVAL_TTL_MS,
  nowFn = Date.now,
  log = () => {},
} = {}) {
  if (!pairingRegistry || typeof pairingRegistry.diagnoseHostKey !== 'function') {
    throw new Error('createCoordinationEngine requires a valid pairingRegistry');
  }

  const resolvedCoreInstanceId = String(
    coreInstanceId
    || (typeof pairingRegistry.getCoreInstanceId === 'function' ? pairingRegistry.getCoreInstanceId() : '')
    || ('core_' + crypto.randomBytes(8).toString('hex'))
  ).trim();

  const coordDir = dataDir ? path.join(path.resolve(dataDir), 'federation', 'coordination') : null;
  const stateFile = coordDir ? path.join(coordDir, 'state.json') : null;
  const auditFile = coordDir ? path.join(coordDir, 'audit.jsonl') : null;

  const protectedRoots = [
    ...(dataDir ? [path.resolve(dataDir)] : []),
    ...(Array.isArray(forbiddenRoots) ? forbiddenRoots.filter(Boolean).map((p) => path.resolve(p)) : []),
  ];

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

  // 注册工作区表：workspaceId -> { workspaceId, realRoot, dev, ino, label, allowedOperations }
  const workspaces = new Map();
  // 持久状态
  const jobs = new Map();
  // approvalId -> { jobId, choice, consumedAt, executionId, revisionHash, originInstanceId, status }
  const consumedApprovals = new Map();
  // 规范化请求去重索引：dedupHash -> { jobId, createdAtMs }
  const dedupIndex = new Map();
  // 源宿主创建时间戳队列：originInstanceId -> number[]
  const originCreationTimestamps = new Map();
  // 运行中的 AbortController / 执行上下文：jobId -> { controller, runId, executionId, isolatedSessionId, connectionEpoch }
  const activeExecutions = new Map();
  // 持久化暂停标记（对应规范 drafts.paused）
  const draftsState = {
    paused: false,
    pausedAt: null,
    pausedReason: null,
    resumedAt: null,
  };

  function recordAudit(event, fields = {}) {
    const auditId = 'aud_' + crypto.randomBytes(6).toString('hex');
    const entry = {
      auditId,
      event,
      at: nowIso(),
      ...fields,
    };
    try {
      appendAuditLine(auditFile, entry);
    } catch (e) {
      log('[coordination] 审计落盘失败: ' + redactHome(String((e && e.message) || e)));
    }
    return entry;
  }

  function saveState() {
    if (!stateFile) return false;
    if (isReadonly()) return false;
    const consumedObj = {};
    for (const [k, v] of consumedApprovals.entries()) {
      consumedObj[k] = v;
    }
    const dedupObj = {};
    const cutoff = nowMs() - Math.max(1000, Number(dedupWindowMs) || DEFAULT_DEDUP_WINDOW_MS);
    for (const [k, v] of dedupIndex.entries()) {
      if (v && Number(v.createdAtMs) >= cutoff) dedupObj[k] = v;
    }
    atomicWriteJson(stateFile, {
      version: 1,
      protocolVersion: COORDINATION_PROTOCOL_VERSION,
      coreInstanceId: resolvedCoreInstanceId,
      updatedAt: nowIso(),
      drafts: { ...draftsState },
      jobs: [...jobs.values()],
      consumedApprovals: consumedObj,
      dedupIndex: dedupObj,
    });
    return true;
  }

  function loadState() {
    if (!stateFile || !fs.existsSync(stateFile)) return;
    try {
      const raw = JSON.parse(fs.readFileSync(stateFile, 'utf8').replace(/^\uFEFF/, ''));
      if (raw && raw.drafts && typeof raw.drafts === 'object') {
        draftsState.paused = Boolean(raw.drafts.paused);
        draftsState.pausedAt = raw.drafts.pausedAt || null;
        draftsState.pausedReason = raw.drafts.pausedReason || null;
        draftsState.resumedAt = raw.drafts.resumedAt || null;
      }
      if (raw && Array.isArray(raw.jobs)) {
        for (const j of raw.jobs) {
          if (!j || typeof j.jobId !== 'string') continue;
          // 重启后，若有处于 executing 的作业说明进程中断，标记为 interrupted 需先对账，绝不盲目重跑
          if (j.status === JOB_STATES.EXECUTING) {
            j.status = JOB_STATES.INTERRUPTED;
            j.reconciliationRequired = true;
            j.interruptedReason = j.interruptedReason || 'core-restarted-during-execution';
          }
          jobs.set(j.jobId, j);
        }
      }
      if (raw && raw.consumedApprovals && typeof raw.consumedApprovals === 'object') {
        for (const [aid, rec] of Object.entries(raw.consumedApprovals)) {
          if (aid && rec && typeof rec === 'object') {
            consumedApprovals.set(aid, rec);
          }
        }
      }
      if (raw && raw.dedupIndex && typeof raw.dedupIndex === 'object') {
        for (const [h, rec] of Object.entries(raw.dedupIndex)) {
          if (h && rec && typeof rec === 'object') {
            dedupIndex.set(h, rec);
          }
        }
      }
    } catch (e) {
      log('[coordination] 加载协调状态失败: ' + redactHome(String((e && e.message) || e)));
    }
  }

  loadState();

  // 订阅配对吊销事件：立即作废未消费审批并中断受影响作业
  if (typeof pairingRegistry.addRevokeListener === 'function') {
    pairingRegistry.addRevokeListener((ev) => {
      const revokedHost = ev && ev.hostInstanceId;
      if (!revokedHost) return;
      const ts = nowIso();
      let changed = false;
      for (const job of jobs.values()) {
        if (job.originInstanceId !== revokedHost && job.targetInstanceId !== revokedHost) continue;
        if (
          job.status === JOB_STATES.AWAITING_ORIGIN
          || job.status === JOB_STATES.RETURN_UNCONFIRMED
          || job.status === JOB_STATES.EXECUTION_QUEUED
          || job.status === JOB_STATES.DRAFTING
          || job.status === JOB_STATES.ACCEPTED
        ) {
          if (job.pendingApproval && job.pendingApproval.approvalId) {
            consumedApprovals.set(job.pendingApproval.approvalId, {
              jobId: job.jobId,
              choice: 'revoked',
              status: 'revoked',
              consumedAt: ts,
              executionId: null,
              revisionHash: job.revisionHash || null,
              originInstanceId: job.originInstanceId,
            });
          }
          job.status = JOB_STATES.BLOCKED;
          job.blockedReason = 'KEY_REVOKED';
          job.pendingApproval = null;
          job.updatedAt = ts;
          job.auditTimeline.push(recordAudit('job.invalidated_on_revoke', {
            jobId: job.jobId,
            revokedHostInstanceId: revokedHost,
          }));
          changed = true;
        } else if (job.status === JOB_STATES.EXECUTING) {
          job.status = JOB_STATES.INTERRUPTED;
          job.interruptedReason = 'KEY_REVOKED';
          job.reconciliationRequired = true;
          job.updatedAt = ts;
          job.auditTimeline.push(recordAudit('job.interrupted_on_revoke', {
            jobId: job.jobId,
            revokedHostInstanceId: revokedHost,
          }));
          const running = activeExecutions.get(job.jobId);
          if (running && running.controller) {
            try { running.controller.abort(new Error('KEY_REVOKED')); } catch {}
          }
          changed = true;
        }
      }
      if (changed) saveState();
    });
  }

  /**
   * 在 Core 注册一个受控工作区 ID（用于执行边界守卫与 TOCTOU 对象身份绑定）。
   */
  function registerWorkspace({ workspaceId, rootPath, label = '', allowedOperations = null } = {}) {
    const id = String(workspaceId || '').trim();
    if (!id || !/^[a-zA-Z0-9._:-]{1,64}$/.test(id)) {
      return { ok: false, statusCode: 400, code: 'INVALID_WORKSPACE_ID', error: 'workspaceId 格式非法' };
    }
    if (!rootPath || typeof rootPath !== 'string') {
      return { ok: false, statusCode: 400, code: 'INVALID_WORKSPACE_ROOT', error: '缺少工作区根目录' };
    }
    const abs = path.resolve(rootPath);
    let lst;
    try {
      lst = fs.lstatSync(abs);
    } catch {
      return { ok: false, statusCode: 422, code: 'WORKSPACE_NOT_FOUND', error: '工作区目录不存在' };
    }
    if (lst.isSymbolicLink() || !lst.isDirectory()) {
      return { ok: false, statusCode: 422, code: 'WORKSPACE_NOT_REAL_DIR', error: '工作区必须是真实普通目录（禁止符号链接或文件）' };
    }
    let realRoot;
    try {
      realRoot = safeRealpath(abs);
    } catch {
      return { ok: false, statusCode: 422, code: 'WORKSPACE_REALPATH_FAILED', error: '无法解析工作区真实路径' };
    }
    if (normForCompare(realRoot) !== normForCompare(abs)) {
      return { ok: false, statusCode: 422, code: 'WORKSPACE_REPARSE_FORBIDDEN', error: '工作区路径包含重解析点或符号链接，已拒绝' };
    }
    if (isProtectedRootPath(realRoot, protectedRoots)) {
      return { ok: false, statusCode: 422, code: 'PROTECTED_WORKSPACE_FORBIDDEN', error: '禁止将系统、Core 数据、凭据或宿主配置目录注册为执行工作区' };
    }

    const st = fs.statSync(realRoot);
    const ops = Array.isArray(allowedOperations)
      ? allowedOperations.filter((op) => ALLOWED_OPERATION_SET.has(op))
      : [...ALLOWED_OPERATIONS];

    const rec = {
      workspaceId: id,
      realRoot,
      dev: st.dev,
      ino: st.ino,
      label: sanitizeText(label || id, 80),
      allowedOperations: ops,
      registeredAt: nowIso(),
    };
    workspaces.set(id, rec);
    return {
      ok: true,
      statusCode: 200,
      workspaceId: rec.workspaceId,
      label: rec.label,
      identity: { dev: rec.dev, ino: rec.ino },
      allowedOperations: [...rec.allowedOperations],
    };
  }

  function unregisterWorkspace(workspaceId) {
    return workspaces.delete(String(workspaceId || '').trim());
  }

  function getWorkspaceMeta(workspaceId) {
    const rec = workspaces.get(String(workspaceId || '').trim());
    if (!rec) return null;
    return {
      workspaceId: rec.workspaceId,
      label: rec.label,
      identity: { dev: rec.dev, ino: rec.ino },
      allowedOperations: [...rec.allowedOperations],
      registeredAt: rec.registeredAt,
    };
  }

  /**
   * 校验 execution = { workspace, operations, scope }，并执行工作区实时对象身份验证。
   */
  function validateExecutionContract(execution, { allowMissingScope = false } = {}) {
    if (!execution || typeof execution !== 'object' || Array.isArray(execution)) {
      return {
        ok: false,
        statusCode: 422,
        code: 'INVALID_EXECUTION_PAYLOAD',
        error: 'Wave 7 作业缺少合法的 payload.execution = { workspace, operations, scope }',
      };
    }

    const workspaceId = String(execution.workspace || execution.workspaceId || '').trim();
    if (!workspaceId) {
      return { ok: false, statusCode: 422, code: 'MISSING_WORKSPACE_ID', error: 'execution.workspace 必须为 Core 登记的工作区 ID' };
    }
    // 禁止在 workspace 字段直接塞绝对路径或穿越路径
    if (workspaceId.includes('/') || workspaceId.includes('\\') || workspaceId.includes('..') || /^[a-zA-Z]:/.test(workspaceId)) {
      return { ok: false, statusCode: 422, code: 'RAW_WORKSPACE_PATH_FORBIDDEN', error: 'execution.workspace 仅接受已登记的工作区 ID，禁止原始路径' };
    }
    const ws = workspaces.get(workspaceId);
    if (!ws) {
      return { ok: false, statusCode: 422, code: 'UNREGISTERED_WORKSPACE', error: '目标工作区 ID 未在 Core 登记授权' };
    }

    // TOCTOU 检查工作区根目录对象身份
    let rootLstat;
    try {
      rootLstat = fs.lstatSync(ws.realRoot);
    } catch {
      return { ok: false, statusCode: 422, code: 'WORKSPACE_UNAVAILABLE', error: '已登记工作区目录不可访问' };
    }
    if (rootLstat.isSymbolicLink() || !rootLstat.isDirectory()) {
      return { ok: false, statusCode: 422, code: 'WORKSPACE_REPLACED', error: '工作区根目录被替换为非普通目录，已阻断' };
    }
    const currentRealRoot = safeRealpath(ws.realRoot);
    if (normForCompare(currentRealRoot) !== normForCompare(ws.realRoot)) {
      return { ok: false, statusCode: 422, code: 'WORKSPACE_REPLACED', error: '工作区真实路径发生变化，已阻断' };
    }
    if (rootLstat.dev !== ws.dev || (ws.ino && rootLstat.ino && rootLstat.ino !== ws.ino)) {
      return { ok: false, statusCode: 422, code: 'WORKSPACE_IDENTITY_CHANGED', error: '工作区目录对象身份已变化（TOCTOU 拦截）' };
    }

    // operations 校验
    const operations = Array.isArray(execution.operations)
      ? execution.operations.map((o) => String(o || '').trim().toLowerCase()).filter(Boolean)
      : [];
    if (!operations.length) {
      return { ok: false, statusCode: 422, code: 'MISSING_OPERATIONS', error: 'execution.operations 不能为空' };
    }
    for (const op of operations) {
      if (!ALLOWED_OPERATION_SET.has(op)) {
        return { ok: false, statusCode: 422, code: 'UNSUPPORTED_OPERATION', error: `不支持的操作类型：${op}` };
      }
      if (!ws.allowedOperations.includes(op)) {
        return { ok: false, statusCode: 422, code: 'OPERATION_NOT_ALLOWED_IN_WORKSPACE', error: `工作区未授权操作：${op}` };
      }
    }

    // scope 校验
    const scope = execution.scope;
    if (!scope || typeof scope !== 'object' || Array.isArray(scope)) {
      if (allowMissingScope) {
        return { ok: false, needsScope: true, statusCode: 422, code: 'NEEDS_SCOPE', error: '缺少执行范围 scope' };
      }
      return { ok: false, statusCode: 422, code: 'MISSING_SCOPE', error: 'execution.scope 缺失或非法' };
    }

    const rawPaths = Array.isArray(scope.paths) ? scope.paths : [];
    if (!rawPaths.length) {
      if (allowMissingScope) {
        return { ok: false, needsScope: true, statusCode: 422, code: 'NEEDS_SCOPE', error: 'execution.scope.paths 不能为空' };
      }
      return { ok: false, statusCode: 422, code: 'EMPTY_SCOPE_PATHS', error: 'execution.scope.paths 必须至少指定一条授权相对路径' };
    }

    const validatedPaths = [];
    for (const p of rawPaths) {
      const check = validateRelativeScopePath(p, ws.realRoot, { dev: ws.dev, ino: ws.ino });
      if (!check.ok) return check;
      validatedPaths.push(check.relativePath);
    }

    const maxWriteBytes = Number.isFinite(Number(scope.maxWriteBytes)) && Number(scope.maxWriteBytes) > 0
      ? Math.min(Math.floor(Number(scope.maxWriteBytes)), 10 * 1024 * 1024)
      : 64 * 1024;
    const maxDurationMs = Number.isFinite(Number(scope.maxDurationMs)) && Number(scope.maxDurationMs) > 0
      ? Math.min(Math.floor(Number(scope.maxDurationMs)), 30 * 60 * 1000)
      : 60 * 1000;
    const maxFiles = Number.isFinite(Number(scope.maxFiles)) && Number(scope.maxFiles) > 0
      ? Math.min(Math.floor(Number(scope.maxFiles)), 100)
      : validatedPaths.length;

    return {
      ok: true,
      workspace: ws,
      normalizedExecution: {
        workspace: ws.workspaceId,
        operations: [...new Set(operations)].sort(),
        scope: {
          paths: [...new Set(validatedPaths)].sort(),
          maxWriteBytes,
          maxDurationMs,
          maxFiles,
          readOnly: scope.readOnly === true,
        },
      },
    };
  }

  function verifyKernelEnvelope(provenance) {
    if (!provenance || typeof provenance !== 'object') {
      return { ok: false, statusCode: 403, code: 'FORGED_KERNEL_STAMP', error: '缺少受信任内核信封来源证明' };
    }
    if (provenance.stampedBy !== 'kernel') {
      return { ok: false, statusCode: 403, code: 'FORGED_KERNEL_STAMP', error: '信封 stampedBy 必须为 kernel' };
    }
    if (provenance.spoofAttemptDetected === true) {
      return { ok: false, statusCode: 403, code: 'FORGED_KERNEL_STAMP', error: '检测到适配器/来源冒充标记，已阻断' };
    }
    return { ok: true };
  }

  function countTargetQueued(targetInstanceId) {
    let n = 0;
    for (const j of jobs.values()) {
      if (j.targetInstanceId !== targetInstanceId) continue;
      if (
        j.status === JOB_STATES.ACCEPTED
        || j.status === JOB_STATES.DRAFTING
        || j.status === JOB_STATES.AWAITING_ORIGIN
        || j.status === JOB_STATES.RETURN_UNCONFIRMED
        || j.status === JOB_STATES.EXECUTION_QUEUED
      ) {
        n += 1;
      }
    }
    return n;
  }

  function countTargetExecuting(targetInstanceId) {
    let n = 0;
    for (const j of jobs.values()) {
      if (j.targetInstanceId === targetInstanceId && j.status === JOB_STATES.EXECUTING) n += 1;
    }
    return n;
  }

  function checkAndRecordOriginRate(originInstanceId) {
    const t = nowMs();
    const cutoff = t - DEFAULT_RATE_WINDOW_MS;
    const list = (originCreationTimestamps.get(originInstanceId) || []).filter((ts) => ts > cutoff);
    if (list.length >= maxCreationsPerMin) {
      originCreationTimestamps.set(originInstanceId, list);
      return false;
    }
    list.push(t);
    originCreationTimestamps.set(originInstanceId, list);
    return true;
  }

  function sanitizeJobForView(job) {
    if (!job) return null;
    return {
      jobId: job.jobId,
      protocolVersion: job.protocolVersion,
      coreInstanceId: job.coreInstanceId,
      kind: job.kind,
      status: job.status,
      originInstanceId: job.originInstanceId,
      targetInstanceId: job.targetInstanceId,
      targetChannel: job.targetChannel,
      title: job.title,
      body: job.body,
      execution: job.execution ? JSON.parse(JSON.stringify(job.execution)) : null,
      plan: job.plan ? JSON.parse(JSON.stringify(job.plan)) : null,
      draft: job.draft ? JSON.parse(JSON.stringify(job.draft)) : null,
      revision: job.revision,
      revisionHash: job.revisionHash || null,
      ref: job.ref || null,
      replyToMessageId: job.replyToMessageId || null,
      pendingApproval: job.pendingApproval ? { ...job.pendingApproval } : null,
      executionId: job.executionId || null,
      runId: job.runId || null,
      isolatedSessionId: job.isolatedSessionId || null,
      connectionEpoch: job.connectionEpoch || null,
      receipt: job.receipt ? JSON.parse(JSON.stringify(job.receipt)) : null,
      reviewReceipt: job.reviewReceipt ? JSON.parse(JSON.stringify(job.reviewReceipt)) : null,
      notifications: Array.isArray(job.notifications) ? job.notifications.map((n) => ({ ...n })) : [],
      blockedReason: job.blockedReason || null,
      interruptedReason: job.interruptedReason || null,
      reconciliationRequired: Boolean(job.reconciliationRequired),
      createdAt: job.createdAt,
      updatedAt: job.updatedAt,
      auditTimeline: Array.isArray(job.auditTimeline) ? job.auditTimeline.map((a) => ({ ...a })) : [],
    };
  }

  async function notifyOriginAndNative(job, kind, summaryPayload) {
    const recipients = [...new Set(['native', job.originInstanceId].filter(Boolean))];
    const sent = [];
    for (const r of recipients) {
      // P1-6：未配置真实送达传输层时绝不假装送达成功（confirmed 严格为 false）
      let confirmed = false;
      let reason = null;
      if (typeof deliveryNotifier === 'function') {
        try {
          const res = await deliveryNotifier({ recipient: r, kind, jobId: job.jobId, payload: summaryPayload });
          confirmed = Boolean(res && res.confirmed === true);
          if (!confirmed) reason = (res && res.reason) || 'DELIVERY_NOT_CONFIRMED';
        } catch {
          confirmed = false;
          reason = 'DELIVERY_EXCEPTION';
        }
      } else {
        confirmed = false;
        reason = 'NO_DELIVERY_TRANSPORT';
      }
      const rec = { recipient: r, kind, confirmed, ...(reason ? { reason } : {}), at: nowIso() };
      job.notifications.push(rec);
      sent.push(rec);
    }
    return sent;
  }

  /**
   * 冻结当前计划与草稿快照，签发一次性 approvalId 与 24h 内有效期。
   */
  function freezeSnapshotAndIssueApproval(job, { plan, draft, approvalTtlMs } = {}) {
    const cleanPlan = plan && typeof plan === 'object' ? JSON.parse(JSON.stringify(plan)) : {
      workspace: job.execution ? job.execution.workspace : null,
      operations: job.execution ? job.execution.operations : [],
      paths: job.execution && job.execution.scope ? job.execution.scope.paths : [],
    };
    const cleanDraft = draft && typeof draft === 'object' ? JSON.parse(JSON.stringify(draft)) : {
      summary: sanitizeText(job.title || job.body, 500),
      readOnlyDrafted: true,
      noSideEffects: true,
    };

    const { revisionHash, ref } = computeRevisionSnapshot({
      jobId: job.jobId,
      plan: cleanPlan,
      draft: cleanDraft,
    });

    const issuedMs = nowMs();
    const rawTtl = Number(approvalTtlMs || defaultApprovalTtlMs);
    const effectiveTtl = Math.min(Math.max(1000, Number.isFinite(rawTtl) ? Math.floor(rawTtl) : DEFAULT_APPROVAL_TTL_MS), MAX_APPROVAL_TTL_MS);
    const issuedAt = nowIso(issuedMs);
    const expiresAt = nowIso(issuedMs + effectiveTtl);
    const approvalId = 'apr_' + crypto.randomBytes(10).toString('hex');
    const replyToMessageId = job.replyToMessageId || ('msg_' + crypto.randomBytes(8).toString('hex'));

    job.plan = cleanPlan;
    job.draft = cleanDraft;
    job.revision = (job.revision || 0) + 1;
    job.revisionHash = revisionHash;
    job.ref = ref;
    job.replyToMessageId = replyToMessageId;
    job.pendingApproval = {
      approvalId,
      protocolVersion: COORDINATION_PROTOCOL_VERSION,
      purpose: COORDINATION_DECISION_PURPOSE,
      coreInstanceId: resolvedCoreInstanceId,
      originInstanceId: job.originInstanceId,
      targetInstanceId: job.targetInstanceId,
      targetChannel: job.targetChannel,
      jobId: job.jobId,
      revisionHash,
      ref,
      replyToMessageId,
      issuedAt,
      expiresAt,
      maxTtlMs: MAX_APPROVAL_TTL_MS,
    };
    job.updatedAt = issuedAt;
    return job.pendingApproval;
  }

  /**
   * 提交 Wave 7 跨宿主作业（POST /api/federation/jobs 或 soul_federation_send 分流入口）。
   */
  async function submitJob(input = {}, context = {}) {
    if (isReadonly() || context.readonly === true) {
      return { ok: false, statusCode: 403, code: 'SOUL_READONLY', error: '只读模式下禁止创建跨宿主协调作业' };
    }

    const o = input && typeof input === 'object' ? input : {};
    const coordVer = String(
      o.coordinationVersion
      || (o.payload && o.payload.coordinationVersion)
      || ''
    ).trim();
    if (coordVer !== COORDINATION_PROTOCOL_VERSION) {
      return {
        ok: false,
        statusCode: 400,
        code: 'UNSUPPORTED_COORDINATION_VERSION',
        error: `不支持的协调协议版本：${coordVer || '(empty)'}，仅支持 ${COORDINATION_PROTOCOL_VERSION}`,
      };
    }

    if (draftsState.paused && o.bypassPause !== true) {
      return {
        ok: false,
        statusCode: 409,
        code: 'COORDINATION_PAUSED',
        paused: true,
        error: '跨宿主协调队列处于紧急暂停状态，禁止新建作业调度',
      };
    }

    const kind = String(o.kind || '').trim().toLowerCase();
    if (!ALLOWED_JOB_KIND_SET.has(kind)) {
      return {
        ok: false,
        statusCode: 422,
        code: 'INVALID_JOB_KIND',
        error: `Wave 7 作业仅支持单播 task 或 handoff，当前 kind=${kind || '(empty)'}`,
      };
    }

    const rawTo = String(o.targetInstanceId || o.toPeer || '').trim();
    if (!rawTo || rawTo.toLowerCase() === 'broadcast' || rawTo === '*') {
      return {
        ok: false,
        statusCode: 422,
        code: 'BROADCAST_FORBIDDEN',
        error: 'Wave 7 执行作业仅允许单播目标宿主实例，禁止广播',
      };
    }

    // P1-1：来源身份必须严格取自服务端认证上下文，绝不回退到调用方自报的 originInstanceId / fromPeer！
    const authOrigin = context && typeof context.authenticatedHostInstanceId === 'string'
      ? context.authenticatedHostInstanceId.trim()
      : '';
    if (!authOrigin) {
      return {
        ok: false,
        statusCode: 401,
        code: 'ORIGIN_AUTH_REQUIRED',
        error: '缺少经服务端认证的来源宿主上下文，拒绝采信调用方自报身份',
      };
    }
    const claimedOrigin = String(o.originInstanceId || o.fromPeer || '').trim();
    if (claimedOrigin && authOrigin !== claimedOrigin) {
      return {
        ok: false,
        statusCode: 403,
        code: 'ORIGIN_SPOOF_DETECTED',
        error: '请求声明的来源实例与已认证宿主上下文不一致',
      };
    }
    const originInstanceId = authOrigin;
    const targetInstanceId = rawTo;

    if (originInstanceId === targetInstanceId) {
      return { ok: false, statusCode: 422, code: 'SELF_TARGET_FORBIDDEN', error: '禁止源宿主向自身提交跨宿主执行作业' };
    }

    // 内核信封来源校验（仅采信服务端 context 传入的 kernelEnvelope；绝不盲信请求体自报）
    const envProv = (context && context.kernelEnvelope) || null;
    if (envProv) {
      const kCheck = verifyKernelEnvelope(envProv);
      if (!kCheck.ok) return kCheck;
    }

    const executionInput = (o.payload && typeof o.payload === 'object' && o.payload.execution)
      ? o.payload.execution
      : o.execution;

    const allowNeedsScope = o.allowNeedsScope === true;
    const execCheck = validateExecutionContract(executionInput, { allowMissingScope: allowNeedsScope });
    if (!execCheck.ok && !execCheck.needsScope) {
      return execCheck;
    }

    // 速率与队列限流
    if (!checkAndRecordOriginRate(originInstanceId)) {
      return {
        ok: false,
        statusCode: 429,
        code: 'RATE_LIMIT_EXCEEDED',
        limitPerMin: maxCreationsPerMin,
        error: `源宿主新建作业速率超限（上限 ${maxCreationsPerMin}/分钟）`,
      };
    }
    if (countTargetQueued(targetInstanceId) >= maxQueuedPerTarget) {
      return {
        ok: false,
        statusCode: 429,
        code: 'TARGET_QUEUE_FULL',
        maxQueuedPerTarget,
        error: `目标宿主等待队列已满（上限 ${maxQueuedPerTarget} 项）`,
      };
    }

    const title = sanitizeText(o.title || '', 200);
    const body = sanitizeText(o.body || '', 4000);
    const targetChannel = String(o.targetChannel || `coord:${targetInstanceId}`).trim().slice(0, 120);

    // 10 分钟规范化请求去重
    const dedupHash = sha256Hex(Buffer.from(canonicalJson([
      COORDINATION_PROTOCOL_VERSION,
      originInstanceId,
      targetInstanceId,
      targetChannel,
      kind,
      title,
      body,
      execCheck.ok ? execCheck.normalizedExecution : null,
    ]), 'utf8'));

    const existingDedup = dedupIndex.get(dedupHash);
    const now = nowMs();
    if (existingDedup && (now - existingDedup.createdAtMs) < dedupWindowMs) {
      return {
        ok: false,
        statusCode: 409,
        code: 'DUPLICATE_JOB_REQUEST',
        existingJobId: existingDedup.jobId,
        error: '10 分钟内检测到重复的规范化跨宿主作业请求',
      };
    }

    const jobId = 'job_' + now.toString(36) + '_' + crypto.randomBytes(6).toString('hex');
    const ts = nowIso(now);

    const job = {
      jobId,
      protocolVersion: COORDINATION_PROTOCOL_VERSION,
      coreInstanceId: resolvedCoreInstanceId,
      kind,
      status: JOB_STATES.ACCEPTED,
      originInstanceId,
      targetInstanceId,
      targetChannel,
      title,
      body,
      execution: execCheck.ok ? execCheck.normalizedExecution : null,
      plan: null,
      draft: null,
      revision: 0,
      revisionHash: null,
      ref: null,
      replyToMessageId: o.replyToMessageId ? String(o.replyToMessageId).trim().slice(0, 120) : null,
      pendingApproval: null,
      executionId: null,
      runId: null,
      isolatedSessionId: null,
      connectionEpoch: null,
      receipt: null,
      reviewReceipt: null,
      notifications: [],
      blockedReason: null,
      interruptedReason: null,
      reconciliationRequired: false,
      createdAt: ts,
      updatedAt: ts,
      auditTimeline: [],
    };

    job.auditTimeline.push(recordAudit('job.accepted', {
      jobId,
      originInstanceId,
      targetInstanceId,
      kind,
    }));

    jobs.set(jobId, job);
    dedupIndex.set(dedupHash, { jobId, createdAtMs: now });

    // 若缺少 scope 且允许记录 needs_scope，止步于 needs_scope（不进入 drafting/execution）
    if (execCheck.needsScope) {
      job.status = JOB_STATES.NEEDS_SCOPE;
      job.blockedReason = 'NEEDS_SCOPE';
      job.updatedAt = nowIso();
      job.auditTimeline.push(recordAudit('job.needs_scope', { jobId }));
      saveState();
      return {
        ok: true,
        statusCode: 202,
        jobId,
        status: job.status,
        job: sanitizeJobForView(job),
      };
    }

    // 配对检查：源宿主与目标宿主必须均处于 active 配对状态
    const originDiag = pairingRegistry.diagnoseHostKey(originInstanceId);
    const targetDiag = pairingRegistry.diagnoseHostKey(targetInstanceId);
    if (!originDiag.ok || !targetDiag.ok) {
      job.status = JOB_STATES.UNPAIRED_HOST;
      job.blockedReason = !originDiag.ok ? `ORIGIN_${originDiag.code}` : `TARGET_${targetDiag.code}`;
      job.updatedAt = nowIso();
      job.auditTimeline.push(recordAudit('job.unpaired_host', {
        jobId,
        reason: job.blockedReason,
      }));
      saveState();
      return {
        ok: false,
        statusCode: 403,
        code: 'UNPAIRED_HOST',
        jobId,
        status: job.status,
        reason: job.blockedReason,
        job: sanitizeJobForView(job),
        error: '源宿主或目标宿主未完成有效 Ed25519 配对，拒绝进入草稿与执行',
      };
    }

    saveState();

    // 默认自动推进只读草稿阶段（除非显式 autoDraft: false）
    if (o.autoDraft !== false) {
      const draftRes = await runDraftStage(jobId, { approvalTtlMs: o.approvalTtlMs });
      if (!draftRes.ok) return draftRes;
      return {
        ok: true,
        statusCode: 201,
        jobId,
        status: draftRes.status,
        revisionHash: draftRes.revisionHash,
        ref: draftRes.ref,
        approvalId: draftRes.approvalId,
        job: draftRes.job,
      };
    }

    return {
      ok: true,
      statusCode: 201,
      jobId,
      status: job.status,
      job: sanitizeJobForView(job),
    };
  }

  /**
   * 只读草稿阶段（无 shell、无写、无 web、无钩子、无任意出站）。
   */
  async function runDraftStage(jobId, { approvalTtlMs } = {}) {
    const job = jobs.get(String(jobId || '').trim());
    if (!job) return { ok: false, statusCode: 404, code: 'JOB_NOT_FOUND', error: '作业不存在' };
    if (job.status !== JOB_STATES.ACCEPTED && job.status !== JOB_STATES.NEEDS_SCOPE) {
      return { ok: false, statusCode: 409, code: 'INVALID_JOB_STATE', error: `当前状态 ${job.status} 不允许进入 drafting` };
    }
    if (draftsState.paused) {
      return { ok: false, statusCode: 409, code: 'COORDINATION_PAUSED', error: '协调队列已暂停，禁止启动草稿' };
    }

    // 检查目标在线（若注入在线探针）
    if (typeof targetOnlineChecker === 'function') {
      const online = await targetOnlineChecker(job.targetInstanceId);
      if (!online) {
        job.status = JOB_STATES.BLOCKED;
        job.blockedReason = 'TARGET_OFFLINE';
        job.updatedAt = nowIso();
        job.auditTimeline.push(recordAudit('job.target_offline_before_draft', { jobId }));
        saveState();
        return { ok: false, statusCode: 503, code: 'TARGET_OFFLINE', jobId, status: job.status, error: '目标宿主当前离线，无法启动只读草稿' };
      }
    }

    // P1-6：未配置真实只读 draftRunner 时必须 fail-closed，绝不伪造草稿或标 readOnlyVerified: true！
    if (typeof draftRunner !== 'function') {
      job.status = JOB_STATES.BLOCKED;
      job.blockedReason = 'DRAFT_RUNNER_UNAVAILABLE';
      job.updatedAt = nowIso();
      job.auditTimeline.push(recordAudit('job.draft_runner_unavailable', { jobId }));
      saveState();
      return {
        ok: false,
        statusCode: 503,
        code: 'DRAFT_RUNNER_UNAVAILABLE',
        jobId,
        status: job.status,
        error: '未配置只读草稿执行器（draftRunner），拒绝伪造草稿或标记 readOnlyVerified',
      };
    }

    job.status = JOB_STATES.DRAFTING;
    job.updatedAt = nowIso();
    job.auditTimeline.push(recordAudit('job.drafting_started', { jobId, readOnly: true }));
    saveState();

    const res = await draftRunner({
      job: sanitizeJobForView(job),
      readOnly: true,
      capabilities: Object.freeze({
        shell: false,
        fileWrite: false,
        web: false,
        hooks: false,
        outboundNetwork: false,
      }),
    });
    if (!res || res.ok === false) {
      job.status = JOB_STATES.BLOCKED;
      job.blockedReason = (res && res.code) || 'DRAFT_FAILED';
      job.updatedAt = nowIso();
      job.auditTimeline.push(recordAudit('job.draft_failed', { jobId, reason: job.blockedReason }));
      saveState();
      return { ok: false, statusCode: 422, code: job.blockedReason, jobId, status: job.status, error: (res && res.error) || '只读草稿生成失败' };
    }
    const plan = res.plan || null;
    const draft = res.draft || null;

    const pending = freezeSnapshotAndIssueApproval(job, { plan, draft, approvalTtlMs });

    // 送达 native 与源宿主（源为 native 时去重）；无送达传输层或未确认一律落入 return_unconfirmed
    const sent = await notifyOriginAndNative(job, 'draft_ready', {
      jobId: job.jobId,
      revisionHash: job.revisionHash,
      ref: job.ref,
      approvalId: pending.approvalId,
      expiresAt: pending.expiresAt,
    });
    const originDelivery = sent.find((x) => x.recipient === job.originInstanceId);
    if (!originDelivery || originDelivery.confirmed !== true) {
      job.status = JOB_STATES.RETURN_UNCONFIRMED;
      job.updatedAt = nowIso();
      job.auditTimeline.push(recordAudit('job.return_unconfirmed', {
        jobId,
        revisionHash: job.revisionHash,
        reason: (originDelivery && originDelivery.reason) || 'ORIGIN_DELIVERY_UNCONFIRMED',
      }));
    } else {
      job.status = JOB_STATES.AWAITING_ORIGIN;
      job.updatedAt = nowIso();
      job.auditTimeline.push(recordAudit('job.awaiting_origin', {
        jobId,
        revisionHash: job.revisionHash,
        ref: job.ref,
        approvalId: pending.approvalId,
      }));
    }

    saveState();
    return {
      ok: true,
      statusCode: 200,
      jobId: job.jobId,
      status: job.status,
      revisionHash: job.revisionHash,
      ref: job.ref,
      approvalId: pending.approvalId,
      job: sanitizeJobForView(job),
    };
  }

  /**
   * 显式确认源宿主收到草稿快照（从 return_unconfirmed -> awaiting_origin）。
   */
  function confirmDraftReturn(jobId) {
    if (isReadonly()) {
      return { ok: false, statusCode: 403, code: 'SOUL_READONLY', error: '只读模式下禁止变更作业状态' };
    }
    const job = jobs.get(String(jobId || '').trim());
    if (!job) return { ok: false, statusCode: 404, code: 'JOB_NOT_FOUND', error: '作业不存在' };
    if (job.status !== JOB_STATES.RETURN_UNCONFIRMED) {
      return { ok: false, statusCode: 409, code: 'INVALID_JOB_STATE', error: `当前状态为 ${job.status}，非 return_unconfirmed` };
    }
    job.status = JOB_STATES.AWAITING_ORIGIN;
    job.updatedAt = nowIso();
    job.auditTimeline.push(recordAudit('job.return_confirmed', { jobId: job.jobId, revisionHash: job.revisionHash }));
    saveState();
    return { ok: true, statusCode: 200, jobId: job.jobId, status: job.status, job: sanitizeJobForView(job) };
  }

  /**
   * 更新草稿或范围：立即重新冻结快照并使旧修订/旧 approvalId 失效。
   */
  function updateDraftOrScope(jobId, { plan, draft, execution, approvalTtlMs } = {}) {
    if (isReadonly()) {
      return { ok: false, statusCode: 403, code: 'SOUL_READONLY', error: '只读模式下禁止修改草稿或范围' };
    }
    const job = jobs.get(String(jobId || '').trim());
    if (!job) return { ok: false, statusCode: 404, code: 'JOB_NOT_FOUND', error: '作业不存在' };
    if (
      job.status !== JOB_STATES.AWAITING_ORIGIN
      && job.status !== JOB_STATES.NEEDS_SCOPE
      && job.status !== JOB_STATES.RETURN_UNCONFIRMED
      && job.status !== JOB_STATES.DRAFTING
    ) {
      return { ok: false, statusCode: 409, code: 'INVALID_JOB_STATE', error: `当前状态 ${job.status} 不允许修改草稿或范围` };
    }

    if (execution !== undefined) {
      const check = validateExecutionContract(execution, { allowMissingScope: false });
      if (!check.ok) return check;
      job.execution = check.normalizedExecution;
    }

    const oldRevisionHash = job.revisionHash;
    const oldApprovalId = job.pendingApproval ? job.pendingApproval.approvalId : null;
    if (oldApprovalId) {
      consumedApprovals.set(oldApprovalId, {
        jobId: job.jobId,
        choice: 'superseded',
        status: 'superseded',
        consumedAt: nowIso(),
        executionId: null,
        revisionHash: oldRevisionHash,
        originInstanceId: job.originInstanceId,
      });
    }

    const nextPlan = plan !== undefined ? plan : {
      ...(job.plan && typeof job.plan === 'object' ? job.plan : {}),
      workspace: job.execution ? job.execution.workspace : null,
      operations: job.execution ? job.execution.operations : [],
      paths: job.execution && job.execution.scope ? job.execution.scope.paths : [],
    };
    const nextDraft = draft !== undefined ? draft : job.draft;

    const pending = freezeSnapshotAndIssueApproval(job, {
      plan: nextPlan,
      draft: nextDraft,
      approvalTtlMs,
    });
    job.status = JOB_STATES.AWAITING_ORIGIN;
    job.blockedReason = null;
    job.auditTimeline.push(recordAudit('job.revision_updated', {
      jobId: job.jobId,
      oldRevisionHash,
      newRevisionHash: job.revisionHash,
      newApprovalId: pending.approvalId,
    }));
    saveState();

    return {
      ok: true,
      statusCode: 200,
      jobId: job.jobId,
      status: job.status,
      revisionHash: job.revisionHash,
      ref: job.ref,
      approvalId: pending.approvalId,
      job: sanitizeJobForView(job),
    };
  }

  /**
   * 授权查看单个作业与脱敏签署快照（GET /api/federation/jobs/:jobId）。
   */
  function showJob(jobId, { requesterInstanceId = null, isTrustedLocal = false } = {}) {
    const job = jobs.get(String(jobId || '').trim());
    if (!job) return { ok: false, statusCode: 404, code: 'JOB_NOT_FOUND', error: '作业不存在' };
    if (!isTrustedLocal) {
      const reqId = String(requesterInstanceId || '').trim();
      if (!reqId || (reqId !== job.originInstanceId && reqId !== job.targetInstanceId && reqId !== 'native')) {
        return { ok: false, statusCode: 403, code: 'FORBIDDEN_JOB_ACCESS', error: '无权查看该跨宿主作业' };
      }
    }
    return {
      ok: true,
      statusCode: 200,
      readonly: true,
      job: sanitizeJobForView(job),
    };
  }

  /**
   * 按实例授权列出协调队列（GET /api/federation/jobs）。
   */
  function listJobs({ requesterInstanceId = null, isTrustedLocal = false, status = null, role = null } = {}) {
    const reqId = String(requesterInstanceId || '').trim();
    const statusFilter = status ? String(status).trim().toLowerCase() : null;
    const roleFilter = role ? String(role).trim().toLowerCase() : null;
    const out = [];
    for (const job of jobs.values()) {
      if (!isTrustedLocal) {
        if (!reqId) continue;
        if (job.originInstanceId !== reqId && job.targetInstanceId !== reqId && reqId !== 'native') continue;
      }
      if (statusFilter && job.status !== statusFilter) continue;
      if (roleFilter === 'origin' && reqId && job.originInstanceId !== reqId) continue;
      if (roleFilter === 'target' && reqId && job.targetInstanceId !== reqId) continue;
      out.push(sanitizeJobForView(job));
    }
    out.sort((a, b) => Date.parse(b.updatedAt || 0) - Date.parse(a.updatedAt || 0));
    return {
      ok: true,
      statusCode: 200,
      paused: draftsState.paused,
      total: out.length,
      jobs: out,
    };
  }

  /**
   * 核心同步 CAS 审批验签与消费入口（POST /api/federation/jobs/:jobId/decision）。
   * 注意：所有验证与一次性 approvalId 消费落盘在首个 await 之前同步完成，彻底免疫并发双提交！
   */
  async function submitDecision(jobId, decisionInput = {}, context = {}) {
    if (isReadonly() || context.readonly === true) {
      return { ok: false, statusCode: 403, code: 'SOUL_READONLY', error: '只读模式下禁止提交审批决定' };
    }
    if (context.authType === 'browser-shared' || context.authType === 'browser-shared-token') {
      return { ok: false, statusCode: 403, code: 'BROWSER_CANNOT_SIGN', error: '浏览器共用凭据不具备审批签署权限' };
    }

    const job = jobs.get(String(jobId || '').trim());
    if (!job) {
      return { ok: false, statusCode: 404, code: 'JOB_NOT_FOUND', error: '作业不存在' };
    }

    const d = decisionInput && typeof decisionInput === 'object' ? decisionInput : {};

    // 1. 内核信封来源校验（P1-1：仅采信服务端 context.kernelEnvelope，严禁读取请求体自报的 kernelStamp/kernelEnvelope）
    if (d.kernelEnvelope !== undefined || d.kernelStamp !== undefined || d.envelopeProvenance !== undefined) {
      return {
        ok: false,
        statusCode: 403,
        code: 'FORGED_KERNEL_STAMP',
        error: '拒绝请求体中调用方自报的 kernelEnvelope / kernelStamp',
      };
    }
    const envProv = (context && context.kernelEnvelope) || null;
    const kCheck = verifyKernelEnvelope(envProv);
    if (!kCheck.ok) return kCheck;

    // 2. 严拒降级协议或未知用途
    if (String(d.protocolVersion || '') !== COORDINATION_PROTOCOL_VERSION) {
      return {
        ok: false,
        statusCode: 400,
        code: 'PROTOCOL_VERSION_MISMATCH',
        error: `仅接受 ${COORDINATION_PROTOCOL_VERSION} 协议决策，禁止降级授权`,
      };
    }
    if (String(d.purpose || '') !== COORDINATION_DECISION_PURPOSE) {
      return {
        ok: false,
        statusCode: 400,
        code: 'INVALID_DECISION_PURPOSE',
        error: `决策 purpose 必须为 ${COORDINATION_DECISION_PURPOSE}`,
      };
    }

    const choice = String(d.choice || '').trim().toLowerCase();
    if (choice !== 'approve' && choice !== 'reject') {
      return { ok: false, statusCode: 400, code: 'INVALID_DECISION_CHOICE', error: 'choice 仅支持 approve 或 reject' };
    }

    // 3. 紧急暂停拦截（暂停期间严禁批准启动执行；恢复后也不会自动重放）
    if (choice === 'approve' && draftsState.paused) {
      return {
        ok: false,
        statusCode: 409,
        code: 'COORDINATION_PAUSED',
        paused: true,
        error: '协调队列处于紧急暂停状态，拒绝批准执行（恢复后不会自动重放）',
      };
    }

    // 4. 一次性 approvalId 重放检查（在任何 await 前同步检查！）
    const approvalId = String(d.approvalId || '').trim();
    if (!approvalId) {
      return { ok: false, statusCode: 400, code: 'MISSING_APPROVAL_ID', error: '缺少 approvalId' };
    }
    if (consumedApprovals.has(approvalId)) {
      const prev = consumedApprovals.get(approvalId);
      const isSuperseded = prev && prev.status === 'superseded';
      const isRevoked = prev && prev.status === 'revoked';
      if (isSuperseded) {
        return {
          ok: false,
          statusCode: 409,
          code: 'REVISION_MISMATCH',
          error: '草稿或范围已变更，旧版审批快照已失效',
        };
      }
      if (isRevoked) {
        return {
          ok: false,
          statusCode: 401,
          code: 'KEY_REVOKED',
          error: '关联配对密钥已吊销，该审批许可已作废',
        };
      }
      return {
        ok: false,
        statusCode: 409,
        code: 'APPROVAL_ALREADY_CONSUMED',
        error: '该 approvalId 已被一次性消费，严禁重放或重复提交',
      };
    }

    // 5. 作业状态与待审快照检查
    if (job.status !== JOB_STATES.AWAITING_ORIGIN || !job.pendingApproval) {
      return {
        ok: false,
        statusCode: 409,
        code: 'INVALID_JOB_STATE',
        status: job.status,
        error: `作业当前状态为 ${job.status}，无法接受审批决定`,
      };
    }

    // 6. Core / Origin / Target / Channel / ReplyTo 绑定校验
    if (String(d.coreInstanceId || '') !== resolvedCoreInstanceId) {
      return { ok: false, statusCode: 403, code: 'CORE_INSTANCE_MISMATCH', error: 'coreInstanceId 不匹配' };
    }

    // 明确拦截接收方自签
    const signerId = String(d.signerInstanceId || d.originInstanceId || '').trim();
    if (signerId === job.targetInstanceId) {
      return { ok: false, statusCode: 403, code: 'TARGET_SELF_APPROVAL_FORBIDDEN', error: '严禁目标宿主对发给自己的作业进行自签批准' };
    }
    if (String(d.originInstanceId || '') !== job.originInstanceId) {
      return { ok: false, statusCode: 403, code: 'WRONG_ORIGIN_HOST', error: '决策 originInstanceId 与作业源宿主不匹配' };
    }
    if (String(d.targetInstanceId || '') !== job.targetInstanceId) {
      return { ok: false, statusCode: 403, code: 'TARGET_MISMATCH', error: '决策 targetInstanceId 与作业目标宿主不匹配' };
    }
    if (String(d.targetChannel || '') !== job.targetChannel) {
      return { ok: false, statusCode: 409, code: 'TARGET_CHANNEL_MISMATCH', error: '决策 targetChannel 与作业目标频道不匹配' };
    }
    if (String(d.replyToMessageId || '') !== job.replyToMessageId) {
      return { ok: false, statusCode: 409, code: 'REPLY_TO_MISMATCH', error: '决策 replyToMessageId 与当前草稿回执不匹配' };
    }
    if (String(d.jobId || job.jobId) !== job.jobId) {
      return { ok: false, statusCode: 409, code: 'JOB_ID_MISMATCH', error: '决策 jobId 不匹配' };
    }

    // 7. 修订哈希与 ref 严格比对
    if (String(d.revisionHash || '') !== job.revisionHash || String(d.ref || '') !== job.ref) {
      return {
        ok: false,
        statusCode: 409,
        code: 'REVISION_MISMATCH',
        expectedRef: job.ref,
        error: '决策绑定的 revisionHash / ref 与当前冻结草稿不一致',
      };
    }
    if (approvalId !== job.pendingApproval.approvalId) {
      return { ok: false, statusCode: 409, code: 'APPROVAL_ID_MISMATCH', error: 'approvalId 与当前待审版本不匹配' };
    }

    // 8. 有效期与 24h 最大 TTL 校验
    const expectedExpiresAt = job.pendingApproval.expiresAt;
    if (String(d.expiresAt || '') !== expectedExpiresAt) {
      return { ok: false, statusCode: 409, code: 'EXPIRES_AT_MISMATCH', error: '决策 expiresAt 与 Core 签发期限不一致' };
    }
    const issuedMs = Date.parse(job.pendingApproval.issuedAt);
    const expMs = Date.parse(expectedExpiresAt);
    if (!Number.isFinite(issuedMs) || !Number.isFinite(expMs) || (expMs - issuedMs) > MAX_APPROVAL_TTL_MS) {
      return { ok: false, statusCode: 410, code: 'APPROVAL_TTL_EXCEEDED', error: '审批期限超出 24 小时最大限制' };
    }
    if (nowMs() >= expMs) {
      return { ok: false, statusCode: 410, code: 'APPROVAL_EXPIRED', error: '审批快照已过期，禁止执行' };
    }

    // 9. Ed25519 密钥诊断与签名校验（严禁无签名/仅凭共享令牌/仅凭 fromPeer 通过）
    const keyId = String(d.keyId || '').trim();
    if (!keyId || !d.signature) {
      return { ok: false, statusCode: 401, code: 'SIGNATURE_REQUIRED', error: '缺少源宿主 keyId 或 Ed25519 签名，拒绝仅凭令牌或声明放行' };
    }
    const originKeyDiag = pairingRegistry.diagnoseHostKey(job.originInstanceId, keyId);
    if (!originKeyDiag.ok) {
      return {
        ok: false,
        statusCode: originKeyDiag.statusCode || 401,
        code: originKeyDiag.code,
        error: originKeyDiag.error,
      };
    }
    // 目标宿主配对也必须仍有效
    if (choice === 'approve') {
      const targetKeyDiag = pairingRegistry.diagnoseHostKey(job.targetInstanceId);
      if (!targetKeyDiag.ok) {
        return {
          ok: false,
          statusCode: targetKeyDiag.statusCode || 401,
          code: `TARGET_${targetKeyDiag.code}`,
          error: '目标宿主配对已失效或被吊销',
        };
      }
    }

    const signingPayload = buildDecisionSigningPayload({
      protocolVersion: COORDINATION_PROTOCOL_VERSION,
      purpose: COORDINATION_DECISION_PURPOSE,
      coreInstanceId: resolvedCoreInstanceId,
      originInstanceId: job.originInstanceId,
      targetInstanceId: job.targetInstanceId,
      targetChannel: job.targetChannel,
      keyId,
      jobId: job.jobId,
      revisionHash: job.revisionHash,
      ref: job.ref,
      replyToMessageId: job.replyToMessageId,
      approvalId,
      choice,
      expiresAt: expectedExpiresAt,
    });

    const sigOk = verifyEd25519Signature({
      publicKeyPem: originKeyDiag.publicKeyPem,
      message: signingPayload,
      signature: d.signature,
    });
    if (!sigOk) {
      return { ok: false, statusCode: 401, code: 'INVALID_SIGNATURE', error: '源宿主 Ed25519 审批签名验证失败' };
    }

    // 10. 原子 CAS：同步同时写入 approvalId 消费账本与作业状态，并立刻原子落盘！
    const ts = nowIso();
    if (choice === 'reject') {
      consumedApprovals.set(approvalId, {
        jobId: job.jobId,
        choice: 'reject',
        status: 'consumed',
        consumedAt: ts,
        executionId: null,
        revisionHash: job.revisionHash,
        originInstanceId: job.originInstanceId,
      });
      job.status = JOB_STATES.REJECTED;
      job.pendingApproval = null;
      job.updatedAt = ts;
      const aud = recordAudit('job.rejected', {
        jobId: job.jobId,
        approvalId,
        revisionHash: job.revisionHash,
        originInstanceId: job.originInstanceId,
        keyId,
      });
      job.auditTimeline.push(aud);
      saveState();

      return {
        ok: true,
        statusCode: 200,
        jobId: job.jobId,
        status: job.status,
        choice: 'reject',
        approvalId,
        auditId: aud.auditId,
        job: sanitizeJobForView(job),
      };
    }

    // choice === 'approve'
    const executionId = 'exec_' + crypto.randomBytes(8).toString('hex');
    consumedApprovals.set(approvalId, {
      jobId: job.jobId,
      choice: 'approve',
      status: 'consumed',
      consumedAt: ts,
      executionId,
      revisionHash: job.revisionHash,
      originInstanceId: job.originInstanceId,
    });
    job.status = JOB_STATES.EXECUTION_QUEUED;
    job.executionId = executionId;
    job.approvedAt = ts;
    job.approvedApprovalId = approvalId;
    job.approvedKeyId = keyId;
    job.pendingApproval = null;
    job.updatedAt = ts;
    const aud = recordAudit('job.approved_queued', {
      jobId: job.jobId,
      approvalId,
      executionId,
      revisionHash: job.revisionHash,
      originInstanceId: job.originInstanceId,
      keyId,
    });
    job.auditTimeline.push(aud);
    saveState();

    // 默认在批准入队后立即尝试执行（除非显式 autoExecute === false）
    if (context.autoExecute === false || d.autoExecute === false) {
      return {
        ok: true,
        statusCode: 200,
        jobId: job.jobId,
        status: job.status,
        choice: 'approve',
        approvalId,
        executionId,
        auditId: aud.auditId,
        job: sanitizeJobForView(job),
      };
    }

    const execRes = await executeQueuedJob(job.jobId, {
      executionRunner: context.executionRunner,
    });

    return {
      ok: execRes.ok,
      statusCode: execRes.statusCode,
      ...(execRes.code ? { code: execRes.code } : {}),
      ...(execRes.error ? { error: execRes.error } : {}),
      jobId: job.jobId,
      status: job.status,
      choice: 'approve',
      approvalId,
      executionId: job.executionId,
      auditId: aud.auditId,
      receipt: job.receipt,
      job: sanitizeJobForView(job),
    };
  }

  /**
   * 启动已入队作业（执行前再次核验暂停、密钥、目标在线、并发名额与 TOCTOU 工作区边界）。
   */
  async function executeQueuedJob(jobId, opts = {}) {
    if (isReadonly()) {
      return { ok: false, statusCode: 403, code: 'SOUL_READONLY', error: '只读模式下禁止执行作业' };
    }
    const job = jobs.get(String(jobId || '').trim());
    if (!job) return { ok: false, statusCode: 404, code: 'JOB_NOT_FOUND', error: '作业不存在' };
    if (job.status !== JOB_STATES.EXECUTION_QUEUED) {
      return { ok: false, statusCode: 409, code: 'INVALID_JOB_STATE', error: `作业状态为 ${job.status}，无法启动执行` };
    }

    // 写前暂停复核
    if (draftsState.paused) {
      return {
        ok: false,
        statusCode: 409,
        code: 'COORDINATION_PAUSED',
        paused: true,
        error: '协调队列已暂停，阻止写前执行启动',
      };
    }

    // 写前密钥复核
    const originCheck = pairingRegistry.diagnoseHostKey(job.originInstanceId, job.approvedKeyId);
    const targetCheck = pairingRegistry.diagnoseHostKey(job.targetInstanceId);
    if (!originCheck.ok || !targetCheck.ok) {
      job.status = JOB_STATES.BLOCKED;
      job.blockedReason = !originCheck.ok ? originCheck.code : `TARGET_${targetCheck.code}`;
      job.updatedAt = nowIso();
      job.auditTimeline.push(recordAudit('job.blocked_pre_exec_key', { jobId: job.jobId, reason: job.blockedReason }));
      saveState();
      return { ok: false, statusCode: 401, code: job.blockedReason, error: '执行前复核发现配对密钥已失效或吊销' };
    }

    // P1-6：未配置真实受控执行器时必须 fail-closed，绝不假装 completed！
    const runner = typeof opts.executionRunner === 'function' ? opts.executionRunner : executionRunner;
    if (typeof runner !== 'function') {
      job.status = JOB_STATES.BLOCKED;
      job.blockedReason = 'EXECUTOR_UNAVAILABLE';
      job.updatedAt = nowIso();
      job.auditTimeline.push(recordAudit('job.executor_unavailable', { jobId: job.jobId, executionId: job.executionId }));
      saveState();
      return {
        ok: false,
        statusCode: 503,
        code: 'EXECUTOR_UNAVAILABLE',
        error: '未配置受控执行器（executionRunner），拒绝空跑标记 completed',
      };
    }

    // 写前在线复核（异步）
    if (typeof targetOnlineChecker === 'function') {
      const online = await targetOnlineChecker(job.targetInstanceId);
      if (!online) {
        return { ok: false, statusCode: 503, code: 'TARGET_OFFLINE', error: '目标宿主离线，暂不启动执行' };
      }
    }

    // ── P1-8：所有异步预检 await 返回后、转入 executing 之前的同步原子二次复核 ──
    if (isReadonly()) {
      return { ok: false, statusCode: 403, code: 'SOUL_READONLY', error: '只读模式下禁止执行作业' };
    }
    // (c) 复核作业仍处于 execution_queued（防止 await 期间已被取消、吊销或被另一调用启动）
    if (job.status !== JOB_STATES.EXECUTION_QUEUED) {
      return {
        ok: false,
        statusCode: 409,
        code: 'INVALID_JOB_STATE',
        status: job.status,
        error: `异步预检后作业状态已变为 ${job.status}，中止启动执行`,
      };
    }
    // (b) 复核紧急暂停标志（防止 await 期间触发了 pause）
    if (draftsState.paused) {
      return {
        ok: false,
        statusCode: 409,
        code: 'COORDINATION_PAUSED',
        paused: true,
        error: '异步预检期间协调队列已暂停，中止启动执行',
      };
    }
    // (a) 复核源与目标配对密钥均未被吊销或轮换
    const postAwaitOriginKey = pairingRegistry.diagnoseHostKey(job.originInstanceId, job.approvedKeyId);
    const postAwaitTargetKey = pairingRegistry.diagnoseHostKey(job.targetInstanceId);
    if (!postAwaitOriginKey.ok || !postAwaitTargetKey.ok) {
      job.status = JOB_STATES.BLOCKED;
      job.blockedReason = !postAwaitOriginKey.ok ? postAwaitOriginKey.code : `TARGET_${postAwaitTargetKey.code}`;
      job.updatedAt = nowIso();
      job.auditTimeline.push(recordAudit('job.blocked_post_await_key', { jobId: job.jobId, reason: job.blockedReason }));
      saveState();
      return {
        ok: false,
        statusCode: 401,
        code: job.blockedReason,
        error: '异步预检期间配对密钥已被吊销或失效，中止启动执行',
      };
    }

    // 目标并发名额复核（默认 1，在 await 后同步复核防止并发突破）
    if (countTargetExecuting(job.targetInstanceId) >= maxConcurrentPerTarget) {
      return {
        ok: false,
        statusCode: 429,
        code: 'TARGET_CONCURRENCY_LIMIT',
        maxConcurrentPerTarget,
        error: `目标宿主并发执行名额已满（上限 ${maxConcurrentPerTarget}）`,
      };
    }

    // 写前 TOCTOU 复核工作区实路径、对象身份与 scope 路径，并构造绑定对象身份的安全文件句柄（P1-7）
    const scopeRecheck = validateExecutionContract(job.execution, { allowMissingScope: false });
    if (!scopeRecheck.ok) {
      job.status = JOB_STATES.BLOCKED;
      job.blockedReason = scopeRecheck.code;
      job.updatedAt = nowIso();
      job.auditTimeline.push(recordAudit('job.blocked_toctou', { jobId: job.jobId, reason: scopeRecheck.code }));
      saveState();
      return scopeRecheck;
    }
    const workspaceHandle = createSafeWorkspaceHandle(scopeRecheck.workspace, job.execution.scope);

    const controller = new AbortController();
    const isolatedSessionId = 'iso_' + crypto.randomBytes(6).toString('hex');
    const connectionEpoch = Number(opts.connectionEpoch) || 1;
    let runId = 'run_' + crypto.randomBytes(8).toString('hex');

    // 可选集成 Wave 6 TaskRun（仅通过注入依赖调用，不修改 src/harness/*）
    if (taskRunManager && typeof taskRunManager.startRun === 'function') {
      try {
        const snap = taskRunManager.startRun({
          runId,
          sessionId: isolatedSessionId,
          goal: job.title || job.jobId,
          workspaceId: job.execution.workspace,
          metadata: {
            wave7JobId: job.jobId,
            executionId: job.executionId,
            revisionHash: job.revisionHash,
          },
        });
        if (snap && snap.runId) runId = snap.runId;
      } catch (e) {
        log('[coordination] TaskRun 适配创建失败: ' + redactHome(String((e && e.message) || e)));
      }
    }

    job.status = JOB_STATES.EXECUTING;
    job.runId = runId;
    job.isolatedSessionId = isolatedSessionId;
    job.connectionEpoch = connectionEpoch;
    job.updatedAt = nowIso();
    job.auditTimeline.push(recordAudit('job.executing', {
      jobId: job.jobId,
      executionId: job.executionId,
      runId,
      isolatedSessionId,
      connectionEpoch,
    }));
    activeExecutions.set(job.jobId, {
      controller,
      runId,
      executionId: job.executionId,
      isolatedSessionId,
      connectionEpoch,
    });
    saveState();

    try {
      const execOut = await runner({
        job: sanitizeJobForView(job),
        executionId: job.executionId,
        runId,
        isolatedSessionId,
        connectionEpoch,
        workspaceRealRoot: scopeRecheck.workspace.realRoot,
        workspaceIdentity: { dev: scopeRecheck.workspace.dev, ino: scopeRecheck.workspace.ino },
        workspaceHandle,
        openSafeFile: workspaceHandle.openSafeFile,
        writeSafeFile: workspaceHandle.writeSafeFile,
        scope: job.execution.scope,
        operations: job.execution.operations,
        abortSignal: controller.signal,
      });

      // 若运行期间已被取消或因吊销中断，保持 interrupted，不覆盖为 completed
      if (controller.signal.aborted || job.status === JOB_STATES.INTERRUPTED) {
        job.status = JOB_STATES.INTERRUPTED;
        job.reconciliationRequired = true;
        job.updatedAt = nowIso();
        saveState();
        return {
          ok: false,
          statusCode: 409,
          code: 'JOB_INTERRUPTED',
          error: '作业执行期间已被定点取消或中断，需先对账',
        };
      }

      // 回执丢失 / 不确定 -> 进入 interrupted，禁止盲目重跑
      if (execOut && (execOut.receiptLost === true || execOut.ambiguous === true)) {
        job.status = JOB_STATES.INTERRUPTED;
        job.interruptedReason = execOut.code || 'RECEIPT_LOST';
        job.reconciliationRequired = true;
        job.updatedAt = nowIso();
        job.auditTimeline.push(recordAudit('job.interrupted_receipt_lost', {
          jobId: job.jobId,
          executionId: job.executionId,
          reason: job.interruptedReason,
        }));
        saveState();
        return {
          ok: false,
          statusCode: 502,
          code: 'EXECUTION_RECEIPT_LOST',
          reconciliationRequired: true,
          error: '执行回执丢失，作业已置为 interrupted，禁止盲目重跑',
        };
      }

      if (!execOut || execOut.ok === false) {
        job.status = JOB_STATES.BLOCKED;
        job.blockedReason = (execOut && execOut.code) || 'EXECUTION_FAILED';
        job.updatedAt = nowIso();
        job.auditTimeline.push(recordAudit('job.execution_failed', {
          jobId: job.jobId,
          executionId: job.executionId,
          reason: job.blockedReason,
        }));
        saveState();
        return {
          ok: false,
          statusCode: (execOut && execOut.statusCode) || 422,
          code: job.blockedReason,
          error: (execOut && execOut.error) || '目标作业执行失败',
        };
      }

      // 可选集成 Wave 6 ReviewEngine 评审产物快照（评审通过绝不授予签署权限）
      if (typeof reviewHook === 'function') {
        const rev = await reviewHook({
          job: sanitizeJobForView(job),
          executionId: job.executionId,
          execResult: execOut,
          snapshotHash: job.revisionHash,
        });
        job.reviewReceipt = rev || null;
        if (rev && rev.passed === false) {
          job.status = JOB_STATES.BLOCKED;
          job.blockedReason = 'REVIEW_GATE_FAILED';
          job.updatedAt = nowIso();
          job.auditTimeline.push(recordAudit('job.review_blocked', { jobId: job.jobId, executionId: job.executionId }));
          saveState();
          return { ok: false, statusCode: 409, code: 'REVIEW_GATE_FAILED', error: '产物独立评审门禁未通过' };
        }
      }

      job.status = JOB_STATES.COMPLETED;
      job.receipt = {
        executionId: job.executionId,
        runId,
        approvalId: job.approvedApprovalId,
        revisionHash: job.revisionHash,
        ref: job.ref,
        workspaceId: job.execution.workspace,
        completedAt: nowIso(),
        summary: sanitizeText(execOut.summary || 'completed', 500),
      };
      job.updatedAt = nowIso();
      job.auditTimeline.push(recordAudit('job.completed', {
        jobId: job.jobId,
        executionId: job.executionId,
        runId,
      }));

      await notifyOriginAndNative(job, 'execution_completed', job.receipt);
      saveState();

      return {
        ok: true,
        statusCode: 200,
        jobId: job.jobId,
        status: job.status,
        executionId: job.executionId,
        receipt: job.receipt,
      };
    } catch (e) {
      job.status = JOB_STATES.INTERRUPTED;
      job.interruptedReason = 'EXECUTION_EXCEPTION';
      job.reconciliationRequired = true;
      job.updatedAt = nowIso();
      job.auditTimeline.push(recordAudit('job.interrupted_exception', {
        jobId: job.jobId,
        executionId: job.executionId,
        error: sanitizeText((e && e.message) || String(e), 200),
      }));
      saveState();
      return {
        ok: false,
        statusCode: 500,
        code: 'EXECUTION_EXCEPTION',
        error: '作业执行异常中断，已标记需对账',
      };
    } finally {
      activeExecutions.delete(job.jobId);
    }
  }

  /**
   * 显式定点取消（严格绑定 jobId + runId + isolatedSessionId + connectionEpoch，绝不触碰用户活跃桌面聊天）。
   */
  async function cancelJob(jobId, opts = {}, context = null) {
    if (isReadonly()) {
      return { ok: false, statusCode: 403, code: 'SOUL_READONLY', error: '只读模式下禁止取消作业' };
    }
    const job = jobs.get(String(jobId || '').trim());
    if (!job) return { ok: false, statusCode: 404, code: 'JOB_NOT_FOUND', error: '作业不存在' };

    // P1-1：无论 context 是否传入，一律 fail-closed 强制授权校验！
    const ctx = (context && typeof context === 'object') ? context : null;
    const trusted = Boolean(ctx && ctx.isTrustedLocal === true);
    const reqId = String((ctx && (ctx.authenticatedHostInstanceId || ctx.requesterInstanceId)) || '').trim();
    if (!trusted && (!reqId || (reqId !== job.originInstanceId && reqId !== job.targetInstanceId && reqId !== 'native'))) {
      return {
        ok: false,
        statusCode: 403,
        code: 'FORBIDDEN_JOB_CANCEL',
        error: '无权取消该跨宿主作业（必须提供已认证归属上下文或受信本地控制面授权）',
      };
    }

    const o = opts && typeof opts === 'object' ? opts : {};
    if (o.runId && job.runId && String(o.runId) !== job.runId) {
      return { ok: false, statusCode: 409, code: 'CANCEL_TARGET_MISMATCH', error: '取消请求的 runId 与作业记录不一致' };
    }
    if (o.isolatedSessionId && job.isolatedSessionId && String(o.isolatedSessionId) !== job.isolatedSessionId) {
      return { ok: false, statusCode: 409, code: 'CANCEL_TARGET_MISMATCH', error: '取消请求的 isolatedSessionId 与作业记录不一致' };
    }
    if (o.connectionEpoch != null && job.connectionEpoch != null && Number(o.connectionEpoch) !== Number(job.connectionEpoch)) {
      return { ok: false, statusCode: 409, code: 'CANCEL_TARGET_MISMATCH', error: '取消请求的 connectionEpoch 与作业记录不一致' };
    }

    if (
      job.status === JOB_STATES.COMPLETED
      || job.status === JOB_STATES.REJECTED
    ) {
      return { ok: false, statusCode: 409, code: 'JOB_ALREADY_TERMINAL', error: `作业已处于终态 ${job.status}` };
    }

    const reason = sanitizeText(o.reason || 'explicit-targeted-cancel', 200);
    const running = activeExecutions.get(job.jobId) || null;
    const cancelTarget = {
      jobId: job.jobId,
      runId: job.runId || (running && running.runId) || null,
      isolatedSessionId: job.isolatedSessionId || (running && running.isolatedSessionId) || null,
      connectionEpoch: job.connectionEpoch || (running && running.connectionEpoch) || null,
      targetInstanceId: job.targetInstanceId,
      fallbackToActiveDesktopChat: false,
    };

    let cancelChannel = 'managed-abort-controller';
    if (running && running.controller) {
      try { running.controller.abort(new Error(reason)); } catch {}
    }

    // 仅在同时拥有隔离会话标识与连接代次时才调用宿主定点取消，否则仅中止受管进程，严禁回退桌面聊天！
    if (
      typeof targetedCancelHandler === 'function'
      && cancelTarget.runId
      && cancelTarget.isolatedSessionId
      && cancelTarget.connectionEpoch != null
    ) {
      cancelChannel = 'targeted-host-cancel';
      try {
        await targetedCancelHandler(cancelTarget);
      } catch (e) {
        log('[coordination] targetedCancelHandler error: ' + redactHome(String((e && e.message) || e)));
      }
    }

    if (taskRunManager && typeof taskRunManager.abortRun === 'function' && cancelTarget.runId) {
      try { taskRunManager.abortRun(cancelTarget.runId, { reason }); } catch {}
    }

    // 若尚有未消费审批，同步作废
    if (job.pendingApproval && job.pendingApproval.approvalId) {
      consumedApprovals.set(job.pendingApproval.approvalId, {
        jobId: job.jobId,
        choice: 'cancelled',
        status: 'cancelled',
        consumedAt: nowIso(),
        executionId: job.executionId,
        revisionHash: job.revisionHash,
        originInstanceId: job.originInstanceId,
      });
      job.pendingApproval = null;
    }

    job.status = JOB_STATES.INTERRUPTED;
    job.interruptedReason = reason;
    job.reconciliationRequired = Boolean(job.executionId);
    job.updatedAt = nowIso();
    const aud = recordAudit('job.cancelled', {
      jobId: job.jobId,
      cancelChannel,
      ...cancelTarget,
    });
    job.auditTimeline.push(aud);
    saveState();

    return {
      ok: true,
      statusCode: 200,
      jobId: job.jobId,
      status: job.status,
      cancelChannel,
      cancelTarget,
      auditId: aud.auditId,
      job: sanitizeJobForView(job),
    };
  }

  /**
   * 持久化紧急暂停（drafts.paused = true）。
   */
  function pause({ reason = 'emergency-pause' } = {}) {
    if (isReadonly()) {
      return { ok: false, statusCode: 403, code: 'SOUL_READONLY', error: '只读模式下禁止切换暂停状态' };
    }
    const ts = nowIso();
    draftsState.paused = true;
    draftsState.pausedAt = ts;
    draftsState.pausedReason = sanitizeText(reason, 200);
    const aud = recordAudit('coordination.paused', { reason: draftsState.pausedReason });
    saveState();
    return {
      ok: true,
      statusCode: 200,
      paused: true,
      drafts: { ...draftsState },
      auditId: aud.auditId,
    };
  }

  /**
   * 解除暂停（严禁自动重放旧审批或自动启动旧作业！）。
   */
  function resume({ reason = 'manual-resume' } = {}) {
    if (isReadonly()) {
      return { ok: false, statusCode: 403, code: 'SOUL_READONLY', error: '只读模式下禁止切换暂停状态' };
    }
    const ts = nowIso();
    draftsState.paused = false;
    draftsState.resumedAt = ts;
    const aud = recordAudit('coordination.resumed', {
      reason: sanitizeText(reason, 200),
      autoReplayedApprovals: 0,
      autoStartedJobs: 0,
    });
    saveState();
    return {
      ok: true,
      statusCode: 200,
      paused: false,
      autoReplayedApprovals: 0,
      autoStartedJobs: 0,
      drafts: { ...draftsState },
      auditId: aud.auditId,
    };
  }

  return {
    getCoreInstanceId: () => resolvedCoreInstanceId,
    registerWorkspace,
    unregisterWorkspace,
    getWorkspaceMeta,
    validateExecutionContract,
    submitJob,
    runDraftStage,
    confirmDraftReturn,
    updateDraftOrScope,
    showJob,
    listJobs,
    submitDecision,
    executeQueuedJob,
    cancelJob,
    pause,
    resume,
    isPaused: () => Boolean(draftsState.paused),
    getPauseState: () => ({ ...draftsState }),
    isApprovalConsumed: (approvalId) => consumedApprovals.has(String(approvalId || '').trim()),
    files: Object.freeze({ coordDir, stateFile, auditFile }),
  };
}
