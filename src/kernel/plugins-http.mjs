// AgentSoul v4 插件工坊 HTTP 接口与动态路由分发层
//
// 路由清单：
//   GET  /api/plugins                核心观测视图（只读，脱敏）
//   POST /api/plugins/discover       重新扫描用户插件目录（需 token）
//   POST /api/plugins/scaffold       一键生成可热加载插件并可选立即激活（需 token）
//   GET  /api/plugins/snapshots      查看灵魂时光机快照列表（只读）
//   POST /api/plugins/snapshots      手动拍摄一次时光机快照（需 token）
//   POST /api/plugins/rollback       回滚至指定时光机快照（需 token）
//   POST /api/plugins/:id/reload     热重载指定插件（需 token）
//   POST /api/plugins/:id/enable     启用插件并持久化（需 token）
//   POST /api/plugins/:id/disable    停用插件并持久化（需 token）
//   GET  /api/plugins/:id/logs       查看单个插件的隔离环形日志（只读，脱敏）
//   *    /api/p/* 及插件注册路由     由 dispatchPluginRoute 分发至已激活插件

import { PLUGIN_ID_RE, sanitizePluginText } from './plugin-host.mjs';

const MAX_ADMIN_BODY_BYTES = 1 * 1024 * 1024;
let _defaultPluginHost = null;

function extractPathname(input) {
  if (typeof input === 'string') return input;
  if (input && typeof input === 'object' && typeof input.url === 'string') {
    try { return new URL(input.url, 'http://localhost').pathname; } catch { return ''; }
  }
  return '';
}

function sendJson(res, code, obj) {
  if (!res || res.writableEnded || res.headersSent) return;
  let body;
  try { body = JSON.stringify(obj); }
  catch { body = JSON.stringify({ ok: false, error: '结果不可序列化' }); }
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  res.end(body);
}

function readJsonBody(req, maxBytes = MAX_ADMIN_BODY_BYTES) {
  if (req && req.body !== undefined) {
    if (req.body && typeof req.body === 'object') return Promise.resolve(req.body);
    return Promise.resolve({});
  }
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > maxBytes) {
        try { req.destroy(); } catch {}
        reject(new Error('请求体超过上限'));
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return resolve(parsed);
        return reject(new Error('请求体必须是 JSON 对象'));
      } catch {
        reject(new Error('JSON 解析失败'));
      }
    });
    req.on('error', reject);
  });
}

function resolveHost(optsOrHost) {
  if (!optsOrHost) return _defaultPluginHost;
  if (typeof optsOrHost.dispatchRoute === 'function') return optsOrHost;
  if (optsOrHost.pluginHost && typeof optsOrHost.pluginHost.dispatchRoute === 'function') {
    return optsOrHost.pluginHost;
  }
  return _defaultPluginHost;
}

/** 绑定默认 PluginHost，支持三参形式调用 dispatchPluginRoute(req, res, pathname) */
export function bindPluginHost(pluginHost) {
  _defaultPluginHost = pluginHost || null;
  return _defaultPluginHost;
}

/** 判断是否为插件工坊管理接口路径（/api/plugins 或 /api/plugins/*） */
export function isPluginsPath(pathnameOrReq) {
  const p = extractPathname(pathnameOrReq);
  return p === '/api/plugins' || p.startsWith('/api/plugins/');
}

/** 判断是否为插件默认动态路由命名空间（/api/p/*） */
export function isPluginDynamicPath(pathnameOrReq) {
  const p = extractPathname(pathnameOrReq);
  return p === '/api/p' || p.startsWith('/api/p/');
}

/** 同步判断某请求是否命中已激活插件注册的动态路由（供外层同步 listener 判路） */
export function hasPluginRoute(req, pathname, optsOrHost) {
  const host = resolveHost(optsOrHost);
  if (!host || typeof host.matchRoute !== 'function') return false;
  const p = extractPathname(pathname || req);
  if (!p) return false;
  return Boolean(host.matchRoute(req && req.method, p));
}

/**
 * 分发插件注册的动态路由（包括 /api/p/* 以及插件声明的其他精确/前缀/正则路由）。
 * @returns {Promise<boolean>} true = 已命中并由插件处理；false = 未命中
 */
export async function dispatchPluginRoute(req, res, pathname, optsOrHost) {
  const host = resolveHost(optsOrHost);
  if (!host || typeof host.dispatchRoute !== 'function') return false;
  const p = extractPathname(pathname || req);
  if (!p) return false;
  return await host.dispatchRoute(req, res, p);
}

/**
 * 处理插件工坊管理 HTTP API。
 * @returns {Promise<boolean>} true = 已处理；false = 非 /api/plugins 路由
 */
