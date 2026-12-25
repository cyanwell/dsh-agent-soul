// src/cognitive/cognitive-http.mjs —— 原生一等「认知哨兵（DejaVu 3.0 × HMM 观察窗）」HTTP 路由处理器
//
// 暴露路由（全部本机回环校验；写/POST 路由需 X-Soul-Token 鉴权）：
//   GET  /api/cognitive/overview
//   POST /api/cognitive/query
//   GET  /api/cognitive/timeline
//   POST /api/cognitive/feedback

import { readonlyEnabled } from '../security/write-manifest.mjs';

const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1']);
const MAX_BODY_BYTES = 256 * 1024;

export const COGNITIVE_READ_ROUTES = Object.freeze([
  '/api/cognitive/overview',
  '/api/cognitive/timeline',
]);

export const COGNITIVE_WRITE_ROUTES = Object.freeze({
  'POST /api/cognitive/query': '融合 HMM 认知状态加权执行既视感召回与风险/经验提示（写/POST 需鉴权）',
  'POST /api/cognitive/feedback': '记录认知哨兵采纳/忽略反馈并持久化至 DejaVu belief_events 与 HMM 图节点正反馈',
});

export function isCognitivePath(pathname) {
  const p = String(pathname || '');
  return p === '/api/cognitive' || p.startsWith('/api/cognitive/');
}

function isLoopbackReq(req) {
  const addr = String((req && req.socket && req.socket.remoteAddress) || '').trim();
  return LOOPBACK_ADDRS.has(addr);
}

function sendJson(res, status, obj, isHead = false) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
  });
  if (isHead || res.__isHead) res.end();
  else res.end(body);
}

function readJsonBody(req) {
  if (req && req.body !== undefined) {
    if (req.body && typeof req.body === 'object' && !Array.isArray(req.body)) return Promise.resolve(req.body);
    if (typeof req.body === 'string' && req.body.trim()) {
      try { return Promise.resolve(JSON.parse(req.body)); } catch { return Promise.reject(new Error('JSON 解析失败')); }
    }
    return Promise.resolve({});
  }
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > MAX_BODY_BYTES) {
        try { req.destroy(); } catch {}
        reject(new Error('请求体过大（上限 256KB）'));
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return resolve(parsed);
        reject(new Error('请求体必须是 JSON 对象'));
      } catch {
        reject(new Error('JSON 解析失败'));
      }
    });
    req.on('error', reject);
  });
}

function checkAuth(req, res, url, deps, { requireAuth = false } = {}) {
  const authObj = deps && deps.auth;
  const verifier = authObj
    ? (typeof authObj.ok === 'function'
        ? (r, u) => authObj.ok(r, u)
        : (typeof authObj.check === 'function' ? (r, u) => authObj.check(r, u) : null))
    : null;
  if (!verifier) {
    if (!requireAuth && deps && deps.allowLocalUnauthenticatedReadOnly === true) {
      return true;
    }
    sendJson(res, 401, {
      ok: false,
      code: 'AUTH_VERIFIER_REQUIRED',
      error: 'missing-auth-verifier',
      message: '认知哨兵接口未配置有效鉴权校验器，已按 fail-closed 原则拒绝访问',
    });
    return false;
  }
  let ok = false;
  try {
    ok = Boolean(verifier(req, url));
  } catch {
    ok = false;
  }
  if (ok) return true;
  sendJson(res, 401, {
    ok: false,
    code: 'AUTH_REQUIRED',
    error: 'missing-or-bad-token',
    message: '认知哨兵接口需要鉴权 token（请通过 X-Soul-Token 或 Authorization: Bearer 提供）',
  });
  return false;
}

function checkWriteAuth(req, res, url, deps) {
  return checkAuth(req, res, url, deps, { requireAuth: true });
}

function isReadonlyMode(deps) {
  if (deps && typeof deps.readonly === 'boolean') return deps.readonly;
  return readonlyEnabled();
}

export async function handleCognitiveHttp(req, res, url, deps = {}) {
  const p = String((url && url.pathname) || '');
  if (!isCognitivePath(p)) return false;

  const method = String((req && req.method) || 'GET').toUpperCase();
  const isHead = method === 'HEAD';
  const isGetOrHead = method === 'GET' || isHead;

  if (!isLoopbackReq(req)) {
    sendJson(res, 403, {
      ok: false,
      code: 'LOOPBACK_ONLY',
      error: 'loopback-only',
      message: '认知哨兵接口仅允许本机回环访问',
    }, isHead);
    return true;
  }

  const hub = deps && deps.cognitiveHub;
  if (!hub) {
    sendJson(res, 503, {
      ok: false,
      code: 'COGNITIVE_HUB_UNAVAILABLE',
      error: 'cognitive-hub-unavailable',
      message: '原生认知哨兵内核尚未挂载',
    }, isHead);
    return true;
  }

  try {
    // 1. GET /api/cognitive/overview
    if (p === '/api/cognitive/overview') {
      if (!isGetOrHead) {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
        return true;
      }
      if (!checkAuth(req, res, url, deps)) return true;
      const sessionId = url.searchParams.get('sessionId') || url.searchParams.get('session') || null;
      const limit = Number(url.searchParams.get('limit')) || 12;
      const data = await hub.overview({ sessionId, limit });
      sendJson(res, 200, data, isHead);
      return true;
    }

    // 2. POST /api/cognitive/query
    if (p === '/api/cognitive/query') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
        return true;
      }
      if (!checkWriteAuth(req, res, url, deps)) return true;
      if (isReadonlyMode(deps)) {
        sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止调用认知哨兵查询写面' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
      const r = await hub.query({
        text: body.text ?? body.query ?? '',
        sessionId: body.sessionId ?? body.session ?? null,
        topK: body.topK ?? body.k ?? 5,
        dryRun: body.dryRun !== false,
      });
      sendJson(res, r.ok ? 200 : (r.status || 400), r);
      return true;
    }

    // 3. GET /api/cognitive/timeline
    if (p === '/api/cognitive/timeline') {
      if (!isGetOrHead) {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
        return true;
      }
      const sessionId = url.searchParams.get('sessionId') || url.searchParams.get('session') || null;
      const source = url.searchParams.get('source') || null;
      const limit = Number(url.searchParams.get('limit')) || 50;
      const data = await hub.timeline({ sessionId, source, limit });
      sendJson(res, 200, data, isHead);
      return true;
    }

    // 4. POST /api/cognitive/feedback
    if (p === '/api/cognitive/feedback') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
        return true;
      }
      if (!checkWriteAuth(req, res, url, deps)) return true;
      if (isReadonlyMode(deps)) {
        sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止写入认知反馈' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
      const r = await hub.recordFeedback(body);
      sendJson(res, r.ok ? 200 : (r.status || 400), r);
      return true;
    }

    sendJson(res, 404, { ok: false, code: 'NOT_FOUND', error: '未知认知哨兵路由: ' + p }, isHead);
    return true;
  } catch (e) {
    sendJson(res, 500, {
      ok: false,
      code: 'COGNITIVE_INTERNAL_ERROR',
      error: String((e && e.message) || e).slice(0, 200),
    }, isHead);
    return true;
  }
}
