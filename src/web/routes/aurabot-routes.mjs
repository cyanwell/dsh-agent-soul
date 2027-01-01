// src/web/routes/aurabot-routes.mjs — Auto-extracted domain routes from src/web/server.mjs
// Preserves exact behavior of server.mjs lines 5712–5807.

export async function handleAurabotDomainRoutes(req, res, p, url, ctx) {
  if (!(p === '/api/internal/aurabot/turn' || p === '/api/aurabot/rust/status' || p.startsWith('/api/aurabot/rust/api/') || ctx.isHuanqiRoutePath(p) || ctx.isSystemV3RoutePath(p))) return false;
  const { config, executeInternalAurabotTurn, handleHuanqiRoutes, handleSystemV3Routes, harnessRuntime, isHuanqiRoutePath, isLoopbackReq, isSystemV3RoutePath, json, kernel, llm, loop, memoryKernel, onAurabotDiskChanged, readBody, readonlyEnabled, rejection, resolveRustAurabotProxyTimeoutMs, server, store, tools } = ctx;

      // —— Pure-Rust AuraBot 内部核心回合回调（POST /api/internal/aurabot/turn，仅回环 + x-soul-token）——
      if (p === '/api/internal/aurabot/turn') {
        if (req.method !== 'POST') {
          return json(res, 405, { ok: false, error: '只支持 POST /api/internal/aurabot/turn' });
        }
        if (!isLoopbackReq(req)) {
          return json(res, 403, { ok: false, error: '只接受本机回环调用' });
        }
        const turnBody = await readBody(req, 24 * 1024 * 1024);
        const turnRes = await executeInternalAurabotTurn(turnBody, {
          llm: llm || (loop && loop.llm) || null,
          loop,
          store,
          tools,
          config,
          kernel,
          harnessRuntime,
          log: (m) => { if (!config || !config.quiet) console.log('  ' + m); },
        });
        const statusCode = Number(turnRes && turnRes.httpStatus) || (turnRes && turnRes.ok ? 200 : 500);
        const { httpStatus: _ignoredStatus, ...outPayload } = turnRes || { ok: false, error: 'internal-turn-failed' };
        return json(res, statusCode, outPayload);
      }

      // —— v2.5 Wave 5：Rust 微内核原生 AuraBot 引擎透传代理（/api/aurabot/rust/*）——
      if (p === '/api/aurabot/rust/status' && (req.method === 'GET' || req.method === 'HEAD')) {
        const k = kernel && typeof kernel.aurabotStatus === 'function' ? kernel : null;
        if (!k || !k.isReady()) {
          return json(res, 200, { ok: false, available: false, engine: 'unavailable', error: 'Rust 微内核尚未就绪' });
        }
        const st = await k.aurabotStatus(2500).catch(() => null);
        if (!st) return json(res, 200, { ok: false, available: false, engine: 'unavailable', error: 'Rust AuraBot 探活无响应' });
        return json(res, 200, { ok: true, available: true, ...st });
      }
      if (p.startsWith('/api/aurabot/rust/api/')) {
        if (!isLoopbackReq(req)) return json(res, 403, { ok: false, error: '只接受本机操作' });
        const k = kernel && (typeof kernel.aurabotApiWithStatus === 'function' || typeof kernel.aurabotApi === 'function') ? kernel : null;
        if (!k || !k.isReady()) {
          return json(res, 503, { ok: false, available: false, error: 'Rust 微内核尚未就绪' });
        }
        const subPath = p.slice('/api/aurabot/rust/api/'.length) + (url.search || '');
        const cleanRoute = p.slice('/api/aurabot/rust/api/'.length).replace(/^\/+/, '');
        const method = String(req.method || 'GET').toUpperCase();
        const body = (method === 'POST' || method === 'PUT' || method === 'PATCH') ? await readBody(req) : null;
        const proxyTimeoutMs = resolveRustAurabotProxyTimeoutMs(cleanRoute);
        let statusCode = 200;
        let respBody = null;
        if (typeof k.aurabotApiWithStatus === 'function') {
          const r = await k.aurabotApiWithStatus(method, subPath, body, proxyTimeoutMs).catch(() => null);
          if (!r || !r.statusCode) {
            return json(res, 502, { ok: false, error: (r && r.error) || 'Rust AuraBot 路由请求失败' });
          }
          statusCode = r.statusCode;
          respBody = r.body != null ? r.body : { ok: statusCode >= 200 && statusCode < 300 };
        } else {
          const r = await k.aurabotApi(method, subPath, body, proxyTimeoutMs).catch(() => null);
          if (!r) return json(res, 502, { ok: false, error: 'Rust AuraBot 路由请求失败' });
          statusCode = r.ok === false ? 500 : 200;
          respBody = r;
        }
        const isConfigWrite = (method === 'POST' || method === 'PUT' || method === 'PATCH')
          && (cleanRoute === 'config' || cleanRoute === 'save' || cleanRoute === 'groups/policy' || cleanRoute === 'title-filter' || cleanRoute === 'personas' || cleanRoute === 'reload');
        if (isConfigWrite && statusCode >= 200 && statusCode < 300 && respBody && respBody.ok !== false && typeof onAurabotDiskChanged === 'function') {
          try { onAurabotDiskChanged(cleanRoute); } catch { /* ignore */ }
        }
        return json(res, statusCode, respBody);
      }

      // —— v3.0 换气与虚拟内存领域路由（已从 server.mjs 拆解至 routes/huanqi-routes.mjs） ——
      if (isHuanqiRoutePath(p)) {
        const handled = await handleHuanqiRoutes(req, res, url, {
          config,
          llm,
          store,
          loop,
          tools,
          json,
          readBody,
          isLoopbackReq,
          readonlyEnabled,
          rejection,
        });
        if (handled) return;
      }

      // —— v3.0 架构全景聚合状态路由（routes/system-v3-routes.mjs） ——
      if (isSystemV3RoutePath(p)) {
        const handled = await handleSystemV3Routes(req, res, url, {
          config,
          loop,
          echoKernel: memoryKernel,
          json,
        });
        if (handled) return;
      }


  return Boolean(res.writableEnded || res.headersSent);
}
