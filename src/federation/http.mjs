// src/federation/http.mjs —— 跨平台联邦通信协作总线 HTTP API
// ============================================================================
// 路由清单：
//   GET  /api/federation/peers         只读：列出全网联邦节点、在线态、传输方式与未读数
//   GET  /api/federation/topology      只读：跨平台协作星图拓扑（nodes / edges / stats / recentMessages）
//   GET  /api/federation/messages      只读：最近脱敏消息记录（支持 ?limit=&peer=&kind=&correlationId=）
//   GET  /api/federation/inbox?peer=   只读：查询指定平台信箱（支持 ?peer=<id>&unreadOnly=true&limit=20&kind=）
//   GET  /api/federation/workspaces    只读：查看各宿主专属通信工作区配置与活跃会话路由映射
//   POST /api/federation/workspaces    需 token + 非只读：配置宿主专属通信工作区与默认会话
//   POST /api/federation/deliver       需 token + 非只读：按目标宿主+工作区+会话 ID 真实投递（含自愈拉起）
//   POST /api/federation/register      需 token：平台节点签到注册
//   POST /api/federation/send          需 token：跨平台发送消息 / 派任务 / 交接 / 广播
//   POST /api/federation/reply         需 token：回复消息并自动路由回源平台
//   POST /api/federation/ack           需 token：签收消息已读已处理
//   Wave 7 原生配对、协调与验收路由：
//   POST /api/harnesses/:id/pair
//   POST /api/harnesses/:id/verify-loop
//   GET  /api/harnesses/:id/verify-loop/:vid
//   GET  /api/federation/jobs
//   POST /api/federation/jobs
//   GET  /api/federation/jobs/:jobId
//   POST /api/federation/jobs/:jobId/decision
//   POST /api/federation/jobs/:jobId/cancel
//   POST /api/federation/coordination/pause

import crypto from 'node:crypto';
import { readonlyEnabled } from '../security/write-manifest.mjs';

const MAX_BODY_BYTES = 1024 * 1024; // 1 MB 上限

function sendJson(res, statusCode, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(statusCode, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  res.end(body);
}

function readJsonBody(req, maxBytes = MAX_BODY_BYTES) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (chunk) => {
      total += chunk.length;
      if (total > maxBytes) {
        reject(new Error('请求体过大（超过 1MB 上限）'));
        try { req.destroy(); } catch {}
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => {
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        resolve(parsed && typeof parsed === 'object' ? parsed : {});
      } catch {
        reject(new Error('JSON 解析失败'));
      }
    });
    req.on('error', reject);
  });
}

function parseUrl(req, pathname) {
  try {
    return new URL(req && req.url ? req.url : pathname, 'http://127.0.0.1');
  } catch {
    return new URL(pathname || '/api/federation', 'http://127.0.0.1');
  }
}

function parseBoolParam(val, defaultVal) {
  if (val == null || val === '') return defaultVal;
  const s = String(val).trim().toLowerCase();
  if (s === '1' || s === 'true' || s === 'yes') return true;
  if (s === '0' || s === 'false' || s === 'no') return false;
  return defaultVal;
}

function verifyOptionalAuth(auth, req, url) {
  if (!auth) return true;
  if (typeof auth === 'object' && typeof auth.ok === 'function') {
    return Boolean(auth.ok(req, url));
  }
  if (typeof auth === 'string' && auth.length > 0) {
    const headers = (req && req.headers) || {};
    const raw = headers['x-soul-token'] || headers.authorization || '';
    const presented = String(Array.isArray(raw) ? raw[0] : raw).replace(/^Bearer\s+/i, '').trim();
    const a = Buffer.from(presented);
    const b = Buffer.from(auth);
    if (a.length !== b.length) return false;
    try { return crypto.timingSafeEqual(a, b); } catch { return false; }
  }
  return true;
}

function isLoopbackHost(hostname) {
  const h = String(hostname || '').trim().toLowerCase().replace(/^\[|\]$/g, '');
  return h === '127.0.0.1' || h === 'localhost' || h === '::1';
}

function isLoopbackRemoteAddress(addr) {
  if (!addr) return true;
  const a = String(addr).trim().toLowerCase();
  return a === '127.0.0.1' || a === '::1' || a === '::ffff:127.0.0.1';
}

