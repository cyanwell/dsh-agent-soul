// src/team/team-http.mjs —— 原生一等智能体团队 REST & SSE HTTP 路由处理器
//
// 暴露路由（全部本机回环校验；写路由需 X-Soul-Token 鉴权并在只读模式拒绝）：
//   GET  /api/team/overview
//   GET  /api/team/instances
//   GET  /api/team/instances/:kind/:id
//   POST /api/team/instances/:kind/:id/steer
//   POST /api/team/instances/:kind/:id/kill
//   GET  /api/team/instances/:kind/:id/stream

import { readonlyEnabled } from '../security/write-manifest.mjs';

const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1']);
const MAX_BODY_BYTES = 256 * 1024;
const SSE_HEARTBEAT_MS = 15000;
const MAX_SSE_GLOBAL = 24;
const MAX_SSE_PER_IP = 8;

const activeSseCleanups = new Set();
const sseIpCounts = new Map();

export const TEAM_READ_ROUTES = Object.freeze([
  '/api/team/overview',
  '/api/team/instances',
]);

export function disposeTeamSse() {
  for (const cleanup of [...activeSseCleanups]) {
    try { cleanup(); } catch {}
  }
  activeSseCleanups.clear();
  sseIpCounts.clear();
}

export function getTeamSseStats() {
  return {
    active: activeSseCleanups.size,
    maxGlobal: MAX_SSE_GLOBAL,
    maxPerIp: MAX_SSE_PER_IP,
  };
}

export function isTeamPath(pathname) {
  const p = String(pathname || '');
  return p === '/api/team' || p.startsWith('/api/team/');
}

function clientIpOf(req) {
  return String((req && req.socket && req.socket.remoteAddress) || 'unknown').trim() || 'unknown';
}

function isLoopbackReq(req) {
  const addr = String((req && req.socket && req.socket.remoteAddress) || '').trim();
  return LOOPBACK_ADDRS.has(addr);
}

function sendJson(res, status, obj, isHead = false, extraHeaders = {}) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
    ...extraHeaders,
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

function parseBoolParam(raw, fallback = false) {
  if (raw === null || raw === undefined || String(raw).trim() === '') return fallback;
  const s = String(raw).trim().toLowerCase();
  if (s === '1' || s === 'true' || s === 'yes' || s === 'on') return true;
  if (s === '0' || s === 'false' || s === 'no' || s === 'off') return false;
  return fallback;
}

function checkWriteAuth(req, res, url, deps) {
  if (!deps || !deps.auth || typeof deps.auth.ok !== 'function') return true;
  if (deps.auth.ok(req, url)) return true;
  sendJson(res, 401, {
    ok: false,
    code: 'AUTH_REQUIRED',
    error: 'missing-or-bad-token',
    message: '该团队写操作需要鉴权 token（请通过 X-Soul-Token 或 Authorization: Bearer 提供）',
  });
  return false;
}

function isReadonlyMode(deps) {
  if (deps && typeof deps.readonly === 'boolean') return deps.readonly;
  return readonlyEnabled();
}