export async function handlePluginsApi(req, res, pathnameArg, { pluginHost } = {}) {
  const pathname = extractPathname(pathnameArg || req);
  if (!isPluginsPath(pathname)) return false;

  const host = resolveHost(pluginHost);
  if (!host) {
    sendJson(res, 503, { ok: false, error: '插件微内核未挂载（pluginHost 不可用）' });
    return true;
  }

  const method = String((req && req.method) || 'GET').toUpperCase();

  try {
    // GET /api/plugins —— 核心观测视图（只读）
    if (pathname === '/api/plugins') {
      if (method !== 'GET' && method !== 'HEAD') {
        sendJson(res, 405, { ok: false, error: '只支持 GET' });
        return true;
      }
      sendJson(res, 200, host.view());
      return true;
    }

    // POST /api/plugins/discover —— 重新扫描用户插件目录
    if (pathname === '/api/plugins/discover') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      const scan = host.discover();
      sendJson(res, 200, { ok: scan.ok, ...scan, view: host.view() });
      return true;
    }

    // POST /api/plugins/scaffold —— 一键生成可热加载插件并可选立即激活
    if (pathname === '/api/plugins/scaffold') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) {
        sendJson(res, 400, { ok: false, error: sanitizePluginText((e && e.message) || e) });
        return true;
      }
      const resScaffold = await host.scaffoldPlugin({
        id: body.id,
        name: body.name,
        description: body.description,
        template: body.template,
        activate: Boolean(body.activate),
      });
      if (!resScaffold.ok) {
        const status = resScaffold.code === 'ALREADY_EXISTS'
          ? 409
          : (resScaffold.code === 'INVALID_ID' || resScaffold.code === 'INVALID_PATH' ? 400 : 500);
        sendJson(res, status, resScaffold);
        return true;
      }
      sendJson(res, 200, { ...resScaffold, view: host.view() });
      return true;
    }

    // GET / POST /api/plugins/snapshots —— 时光机快照列表 / 手动拍摄快照
    if (pathname === '/api/plugins/snapshots') {
      if (method === 'GET' || method === 'HEAD') {
        sendJson(res, 200, { ok: true, snapshots: host.listSnapshots() });
        return true;
      }
      if (method === 'POST') {
        let body = {};
        try { body = await readJsonBody(req); }
        catch (e) {
          sendJson(res, 400, { ok: false, error: sanitizePluginText((e && e.message) || e) });
          return true;
        }
        const snap = host.createSnapshot(body.reason || 'manual-api');
        sendJson(res, 200, { ok: true, snapshot: snap, snapshots: host.listSnapshots() });
        return true;
      }
      sendJson(res, 405, { ok: false, error: '只支持 GET 或 POST' });
      return true;
    }

    // POST /api/plugins/rollback —— 回滚至指定时光机快照
    if (pathname === '/api/plugins/rollback') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) {
        sendJson(res, 400, { ok: false, error: sanitizePluginText((e && e.message) || e) });
        return true;
      }
      const snapshotId = String(body.snapshotId || body.id || '').trim();
      if (!snapshotId) {
        sendJson(res, 400, { ok: false, error: '缺少 snapshotId' });
        return true;
      }
      const rb = await host.rollbackSnapshot(snapshotId);
      if (!rb.ok && String(rb.error || '').includes('不存在')) {
        sendJson(res, 404, rb);
        return true;
      }
      sendJson(res, rb.ok ? 200 : 500, { ...rb, view: host.view() });
      return true;
    }

    // /api/plugins/:id/:action
    const rest = pathname.slice('/api/plugins/'.length);
    const parts = rest.split('/').filter(Boolean);
    if (parts.length === 2) {
      let id;
      try { id = decodeURIComponent(parts[0]); } catch { id = ''; }
      const action = parts[1];
      if (!PLUGIN_ID_RE.test(id)) {
        sendJson(res, 400, { ok: false, error: '非法插件 id' });
        return true;
      }

      if (action === 'logs') {
        if (method !== 'GET' && method !== 'HEAD') {
          sendJson(res, 405, { ok: false, error: '只支持 GET' });
          return true;
        }
        const data = host.getLogs(id);
        if (!data) {
          sendJson(res, 404, { ok: false, error: '插件不存在: ' + id });
          return true;
        }
        sendJson(res, 200, data);
        return true;
      }

      if (action === 'reload') {
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, error: '只支持 POST' });
          return true;
        }
        let body = {};
        try { body = await readJsonBody(req); }
        catch (e) {
          sendJson(res, 400, { ok: false, error: sanitizePluginText((e && e.message) || e) });
          return true;
        }
        const r = await host.reload(id, {
          rollbackOnError: body.rollbackOnError !== false,
          reason: body.reason || 'http-api',
        });
        if (!r.ok && String(r.error || '').includes('不存在')) {
          sendJson(res, 404, r);
          return true;
        }
        const code = r.ok ? 200 : (r.recoveredFromFault ? 422 : 500);
        sendJson(res, code, { ...r, plugin: host.getPluginView(id) });
        return true;
      }

      if (action === 'enable') {
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, error: '只支持 POST' });
          return true;
        }
        const r = await host.enable(id);
        if (!r.ok && String(r.error || '').includes('不存在')) {
          sendJson(res, 404, r);
          return true;
        }
        sendJson(res, r.ok ? 200 : 500, { ...r, plugin: host.getPluginView(id) });
        return true;
      }

      if (action === 'disable') {
        if (method !== 'POST') {
          sendJson(res, 405, { ok: false, error: '只支持 POST' });
          return true;
        }
        const r = await host.disable(id);
        if (!r.ok && String(r.error || '').includes('不存在')) {
          sendJson(res, 404, r);
          return true;
        }
        sendJson(res, 200, { ...r, plugin: host.getPluginView(id) });
        return true;
      }
    }

    sendJson(res, 404, { ok: false, error: '未知插件工坊接口: ' + pathname });
    return true;
  } catch (e) {
    sendJson(res, 500, { ok: false, error: sanitizePluginText((e && e.message) || e) });
    return true;
  }
}