function effectivePort(urlObj) {
  if (urlObj.port) return String(urlObj.port);
  return urlObj.protocol === 'https:' ? '443' : '80';
}

function parseOriginTuple(raw) {
  try {
    const u = new URL(String(raw || '').trim());
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return null;
    const hostname = u.hostname.toLowerCase().replace(/^\[|\]$/g, '');
    return {
      protocol: u.protocol.toLowerCase(),
      hostname,
      port: effectivePort(u),
    };
  } catch {
    return null;
  }
}

/**
 * 校验本机 loopback 请求来源（socket remoteAddress + Host 头，覆盖所有 Wave 7 敏感 GET 与写路由）。
 */
function isLoopbackRequest(req) {
  const remoteAddr = req && req.socket && req.socket.remoteAddress;
  if (remoteAddr && !isLoopbackRemoteAddress(remoteAddr)) return false;

  const hostHeader = getHeaderValue(req, 'host');
  if (hostHeader) {
    const scheme = (req && req.socket && req.socket.encrypted) ? 'https:' : 'http:';
    const parsedHost = parseOriginTuple(`${scheme}//${hostHeader}`);
    if (!parsedHost || !isLoopbackHost(parsedHost.hostname)) return false;
  }
  return true;
}

/**
 * 写路由严格 Origin 校验：强制比对 scheme + hostname + port（绝不只比对 hostname！）。
 */
function isStrictAllowedOrigin(req, allowedOrigins = null) {
  const rawOrigin = getHeaderValue(req, 'origin');
  if (!rawOrigin) return true;
  const originTuple = parseOriginTuple(rawOrigin);
  if (!originTuple || !isLoopbackHost(originTuple.hostname)) return false;

  if (Array.isArray(allowedOrigins) && allowedOrigins.length > 0) {
    return allowedOrigins.some((allowed) => {
      const a = parseOriginTuple(allowed);
      return Boolean(a && a.protocol === originTuple.protocol && a.hostname === originTuple.hostname && a.port === originTuple.port);
    });
  }

  const hostHeader = getHeaderValue(req, 'host');
  if (!hostHeader) return false;
  const scheme = (req && req.socket && req.socket.encrypted) ? 'https:' : 'http:';
  const expectedTuple = parseOriginTuple(`${scheme}//${hostHeader}`);
  if (!expectedTuple) return false;

  return (
    originTuple.protocol === expectedTuple.protocol
    && originTuple.hostname === expectedTuple.hostname
    && originTuple.port === expectedTuple.port
  );
}

function getHeaderValue(req, name) {
  const headers = (req && req.headers) || {};
  const raw = headers[name.toLowerCase()];
  if (raw == null) return '';
  return String(Array.isArray(raw) ? raw[0] : raw).trim();
}

const HARNESS_PAIR_RE = /^\/api\/harnesses\/([^/]+)\/pair$/;
const HARNESS_VERIFY_START_RE = /^\/api\/harnesses\/([^/]+)\/verify-loop$/;
const HARNESS_VERIFY_STATUS_RE = /^\/api\/harnesses\/([^/]+)\/verify-loop\/([^/]+)$/;
const FED_JOB_ITEM_RE = /^\/api\/federation\/jobs\/([^/]+)$/;
const FED_JOB_DECISION_RE = /^\/api\/federation\/jobs\/([^/]+)\/decision$/;
const FED_JOB_CANCEL_RE = /^\/api\/federation\/jobs\/([^/]+)\/cancel$/;

export function isWave7HarnessPath(pathname) {
  const p = String(pathname || '');
  return HARNESS_PAIR_RE.test(p) || HARNESS_VERIFY_START_RE.test(p) || HARNESS_VERIFY_STATUS_RE.test(p);
}

export function isWave7FederationPath(pathname) {
  const p = String(pathname || '');
  return (
    p === '/api/federation/jobs'
    || p.startsWith('/api/federation/jobs/')
    || p === '/api/federation/coordination'
    || p.startsWith('/api/federation/coordination/')
  );
}

export function isFederationPath(pathname) {
  const p = String(pathname || '');
  return p === '/api/federation' || p.startsWith('/api/federation/');
}

/**
 * Wave 7 配对、协调与闭环验收专用 HTTP 路由处理器。
 */
