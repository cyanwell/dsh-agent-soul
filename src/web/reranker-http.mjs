/**
 * AgentSoul P1 · 本机 Cross-Encoder 精排硬件推荐与按需安装 HTTP 路由
 *
 * 路由清单：
 *   GET  /api/echo/reranker/status      只读返回脱敏硬件画像、推荐档位与理由、三档模型规格、已安装态与下载进度
 *   POST /api/echo/reranker/install     （本机回环 + 鉴权 + 非只读）异步启动受控白名单按需下载（单飞防重）
 *   POST /api/echo/reranker/cancel      （本机回环 + 鉴权 + 非只读）取消进行中的按需下载并清理临时文件
 *   POST /api/echo/reranker/uninstall   （本机回环 + 鉴权 + 非只读）安全卸载指定档位模型目录
 */

import {
  DOWNLOADABLE_TIERS,
  getDefaultRerankerManager,
  sanitizeErrorMessage,
} from '../db/echo-reranker.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';

const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1']);
const MAX_BODY_BYTES = 32 * 1024;
const FORBIDDEN_KEYS = new Set(['__proto__', 'constructor', 'prototype']);

export const RERANKER_HTTP_PATHS = Object.freeze([
  '/api/echo/reranker/status',
  '/api/echo/reranker/install',
  '/api/echo/reranker/cancel',
  '/api/echo/reranker/uninstall',
]);

const RERANKER_PATH_SET = new Set(RERANKER_HTTP_PATHS);

export function isRerankerPath(pathname) {
  const p = String(pathname || '').split('?')[0];
  return RERANKER_PATH_SET.has(p);
}

function defaultIsLoopbackReq(req) {
  const addr = String((req && req.socket && req.socket.remoteAddress) || '').trim();
  return LOOPBACK_ADDRS.has(addr);
}

function sendJson(res, code, obj, isHead = false) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  if (isHead || res.__isHead) res.end();
  else res.end(body);
}

function hasDangerousKey(obj, depth = 0) {
  if (!obj || typeof obj !== 'object' || depth > 6) return false;
  if (Array.isArray(obj)) return obj.some((x) => hasDangerousKey(x, depth + 1));
  for (const k of Object.keys(obj)) {
    if (FORBIDDEN_KEYS.has(k)) return true;
    if (hasDangerousKey(obj[k], depth + 1)) return true;
  }
  return false;
}

function readJsonBody(req, maxBytes = MAX_BODY_BYTES) {
  return new Promise((resolve, reject) => {
    if (req && req._parsedBody && typeof req._parsedBody === 'object' && !Array.isArray(req._parsedBody)) {
      return resolve(req._parsedBody);
    }
    const chunks = [];
    let total = 0;
    let settled = false;
    req.on('data', (c) => {
      if (settled) return;
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > maxBytes) {
        settled = true;
        const err = new Error('请求体过大（上限 32KB）');
        err.statusCode = 413;
        reject(err);
        try { req.destroy(); } catch {}
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (settled) return;
      settled = true;
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
          const err = new Error('请求体必须是 JSON 对象');
          err.statusCode = 400;
          return reject(err);
        }
        if (hasDangerousKey(parsed)) {
          const err = new Error('请求体包含非法键名');
          err.statusCode = 400;
          return reject(err);
        }
        resolve(parsed);
      } catch {
        const err = new Error('JSON 解析失败');
        err.statusCode = 400;
        reject(err);
      }
    });
    req.on('error', (err) => {
      if (!settled) {
        settled = true;
        reject(err);
      }
    });
  });
}

function isReadonlyMode(deps) {
  if (deps && typeof deps.readonly === 'boolean') return deps.readonly;
  return readonlyEnabled();
}

function enforceWriteGuards(req, res, url, deps) {
  const loopbackCheck = (deps && typeof deps.isLoopbackReq === 'function')
    ? deps.isLoopbackReq
    : defaultIsLoopbackReq;
  if (!loopbackCheck(req)) {
    sendJson(res, 403, {
      ok: false,
      code: 'LOOPBACK_ONLY',
      error: '精排模型安装/取消/卸载仅允许本机回环请求（127.0.0.1 / ::1）',
    });
    return false;
  }

  const auth = deps && deps.auth;
  if (!auth || typeof auth.ok !== 'function' || !auth.ok(req, url)) {
    sendJson(res, 401, {
      ok: false,
      code: 'AUTH_REQUIRED',
      error: '该接口需要宿主鉴权 token（请通过 X-Soul-Token 或 Authorization: Bearer 提供）',
    });
    return false;
  }

  if (isReadonlyMode(deps)) {
    sendJson(res, 403, {
      ok: false,
      status: 'rejected',
      reason: 'UNAVAILABLE',
      code: 'SOUL_READONLY',
      service: 'online',
      error: '只读模式下禁止下载或卸载精排模型',
    });
    return false;
  }
  return true;
}

