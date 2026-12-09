/**
 * HPA HTTP 桥 —— 把 gateway 接到 Node 的 req/res 上（HPA §9.5，v1.2 增补）
 *
 * 为什么需要它：`plugins-http.mjs`（322 行）是绑在**旧 plugin-host** 上的，
 * 新 host 要接管 HTTP 才能谈得上"旧宿主可以退役"（§10.3 的前置条件之一）。
 *
 * 它只做四件事：
 *   1. 判定路径属不属于插件区（/api/p/...）
 *   2. 找路由：先精确匹配，再按最长前缀匹配（前缀匹配的剩余段作为 params.rest）
 *   3. 读 body、拼 payload，交给 gateway.dispatchRoute（限流与鉴权都在网关层）
 *   4. 把结果翻译成状态码 + JSON
 *
 * ★ 不直接调 host/handler：一切都走 gateway，否则限流和鉴权会被绕过去。
 */

import { ERROR_CODES } from './contract.mjs';

export const DEFAULT_PREFIX = '/api/p/';

/** 错误码 → HTTP 状态码 */
const STATUS_BY_CODE = Object.freeze({
  [ERROR_CODES.ROUTE_NOT_FOUND]: 404,
  [ERROR_CODES.ADAPTER_NO_MATCH]: 404,
  [ERROR_CODES.SERVICE_UNAVAILABLE]: 503,
  [ERROR_CODES.CIRCUIT_OPEN]: 503,
  [ERROR_CODES.SANDBOX_CRASHED]: 503,
  [ERROR_CODES.SANDBOX_TERMINATED]: 503,
  [ERROR_CODES.RATE_LIMITED]: 429,
  [ERROR_CODES.AUTH_DENIED]: 403,
  [ERROR_CODES.AUTH_FAILED]: 401,
  [ERROR_CODES.TOOL_EXEC_FAILED]: 500,
  [ERROR_CODES.SANDBOX_TIMEOUT]: 504,
});

function statusFor(code) {
  return STATUS_BY_CODE[code] || 500;
}

/** 从 req 上取路径与查询串（兼容 req.url 与已解析的 pathname） */
function readTarget(req, fallbackPath) {
  if (fallbackPath) return { pathname: String(fallbackPath), query: {} };
  const raw = String((req && (req.url || req.pathname)) || '/');
  const qIndex = raw.indexOf('?');
  const pathname = qIndex >= 0 ? raw.slice(0, qIndex) : raw;
  const query = {};
  if (qIndex >= 0) {
    for (const [k, v] of new URLSearchParams(raw.slice(qIndex + 1))) query[k] = v;
  }
  return { pathname, query };
}

/** 读 body（JSON）。超限或非法 JSON 都返回结构化错误，不抛 */
function readJsonBody(req, maxBytes) {
  return new Promise((resolve) => {
    if (!req || typeof req.on !== 'function') return resolve({ ok: true, value: {} });

    let size = 0;
    const chunks = [];
    let settled = false;
    const finish = (r) => { if (!settled) { settled = true; resolve(r); } };

    req.on('data', (c) => {
      size += c && c.length ? c.length : 0;
      if (size > maxBytes) {
        finish({ ok: false, code: 'BODY_TOO_LARGE', message: `请求体超过 ${maxBytes} 字节` });
        return;
      }
      chunks.push(c);
    });
    req.on('end', () => {
      const text = Buffer.concat(chunks).toString('utf8').trim();
      if (!text) return finish({ ok: true, value: {} });
      try {
        finish({ ok: true, value: JSON.parse(text) });
      } catch {
        finish({ ok: false, code: 'BAD_JSON', message: '请求体不是合法 JSON' });
      }
    });
    req.on('error', (e) => finish({ ok: false, code: 'BODY_ERROR', message: String((e && e.message) || e) }));
  });
}

function sendJson(res, status, obj, extraHeaders = {}) {
  const text = JSON.stringify(obj);
  try {
    if (typeof res.writeHead === 'function') {
      res.writeHead(status, {
        'content-type': 'application/json; charset=utf-8',
        'content-length': Buffer.byteLength(text),
        ...extraHeaders,
      });
    }
    if (typeof res.end === 'function') res.end(text);
  } catch {
    /* 连接已断，忽略 */
  }
  return { status, body: obj };
}