export async function handleWave7CoordinationApi(
  req,
  res,
  pathname,
  {
    pairing = null,
    coordination = null,
    verification = null,
    auth = null,
    requireAuth = false,
    readonly = undefined,
    authContext = null,
    allowedOrigins = null,
  } = {},
) {
  const p = String(pathname || '');
  const pairMatch = HARNESS_PAIR_RE.exec(p);
  const verifyStartMatch = HARNESS_VERIFY_START_RE.exec(p);
  const verifyStatusMatch = HARNESS_VERIFY_STATUS_RE.exec(p);
  const jobItemMatch = FED_JOB_ITEM_RE.exec(p);
  const jobDecisionMatch = FED_JOB_DECISION_RE.exec(p);
  const jobCancelMatch = FED_JOB_CANCEL_RE.exec(p);
  const isJobsList = p === '/api/federation/jobs';
  const isPauseRoute = p === '/api/federation/coordination/pause';

  const matched = Boolean(
    pairMatch || verifyStartMatch || verifyStatusMatch || jobItemMatch || jobDecisionMatch || jobCancelMatch || isJobsList || isPauseRoute
  );
  if (!matched) return false;

  const method = String((req && req.method) || 'GET').toUpperCase();
  const url = parseUrl(req, p);
  const isReadonly = typeof readonly === 'boolean' ? readonly : readonlyEnabled();

  // P1-1：全部 Wave 7 路由（含敏感 GET 与全部写路由）强制本机 loopback 检查
  if (!isLoopbackRequest(req)) {
    sendJson(res, 403, { ok: false, code: 'FORBIDDEN_NON_LOOPBACK', error: 'Wave 7 接口仅允许本机 loopback 访问' });
    return true;
  }

  // P1-1：若存在 Origin 头（含写路由与跨域 GET），严格校验 scheme + hostname + port
  if (!isStrictAllowedOrigin(req, allowedOrigins)) {
    sendJson(res, 403, { ok: false, code: 'FORBIDDEN_ORIGIN', error: 'Origin 未通过严格的 scheme+host+port 同源校验' });
    return true;
  }

  // Fail-closed 入口鉴权与只读门禁
  if (method !== 'GET' && method !== 'HEAD') {
    if ((requireAuth && !auth) || !verifyOptionalAuth(auth, req, url)) {
      sendJson(res, 401, {
        ok: false,
        code: 'UNAUTHORIZED',
        error: 'missing-or-bad-token',
        hint: '请携带有效的本地认证凭据',
      });
      return true;
    }
    if (isReadonly) {
      sendJson(res, 403, {
        ok: false,
        code: 'SOUL_READONLY',
        error: '只读模式下禁止配对、协调作业或验收写操作',
      });
      return true;
    }
  } else if ((requireAuth && !auth) || (auth && !verifyOptionalAuth(auth, req, url))) {
    sendJson(res, 401, { ok: false, code: 'UNAUTHORIZED', error: 'missing-or-bad-token' });
    return true;
  }

  // POST /api/harnesses/:id/pair
  if (pairMatch) {
    if (method !== 'POST') {
      sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
      return true;
    }
    if (!pairing || typeof pairing.handlePairAction !== 'function') {
      sendJson(res, 503, { ok: false, code: 'PAIRING_UNAVAILABLE', error: '宿主配对注册表未初始化' });
      return true;
    }
    let body;
    try { body = await readJsonBody(req); }
    catch (e) { sendJson(res, 400, { ok: false, code: 'INVALID_JSON', error: String((e && e.message) || e) }); return true; }
    const harnessId = decodeURIComponent(pairMatch[1]);
    // P1-2：仅受信本地 UI 上下文可在 begin 接收 confirmationToken；confirm/rotate 须携带服务端签发的单次 confirmationToken
    const trustedLocalUi = Boolean(authContext && authContext.trustedLocalUi === true);
    const result = pairing.handlePairAction(harnessId, body, {
      readonly: isReadonly,
      trustedLocalUi,
    });
    sendJson(res, result.statusCode || (result.ok ? 200 : 400), result);
    return true;
  }

  // POST /api/harnesses/:id/verify-loop
  if (verifyStartMatch) {
    if (method !== 'POST') {
      sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
      return true;
    }
    if (!verification || typeof verification.startVerificationLoop !== 'function') {
      sendJson(res, 503, { ok: false, code: 'VERIFICATION_UNAVAILABLE', error: '闭环验收引擎未初始化' });
      return true;
    }
    let body;
    try { body = await readJsonBody(req); }
    catch (e) { sendJson(res, 400, { ok: false, code: 'INVALID_JSON', error: String((e && e.message) || e) }); return true; }
    const harnessId = decodeURIComponent(verifyStartMatch[1]);
    const result = await verification.startVerificationLoop({
      ...body,
      harnessId,
    });
    sendJson(res, result.statusCode || (result.ok ? 202 : 400), result);
    return true;
  }

  // GET /api/harnesses/:id/verify-loop/:vid
  if (verifyStatusMatch) {
    if (method !== 'GET') {
      sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET' });
      return true;
    }
    if (!verification || typeof verification.getVerificationStatus !== 'function') {
      sendJson(res, 503, { ok: false, code: 'VERIFICATION_UNAVAILABLE', error: '闭环验收引擎未初始化' });
      return true;
    }
    const vid = decodeURIComponent(verifyStatusMatch[2]);
    const result = verification.getVerificationStatus(vid);
    sendJson(res, result.statusCode || (result.ok ? 200 : 404), result);
    return true;
  }

  if (!coordination) {
    sendJson(res, 503, { ok: false, code: 'COORDINATION_UNAVAILABLE', error: 'Wave 7 跨宿主协调引擎未初始化' });
    return true;
  }

  // P1-1：严禁从可伪造的普通请求头或查询参数推导认证宿主身份或受信本地权限，仅采信服务端 authContext！
  const requesterInstanceId = (authContext && typeof authContext.authenticatedHostInstanceId === 'string' && authContext.authenticatedHostInstanceId.trim())
    ? authContext.authenticatedHostInstanceId.trim()
    : null;
  const isTrustedLocal = Boolean(authContext && authContext.isTrustedLocal === true);

  // GET /api/federation/jobs & POST /api/federation/jobs
  if (isJobsList) {
    if (method === 'GET') {
      if (!isTrustedLocal && !requesterInstanceId) {
        sendJson(res, 403, { ok: false, code: 'FORBIDDEN_JOB_ACCESS', error: '缺少已认证宿主上下文或受信本地授权' });
        return true;
      }
      const result = coordination.listJobs({
        requesterInstanceId,
        isTrustedLocal,
        status: url.searchParams.get('status') || null,
        role: url.searchParams.get('role') || null,
      });
      sendJson(res, result.statusCode || 200, result);
      return true;
    }
    if (method === 'POST') {
      let body;
      try { body = await readJsonBody(req); }
      catch (e) { sendJson(res, 400, { ok: false, code: 'INVALID_JSON', error: String((e && e.message) || e) }); return true; }
      if (body && (body.kernelEnvelope !== undefined || body.kernelStamp !== undefined || body.envelopeProvenance !== undefined)) {
        sendJson(res, 403, { ok: false, code: 'FORGED_KERNEL_STAMP', error: '拒绝请求体自报的 kernelStamp / kernelEnvelope' });
        return true;
      }
      const result = await coordination.submitJob(body, {
        authenticatedHostInstanceId: requesterInstanceId || undefined,
        kernelEnvelope: (authContext && authContext.kernelEnvelope) || { stampedBy: 'kernel', adapter: 'http', spoofAttemptDetected: false },
        readonly: isReadonly,
      });
      sendJson(res, result.statusCode || (result.ok ? 201 : 400), result);
      return true;
    }
    sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET / POST' });
    return true;
  }

  // GET /api/federation/jobs/:jobId
  if (jobItemMatch) {
    if (method !== 'GET') {
      sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET' });
      return true;
    }
    const jobId = decodeURIComponent(jobItemMatch[1]);
    const result = coordination.showJob(jobId, { requesterInstanceId, isTrustedLocal });
    sendJson(res, result.statusCode || (result.ok ? 200 : 404), result);
    return true;
  }

  // POST /api/federation/jobs/:jobId/decision
  if (jobDecisionMatch) {
    if (method !== 'POST') {
      sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
      return true;
    }
    let body;
    try { body = await readJsonBody(req); }
    catch (e) { sendJson(res, 400, { ok: false, code: 'INVALID_JSON', error: String((e && e.message) || e) }); return true; }
    // P1-1：严禁采信请求体中的 kernelStamp / kernelEnvelope
    if (body && (body.kernelEnvelope !== undefined || body.kernelStamp !== undefined || body.envelopeProvenance !== undefined)) {
      sendJson(res, 403, { ok: false, code: 'FORGED_KERNEL_STAMP', error: '拒绝请求体自报的 kernelStamp / kernelEnvelope' });
      return true;
    }
    const jobId = decodeURIComponent(jobDecisionMatch[1]);
    const authType = (authContext && authContext.authType) || '';
    const kernelEnvelope = (authContext && authContext.kernelEnvelope)
      || { stampedBy: 'kernel', adapter: 'http', spoofAttemptDetected: false };
    const result = await coordination.submitDecision(jobId, body, {
      authType,
      kernelEnvelope,
      readonly: isReadonly,
    });
    sendJson(res, result.statusCode || (result.ok ? 200 : 400), result);
    return true;
  }

  // POST /api/federation/jobs/:jobId/cancel
  if (jobCancelMatch) {
    if (method !== 'POST') {
      sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
      return true;
    }
    if (!isTrustedLocal && !requesterInstanceId) {
      sendJson(res, 403, { ok: false, code: 'FORBIDDEN_JOB_CANCEL', error: '取消作业需要归属宿主认证或受信本地授权' });
      return true;
    }
    let body;
    try { body = await readJsonBody(req); }
    catch (e) { sendJson(res, 400, { ok: false, code: 'INVALID_JSON', error: String((e && e.message) || e) }); return true; }
    const jobId = decodeURIComponent(jobCancelMatch[1]);
    const result = await coordination.cancelJob(jobId, body, { requesterInstanceId, isTrustedLocal });
    sendJson(res, result.statusCode || (result.ok ? 200 : 400), result);
    return true;
  }

  // POST /api/federation/coordination/pause
  if (isPauseRoute) {
    if (method !== 'POST') {
      sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
      return true;
    }
    if (!isTrustedLocal) {
      sendJson(res, 403, { ok: false, code: 'TRUSTED_LOCAL_REQUIRED', error: '仅受信本地控制面允许切换全局紧急暂停状态' });
      return true;
    }
    let body;
    try { body = await readJsonBody(req); }
    catch (e) { sendJson(res, 400, { ok: false, code: 'INVALID_JSON', error: String((e && e.message) || e) }); return true; }
    const wantResume = body.paused === false || String(body.action || '').trim().toLowerCase() === 'resume';
    const result = wantResume
      ? coordination.resume({ reason: body.reason })
      : coordination.pause({ reason: body.reason });
    sendJson(res, result.statusCode || (result.ok ? 200 : 400), result);
    return true;
  }

  return false;
}