export async function handleTeamHttp(req, res, url, deps = {}) {
  const p = String((url && url.pathname) || '');
  if (!isTeamPath(p)) return false;

  const method = String((req && req.method) || 'GET').toUpperCase();
  const isHead = method === 'HEAD';
  const isGetOrHead = method === 'GET' || isHead;

  if (!isLoopbackReq(req)) {
    sendJson(res, 403, {
      ok: false,
      code: 'LOOPBACK_ONLY',
      error: 'loopback-only',
      message: '团队指挥台接口仅允许本机回环访问',
    }, isHead);
    return true;
  }

  const hub = deps && deps.teamHub;
  if (!hub) {
    sendJson(res, 503, {
      ok: false,
      code: 'TEAM_HUB_UNAVAILABLE',
      error: 'team-hub-unavailable',
      message: '原生团队内核尚未挂载',
    }, isHead);
    return true;
  }

  try {
    // 1. GET /api/team/overview
    if (p === '/api/team/overview') {
      if (!isGetOrHead) {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
        return true;
      }
      const data = await hub.overview();
      sendJson(res, 200, data, isHead);
      return true;
    }

    // 2. GET /api/team/instances
    if (p === '/api/team/instances') {
      if (!isGetOrHead) {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
        return true;
      }
      const kind = url.searchParams.get('kind') || null;
      const status = url.searchParams.get('status') || null;
      const includeLinkedSwarms = parseBoolParam(url.searchParams.get('includeLinkedSwarms'), true);
      const data = await hub.listInstances({ kind, status, includeLinkedSwarms });
      sendJson(res, 200, data, isHead);
      return true;
    }

    // 匹配 /api/team/instances/:kind/:id[/steer|/kill|/stream]
    const m = /^\/api\/team\/instances\/([^/]+)\/([^/]+)(?:\/(steer|kill|stream))?$/.exec(p);
    if (!m) {
      sendJson(res, 404, { ok: false, code: 'NOT_FOUND', error: '未知团队路由: ' + p }, isHead);
      return true;
    }

    let kind = '';
    let id = '';
    try {
      kind = decodeURIComponent(m[1]);
      id = decodeURIComponent(m[2]);
    } catch {
      sendJson(res, 400, { ok: false, code: 'BAD_URI_ENCODING', error: '非法路径参数编码' }, isHead);
      return true;
    }
    const action = m[3] || '';

    // 3. GET /api/team/instances/:kind/:id
    if (!action) {
      if (!isGetOrHead) {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
        return true;
      }
      const detail = await hub.getInstanceDetail(kind, id, {
        includeKilled: parseBoolParam(url.searchParams.get('includeKilled'), true),
        includeAcked: parseBoolParam(url.searchParams.get('includeAcked'), false),
        recentBoard: Number(url.searchParams.get('recentBoard')) || 50,
        logLimit: Number(url.searchParams.get('logLimit')) || 25,
      });
      sendJson(res, detail.ok ? 200 : (detail.status || 400), detail, isHead);
      return true;
    }

    // 4. POST /api/team/instances/:kind/:id/steer
    if (action === 'steer') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
        return true;
      }
      if (!checkWriteAuth(req, res, url, deps)) return true;
      if (isReadonlyMode(deps)) {
        sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止团队纠偏' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
      const r = await hub.steerInstance(kind, id, body);
      sendJson(res, r.ok ? 200 : (r.status || 400), r);
      return true;
    }

    // 5. POST /api/team/instances/:kind/:id/kill
    if (action === 'kill') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
        return true;
      }
      if (!checkWriteAuth(req, res, url, deps)) return true;
      if (isReadonlyMode(deps)) {
        sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: 'readonly', message: '只读模式下禁止终止团队或成员' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) { sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: String(e.message || e) }); return true; }
      const r = await hub.killInstance(kind, id, body);
      sendJson(res, r.ok ? 200 : (r.status || 400), r);
      return true;
    }

    // 6. GET /api/team/instances/:kind/:id/stream (SSE)
    if (action === 'stream') {
      if (method !== 'GET') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' });
        return true;
      }
      const ip = clientIpOf(req);
      if (activeSseCleanups.size >= MAX_SSE_GLOBAL) {
        sendJson(res, 429, {
          ok: false,
          code: 'TOO_MANY_CONNECTIONS',
          error: `团队 SSE 全局并发连接已达上限 ${MAX_SSE_GLOBAL}`,
        }, false, { 'Retry-After': '5' });
        return true;
      }
      if ((sseIpCounts.get(ip) || 0) >= MAX_SSE_PER_IP) {
        sendJson(res, 429, {
          ok: false,
          code: 'TOO_MANY_CONNECTIONS_PER_IP',
          error: `单 IP 团队 SSE 连接已达上限 ${MAX_SSE_PER_IP}`,
        }, false, { 'Retry-After': '5' });
        return true;
      }
      if (req.destroyed || res.destroyed || res.writableEnded) return true;

      let closed = false;
      let seq = 0;
      let heartbeat = null;
      let subRef = null;
      let registered = false;

      const cleanup = () => {
        if (closed) return;
        closed = true;
        if (heartbeat) {
          clearInterval(heartbeat);
          heartbeat = null;
        }
        if (subRef) {
          try { subRef.unsubscribe(); } catch {}
          subRef = null;
        }
        if (registered) {
          registered = false;
          activeSseCleanups.delete(cleanup);
          const nextCnt = (sseIpCounts.get(ip) || 0) - 1;
          if (nextCnt <= 0) sseIpCounts.delete(ip);
          else sseIpCounts.set(ip, nextCnt);
        }
        try { if (!res.writableEnded) res.end(); } catch {}
      };

      const writeEvent = (eventName, data) => {
        if (closed || res.writableEnded || res.destroyed) {
          cleanup();
          return;
        }
        seq += 1;
        try {
          res.write(`id: ${seq}\nevent: ${eventName}\ndata: ${JSON.stringify(data)}\n\n`);
        } catch {
          cleanup();
        }
      };

      const sub = await hub.subscribeStream(kind, id, writeEvent);
      if (!sub.ok) {
        sendJson(res, sub.status || 404, sub);
        return true;
      }
      subRef = sub;

      // M2 竞态防护：await subscribeStream 期间客户端若已断开，立刻退订释放资源，绝不留悬挂监听器！
      if (req.destroyed || res.destroyed || res.writableEnded || res.headersSent) {
        cleanup();
        return true;
      }

      registered = true;
      activeSseCleanups.add(cleanup);
      sseIpCounts.set(ip, (sseIpCounts.get(ip) || 0) + 1);

      res.writeHead(200, {
        'Content-Type': 'text/event-stream; charset=utf-8',
        'Cache-Control': 'no-cache, no-store',
        Connection: 'keep-alive',
        'X-Accel-Buffering': 'no',
        'X-Content-Type-Options': 'nosniff',
      });
      try {
        res.write(': connected\n\n');
        res.write('retry: 5000\n\n');
      } catch {
        cleanup();
        return true;
      }
      writeEvent('snapshot', sub.snapshot);

      heartbeat = setInterval(() => {
        if (closed || res.writableEnded || res.destroyed) {
          cleanup();
          return;
        }
        try { res.write(': ping\n\n'); } catch { cleanup(); }
      }, SSE_HEARTBEAT_MS);
      heartbeat.unref?.();

      req.on('close', cleanup);
      res.on('close', cleanup);
      res.on('error', cleanup);
      return true;
    }

    sendJson(res, 404, { ok: false, code: 'NOT_FOUND', error: '未知团队路由: ' + p }, isHead);
    return true;
  } catch (e) {
    sendJson(res, 500, {
      ok: false,
      code: 'TEAM_INTERNAL_ERROR',
      error: String((e && e.message) || e).slice(0, 200),
    }, isHead);
    return true;
  }
}
