import { readonlyEnabled } from '../security/write-manifest.mjs';

const PATHS = new Set(['/api/plugins/catalog', '/api/plugins/install', '/api/plugins/uninstall', '/api/plugins/reload']);
const MOCK_CATALOG = Object.freeze([
  { id: 'sample-reader', name: '示例只读扩展', version: '1.0.0', description: '展示经过本地契约校验的离线示例。', capabilities: [], compatible: true, installed: false, installable: false, mock: true, badges: [{ id: 'manifest', label: 'Manifest 合约通过' }, { id: 'scan', label: '自动扫描通过' }], audit: { reportId: 'mock-audit-1', scannedAt: '2026-12-14T00:00:00.000Z', commit: '0000000000000000000000000000000000000000' } },
]);
const ID_RE = /^[a-z0-9][a-z0-9_-]{0,47}$/;
const CAPABILITIES = new Set(['events:read', 'sessions:read', 'ui:panel', 'tools:register']);

function json(res, status, value, head = false) {
  if (!res || res.writableEnded) return;
  const body = JSON.stringify(value);
  res.writeHead(status, { 'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff', 'Content-Length': Buffer.byteLength(body) });
  res.end(head ? undefined : body);
}
function loopback(req) {
  const ip = String(req?.socket?.remoteAddress || '').toLowerCase();
  return !ip || ip === '::1' || ip === 'localhost' || ip.startsWith('127.') || ip === '::ffff:127.0.0.1';
}
function authorized(req, deps, url) { return Boolean(deps?.checkAuth?.(req, url) ?? deps?.requireAuth?.(req, url) ?? deps?.auth?.ok?.(req, url)); }
async function body(req) {
  if (req?._parsedBody && typeof req._parsedBody === 'object') return req._parsedBody;
  const chunks = []; let length = 0;
  for await (const chunk of req) { length += chunk.length; if (length > 16384) throw Object.assign(new Error('请求体超过大小限制'), { statusCode: 413 }); chunks.push(chunk); }
  return length ? JSON.parse(Buffer.concat(chunks).toString('utf8')) : {};
}
function validateManifest(manifest, pluginId) {
  if (!manifest || typeof manifest !== 'object' || Array.isArray(manifest)) return { ok: false, reason: 'Manifest 格式无效' };
  const id = String(manifest.id || manifest.name || '');
  if (!ID_RE.test(id) || id !== pluginId) return { ok: false, reason: '插件 ID 与清单 ID 不匹配' };
  if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(String(manifest.version || ''))) return { ok: false, reason: '插件版本必须符合语义化版本格式' };
  const entry = String(manifest.entry || '');
  if (!entry || entry.startsWith('/') || /^[A-Za-z]:/.test(entry) || entry.split(/[\\/]/).includes('..')) return { ok: false, reason: '入口必须是插件目录内的相对路径' };
  const capabilities = Array.isArray(manifest.capabilities) ? manifest.capabilities : [];
  if (capabilities.some((cap) => !CAPABILITIES.has(String(cap)))) return { ok: false, reason: 'Manifest 声明了不支持的能力' };
  return { ok: true, manifest: { id, version: manifest.version, entry, capabilities } };
}
async function officialCatalog(deps, query) {
  const fetcher = deps.fetchImpl || globalThis.fetch;
  if (typeof fetcher !== 'function') throw new Error('网络不可用');
  const base = String(deps.cloudBaseUrl || 'https://agentsoul.ink').replace(/\/+$/, '');
  const response = await fetcher(`${base}/api/plugins/catalog${query}`, { headers: { Accept: 'application/json' } });
  if (!response.ok) throw new Error(`官网请求失败 (${response.status})`);
  return response.json();
}

export function isPluginMarketplacePath(pathname) {
  const path = String(pathname || '').split('?')[0].replace(/\/+$/, '') || '/';
  return PATHS.has(path);
}