function resolveManager(deps) {
  if (deps && deps.manager) return deps.manager;
  const dataDir = (deps && (deps.dataDir || (deps.config && deps.config.dataDir))) || '.';
  return getDefaultRerankerManager(dataDir, {
    ...(deps && deps.fetchFn ? { fetchFn: deps.fetchFn } : {}),
    ...(deps && deps.hardwareDetector ? { hardwareDetector: deps.hardwareDetector } : {}),
  });
}

export async function handleRerankerHttp(req, res, deps = {}) {
  const t0 = Date.now();
  let url;
  try {
    url = new URL(req.url || '/', 'http://localhost');
  } catch {
    return false;
  }
  const p = url.pathname;
  if (!isRerankerPath(p)) return false;

  const method = String(req.method || 'GET').toUpperCase();
  const isHead = method === 'HEAD';
  const isGetOrHead = method === 'GET' || isHead;

  try {
    const manager = resolveManager(deps);

    // 1. GET /api/echo/reranker/status
    if (p === '/api/echo/reranker/status') {
      if (!isGetOrHead) {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET / HEAD' });
        return true;
      }
      const refreshParam = String(url.searchParams.get('refresh') || '').trim().toLowerCase();
      const forceRefreshHardware = refreshParam === '1' || refreshParam === 'true';
      const status = await manager.getStatus({ forceRefreshHardware });
      sendJson(res, 200, {
        ...status,
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }

    // 2. POST /api/echo/reranker/install
    if (p === '/api/echo/reranker/install') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
        return true;
      }
      if (!enforceWriteGuards(req, res, url, deps)) return true;

      let body = {};
      try {
        body = await readJsonBody(req);
      } catch (e) {
        sendJson(res, e.statusCode || 400, { ok: false, code: 'INVALID_BODY', error: sanitizeErrorMessage(e) });
        return true;
      }

      // 严禁客户端覆盖下载源 URL（防 SSRF），仅接受受控档位与镜像布尔开关
      if (body.url !== undefined || body.baseUrl !== undefined || body.mirrorUrl !== undefined) {
        sendJson(res, 400, {
          ok: false,
          code: 'DISALLOWED_URL_OVERRIDE',
          error: '不允许自定义模型下载 URL，请通过 tier 与 useMirror 参数使用受控白名单源',
        });
        return true;
      }

      const tier = String(body.tier || '').trim();
      if (!DOWNLOADABLE_TIERS.includes(tier)) {
        sendJson(res, 400, {
          ok: false,
          code: 'INVALID_TIER',
          error: `tier 仅支持 ${DOWNLOADABLE_TIERS.join(' 或 ')}`,
        });
        return true;
      }
      const useMirror = body.useMirror === undefined ? true : Boolean(body.useMirror);
      const started = manager.startInstall({ tier, useMirror });
      if (!started.ok) {
        const code = started.busy ? 409 : 400;
        sendJson(res, code, {
          ok: false,
          busy: Boolean(started.busy),
          code: started.code || 'INSTALL_REJECTED',
          error: started.error || '无法启动精排模型下载',
          download: started.download,
          ms: Date.now() - t0,
        });
        return true;
      }

      sendJson(res, 202, {
        ok: true,
        accepted: true,
        tier: started.tier,
        useMirror: started.useMirror,
        download: started.download,
        ms: Date.now() - t0,
      });
      return true;
    }

    // 3. POST /api/echo/reranker/cancel
    if (p === '/api/echo/reranker/cancel') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
        return true;
      }
      if (!enforceWriteGuards(req, res, url, deps)) return true;

      const result = manager.cancelDownload();
      sendJson(res, 200, {
        ...result,
        ms: Date.now() - t0,
      });
      return true;
    }

    // 4. POST /api/echo/reranker/uninstall
    if (p === '/api/echo/reranker/uninstall') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 POST' });
        return true;
      }
      if (!enforceWriteGuards(req, res, url, deps)) return true;

      let body = {};
      try {
        body = await readJsonBody(req);
      } catch (e) {
        sendJson(res, e.statusCode || 400, { ok: false, code: 'INVALID_BODY', error: sanitizeErrorMessage(e) });
        return true;
      }

      const tier = String(body.tier || '').trim();
      if (!DOWNLOADABLE_TIERS.includes(tier)) {
        sendJson(res, 400, {
          ok: false,
          code: 'INVALID_TIER',
          error: `tier 仅支持 ${DOWNLOADABLE_TIERS.join(' 或 ')}`,
        });
        return true;
      }

      const result = await manager.uninstall(tier);
      sendJson(res, result.ok ? 200 : 400, {
        ...result,
        ms: Date.now() - t0,
      });
      return true;
    }
  } catch (err) {
    sendJson(res, 500, {
      ok: false,
      code: 'RERANKER_HTTP_ERROR',
      error: sanitizeErrorMessage(err),
      ms: Date.now() - t0,
    });
    return true;
  }

  return false;
}