export function createHttpBridge(options = {}) {
  if (!options.gateway) throw new Error('createHttpBridge 需要一个 gateway');

  const gateway = options.gateway;
  const prefix = options.prefix || DEFAULT_PREFIX;
  const bodyLimit = Number(options.bodyLimitBytes) > 0 ? Number(options.bodyLimitBytes) : 1024 * 1024;
  const introspection = options.introspection !== false;

  /** 属不属于插件区 */
  function isPluginPath(pathname) {
    const p = String(pathname || '');
    return p === prefix.slice(0, -1) || p.startsWith(prefix);
  }

  /** 是否自省端点（宿主自己提供的，不属于任何插件） */
  function isIntrospectionPath(pathname) {
    const p = String(pathname || '');
    return introspection && (p === prefix + '_hpa' || p === prefix + '_hpa/plugins');
  }

  /** 这个路径现在会不会被本桥处理（精确/前缀路由，或自省端点） */
  function hasRoute(pathname) {
    return isIntrospectionPath(pathname) || Boolean(matchRoute(pathname));
  }

  /**
   * 找路由。先精确，再最长前缀（剩余段作为 params.rest）。
   * @returns {{key:string, params:object}|null}
   */
  function matchRoute(pathname) {
    const p = String(pathname || '');
    const routes = gateway.listRoutes().map((r) => r.key);

    if (routes.includes(p)) return { key: p, params: {} };

    let best = null;
    for (const key of routes) {
      if (!key || key === prefix) continue;
      const k = key.endsWith('/') ? key : key + '/';
      if (p.startsWith(k) && p.length > k.length) {
        if (!best || key.length > best.length) best = key;
      }
    }
    if (!best) return null;
    const rest = p.slice(best.endsWith('/') ? best.length : best.length + 1);
    return { key: best, params: { rest } };
  }

  async function dispatch(req, res, pathnameArg) {
    const { pathname, query } = readTarget(req, pathnameArg);

    // 自省端点：宿主自己提供的，不经过插件
    if (isIntrospectionPath(pathname)) {
      return sendJson(res, 200, { ok: true, value: gateway.snapshot() });
    }

    const hit = matchRoute(pathname);
    if (!hit) {
      return sendJson(res, 404, {
        ok: false,
        code: ERROR_CODES.ROUTE_NOT_FOUND,
        message: `没有插件注册路由：${pathname}`,
      });
    }

    const body = await readJsonBody(req, bodyLimit);
    if (!body.ok) {
      return sendJson(res, 400, { ok: false, code: body.code, message: body.message });
    }

    const method = String((req && req.method) || 'GET').toUpperCase();
    const payload = { method, path: pathname, query, params: hit.params, body: body.value };

    const result = await gateway.dispatchRoute(hit.key, payload);
    if (result && result.ok) {
      return sendJson(res, 200, result.value === undefined ? { ok: true } : result.value);
    }

    const code = (result && result.code) || ERROR_CODES.TOOL_EXEC_FAILED;
    const status = statusFor(code);
    const out = {
      ok: false,
      code,
      message: (result && result.message) || '插件路由执行失败',
      ...(result && result.human ? { human: result.human } : {}),
    };
    if (code === ERROR_CODES.RATE_LIMITED && result && result.retryAfterMs) {
      // 注意：要并进 writeHead，不能只 setHeader —— 后者会被 writeHead 的头对象盖掉
      return sendJson(res, status, out, { 'retry-after': String(Math.ceil(result.retryAfterMs / 1000)) });
    }
    return sendJson(res, status, out);
  }

  /** 一站式入口：不属于插件区就返回 null（交给宿主路由） */
  async function handle(req, res) {
    const { pathname } = readTarget(req);
    if (!isPluginPath(pathname)) return null;
    return dispatch(req, res, pathname);
  }

  return {
    isPluginPath,
    isIntrospectionPath,
    hasRoute,
    matchRoute,
    dispatch,
    handle,
    prefix,
    stats() {
      return { prefix, routes: gateway.listRoutes().length, introspection };
    },
  };
}
