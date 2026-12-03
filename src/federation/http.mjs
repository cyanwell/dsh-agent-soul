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

export function isFederationPath(pathname) {
  const p = String(pathname || '');
  return p === '/api/federation' || p.startsWith('/api/federation/');
}

/**
 * 联邦 HTTP 路由处理器。
 * 约定：路径属于 /api/federation/* 时处理并返回 true，否则返回 false。
 */
export async function handleFederationApi(req, res, pathname, { mesh, sessionRouter = null, auth = null, readonly = undefined } = {}) {
  const p = String(pathname || '');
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
    const code = result.ok ? 200 : (result.code === 'LOOP_PREVENTED' ? 409 : 400);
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