/**
 * 联邦 HTTP 路由处理器。
 * 约定：路径属于 /api/federation/* 时处理并返回 true，否则返回 false。
 */
export async function handleFederationApi(
  req,
  res,
  pathname,
  {
    mesh,
    sessionRouter = null,
    pairing = null,
    coordination = null,
    verification = null,
    auth = null,
    requireAuthForWave7 = false,
    readonly = undefined,
    authContext = null,
    allowedOrigins = null,
  } = {},
) {
  const p = String(pathname || '');

  // 先尝试命中 Wave 7 配对、协调作业与闭环验收路由
  const resolvedCoordination = coordination || (mesh && typeof mesh.getCoordination === 'function' ? mesh.getCoordination() : null) || null;
  if (
    isWave7HarnessPath(p)
    || p === '/api/federation/jobs'
    || p.startsWith('/api/federation/jobs/')
    || p === '/api/federation/coordination/pause'
  ) {
    const handledWave7 = await handleWave7CoordinationApi(req, res, p, {
      pairing,
      coordination: resolvedCoordination,
      verification,
      auth,
      requireAuth: requireAuthForWave7,
      readonly,
      authContext,
      allowedOrigins,
    });
    if (handledWave7) return true;
  }

  if (!isFederationPath(p)) return false;

  const router = sessionRouter || (mesh && typeof mesh.getSessionRouter === 'function' ? mesh.getSessionRouter() : null) || globalThis.__sessionRouter || null;
  const isReadonly = typeof readonly === 'boolean' ? readonly : readonlyEnabled();

  if (!mesh && p !== '/api/federation/workspaces' && p !== '/api/federation/deliver') {
    sendJson(res, 503, { ok: false, code: 'FEDERATION_UNAVAILABLE', error: '联邦通信总线未初始化' });
    return true;
  }

  const method = String((req && req.method) || 'GET').toUpperCase();
  const url = parseUrl(req, p);

  // 写操作兜底鉴权（与 core-entry 外层鉴权互补，未传 auth 时交给外层）
  if (method !== 'GET' && method !== 'HEAD') {
    if (!verifyOptionalAuth(auth, req, url)) {
      sendJson(res, 401, {
        ok: false,
        error: 'missing-or-bad-token',
        hint: '请携带 X-Soul-Token 请求头（取自 <dataDir>/token.txt）',
      });
      return true;
    }
    if (isReadonly) {
      sendJson(res, 403, {
        ok: false,
        status: 'rejected',
        reason: 'UNAVAILABLE',
        code: 'SOUL_READONLY',
        service: 'online',
        error: '只读模式下禁止跨平台联邦写入或真实会话投递',
      });
      return true;
    }
  }

  // ── 只读 GET 路由（严禁落盘副作用） ─────────────────────────────────────

  if (method === 'GET' && p === '/api/federation/workspaces') {
    if (!router) {
      sendJson(res, 503, { ok: false, code: 'SESSION_ROUTER_UNAVAILABLE', error: '跨宿主会话路由器未初始化' });
      return true;
    }
    sendJson(res, 200, router.getHostWorkspaces());
    return true;
  }

  if (method === 'GET' && p === '/api/federation/peers') {
    const peers = mesh.listPeers();
    sendJson(res, 200, { ok: true, total: peers.length, peers });
    return true;
  }

  if (method === 'GET' && (p === '/api/federation/topology' || p === '/api/federation')) {
    sendJson(res, 200, mesh.topology());
    return true;
  }

  if (method === 'GET' && p === '/api/federation/messages') {
    const rawLimit = url.searchParams.get('limit');
    const parsedLimit = (rawLimit === null || rawLimit === undefined || String(rawLimit).trim() === '') ? NaN : Number(rawLimit);
    const limit = Number.isFinite(parsedLimit) && parsedLimit > 0 ? Math.max(1, Math.floor(parsedLimit)) : 50;
    const peer = url.searchParams.get('peer') || null;
    const kind = url.searchParams.get('kind') || null;
    const correlationId = url.searchParams.get('correlationId') || null;
    const messages = mesh.listMessages({ limit, peer, kind, correlationId });
    sendJson(res, 200, { ok: true, count: messages.length, messages });
    return true;
  }

  if (method === 'GET' && p === '/api/federation/inbox') {
    const peer = String(url.searchParams.get('peer') || '').trim();
    if (!peer) {
      sendJson(res, 400, { ok: false, code: 'MISSING_PEER', error: '缺少查询参数 ?peer=<id>' });
      return true;
    }
    const unreadOnly = parseBoolParam(url.searchParams.get('unreadOnly'), true);
    const rawLimit = url.searchParams.get('limit');
    const parsedLimit = (rawLimit === null || rawLimit === undefined || String(rawLimit).trim() === '') ? NaN : Number(rawLimit);
    const limit = Number.isFinite(parsedLimit) && parsedLimit > 0 ? Math.max(1, Math.floor(parsedLimit)) : 20;
    const kind = url.searchParams.get('kind') || null;
    const includeWsDelivered = parseBoolParam(url.searchParams.get('includeWsDelivered'), false);
    // GET 严格只读：不自动 markRead，不写磁盘
    const inbox = mesh.readInbox(peer, { unreadOnly, limit, markRead: false, kind, includeWsDelivered });
    sendJson(res, inbox.ok ? 200 : 400, inbox);
    return true;
  }

  // ── 写操作 POST 路由（需 token + 非只读） ─────────────────────────────────

  if (method === 'POST' && p === '/api/federation/workspaces') {
    if (!router) {
      sendJson(res, 503, { ok: false, code: 'SESSION_ROUTER_UNAVAILABLE', error: '跨宿主会话路由器未初始化' });
      return true;
    }
    let body;
    try { body = await readJsonBody(req); }
    catch (e) { sendJson(res, 400, { ok: false, error: String((e && e.message) || e) }); return true; }

    if (body.hostWorkspaces && typeof body.hostWorkspaces === 'object' && !Array.isArray(body.hostWorkspaces)) {
      const updated = {};
      for (const [hostKey, spec] of Object.entries(body.hostWorkspaces)) {
        const r = router.configureHostWorkspace(hostKey, spec);
        if (!r.ok) {
          sendJson(res, r.code === 'SOUL_READONLY' ? 403 : 400, r);
          return true;
        }
        updated[r.host] = r.config;
      }
      sendJson(res, 200, { ok: true, updated, ...router.getHostWorkspaces() });
      return true;
    }

    const host = body.host || body.targetHost || '';
    const r = router.configureHostWorkspace(host, body);
    const code = r.ok ? 200 : (r.code === 'SOUL_READONLY' ? 403 : 400);
    sendJson(res, code, r.ok ? { ...r, ...router.getHostWorkspaces() } : r);
    return true;
  }

  if (method === 'POST' && p === '/api/federation/deliver') {
    if (!router) {
      sendJson(res, 503, { ok: false, code: 'SESSION_ROUTER_UNAVAILABLE', error: '跨宿主会话路由器未初始化' });
      return true;
    }
    let body;
    try { body = await readJsonBody(req); }
    catch (e) { sendJson(res, 400, { ok: false, error: String((e && e.message) || e) }); return true; }
    const result = await router.deliverToHostSession(body);
    const code = result.ok
      ? 200
      : (result.code === 'SOUL_READONLY'
        ? 403
        : (result.code === 'HOST_OFFLINE' || result.stage === 'ls_unavailable'
          ? 503
          : (result.code === 'SESSION_NOT_FOUND' ? 404 : 400)));
    sendJson(res, code, result);
    return true;
  }

  if (method === 'POST' && p === '/api/federation/register') {
    let body;
    try { body = await readJsonBody(req); }
    catch (e) { sendJson(res, 400, { ok: false, error: String((e && e.message) || e) }); return true; }
    try {
      const peer = mesh.registerPeer(body);
      sendJson(res, 200, { ok: true, peer });
    } catch (e) {
      sendJson(res, 400, { ok: false, error: String((e && e.message) || e) });
    }
    return true;
  }

  if (method === 'POST' && p === '/api/federation/send') {
    let body;
    try { body = await readJsonBody(req); }
    catch (e) { sendJson(res, 400, { ok: false, error: String((e && e.message) || e) }); return true; }
    const result = await mesh.sendMessage(body);
    const code = result.statusCode || (result.ok ? 200 : (result.code === 'LOOP_PREVENTED' ? 409 : 400));
    sendJson(res, code, result);
    return true;
  }

  if (method === 'POST' && p === '/api/federation/reply') {
    let body;
    try { body = await readJsonBody(req); }
    catch (e) { sendJson(res, 400, { ok: false, error: String((e && e.message) || e) }); return true; }
    const result = await mesh.replyMessage(body);
    const code = result.ok
      ? 200
      : (result.code === 'MESSAGE_NOT_FOUND' ? 404 : (result.code === 'LOOP_PREVENTED' ? 409 : 400));
    sendJson(res, code, result);
    return true;
  }

  if (method === 'POST' && p === '/api/federation/ack') {
    let body;
    try { body = await readJsonBody(req); }
    catch (e) { sendJson(res, 400, { ok: false, error: String((e && e.message) || e) }); return true; }
    const peerId = body.peerId || body.peer || '';
    const messageId = body.messageId || body.id || '';
    const result = mesh.ackMessage(peerId, messageId);
    const code = result.ok
      ? 200
      : (result.code === 'MESSAGE_NOT_FOUND' ? 404 : (result.code === 'FORBIDDEN_ACK' ? 403 : 400));
    sendJson(res, code, result);
    return true;
  }

  sendJson(res, method === 'GET' || method === 'POST' ? 404 : 405, {
    ok: false,
    error: '未匹配联邦接口路由或方法不受支持',
  });
  return true;
}