export async function handlePluginMarketplaceApi(req, res, urlOrPath, deps = {}) {
  const url = urlOrPath instanceof URL ? urlOrPath : new URL(req?.url || urlOrPath || '/', 'http://127.0.0.1');
  const path = url.pathname.replace(/\/+$/, '') || '/';
  if (!isPluginMarketplacePath(path)) return false;
  const method = String(req?.method || 'GET').toUpperCase(); const read = method === 'GET' || method === 'HEAD'; const head = method === 'HEAD';
  if (!(deps.isLoopbackReq ? deps.isLoopbackReq(req) : loopback(req))) { json(res, 403, { ok: false, code: 'LOOPBACK_ONLY' }, head); return true; }
  if (!read && !authorized(req, deps, url)) { json(res, 401, { ok: false, code: 'UNAUTHORIZED' }); return true; }
  if (!read && (deps.isReadonly?.() ?? readonlyEnabled())) { json(res, 403, { ok: false, code: 'SOUL_READONLY' }); return true; }
  try {
    if (path === '/api/plugins/catalog') {
      if (!read) { json(res, 405, { ok: false, error: '仅支持 GET' }); return true; }
      const query = new URLSearchParams();
      for (const key of ['cursor', 'q', 'tag']) { const value = url.searchParams.get(key); if (value) query.set(key, value.slice(0, 100)); }
      try { json(res, 200, { ok: true, ...(await officialCatalog(deps, query.size ? `?${query}` : '')), mock: false }, head); }
      catch (err) { json(res, 200, { ok: true, items: MOCK_CATALOG, nextCursor: null, mock: true, degraded: true, errorCode: (err && err.code) || 'CLOUD_UNAVAILABLE' }, head); }
      return true;
    }
    if (method !== 'POST') { json(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
    const input = await body(req); const pluginId = String(input.pluginId || '');
    if (!ID_RE.test(pluginId)) { json(res, 400, { ok: false, code: 'INVALID_PLUGIN_ID' }); return true; }
    const action = path.endsWith('/install') ? 'install' : path.endsWith('/uninstall') ? 'uninstall' : 'reload';
    const handler = deps.pluginHostActions?.[action];
    let actionPayload;

    if (action === 'install') {
      // 安装新插件必须通过在线目录与安全审计强校验（拒绝吊销/未审核/非法 Manifest）
      const catalog = await deps.getCatalogEntry?.(pluginId);
      if (!catalog || catalog.revoked || !catalog.installable || !catalog.manifest) {
        json(res, 403, { ok: false, code: 'PLUGIN_NOT_APPROVED', error: '插件没有可验证的已发布审核记录' });
        return true;
      }
      const checked = validateManifest(catalog.manifest, pluginId);
      if (!checked.ok || catalog.audit?.scanPassed !== true || !catalog.audit?.reportId || !catalog.audit?.commit) {
        json(res, 400, { ok: false, code: 'CONTRACT_REJECTED', error: checked.reason || '安全审核记录不完整' });
        return true;
      }
      if (input.confirmation !== true) {
        json(res, 400, { ok: false, code: 'CONFIRMATION_REQUIRED', error: '请确认插件动作及其能力影响' });
        return true;
      }
      actionPayload = {
        pluginId,
        version: catalog.version,
        manifest: checked.manifest,
        audit: catalog.audit,
        confirmation: true,
      };
    } else {
      // uninstall / reload 作用于本机已安装插件：严禁阻塞于在线目录强校验，确保已下架/已吊销/离线时也能立即安全卸载或重载
      if (input.confirmation !== true) {
        json(res, 400, { ok: false, code: 'CONFIRMATION_REQUIRED', error: '请确认插件动作及其能力影响' });
        return true;
      }
      actionPayload = { pluginId, confirmation: true };
    }

    if (typeof handler !== 'function') {
      json(res, 501, { ok: false, code: 'PLUGIN_ACTION_UNAVAILABLE', error: 'Core 尚未提供该受控插件动作' });
      return true;
    }
    const result = await handler(actionPayload);
    if (!result || result.ok === false) {
      const code = String((result && result.code) || 'PLUGIN_ACTION_FAILED');
      let status = Number(result && result.status);
      if (!Number.isInteger(status) || status < 400 || status >= 600) {
        if (code === 'PLUGIN_ACTION_UNAVAILABLE' || code === 'PLUGIN_DOWNLOAD_NOT_IMPLEMENTED') status = 501;
        else if (code === 'PLUGIN_NOT_FOUND' || code === 'NOT_FOUND') status = 404;
        else if (code === 'INVALID_PLUGIN_ID' || code === 'CONFIRMATION_REQUIRED' || code === 'INVALID_INPUT') status = 400;
        else if (code === 'CONTRACT_REJECTED' || code === 'VALIDATION_FAILED') status = 422;
        else status = 422;
      }
      json(res, status, {
        ok: false,
        action,
        code,
        error: String((result && result.error) || '插件动作执行失败'),
        result: result || null,
        executedExternalScript: false,
      });
      return true;
    }
    json(res, 200, { ok: true, action, result, executedExternalScript: false }); return true;
  } catch (error) {
    json(res, Number(error?.statusCode) || 500, { ok: false, code: 'MARKETPLACE_ERROR', error: String(error?.message || error).slice(0, 160) }); return true;
  }
}

export const marketplaceContract = Object.freeze({ validateManifest });
