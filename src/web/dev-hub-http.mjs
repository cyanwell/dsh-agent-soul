import { readonlyEnabled } from '../security/write-manifest.mjs';

const PATHS = new Set(['/api/dev/feed', '/api/dev/messages', '/api/dev/debug/status', '/api/dev/debug/probe', '/api/dev/debug/export', '/api/dev/gh/status', '/api/dev/gh/guide']);
const MOCK_FEED = Object.freeze([{ id: 'mock-1', kind: 'commit', title: '本地开发动态示例', ref: 'dev', createdAt: '2026-12-14T00:00:00.000Z', mock: true }]);
const MOCK_MESSAGES = Object.freeze([{ id: 'mock-msg-1', author: '共创者示例', body: '本地交流室已启用。连接官网后会显示已认证共创者内容。', createdAt: '2026-12-14T00:00:00.000Z', mock: true }]);
const MAX_BODY = 16 * 1024;
const SECRET_RE = /(?:sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9]{20,}|Bearer\s+[A-Za-z0-9._-]{12,}|-----BEGIN [A-Z ]*PRIVATE KEY-----|(?:api[_-]?key|token|secret)\s*[:=]\s*[^\s]{8,}|[A-Za-z]:\\Users\\[^\s]+)/i;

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
function authorized(req, deps, url) {
  return Boolean(deps?.checkAuth?.(req, url) ?? deps?.requireAuth?.(req, url) ?? deps?.auth?.ok?.(req, url));
}
async function readBody(req) {
  if (req?._parsedBody && typeof req._parsedBody === 'object') return req._parsedBody;
  const chunks = []; let size = 0;
  for await (const chunk of req) { size += chunk.length; if (size > MAX_BODY) throw Object.assign(new Error('请求体超过大小限制'), { statusCode: 413 }); chunks.push(chunk); }
  return size ? JSON.parse(Buffer.concat(chunks).toString('utf8')) : {};
}
function safeText(raw) {
  const text = String(raw || '').trim();
  if (!text || text.length > 8192) return { ok: false, error: '内容不能为空且不得超过 8 KiB' };
  if (SECRET_RE.test(text)) return { ok: false, error: '内容疑似包含凭据或本机路径，请清理后重试' };
  if (/<\/?[a-z][^>]*>/i.test(text) || /javascript:/i.test(text)) return { ok: false, error: '仅支持纯文本内容' };
  return { ok: true, text };
}
async function cloudJson(deps, path, init) {
  const fetcher = deps?.fetchImpl || globalThis.fetch;
  const base = String(deps?.cloudBaseUrl || 'https://agentsoul.ink').replace(/\/+$/, '');
  if (typeof fetcher !== 'function') throw new Error('网络不可用');
  const response = await fetcher(`${base}${path}`, { ...init, headers: { Accept: 'application/json', ...(init?.body ? { 'Content-Type': 'application/json' } : {}), ...(init?.headers || {}) } });
  if (!response.ok) throw new Error(`官网请求失败 (${response.status})`);
  return response.json();
}
function sanitizeDiagnostic(value) {
  const text = JSON.stringify(value ?? {});
  return text.replace(/(?:sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9]{20,}|Bearer\s+[A-Za-z0-9._-]{12,})/gi, '[已脱敏凭据]')
    .replace(/[A-Za-z]:\\Users\\[^\\" ]+/gi, '[本机用户目录]');
}

export function isDevHubPath(pathname) {
  const path = String(pathname || '').split('?')[0].replace(/\/+$/, '') || '/';
  return PATHS.has(path);
}

export async function handleDevHubApi(req, res, urlOrPath, deps = {}) {
  const url = urlOrPath instanceof URL ? urlOrPath : new URL((req?.url || urlOrPath || '/'), 'http://127.0.0.1');
  const path = url.pathname.replace(/\/+$/, '') || '/';
  if (!isDevHubPath(path)) return false;
  const method = String(req?.method || 'GET').toUpperCase();
  const read = method === 'GET' || method === 'HEAD';
  const head = method === 'HEAD';
  if (!(deps.isLoopbackReq ? deps.isLoopbackReq(req) : loopback(req))) { json(res, 403, { ok: false, code: 'LOOPBACK_ONLY' }, head); return true; }
  if (!read && !authorized(req, deps, url)) { json(res, 401, { ok: false, code: 'UNAUTHORIZED' }); return true; }
  if (!read && (deps.isReadonly?.() ?? readonlyEnabled())) { json(res, 403, { ok: false, code: 'SOUL_READONLY', error: '只读模式禁止此操作' }); return true; }
  try {
    if (path === '/api/dev/feed' || path === '/api/dev/messages') {
      if (!read) {
        const body = await readBody(req); const checked = safeText(body.body);
        if (!checked.ok) { json(res, 400, { ok: false, code: 'PRIVACY_BLOCKED', error: checked.error }); return true; }
        if (path.endsWith('/messages')) {
          const account = await deps.devAccountService?.getStatus?.().catch(() => null);
          if (!account?.authenticated || !['developer', 'maintainer', 'admin'].includes(String(account?.user?.role || '').toLowerCase())) {
            json(res, 403, { ok: false, code: 'DEVELOPER_ACCOUNT_REQUIRED' }); return true;
          }
          // Cloud writes must go through an account service that owns the bearer
          // credential. Never accept or forward a token from this request.
          if (typeof deps.postMessage !== 'function') { json(res, 503, { ok: false, code: 'CLOUD_WRITE_UNAVAILABLE' }); return true; }
          const data = await deps.postMessage({ body: checked.text, topic: 'general' });
          if (!data?.ok) { json(res, Number(data?.status) || 503, { ok: false, code: data?.code || 'HUB_POST_FAILED' }); return true; }
          json(res, 201, { ...data, privacyChecked: true }); return true;
        }
        json(res, 405, { ok: false, error: '此路由仅允许读取' }); return true;
      }
      const endpoint = path.endsWith('/feed') ? '/api/dev/feed' : '/api/hub/posts?topic=general';
      try { json(res, 200, { ok: true, ...(await cloudJson(deps, endpoint)), mock: false }, head); }
      catch (err) { json(res, 200, { ok: true, items: path.endsWith('/feed') ? MOCK_FEED : MOCK_MESSAGES, nextCursor: null, retryAfterMs: 30000, serverTime: new Date().toISOString(), mock: true, degraded: true, errorCode: (err && err.code) || 'CLOUD_UNAVAILABLE' }, head); }
      return true;
    }
    if (path === '/api/dev/debug/status') {
      const account = await deps.devAccountService?.getStatus?.().catch(() => null);
      const grant = await deps.getDebugState?.() || { enabled: false };
      json(res, 200, { ok: true, authenticated: Boolean(account?.authenticated), role: account?.user?.role || null, highestDebugEnabled: Boolean(grant.enabled), localGrant: grant, probes: ['leases-events', 'prefix-cache', 'echo', 'diagnostics-export'] }, head); return true;
    }
    if (path === '/api/dev/debug/probe') {
      const account = await deps.devAccountService?.getStatus?.().catch(() => null);
      const grant = await deps.getDebugState?.() || {};
      if (!account?.authenticated || !account.debugPermission || !grant.enabled) { json(res, 403, { ok: false, code: 'DEBUG_PERMISSION_REQUIRED' }, head); return true; }
      const rawProbe = String(url.searchParams.get('probe') || '').trim().toLowerCase();
      const probe = ['leases-events', 'prefix-cache', 'echo'].includes(rawProbe) ? rawProbe : 'all';
      const state = await deps.getProbeSnapshot?.(probe === 'all' ? undefined : probe)
        || { eventBus: { available: false, subscribers: 0, dropped: 0 }, leases: { available: false, count: 0, items: [] }, prefixCache: { available: false, hits: 0, misses: 0, ratio: null }, echo: { available: false, queryCount: 0, candidates: 0, elapsedMs: null } };
      let selected = state;
      if (probe === 'leases-events') {
        selected = { leases: state.leases ?? null, eventBus: state.eventBus ?? null, hostControl: state.hostControl ?? null };
      } else if (probe === 'prefix-cache') {
        selected = { prefixCache: state.prefixCache ?? null };
      } else if (probe === 'echo') {
        selected = { echo: state.echo ?? null };
      }
      json(res, 200, { ok: true, readonly: true, probe, selected, snapshot: state, updatedAt: new Date().toISOString() }, head); return true;
    }
    if (path === '/api/dev/debug/export') {
      if (method !== 'POST') { json(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const body = await readBody(req).catch(() => ({}));
      const account = await deps.devAccountService?.getStatus?.().catch(() => null);
      const grant = await deps.getDebugState?.() || {};
      const hasDebugPerm = typeof account?.debugPermission === 'boolean'
        ? account.debugPermission
        : ['developer', 'maintainer', 'admin'].includes(String(account?.user?.role || '').toLowerCase());
      if (!account?.authenticated || !hasDebugPerm || !grant.enabled) { json(res, 403, { ok: false, code: 'DEBUG_PERMISSION_REQUIRED' }); return true; }
      const report = sanitizeDiagnostic(await deps.getDiagnosticReport?.() || { version: 'local', generatedAt: new Date().toISOString(), probes: await deps.getProbeSnapshot?.() });
      json(res, 200, { ok: true, preview: Boolean(body && body.preview), report, uploaded: false }); return true;
    }
    if (path === '/api/dev/gh/status' || path === '/api/dev/gh/guide') {
      const fresh = url.searchParams.get('fresh') === '1' || url.searchParams.get('fresh') === 'true'
        || url.searchParams.get('refresh') === '1' || url.searchParams.get('refresh') === 'true';
      const status = await deps.ghStatus?.({ fresh }) || { installed: false, authenticated: false, version: null, account: null, protocol: 'https', fork: 'unknown', devRemote: 'unknown' };
      json(res, 200, { ok: true, status, commands: ['gh auth login --web', 'git remote -v', 'git switch -c dev'], shellExecuted: false }, head); return true;
    }
  } catch (error) {
    json(res, Number(error?.statusCode) || 500, { ok: false, code: 'DEV_HUB_ERROR', error: String(error?.message || error).slice(0, 160) }, head); return true;
  }
  return true;
}
