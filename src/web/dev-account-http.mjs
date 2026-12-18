// src/web/dev-account-http.mjs
// AgentSoul v4 Wave 6.5 — 统一开发者账号客户端本地代理与 RFC 8628 设备码授权状态机
//
// 严格安全边界：
//   1. 绝不落盘明文密码或明文云端 Token；所有会话凭据仅通过可注入 DPAPI/Vault SecretStore 适配器托管。
//   2. device_code 仅由 Core 进程内存持有，绝不返回给前端 UI；单次原子消费并立即销毁。
//   3. 外部 R2 预签名上传请求绝不附带本机 X-Soul-Token 或云端 Bearer JWT。
//   4. 写操作强制本机回环 + fail-closed 鉴权 + 只读模式拒绝（SOUL_READONLY）。
//
// 路由清单：
//   GET  /api/dev-account/status                 查询设备码流程态与本地会话脱敏状态
//   GET  /api/dev-account/me                     获取当前开发者身份与能力（含单飞刷新）
//   POST /api/dev-account/device/start           发起 RFC 8628 设备码登录流程
//   POST /api/dev-account/device/poll            轮询设备码授权结果（含防重放与 slow_down）
//   POST /api/dev-account/device/cancel          取消当前设备码流程并销毁内存 device_code
//   POST /api/dev-account/logout                 吊销云端与本地会话并清空 SecretStore
//   POST /api/dev-account/developer-mode         切换本地开发者模式开关
//   POST /api/dev-account/submissions/preflight  隐私预检 + Manifest 规范化与 SHA-256 计算
//   POST /api/dev-account/submissions            面向 agentsoul.ink 的幂等投稿代理
//   GET  /api/dev-account/submissions            查询当前开发者的提交历史

import crypto from 'node:crypto';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { scanAndSanitizeText, loadLocalPrivacyRules } from './privacy-sanitizer.mjs';

export const DEFAULT_CLOUD_BASE_URL = 'https://agentsoul.ink';
export const DEFAULT_DEVICE_EXPIRES_SEC = 600;
export const DEFAULT_POLL_INTERVAL_SEC = 5;
export const SLOW_DOWN_INCREMENT_SEC = 5;
export const MAX_SUBMISSION_PACKAGE_BYTES = 20 * 1024 * 1024;
const MAX_JSON_BODY_BYTES = 8 * 1024 * 1024;
const MAX_SUBMISSION_FILES = 200;
const REFRESH_LEAD_MS = 90 * 1000;
const SESSION_STORE_KEY = 'agentsoul:dev-account:session:v1';

const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1', 'localhost']);
const FORBIDDEN_KEYS = new Set(['__proto__', 'constructor', 'prototype']);

export const DEVICE_FLOW_STATES = Object.freeze({
  IDLE: 'idle',
  PENDING_USER_CODE: 'pending_user_code',
  POLLING: 'polling',
  AUTHORIZED: 'authorized',
  EXPIRED: 'expired',
  DENIED: 'denied',
  REVOKED: 'revoked',
});

export const SUBMISSION_KINDS = Object.freeze(['pr-draft', 'issue', 'plugin', 'theme', 'code']);
const SUBMISSION_KIND_SET = new Set(SUBMISSION_KINDS);
const SUBMITTABLE_ROLES = new Set(['developer', 'maintainer', 'admin']);
const ALLOWED_ORIGINALITY = new Set(['original', 'adapted', 'third-party']);

export const DEV_ACCOUNT_READ_ROUTES = Object.freeze([
  '/api/dev-account/status',
  '/api/dev-account/me',
  '/api/dev-account/submissions',
  '/api/dev-account/workshop/plugins',
]);

export const DEV_ACCOUNT_WRITE_ROUTES = Object.freeze({
  'POST /api/dev-account/apply': '向 agentsoul.ink 提交开发者注册申请',
  'POST /api/dev-account/login': '登录已审批开发者账号并自动解锁本机开发者模式',
  'POST /api/dev-account/device/start': '发起 RFC 8628 设备码授权流程',
  'POST /api/dev-account/device/poll': '轮询设备码授权状态并原子换取会话',
  'POST /api/dev-account/device/cancel': '取消当前设备码授权流程',
  'POST /api/dev-account/email/activate': '请求邮箱发送官网激活链接，不接收密码',
  'POST /api/dev-account/highest-debug-mode': '受开发者权限门控切换最高级调试模式',
  'POST /api/dev-account/logout': '登出开发者账号并清理本地 SecretStore',
  'POST /api/dev-account/developer-mode': '切换本机开发者模式状态',
  'POST /api/dev-account/submissions/preflight': '执行本地隐私预检并生成规范化 Manifest',
  'POST /api/dev-account/submissions': '通过 agentsoul.ink 代理提交产物并创建审核 PR',
  'POST /api/dev-account/workshop/install': '从插件工坊校验 SHA-256 并安全安装已审核插件',
  'POST /api/dev-account/workshop/submit': '从开发者工作台一键投稿插件至插件工坊审批队列',
});

const DEV_ACCOUNT_PATH_SET = new Set([
  '/api/dev-account/status',
  '/api/dev-account/me',
  '/api/dev-account/apply',
  '/api/dev-account/login',
  '/api/dev-account/device/start',
  '/api/dev-account/device/poll',
  '/api/dev-account/device/cancel',
  '/api/dev-account/email/activate',
  '/api/dev-account/logout',
  '/api/dev-account/developer-mode',
  '/api/dev-account/highest-debug-mode',
  '/api/dev-account/submissions/preflight',
  '/api/dev-account/submissions',
  '/api/dev-account/workshop/plugins',
  '/api/dev-account/workshop/install',
  '/api/dev-account/workshop/submit',
]);

export function isDevAccountPath(pathname) {
  const p = String(pathname || '').split('?')[0].replace(/\/+$/, '') || '/';
  return DEV_ACCOUNT_PATH_SET.has(p);
}

/**
 * 纯内存 SecretStore 默认实现：绝不落盘任何明文 Token 或密码。
 * 生产运行时由 Core 注入原生 DPAPI / OS Keychain / Vault 适配器替换。
 */
export function createMemorySecretStore() {
  const vault = new Map();
  return {
    backend: 'memory-ephemeral',
    async get(key) {
      return vault.has(key) ? vault.get(key) : null;
    },
    async set(key, value) {
      vault.set(key, value);
    },
    async delete(key) {
      vault.delete(key);
    },
  };
}

function isPlainObject(v) {
  return Boolean(v) && typeof v === 'object' && !Array.isArray(v);
}

function hasDangerousKey(obj, depth = 0) {
  if (!obj || typeof obj !== 'object' || depth > 8) return false;
  if (Array.isArray(obj)) return obj.some((x) => hasDangerousKey(x, depth + 1));
  for (const k of Object.keys(obj)) {
    if (FORBIDDEN_KEYS.has(k)) return true;
    if (hasDangerousKey(obj[k], depth + 1)) return true;
  }
  return false;
}

function defaultIsLoopbackReq(req) {
  const addr = String((req && req.socket && req.socket.remoteAddress) || '').trim().toLowerCase();
  if (!addr) return true;
  return LOOPBACK_ADDRS.has(addr) || addr.startsWith('127.');
}

function checkWriteAuth(req, url, deps) {
  if (!deps || typeof deps !== 'object') return false;
  if (typeof deps.checkAuth === 'function') return Boolean(deps.checkAuth(req, url));
  if (typeof deps.requireAuth === 'function') return Boolean(deps.requireAuth(req, url));
  if (deps.auth && typeof deps.auth.ok === 'function') return Boolean(deps.auth.ok(req, url));
  return false;
}

function isReadonlyMode(deps) {
  if (deps && typeof deps.isReadonly === 'function') return Boolean(deps.isReadonly());
  return readonlyEnabled();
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

function sendReadonlyRejection(res, action) {
  sendJson(res, 403, {
    ok: false,
    status: 'rejected',
    reason: 'UNAVAILABLE',
    code: 'SOUL_READONLY',
    action,
    error: '只读模式禁止执行开发者账号写操作',
  });
}

function readJsonBody(req, maxBytes = MAX_JSON_BODY_BYTES) {
  return new Promise((resolve, reject) => {
    if (req && isPlainObject(req._parsedBody)) {
      return resolve(req._parsedBody);
    }
    const chunks = [];
    let total = 0;
    let settled = false;
    req.on('data', (chunk) => {
      if (settled) return;
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk));
      total += buf.length;
      if (total > maxBytes) {
        settled = true;
        const err = new Error('请求体超过大小限制');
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
        if (!isPlainObject(parsed)) {
          const err = new Error('请求体必须是 JSON 对象');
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

function sha256Hex(bufOrText) {
  return crypto.createHash('sha256').update(bufOrText).digest('hex');
}

function sanitizeUserView(user) {
  if (!user || typeof user !== 'object') return null;
  const role = String(user.role || 'applicant').trim().toLowerCase();
  const status = String(user.status || 'active').trim().toLowerCase();
  const canSubmit = status === 'active' && SUBMITTABLE_ROLES.has(role);
  const capabilities = Array.isArray(user.capabilities)
    ? user.capabilities.map((c) => String(c))
    : (canSubmit ? ['submission:create', 'submission:read'] : ['submission:read']);
  return {
    id: String(user.id || ''),
    displayName: String(user.displayName || user.display_name || 'Developer').slice(0, 80),
    githubHandle: user.githubHandle || user.github_handle ? String(user.githubHandle || user.github_handle).slice(0, 64) : null,
    role,
    status,
    canSubmit,
    capabilities,
  };
}

function normalizeRelativeFilePath(rawPath) {
  const s = String(rawPath || '').trim().replace(/\\/g, '/');
  if (!s) return { ok: false, error: '文件路径不能为空' };
  if (s.startsWith('/') || /^[A-Za-z]:\//.test(s)) {
    return { ok: false, error: '禁止提交绝对路径文件' };
  }
  if (s.includes('\0')) {
    return { ok: false, error: '文件路径包含非法空字节' };
  }
  const parts = s.split('/');
  const clean = [];
  for (const seg of parts) {
    if (!seg || seg === '.') continue;
    if (seg === '..') return { ok: false, error: '禁止路径穿越（..）' };
    clean.push(seg);
  }
  if (!clean.length) return { ok: false, error: '文件路径无效' };
  return { ok: true, path: clean.join('/') };
}

function isPrivateOrLoopbackIPv4(a, b) {
  if (a === 0 || a === 10 || a === 127) return true;
  if (a === 169 && b === 254) return true;
  if (a === 172 && b >= 16 && b <= 31) return true;
  if (a === 192 && b === 168) return true;
  if (a === 100 && b >= 64 && b <= 127) return true;
  if (a >= 224) return true;
  return false;
}

function isBlockedArtifactHost(rawHostname) {
  const host = String(rawHostname || '').trim().toLowerCase().replace(/^\[|\]$/g, '').replace(/\.+$/, '');
  if (!host) return true;
  if (host === 'localhost' || host.endsWith('.localhost') || host.endsWith('.local') || host.endsWith('.internal')) {
    return true;
  }
  const ipv4Match = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(host);
  if (ipv4Match) {
    const parts = ipv4Match.slice(1).map((x) => Number(x));
    if (parts.some((n) => n < 0 || n > 255)) return true;
    return isPrivateOrLoopbackIPv4(parts[0], parts[1]);
  }
  if (host.includes(':')) {
    if (
      host === '::1'
      || host === '::'
      || host === '0:0:0:0:0:0:0:1'
      || host === '0:0:0:0:0:0:0:0'
      || /^fe[89ab][0-9a-f]:/i.test(host)
      || /^f[cd][0-9a-f]{2}:/i.test(host)
    ) {
      return true;
    }
    // IPv4-mapped IPv6: ::ffff:127.0.0.1 或 WHATWG URL 规范化后的 ::ffff:7f00:1
    const mappedDec = /^::ffff:(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/i.exec(host);
    if (mappedDec) {
      return isPrivateOrLoopbackIPv4(Number(mappedDec[1]), Number(mappedDec[2]));
    }
    const mappedHex = /^::ffff:([0-9a-f]{1,4}):([0-9a-f]{1,4})$/i.exec(host);
    if (mappedHex) {
      const hi = parseInt(mappedHex[1], 16);
      const a = (hi >> 8) & 0xff;
      const b = hi & 0xff;
      return isPrivateOrLoopbackIPv4(a, b);
    }
  }
  return false;
}

export function validateArtifactDownloadUrl(rawUrl, { allowInsecureTestUrls = false } = {}) {
  const s = String(rawUrl || '').trim();
  if (!s) {
    return { ok: false, status: 400, code: 'INVALID_DOWNLOAD_URL', error: '插件下载地址不能为空' };
  }
  let parsed;
  try {
    parsed = new URL(s);
  } catch {
    return { ok: false, status: 400, code: 'INVALID_DOWNLOAD_URL', error: '插件下载地址格式无效' };
  }
  if (parsed.username || parsed.password) {
    return { ok: false, status: 400, code: 'UNSAFE_DOWNLOAD_URL', error: '插件下载地址禁止内嵌认证凭据' };
  }
  if (allowInsecureTestUrls) {
    if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') {
      return { ok: false, status: 400, code: 'UNSAFE_DOWNLOAD_URL', error: `不支持的下载协议: ${parsed.protocol}` };
    }
    return { ok: true, url: parsed.toString() };
  }
  if (parsed.protocol !== 'https:') {
    return {
      ok: false,
      status: 400,
      code: 'UNSAFE_DOWNLOAD_URL',
      error: `插件产物下载强制要求 https:// 协议，已拒绝: ${parsed.protocol}`,
    };
  }
  if (isBlockedArtifactHost(parsed.hostname)) {
    return {
      ok: false,
      status: 400,
      code: 'UNSAFE_DOWNLOAD_URL',
      error: `禁止向本机回环或内网地址下载插件产物: ${parsed.hostname}`,
    };
  }
  return { ok: true, url: parsed.toString() };
}

function buildDefaultCloudClient({ cloudBaseUrl, fetchImpl, allowInsecureTestUrls = false, maxArtifactBytes = MAX_SUBMISSION_PACKAGE_BYTES }) {
  const base = String(cloudBaseUrl || DEFAULT_CLOUD_BASE_URL).replace(/\/+$/, '');
  const doFetch = typeof fetchImpl === 'function' ? fetchImpl : globalThis.fetch;

  async function requestJson(method, apiPath, { body = null, accessToken = null } = {}) {
    if (typeof doFetch !== 'function') {
      const err = new Error('当前运行环境未提供 fetch 实现');
      err.code = 'OFFLINE';
      throw err;
    }
    const headers = {
      Accept: 'application/json',
      'User-Agent': 'AgentSoul-Core-DevProxy/4.0',
    };
    if (accessToken) headers.Authorization = `Bearer ${accessToken}`;
    let payload;
    if (body !== null && body !== undefined) {
      headers['Content-Type'] = 'application/json; charset=utf-8';
      payload = JSON.stringify(body);
    }
    let res;
    try {
      res = await doFetch(`${base}${apiPath}`, {
        method,
        headers,
        body: payload,
      });
    } catch (e) {
      const err = new Error(String((e && e.message) || e || '网络不可达'));
      err.code = 'OFFLINE';
      throw err;
    }
    let parsed = null;
    try {
      parsed = await res.json();
    } catch {
      parsed = null;
    }
    return { status: res.status, ok: res.ok, data: parsed || {} };
  }

  return {
    async applyDeveloper(payload = {}) {
      const target = payload.password ? '/api/dev/register' : '/api/dev/apply';
      return requestJson('POST', target, { body: payload });
    },
    async loginWithPassword({ identity, email, githubHandle, password }) {
      return requestJson('POST', '/api/dev/login', {
        body: { identity: identity || email || githubHandle || '', password },
      });
    },
    async startEmailActivation({ email, endpointPath = '/api/dev/apply' } = {}) {
      const targetPath = String(endpointPath || '/api/dev/apply').startsWith('/')
        ? String(endpointPath || '/api/dev/apply')
        : '/' + String(endpointPath || 'api/dev/apply');
      return requestJson('POST', targetPath, {
        body: { email, mode: 'activation', source: 'agentsoul-core' },
      });
    },
    async startDeviceAuth({ client = 'webui' } = {}) {
      const res = await requestJson('POST', '/api/auth/device/start', { body: { client } });
      if (res.status === 404) {
        return requestJson('POST', '/api/dev/device-code', { body: { action: 'start', client } });
      }
      return res;
    },
    async pollDeviceAuth({ deviceCode }) {
      const res = await requestJson('POST', '/api/auth/device/poll', { body: { device_code: deviceCode } });
      if (res.status === 404) {
        return requestJson('POST', '/api/dev/device-code', { body: { action: 'poll', device_code: deviceCode } });
      }
      return res;
    },
    async refreshSession({ refreshToken }) {
      return requestJson('POST', '/api/auth/refresh', { body: { refresh_token: refreshToken } });
    },
    async logout({ refreshToken, accessToken }) {
      const res = await requestJson('POST', '/api/dev/logout', {
        body: refreshToken ? { refresh_token: refreshToken } : {},
        accessToken,
      });
      if (res.status === 404) {
        return requestJson('POST', '/api/auth/logout', {
          body: refreshToken ? { refresh_token: refreshToken } : {},
          accessToken,
        });
      }
      return res;
    },
    async getMe({ accessToken }) {
      return requestJson('GET', '/api/dev/me', { accessToken });
    },
    async listWorkshopPlugins({ q = '', category = '', verified = '' } = {}) {
      const params = new URLSearchParams();
      if (q) params.set('q', String(q));
      if (category) params.set('category', String(category));
      if (verified) params.set('verified', String(verified));
      const qs = params.toString() ? `?${params.toString()}` : '';
      const res = await requestJson('GET', `/api/plugins${qs}`);
      if (res.status === 404) {
        return requestJson('GET', `/api/plugins/catalog${qs}`);
      }
      return res;
    },
    async submitWorkshopPlugin({ accessToken, payload }) {
      return requestJson('POST', '/api/plugins/submit', { accessToken, body: payload });
    },
    async downloadPluginArtifact({ downloadUrl, maxBytes = maxArtifactBytes } = {}) {
      const urlCheck = validateArtifactDownloadUrl(downloadUrl, { allowInsecureTestUrls });
      if (!urlCheck.ok) {
        return { ok: false, status: urlCheck.status, code: urlCheck.code, error: urlCheck.error, buffer: null };
      }
      if (typeof doFetch !== 'function') {
        const err = new Error('当前运行环境未提供 fetch 实现');
        err.code = 'OFFLINE';
        throw err;
      }
      const byteCap = Number.isFinite(Number(maxBytes)) && Number(maxBytes) > 0
        ? Math.floor(Number(maxBytes))
        : MAX_SUBMISSION_PACKAGE_BYTES;

      // 严禁向外部下载源附带 X-Soul-Token 或云端 Bearer Authorization；且手动校验每跳重定向目标防 SSRF
      let currentUrl = urlCheck.url;
      let res = null;
      for (let hops = 0; hops < 4; hops++) {
        res = await doFetch(currentUrl, {
          method: 'GET',
          redirect: 'manual',
          headers: { 'User-Agent': 'AgentSoul-Core-Workshop/4.3' },
        });
        if (res.url) {
          const finalUrlCheck = validateArtifactDownloadUrl(res.url, { allowInsecureTestUrls });
          if (!finalUrlCheck.ok) {
            if (res.body && typeof res.body.cancel === 'function') await res.body.cancel().catch(() => {});
            return { ok: false, status: finalUrlCheck.status, code: finalUrlCheck.code, error: finalUrlCheck.error, buffer: null };
          }
        }
        if (res.status >= 300 && res.status < 400) {
          const loc = res.headers && typeof res.headers.get === 'function' ? res.headers.get('location') : null;
          if (!loc) break;
          let nextUrl;
          try {
            nextUrl = new URL(loc, currentUrl).toString();
          } catch {
            return { ok: false, status: 400, code: 'INVALID_DOWNLOAD_URL', error: '插件下载重定向目标无效', buffer: null };
          }
          const nextCheck = validateArtifactDownloadUrl(nextUrl, { allowInsecureTestUrls });
          if (!nextCheck.ok) {
            return { ok: false, status: nextCheck.status, code: nextCheck.code, error: nextCheck.error, buffer: null };
          }
          currentUrl = nextCheck.url;
          continue;
        }
        break;
      }
      if (!res || !res.ok) return { ok: false, status: res ? res.status : 502, buffer: null };

      const clHeader = res.headers && typeof res.headers.get === 'function' ? res.headers.get('content-length') : null;
      if (clHeader !== null && clHeader !== undefined && String(clHeader).trim() !== '') {
        const declared = Number(clHeader);
        if (Number.isFinite(declared) && declared > byteCap) {
          if (res.body && typeof res.body.cancel === 'function') await res.body.cancel().catch(() => {});
          return {
            ok: false,
            status: 413,
            code: 'ARTIFACT_TOO_LARGE',
            error: `插件产物超出最大体积限制（${declared} > ${byteCap} 字节）`,
            buffer: null,
          };
        }
      }

      if (res.body && typeof res.body.getReader === 'function') {
        const reader = res.body.getReader();
        const chunks = [];
        let totalBytes = 0;
        try {
          while (true) {
            const { done, value } = await reader.read();
            if (done) break;
            if (!value) continue;
            const chunk = Buffer.isBuffer(value)
              ? value
              : Buffer.from(value.buffer, value.byteOffset, value.byteLength);
            totalBytes += chunk.length;
            if (totalBytes > byteCap) {
              await reader.cancel().catch(() => {});
              return {
                ok: false,
                status: 413,
                code: 'ARTIFACT_TOO_LARGE',
                error: `插件产物下载流超出最大体积限制（> ${byteCap} 字节）`,
                buffer: null,
              };
            }
            chunks.push(chunk);
          }
        } finally {
          try { reader.releaseLock(); } catch {}
        }
        return { ok: true, status: res.status, buffer: Buffer.concat(chunks, totalBytes) };
      }

      const ab = await res.arrayBuffer();
      const buf = Buffer.from(ab);
      if (buf.length > byteCap) {
        return {
          ok: false,
          status: 413,
          code: 'ARTIFACT_TOO_LARGE',
          error: `插件产物超出最大体积限制（${buf.length} > ${byteCap} 字节）`,
          buffer: null,
        };
      }
      return { ok: true, status: res.status, buffer: buf };
    },
    async createSubmission({ accessToken, payload, idempotencyKey }) {
      return requestJson('POST', '/api/dev/submissions', {
        accessToken,
        body: { ...payload, idempotencyKey },
      });
    },
    async createHubPost({ accessToken, payload }) {
      return requestJson('POST', '/api/hub/posts', { accessToken, body: payload });
    },
    async uploadArtifact({ uploadUrl, contentBuffer, contentType = 'application/octet-stream' }) {
      if (typeof doFetch !== 'function') {
        const err = new Error('当前运行环境未提供 fetch 实现');
        err.code = 'OFFLINE';
        throw err;
      }
      // 严禁向外部 R2 预签名 URL 附带 X-Soul-Token 或云端 Bearer Authorization
      const res = await doFetch(uploadUrl, {
        method: 'PUT',
        headers: {
          'Content-Type': contentType,
        },
        body: contentBuffer,
      });
      return { status: res.status, ok: res.ok };
    },
    async finalizeSubmission({ accessToken, submissionId, packageSha256, idempotencyKey }) {
      return requestJson('POST', `/api/dev/submissions/${encodeURIComponent(submissionId)}/finalize`, {
        accessToken,
        body: { packageSha256, idempotencyKey },
      });
    },
    async listSubmissions({ accessToken }) {
      return requestJson('GET', '/api/dev/submissions', { accessToken });
    },
  };
}

export function createDevAccountService(opts = {}) {
  const nowFn = typeof opts.nowFn === 'function' ? opts.nowFn : () => Date.now();
  const secretStore = opts.secretStore || createMemorySecretStore();
  const cloudBaseUrl = String(opts.cloudBaseUrl || DEFAULT_CLOUD_BASE_URL).replace(/\/+$/, '');
  const cloud = opts.cloudClient || buildDefaultCloudClient({
    cloudBaseUrl,
    fetchImpl: opts.fetchImpl,
    allowInsecureTestUrls: opts.allowInsecureTestUrls === true,
    maxArtifactBytes: opts.maxArtifactBytes || MAX_SUBMISSION_PACKAGE_BYTES,
  });
  const localPrivacyRules = opts.localPrivacyRules || loadLocalPrivacyRules();

  let developerModeEnabled = Boolean(opts.initialDeveloperMode);
  let highestDebugEnabled = false;
  let flowState = DEVICE_FLOW_STATES.IDLE;
  let lastErrorCode = null;
  let lastErrorMessage = null;

  /**
   * 仅存于进程内存的设备码流程状态：
   * deviceCode 绝不序列化给前端，且消费/过期/拒绝/取消时立即置 null。
   */
  let activeFlow = null;
  const retiredFlows = new Map(); // flowId -> { state, consumedAt, deniedAt, expiresAt }
  let refreshInFlight = null;

  const preflightCache = new Map(); // preflightToken -> { manifest, packageSha256, filesNormalized, createdAt, clean }
  const submissionIdempotency = new Map(); // idempotencyKey -> receipt

  function rememberRetiredFlow(flow, finalState) {
    if (!flow || !flow.flowId) return;
    retiredFlows.set(flow.flowId, {
      state: finalState,
      consumedAt: flow.consumedAt || null,
      deniedAt: flow.deniedAt || null,
      expiresAt: flow.expiresAt || 0,
    });
    if (retiredFlows.size > 64) {
      const oldest = retiredFlows.keys().next().value;
      if (oldest) retiredFlows.delete(oldest);
    }
  }

  function clearActiveFlow(finalState = DEVICE_FLOW_STATES.IDLE) {
    if (activeFlow) {
      activeFlow.deviceCode = null;
      rememberRetiredFlow(activeFlow, finalState);
      activeFlow = null;
    }
    flowState = finalState;
  }

  async function readSessionRecord() {
    const raw = await secretStore.get(SESSION_STORE_KEY);
    if (!raw) return null;
    if (typeof raw === 'string') {
      try { return JSON.parse(raw); } catch { return null; }
    }
    return isPlainObject(raw) ? raw : null;
  }

  async function writeSessionRecord(record) {
    await secretStore.set(SESSION_STORE_KEY, JSON.stringify(record));
  }

  async function clearSessionRecord() {
    await secretStore.delete(SESSION_STORE_KEY);
  }

  function publicFlowView() {
    if (!activeFlow) {
      return {
        state: flowState,
        flowId: null,
        userCode: null,
        verificationUri: null,
        verificationUriComplete: null,
        intervalSec: DEFAULT_POLL_INTERVAL_SEC,
        expiresAt: null,
        remainingSec: 0,
        lastErrorCode,
        lastErrorMessage,
      };
    }
    const now = nowFn();
    const remainingSec = Math.max(0, Math.ceil((activeFlow.expiresAt - now) / 1000));
    return {
      state: flowState,
      flowId: activeFlow.flowId,
      userCode: activeFlow.userCode,
      verificationUri: activeFlow.verificationUri,
      verificationUriComplete: activeFlow.verificationUriComplete || null,
      intervalSec: activeFlow.intervalSec,
      expiresAt: activeFlow.expiresAt,
      remainingSec,
      lastErrorCode,
      lastErrorMessage,
    };
  }

  async function ensureFreshAccessToken() {
    const session = await readSessionRecord();
    if (!session || !session.accessToken) {
      return { ok: false, status: 401, code: 'UNAUTHENTICATED', error: '开发者账号尚未登录' };
    }
    if (flowState === DEVICE_FLOW_STATES.REVOKED) {
      return { ok: false, status: 403, code: 'ACCOUNT_REVOKED', error: '开发者会话已被吊销，请重新授权' };
    }
    const now = nowFn();
    const needsRefresh = Number(session.expiresAt) > 0 && (Number(session.expiresAt) - now) <= REFRESH_LEAD_MS;
    if (!needsRefresh) {
      return { ok: true, session };
    }
    if (!session.refreshToken) {
      await clearSessionRecord();
      flowState = DEVICE_FLOW_STATES.IDLE;
      return { ok: false, status: 401, code: 'SESSION_EXPIRED', error: '会话已过期，请重新登录' };
    }

    // 单飞合并：多个并发请求共享同一次 refresh
    if (!refreshInFlight) {
      refreshInFlight = (async () => {
        try {
          const res = await cloud.refreshSession({ refreshToken: session.refreshToken });
          if (res.status === 401 || res.status === 403) {
            const errCode = String((res.data && (res.data.code || res.data.error)) || 'revoked').toLowerCase();
            await clearSessionRecord();
            if (errCode.includes('revok') || errCode.includes('suspend')) {
              flowState = DEVICE_FLOW_STATES.REVOKED;
              lastErrorCode = 'revoked';
              lastErrorMessage = '开发者账号或会话已被吊销';
              return { ok: false, status: 403, code: 'ACCOUNT_REVOKED', error: lastErrorMessage };
            }
            flowState = DEVICE_FLOW_STATES.IDLE;
            return { ok: false, status: 401, code: 'REFRESH_FAILED', error: '会话刷新失败，请重新登录' };
          }
          if (!res.ok || !res.data || !res.data.access_token) {
            return { ok: false, status: 502, code: 'REFRESH_UPSTREAM_ERROR', error: '云端刷新响应异常' };
          }
          const expiresInSec = Math.max(60, Number(res.data.expires_in) || 900);
          const updated = {
            ...session,
            accessToken: String(res.data.access_token),
            refreshToken: res.data.refresh_token ? String(res.data.refresh_token) : session.refreshToken,
            expiresAt: nowFn() + expiresInSec * 1000,
            refreshedAt: nowFn(),
          };
          await writeSessionRecord(updated);
          return { ok: true, session: updated };
        } catch (err) {
          return {
            ok: false,
            status: 503,
            code: 'OFFLINE',
            error: `无法连接云端刷新会话：${String((err && err.message) || err)}`,
          };
        } finally {
          refreshInFlight = null;
        }
      })();
    }
    return refreshInFlight;
  }

  async function startDeviceFlow(body = {}) {
    // 开启新流程前立即废止旧流程，避免迟到 poll 污染状态
    if (activeFlow) {
      clearActiveFlow(DEVICE_FLOW_STATES.IDLE);
    }
    lastErrorCode = null;
    lastErrorMessage = null;

    let res;
    try {
      res = await cloud.startDeviceAuth({ client: body.client === 'native' ? 'native' : 'webui' });
    } catch (err) {
      lastErrorCode = 'offline';
      lastErrorMessage = '无法连接开发者账号服务，请检查网络';
      return { ok: false, status: 503, code: 'OFFLINE', state: flowState, error: lastErrorMessage };
    }

    if (!res.ok || !res.data || !res.data.device_code || !res.data.user_code) {
      lastErrorCode = String((res.data && res.data.error) || 'device_start_failed');
      lastErrorMessage = String((res.data && (res.data.message || res.data.error_description)) || '设备码申请失败');
      return { ok: false, status: res.status || 502, code: lastErrorCode, state: flowState, error: lastErrorMessage };
    }

    const now = nowFn();
    const expiresInSec = Math.max(60, Math.min(3600, Number(res.data.expires_in) || DEFAULT_DEVICE_EXPIRES_SEC));
    const intervalSec = Math.max(2, Math.min(60, Number(res.data.interval) || DEFAULT_POLL_INTERVAL_SEC));
    const flowId = `devflow-${crypto.randomBytes(10).toString('hex')}`;

    activeFlow = {
      flowId,
      deviceCode: String(res.data.device_code),
      userCode: String(res.data.user_code),
      verificationUri: String(res.data.verification_uri || `${cloudBaseUrl}/device`),
      verificationUriComplete: res.data.verification_uri_complete ? String(res.data.verification_uri_complete) : null,
      intervalSec,
      startedAt: now,
      expiresAt: now + expiresInSec * 1000,
      lastPollAt: 0,
      consumedAt: null,
      deniedAt: null,
    };
    flowState = DEVICE_FLOW_STATES.PENDING_USER_CODE;

    return {
      ok: true,
      state: flowState,
      flowId: activeFlow.flowId,
      userCode: activeFlow.userCode,
      verificationUri: activeFlow.verificationUri,
      verificationUriComplete: activeFlow.verificationUriComplete,
      expiresIn: expiresInSec,
      expiresAt: activeFlow.expiresAt,
      interval: activeFlow.intervalSec,
    };
  }

  async function pollDeviceFlow(body = {}) {
    const reqFlowId = String(body.flowId || '').trim();
    if (!reqFlowId) {
      return { ok: false, status: 400, code: 'MISSING_FLOW_ID', error: '缺少 flowId' };
    }

    if (!activeFlow || activeFlow.flowId !== reqFlowId) {
      const retired = retiredFlows.get(reqFlowId);
      if (retired) {
        if (retired.consumedAt) {
          return {
            ok: false,
            status: 409,
            code: 'DEVICE_CODE_CONSUMED',
            state: retired.state,
            error: '该设备码流程已消费完成，禁止重放',
          };
        }
        return {
          ok: false,
          status: 409,
          code: 'FLOW_SUPERSEDED',
          state: retired.state,
          error: `设备码流程已终止（${retired.state}），请重新发起`,
        };
      }
      return {
        ok: false,
        status: 409,
        code: 'FLOW_MISMATCH',
        state: flowState,
        error: 'flowId 与当前活跃设备码流程不匹配',
      };
    }

    if (activeFlow.consumedAt) {
      return {
        ok: false,
        status: 409,
        code: 'DEVICE_CODE_CONSUMED',
        state: DEVICE_FLOW_STATES.AUTHORIZED,
        error: '设备码已消费，禁止重复换取',
      };
    }

    const now = nowFn();
    if (now >= activeFlow.expiresAt) {
      lastErrorCode = 'expired_token';
      lastErrorMessage = '设备码已过期，请重新获取';
      clearActiveFlow(DEVICE_FLOW_STATES.EXPIRED);
      return {
        ok: false,
        status: 410,
        code: 'expired_token',
        state: DEVICE_FLOW_STATES.EXPIRED,
        error: lastErrorMessage,
      };
    }

    // 标记进入 polling 态
    flowState = DEVICE_FLOW_STATES.POLLING;
    activeFlow.lastPollAt = now;

    const currentFlowRef = activeFlow;
    let res;
    try {
      res = await cloud.pollDeviceAuth({ deviceCode: currentFlowRef.deviceCode });
    } catch {
      const remainingSec = Math.max(0, Math.ceil((currentFlowRef.expiresAt - nowFn()) / 1000));
      return {
        ok: false,
        status: 503,
        code: 'offline',
        state: DEVICE_FLOW_STATES.POLLING,
        retryable: true,
        interval: currentFlowRef.intervalSec,
        remainingSec,
        error: '网络中断，保留剩余时间等待重试',
      };
    }

    // 异步响应返回时若用户已取消或已开启新流程，直接丢弃迟到响应
    if (!activeFlow || activeFlow.flowId !== currentFlowRef.flowId) {
      return {
        ok: false,
        status: 409,
        code: 'FLOW_SUPERSEDED',
        state: flowState,
        error: '旧设备码流程已被替代，已丢弃迟到响应',
      };
    }

    const payload = res.data || {};
    const errCode = String(payload.error || payload.code || '').trim().toLowerCase();

    if (!res.ok || errCode) {
      if (errCode === 'authorization_pending') {
        const remainingSec = Math.max(0, Math.ceil((activeFlow.expiresAt - nowFn()) / 1000));
        return {
          ok: true,
          pending: true,
          code: 'authorization_pending',
          state: DEVICE_FLOW_STATES.POLLING,
          flowId: activeFlow.flowId,
          interval: activeFlow.intervalSec,
          remainingSec,
        };
      }
      if (errCode === 'slow_down') {
        activeFlow.intervalSec += SLOW_DOWN_INCREMENT_SEC;
        const remainingSec = Math.max(0, Math.ceil((activeFlow.expiresAt - nowFn()) / 1000));
        return {
          ok: true,
          pending: true,
          code: 'slow_down',
          state: DEVICE_FLOW_STATES.POLLING,
          flowId: activeFlow.flowId,
          interval: activeFlow.intervalSec,
          remainingSec,
          message: '服务繁忙，已自动延长轮询间隔',
        };
      }
      if (errCode === 'access_denied') {
        activeFlow.deniedAt = nowFn();
        lastErrorCode = 'access_denied';
        lastErrorMessage = '设备授权已在浏览器端被拒绝';
        clearActiveFlow(DEVICE_FLOW_STATES.DENIED);
        return {
          ok: false,
          status: 403,
          code: 'access_denied',
          state: DEVICE_FLOW_STATES.DENIED,
          error: lastErrorMessage,
        };
      }
      if (errCode === 'expired_token') {
        lastErrorCode = 'expired_token';
        lastErrorMessage = '设备码已过期，请重新获取';
        clearActiveFlow(DEVICE_FLOW_STATES.EXPIRED);
        return {
          ok: false,
          status: 410,
          code: 'expired_token',
          state: DEVICE_FLOW_STATES.EXPIRED,
          error: lastErrorMessage,
        };
      }
      if (errCode === 'revoked' || errCode === 'suspended' || errCode === 'account_revoked') {
        await clearSessionRecord();
        lastErrorCode = errCode;
        lastErrorMessage = '开发者账号受限或已吊销，已冻结提交能力';
        clearActiveFlow(DEVICE_FLOW_STATES.REVOKED);
        return {
          ok: false,
          status: 403,
          code: errCode,
          state: DEVICE_FLOW_STATES.REVOKED,
          error: lastErrorMessage,
        };
      }
      lastErrorCode = errCode || 'poll_failed';
      lastErrorMessage = String(payload.message || payload.error_description || '设备码轮询终止');
      clearActiveFlow(DEVICE_FLOW_STATES.IDLE);
      return {
        ok: false,
        status: res.status || 400,
        code: lastErrorCode,
        state: DEVICE_FLOW_STATES.IDLE,
        error: lastErrorMessage,
      };
    }

    if (!payload.access_token) {
      return {
        ok: false,
        status: 502,
        code: 'INVALID_TOKEN_RESPONSE',
        state: DEVICE_FLOW_STATES.POLLING,
        error: '云端未返回有效会话凭据',
      };
    }

    // 原子单次消费：立即标记 consumedAt 并销毁内存 deviceCode
    const consumedAt = nowFn();
    activeFlow.consumedAt = consumedAt;
    activeFlow.deviceCode = null;
    const expiresInSec = Math.max(60, Number(payload.expires_in) || 900);
    const accessToken = String(payload.access_token);
    const refreshToken = payload.refresh_token ? String(payload.refresh_token) : null;

    let user = payload.user ? sanitizeUserView(payload.user) : null;
    if (!user) {
      try {
        const meRes = await cloud.getMe({ accessToken });
        if (meRes.ok && meRes.data) {
          user = sanitizeUserView(meRes.data.user || meRes.data);
        }
      } catch {
        // 允许后续 /me 补拉
      }
    }

    if (user && (user.status === 'suspended' || user.status === 'revoked')) {
      await clearSessionRecord();
      lastErrorCode = 'revoked';
      lastErrorMessage = '开发者账号状态受限，已禁止授权';
      clearActiveFlow(DEVICE_FLOW_STATES.REVOKED);
      return {
        ok: false,
        status: 403,
        code: 'revoked',
        state: DEVICE_FLOW_STATES.REVOKED,
        error: lastErrorMessage,
      };
    }

    await writeSessionRecord({
      accessToken,
      refreshToken,
      expiresAt: consumedAt + expiresInSec * 1000,
      authorizedAt: consumedAt,
      user,
    });

    const isApprovedDeveloper = Boolean(user && user.canSubmit);
    if (isApprovedDeveloper) {
      developerModeEnabled = true;
    }

    clearActiveFlow(DEVICE_FLOW_STATES.AUTHORIZED);
    lastErrorCode = null;
    lastErrorMessage = null;

    return {
      ok: true,
      authenticated: true,
      state: DEVICE_FLOW_STATES.AUTHORIZED,
      user,
      developerModeEnabled,
      highestDebugEnabled,
      debugPermission: SUBMITTABLE_ROLES.has(String(user?.role || '').toLowerCase()),
      developerCapabilities: buildDeveloperCapabilities(user, developerModeEnabled),
    };
  }

  function buildDeveloperCapabilities(user, devMode) {
    const approved = Boolean(user && user.canSubmit && devMode);
    return {
      developerMode: Boolean(devMode),
      ghCliPreflight: approved,
      fullDebugEndpoints: approved,
      devFeedSync: approved,
      workshopPublish: approved,
    };
  }

  async function applyForDeveloper(body = {}) {
    const email = String(body.email || body.contactEmail || '').trim().toLowerCase();
    const githubHandle = String(body.githubHandle || body.githubId || body.github_id || '').trim().replace(/^@+/, '');
    const displayName = String(body.displayName || body.nickname || githubHandle).trim().slice(0, 64);
    const bio = String(body.bio || '').trim().slice(0, 400);
    const intendedContributions = String(body.intendedContributions || body.direction || body.directions || '').trim().slice(0, 500);
    const areas = Array.isArray(body.areas) ? body.areas : [];
    const password = typeof body.password === 'string' && body.password ? body.password : undefined;

    if (!email || !githubHandle || intendedContributions.length < 2) {
      return { ok: false, status: 400, code: 'INVALID_APPLICATION', error: '请填写有效的邮箱、GitHub 用户名和贡献说明' };
    }
    if (typeof cloud.applyDeveloper !== 'function') {
      return { ok: false, status: 503, code: 'CLOUD_APPLY_UNAVAILABLE', error: '云端申请接口未配置' };
    }
    try {
      const res = await cloud.applyDeveloper({
        email,
        githubHandle,
        displayName,
        bio,
        intendedContributions,
        areas,
        ...(password ? { password } : {}),
      });
      if (!res.ok) {
        return {
          ok: false,
          status: res.status || 400,
          code: String((res.data && res.data.error) || 'APPLY_FAILED'),
          error: String((res.data && (res.data.message || res.data.error)) || '开发者申请提交失败'),
        };
      }
      return {
        ok: true,
        id: res.data?.id || null,
        status: res.data?.status || 'pending',
        emailNotifyStatus: res.data?.emailNotifyStatus || 'queued_no_provider',
        message: res.data?.message || '申请已提交，等待管理员审批',
      };
    } catch (err) {
      return { ok: false, status: 503, code: 'OFFLINE', error: `无法连接官网提交申请：${String(err?.message || err)}` };
    }
  }

  async function loginWithCredentials(body = {}) {
    const identity = String(body.identity || body.email || body.githubHandle || body.githubId || '').trim();
    const password = String(body.password || '');
    if (!identity || !password) {
      return { ok: false, status: 400, code: 'INVALID_CREDENTIALS', error: '请输入开发者邮箱/GitHub 用户名和密码' };
    }
    if (typeof cloud.loginWithPassword !== 'function') {
      return { ok: false, status: 503, code: 'CLOUD_LOGIN_UNAVAILABLE', error: '云端登录接口未配置' };
    }
    let res;
    try {
      res = await cloud.loginWithPassword({ identity, password });
    } catch (err) {
      return { ok: false, status: 503, code: 'OFFLINE', error: `无法连接开发者登录服务：${String(err?.message || err)}` };
    }
    const payload = res.data || {};
    const accessToken = String(payload.accessToken || payload.access_token || payload.sessionToken || '').trim();
    if (!res.ok || !accessToken) {
      return {
        ok: false,
        status: res.status || 401,
        code: String(payload.code || payload.error || 'LOGIN_FAILED'),
        error: String(payload.message || payload.error || '账号或密码无效，或申请尚未通过管理员审批'),
      };
    }

    let user = payload.user ? sanitizeUserView(payload.user) : null;
    if (!user && typeof cloud.getMe === 'function') {
      try {
        const meRes = await cloud.getMe({ accessToken });
        if (meRes.ok && meRes.data) user = sanitizeUserView(meRes.data.user || meRes.data);
      } catch {}
    }

    if (user && (user.status === 'suspended' || user.status === 'revoked' || user.status === 'disabled')) {
      await clearSessionRecord();
      flowState = DEVICE_FLOW_STATES.REVOKED;
      return { ok: false, status: 403, code: 'ACCOUNT_REVOKED', error: '开发者账号处于停用或吊销状态' };
    }

    const now = nowFn();
    const expiresInSec = Math.max(60, Number(payload.expiresIn || payload.expires_in) || 604800);
    await writeSessionRecord({
      accessToken,
      refreshToken: payload.refreshToken || payload.refresh_token || null,
      expiresAt: now + expiresInSec * 1000,
      authorizedAt: now,
      user,
    });

    const isApprovedDeveloper = Boolean(user && user.canSubmit);
    if (isApprovedDeveloper) {
      developerModeEnabled = true;
    }
    clearActiveFlow(DEVICE_FLOW_STATES.AUTHORIZED);
    lastErrorCode = null;
    lastErrorMessage = null;

    return {
      ok: true,
      authenticated: true,
      state: DEVICE_FLOW_STATES.AUTHORIZED,
      user,
      developerModeEnabled,
      highestDebugEnabled,
      debugPermission: isApprovedDeveloper,
      developerCapabilities: buildDeveloperCapabilities(user, developerModeEnabled),
    };
  }

  async function listWorkshopPlugins(queryParams = {}) {
    if (typeof cloud.listWorkshopPlugins !== 'function') {
      return { ok: false, status: 503, code: 'WORKSHOP_UNAVAILABLE', error: '插件工坊客户端未配置' };
    }
    try {
      const res = await cloud.listWorkshopPlugins(queryParams);
      if (!res.ok) {
        return {
          ok: false,
          status: res.status || 502,
          code: 'WORKSHOP_LIST_FAILED',
          error: String((res.data && res.data.error) || '拉取插件工坊目录失败'),
        };
      }
      const list = Array.isArray(res.data?.plugins)
        ? res.data.plugins
        : (Array.isArray(res.data?.catalog) ? res.data.catalog : []);
      return {
        ok: true,
        count: list.length,
        source: res.data?.source || 'cloud',
        plugins: list,
      };
    } catch (err) {
      return { ok: false, status: 503, code: 'OFFLINE', error: `无法连接插件工坊：${String(err?.message || err)}` };
    }
  }

  async function installWorkshopPlugin(body = {}) {
    const pluginId = String(body.pluginId || body.id || '').trim();
    if (!pluginId) {
      return { ok: false, status: 400, code: 'MISSING_PLUGIN_ID', error: '缺少 pluginId' };
    }
    if (body.confirm !== true && body.confirmation !== true) {
      return { ok: false, status: 400, code: 'CONFIRMATION_REQUIRED', error: '安装社区插件需显式确认 confirm=true' };
    }

    const catalogRes = await listWorkshopPlugins({ q: pluginId });
    if (!catalogRes.ok) return catalogRes;
    const entry = (catalogRes.plugins || []).find(
      (p) => String(p.pluginId || p.id || '').toLowerCase() === pluginId.toLowerCase(),
    );
    if (!entry) {
      return { ok: false, status: 404, code: 'PLUGIN_NOT_FOUND', error: `插件工坊中未找到 ${pluginId}` };
    }
    const expectedSha = String(entry.sha256 || '').trim().toLowerCase();
    if (!entry.installable || !/^[a-f0-9]{64}$/.test(expectedSha)) {
      return {
        ok: false,
        status: 403,
        code: 'PLUGIN_NOT_VERIFIED',
        error: '该插件尚未通过管理员审核或缺少有效的 64 位 SHA-256 校验值，已拒绝安装',
      };
    }
    if (body.expectedSha256 && String(body.expectedSha256).trim().toLowerCase() !== expectedSha) {
      return {
        ok: false,
        status: 422,
        code: 'SHA256_MISMATCH',
        error: '指定的 expectedSha256 与插件工坊审核记录不一致，已阻断安装',
      };
    }

    let artifactBuffer = null;
    const maxArtifactBytes = Number.isFinite(Number(opts.maxArtifactBytes)) && Number(opts.maxArtifactBytes) > 0
      ? Math.floor(Number(opts.maxArtifactBytes))
      : MAX_SUBMISSION_PACKAGE_BYTES;
    if (body.artifactContent !== undefined && body.artifactContent !== null) {
      artifactBuffer = Buffer.isBuffer(body.artifactContent)
        ? body.artifactContent
        : Buffer.from(String(body.artifactContent), 'utf8');
      if (artifactBuffer.length > maxArtifactBytes) {
        return {
          ok: false,
          status: 413,
          code: 'ARTIFACT_TOO_LARGE',
          error: `插件产物超出最大体积限制（${artifactBuffer.length} > ${maxArtifactBytes} 字节）`,
        };
      }
    } else if (entry.downloadUrl && typeof cloud.downloadPluginArtifact === 'function') {
      try {
        const dl = await cloud.downloadPluginArtifact({ downloadUrl: entry.downloadUrl, maxBytes: maxArtifactBytes });
        if (!dl.ok || !dl.buffer) {
          if (dl.code === 'ARTIFACT_TOO_LARGE') {
            return {
              ok: false,
              status: 413,
              code: 'ARTIFACT_TOO_LARGE',
              error: dl.error || '插件产物超出最大体积限制',
            };
          }
          if (dl.code === 'UNSAFE_DOWNLOAD_URL' || dl.code === 'INVALID_DOWNLOAD_URL') {
            return {
              ok: false,
              status: dl.status || 400,
              code: dl.code,
              error: dl.error || '插件下载地址不合法或不安全',
            };
          }
          return { ok: false, status: 502, code: 'PLUGIN_DOWNLOAD_FAILED', error: `下载插件产物失败（HTTP ${dl.status}）` };
        }
        artifactBuffer = dl.buffer;
      } catch (err) {
        return { ok: false, status: 503, code: 'OFFLINE', error: `下载插件产物中断：${String(err?.message || err)}` };
      }
    }

    if (!artifactBuffer) {
      return { ok: false, status: 422, code: 'ARTIFACT_UNAVAILABLE', error: '未能获取可验证的插件产物内容' };
    }

    const actualSha = sha256Hex(artifactBuffer);
    if (actualSha !== expectedSha) {
      return {
        ok: false,
        status: 422,
        code: 'SHA256_MISMATCH',
        expectedSha256: expectedSha,
        actualSha256: actualSha,
        error: '插件产物 SHA-256 校验不匹配，疑似被篡改，已阻断安装',
      };
    }

    let installReceipt = { installed: true, mode: 'verified-dry-run' };
    if (typeof opts.installPlugin === 'function') {
      installReceipt = await opts.installPlugin({
        plugin: entry,
        sha256: actualSha,
        artifactBuffer,
      });
    }

    return {
      ok: true,
      installed: true,
      pluginId: entry.pluginId || entry.id,
      version: entry.version,
      sha256Verified: true,
      sha256: actualSha,
      receipt: installReceipt,
    };
  }

  async function submitWorkshopPlugin(body = {}) {
    if (flowState === DEVICE_FLOW_STATES.REVOKED) {
      return { ok: false, status: 403, code: 'ACCOUNT_REVOKED', error: '账号已被吊销，禁止投稿插件工坊' };
    }
    const ensured = await ensureFreshAccessToken();
    if (!ensured.ok) {
      return { ok: false, status: ensured.status, code: ensured.code, error: ensured.error };
    }
    const user = sanitizeUserView(ensured.session.user);
    if (!user || !user.canSubmit) {
      return { ok: false, status: 403, code: 'DEVELOPER_ROLE_REQUIRED', error: '仅已审批开发者可向插件工坊投稿' };
    }
    if (typeof cloud.submitWorkshopPlugin !== 'function') {
      return { ok: false, status: 503, code: 'WORKSHOP_SUBMIT_UNAVAILABLE', error: '插件工坊投稿接口未配置' };
    }

    let computedSha = String(body.sha256 || '').trim().toLowerCase();
    let manifestObj = isPlainObject(body.manifest) ? body.manifest : null;

    if (Array.isArray(body.files) && body.files.length > 0) {
      const pf = preflightSubmission({
        kind: 'plugin',
        project: String(body.pluginId || body.project || body.name || 'plugin').replace(/[^A-Za-z0-9._-]/g, '-'),
        title: String(body.name || 'Plugin Submission'),
        declaration: {
          originality: 'original',
          license: String(body.license || 'MIT'),
          description: String(body.description || body.summary || ''),
        },
        files: body.files,
      });
      if (!pf.ok) return pf;
      if (!pf.clean) {
        return {
          ok: false,
          status: 422,
          code: 'PRIVACY_SCAN_BLOCKED',
          findings: pf.findings,
          error: '本地隐私/密钥预检未通过，已阻断插件工坊投稿',
        };
      }
      if (!computedSha) computedSha = pf.manifest.packageSha256;
      if (!manifestObj) manifestObj = pf.manifest;
    }

    const payload = {
      pluginId: body.pluginId || body.id,
      name: body.name,
      version: body.version || '1.0.0',
      category: body.category || 'tools',
      repositoryUrl: body.repositoryUrl || body.repoUrl,
      downloadUrl: body.downloadUrl || body.repositoryUrl || body.repoUrl,
      manifestUrl: body.manifestUrl || '',
      manifest: manifestObj,
      description: body.description || body.summary || '',
      installCommand: body.installCommand || '',
      permissions: body.permissions || '',
      sha256: computedSha,
    };

    try {
      const res = await cloud.submitWorkshopPlugin({
        accessToken: ensured.session.accessToken,
        payload,
      });
      if (!res.ok) {
        return {
          ok: false,
          status: res.status || 400,
          code: String((res.data && res.data.error) || 'WORKSHOP_SUBMIT_FAILED'),
          error: String((res.data && (res.data.message || res.data.error)) || '插件工坊投稿失败'),
        };
      }
      return {
        ok: true,
        id: res.data?.id || null,
        pluginId: res.data?.pluginId || payload.pluginId || null,
        status: res.data?.status || 'submitted',
        emailNotifyStatus: res.data?.emailNotifyStatus || 'queued_no_provider',
        sha256: computedSha,
        message: res.data?.message || '已提交至插件工坊管理员审核队列',
      };
    } catch (err) {
      return { ok: false, status: 503, code: 'OFFLINE', error: `无法连接插件工坊提交：${String(err?.message || err)}` };
    }
  }

  function cancelDeviceFlow() {
    clearActiveFlow(DEVICE_FLOW_STATES.IDLE);
    lastErrorCode = null;
    lastErrorMessage = null;
    return { ok: true, state: DEVICE_FLOW_STATES.IDLE };
  }

  async function getStatus() {
    const session = await readSessionRecord();
    const hasSession = Boolean(session && session.accessToken);
    if (hasSession && flowState === DEVICE_FLOW_STATES.IDLE) {
      flowState = DEVICE_FLOW_STATES.AUTHORIZED;
    }
    return {
      ok: true,
      authenticated: hasSession && flowState !== DEVICE_FLOW_STATES.REVOKED,
      state: flowState,
      developerModeEnabled,
      highestDebugEnabled,
      debugPermission: hasSession && SUBMITTABLE_ROLES.has(String(session.user?.role || '').toLowerCase()),
      developerCapabilities: buildDeveloperCapabilities(hasSession ? sanitizeUserView(session.user) : null, developerModeEnabled),
      secretStoreBackend: secretStore.backend || 'injected-vault',
      cloudBaseUrl,
      user: hasSession ? sanitizeUserView(session.user) : null,
      sessionExpiresAt: hasSession ? Number(session.expiresAt) || null : null,
      flow: publicFlowView(),
    };
  }

  async function getMe() {
    const ensured = await ensureFreshAccessToken();
    if (!ensured.ok) {
      return {
        ok: false,
        status: ensured.status,
        code: ensured.code,
        state: flowState,
        authenticated: false,
        developerModeEnabled,
        error: ensured.error,
      };
    }
    try {
      const res = await cloud.getMe({ accessToken: ensured.session.accessToken });
      if (res.status === 401 || res.status === 403) {
        const errCode = String((res.data && (res.data.code || res.data.error)) || 'revoked').toLowerCase();
        await clearSessionRecord();
        if (errCode.includes('revok') || errCode.includes('suspend')) {
          flowState = DEVICE_FLOW_STATES.REVOKED;
          return {
            ok: false,
            status: 403,
            code: 'ACCOUNT_REVOKED',
            state: DEVICE_FLOW_STATES.REVOKED,
            authenticated: false,
            error: '开发者账号已被吊销或停用',
          };
        }
        flowState = DEVICE_FLOW_STATES.IDLE;
        return {
          ok: false,
          status: 401,
          code: 'SESSION_INVALID',
          state: DEVICE_FLOW_STATES.IDLE,
          authenticated: false,
          error: '会话已失效，请重新登录',
        };
      }
      if (res.ok && res.data) {
        const user = sanitizeUserView(res.data.user || res.data);
        if (user && (user.status === 'suspended' || user.status === 'revoked')) {
          await clearSessionRecord();
          flowState = DEVICE_FLOW_STATES.REVOKED;
          return {
            ok: false,
            status: 403,
            code: 'ACCOUNT_REVOKED',
            state: DEVICE_FLOW_STATES.REVOKED,
            authenticated: false,
            user,
            error: '开发者账号处于受限状态，已冻结本地会话',
          };
        }
        await writeSessionRecord({ ...ensured.session, user });
        flowState = DEVICE_FLOW_STATES.AUTHORIZED;
        return {
          ok: true,
          authenticated: true,
          state: DEVICE_FLOW_STATES.AUTHORIZED,
          developerModeEnabled,
          user,
        };
      }
      return {
        ok: true,
        authenticated: true,
        state: flowState,
        developerModeEnabled,
        user: sanitizeUserView(ensured.session.user),
        stale: true,
      };
    } catch {
      return {
        ok: true,
        authenticated: true,
        state: flowState,
        developerModeEnabled,
        user: sanitizeUserView(ensured.session.user),
        offline: true,
      };
    }
  }

  async function postHubMessage(input = {}) {
    const body = String(input.body || '').trim();
    if (!body || body.length > 8192) return { ok: false, status: 400, code: 'INVALID_MESSAGE' };
    const ensured = await ensureFreshAccessToken();
    if (!ensured.ok) return { ok: false, status: ensured.status, code: ensured.code || 'AUTH_REQUIRED' };
    if (!SUBMITTABLE_ROLES.has(String(ensured.session?.user?.role || '').toLowerCase())) {
      return { ok: false, status: 403, code: 'DEVELOPER_PERMISSION_REQUIRED' };
    }
    try {
      const response = await cloud.createHubPost({
        accessToken: ensured.session.accessToken,
        payload: { body, topic: 'general' },
      });
      if (!response.ok) return { ok: false, status: response.status || 503, code: response.data?.code || 'HUB_POST_FAILED' };
      return { ok: true, ...response.data };
    } catch {
      return { ok: false, status: 503, code: 'OFFLINE' };
    }
  }

  async function logout() {
    const session = await readSessionRecord();
    if (session && (session.refreshToken || session.accessToken)) {
      try {
        await cloud.logout({
          refreshToken: session.refreshToken,
          accessToken: session.accessToken,
        });
      } catch {
        // 云端不可达时仍必须彻底清理本地凭据
      }
    }
    await clearSessionRecord();
    clearActiveFlow(DEVICE_FLOW_STATES.IDLE);
    developerModeEnabled = false;
    highestDebugEnabled = false;
    preflightCache.clear();
    lastErrorCode = null;
    lastErrorMessage = null;
    return {
      ok: true,
      authenticated: false,
      developerModeEnabled: false,
      state: DEVICE_FLOW_STATES.IDLE,
    };
  }

  async function setDeveloperMode(enabled) {
    if (typeof enabled !== 'boolean') {
      return { ok: false, status: 400, error: 'enabled 必须是布尔值' };
    }
    const session = await readSessionRecord();
    if (enabled && (!session?.accessToken || !SUBMITTABLE_ROLES.has(String(session.user?.role || '').toLowerCase()))) {
      return { ok: false, status: 403, code: 'DEVELOPER_PERMISSION_REQUIRED', error: '需要已认证的开发者账户才能启用本机开发者模式' };
    }
    developerModeEnabled = enabled;
    if (!enabled) highestDebugEnabled = false;
    return { ok: true, developerModeEnabled, highestDebugEnabled };
  }

  async function setHighestDebugMode(enabled) {
    if (typeof enabled !== 'boolean') return { ok: false, status: 400, error: 'enabled 必须是布尔值' };
    const session = await readSessionRecord();
    if (enabled && (!developerModeEnabled || !session?.accessToken || !SUBMITTABLE_ROLES.has(String(session.user?.role || '').toLowerCase()))) {
      return { ok: false, status: 403, code: 'DEBUG_PERMISSION_REQUIRED', error: '需要开发者登录并启用本机开发者模式' };
    }
    highestDebugEnabled = enabled;
    return { ok: true, highestDebugEnabled };
  }

  async function startEmailActivation(body = {}) {
    const email = String(body.email || '').trim().toLowerCase();
    if (!/^[^\s@]{1,100}@[A-Za-z0-9.-]{1,190}\.[A-Za-z]{2,}$/.test(email)) return { ok: false, status: 400, code: 'INVALID_EMAIL', error: '请输入有效邮箱地址' };
    const portalUrl = `${cloudBaseUrl}/dev`;
    if (typeof opts.startEmailActivation === 'function') {
      try {
        const res = await opts.startEmailActivation({ email, cloudBaseUrl, portalUrl });
        if (res && typeof res === 'object' && res.ok === false) {
          return {
            ok: false,
            status: Number(res.status) || 400,
            code: String(res.code || 'EMAIL_ACTIVATION_FAILED'),
            error: String(res.error || '邮箱激活请求失败'),
            portalUrl: res.portalUrl || portalUrl,
          };
        }
        return {
          ok: true,
          state: (res && res.state) || 'activation_pending',
          message: (res && res.message) || '请通过邮箱中的官网激活链接继续登录',
          portalUrl: (res && res.portalUrl) || portalUrl,
          ...(res && res.requestId ? { requestId: res.requestId } : {}),
        };
      } catch (err) {
        const isOffline = err && (err.code === 'OFFLINE' || /fetch|network|ECONN|ENOTFOUND|ETIMEDOUT/i.test(String(err.message || '')));
        return {
          ok: false,
          status: 503,
          code: isOffline ? 'OFFLINE' : 'EMAIL_ACTIVATION_FAILED',
          error: isOffline ? '无法连接官网，请稍后重试' : String((err && err.message) || '官网邮箱激活请求失败').slice(0, 160),
          portalUrl,
        };
      }
    }
    if (cloud && typeof cloud.startEmailActivation === 'function') {
      try {
        const res = await cloud.startEmailActivation({
          email,
          endpointPath: opts.emailActivationPath || '/api/dev/apply',
        });
        if (res && res.ok) {
          return {
            ok: true,
            state: (res.data && res.data.state) || 'activation_pending',
            message: (res.data && res.data.message) || '已提交官网邮箱激活请求，请查收邮箱中的激活链接继续登录',
            portalUrl: (res.data && res.data.portalUrl) || portalUrl,
            ...(res.data && res.data.requestId ? { requestId: res.data.requestId } : {}),
          };
        }
        const status = Number(res && res.status) || 502;
        const data = (res && res.data) || {};
        return {
          ok: false,
          status: status >= 400 && status < 600 ? status : 502,
          code: String(data.code || (status === 404 ? 'EMAIL_ACTIVATION_ENDPOINT_NOT_FOUND' : 'EMAIL_ACTIVATION_REJECTED')),
          error: String(data.error || data.message || `官网邮箱激活返回 HTTP ${status}，可前往官网开发者页面完成激活`),
          portalUrl,
        };
      } catch (err) {
        return {
          ok: false,
          status: 503,
          code: 'OFFLINE',
          error: '无法连接官网，请稍后重试或直接访问官网开发者页面',
          portalUrl,
        };
      }
    }
    return {
      ok: false,
      status: 503,
      code: 'EMAIL_ACTIVATION_UNAVAILABLE',
      error: '官网邮箱激活服务尚不可用，请直接前往官网开发者页面申请',
      portalUrl,
    };
  }

  function preflightSubmission(body = {}) {
    const kind = String(body.kind || '').trim().toLowerCase();
    if (!SUBMISSION_KIND_SET.has(kind)) {
      return { ok: false, status: 400, code: 'INVALID_KIND', error: `不支持的产物类型: ${kind}` };
    }
    const project = String(body.project || '').trim();
    if (!project || project.length > 80 || !/^[A-Za-z0-9][A-Za-z0-9._-]{0,79}$/.test(project)) {
      return { ok: false, status: 400, code: 'INVALID_PROJECT', error: 'project 名称不合法' };
    }
    const title = String(body.title || '').trim();
    if (!title || title.length > 140) {
      return { ok: false, status: 400, code: 'INVALID_TITLE', error: 'title 不能为空且不超过 140 字符' };
    }
    const decl = isPlainObject(body.declaration) ? body.declaration : {};
    const originality = String(decl.originality || 'original').trim().toLowerCase();
    if (!ALLOWED_ORIGINALITY.has(originality)) {
      return { ok: false, status: 400, code: 'INVALID_ORIGINALITY', error: 'originality 仅支持 original / adapted / third-party' };
    }
    const license = String(decl.license || '').trim();
    if (!license || license.length > 64) {
      return { ok: false, status: 400, code: 'INVALID_LICENSE', error: '缺少许可证声明 license' };
    }
    const description = String(decl.description || '').trim();
    if (!description || description.length > 4000) {
      return { ok: false, status: 400, code: 'INVALID_DESCRIPTION', error: '缺少贡献说明 description（≤4000 字）' };
    }

    const rawFiles = Array.isArray(body.files) ? body.files : [];
    if (!rawFiles.length) {
      return { ok: false, status: 400, code: 'EMPTY_FILES', error: '至少需要包含 1 个产物文件' };
    }
    if (rawFiles.length > MAX_SUBMISSION_FILES) {
      return { ok: false, status: 400, code: 'TOO_MANY_FILES', error: `单包文件数不能超过 ${MAX_SUBMISSION_FILES}` };
    }

    const autoSanitizeCopy = body.autoSanitizeCopy === true;
    const seenPaths = new Set();
    const normalizedEntries = [];
    let totalBytes = 0;

    for (const f of rawFiles) {
      if (!isPlainObject(f)) {
        return { ok: false, status: 400, code: 'INVALID_FILE_ENTRY', error: '文件项必须是对象' };
      }
      if (f.isSymlink === true) {
        return { ok: false, status: 400, code: 'SYMLINK_FORBIDDEN', error: '禁止提交符号链接文件' };
      }
      const norm = normalizeRelativeFilePath(f.path);
      if (!norm.ok) {
        return { ok: false, status: 400, code: 'INVALID_FILE_PATH', error: norm.error };
      }
      if (seenPaths.has(norm.path)) {
        return { ok: false, status: 400, code: 'DUPLICATE_FILE_PATH', error: `重复的文件路径: ${norm.path}` };
      }
      seenPaths.add(norm.path);

      const content = typeof f.content === 'string' ? f.content : '';
      const bytes = Buffer.byteLength(content, 'utf8');
      totalBytes += bytes;
      if (totalBytes > MAX_SUBMISSION_PACKAGE_BYTES) {
        return {
          ok: false,
          status: 413,
          code: 'PACKAGE_TOO_LARGE',
          error: `产物体积超过上限（最大 ${Math.round(MAX_SUBMISSION_PACKAGE_BYTES / (1024 * 1024))} MB）`,
        };
      }
      normalizedEntries.push({ path: norm.path, content });
    }

    normalizedEntries.sort((a, b) => a.path.localeCompare(b.path));

    const findings = [];
    const manifestFiles = [];
    const sanitizedCopies = [];
    let secretCount = 0;
    let pathPrivacyCount = 0;
    let idCount = 0;

    // 也扫描声明字段，防止用户在标题或描述里带入敏感信息
    const declScan = scanAndSanitizeText('CONTRIBUTION.json', `${title}\n${description}`, localPrivacyRules, { autoFix: false });
    for (const h of declScan.secretHits) {
      secretCount += 1;
      findings.push({ file: 'CONTRIBUTION.json', line: h.line, category: 'secret', rule: h.kind, maskedHint: '[REDACTED_SECRET]' });
    }
    for (const h of declScan.privacyHits) {
      pathPrivacyCount += 1;
      findings.push({ file: 'CONTRIBUTION.json', line: h.line, category: 'path', rule: h.kind, maskedHint: '<USER>' });
    }
    for (const h of declScan.unknownIdHits) {
      idCount += 1;
      findings.push({ file: 'CONTRIBUTION.json', line: h.line, category: 'identity', rule: h.kind, maskedHint: '<ID>' });
    }

    let finalTotalBytes = 0;
    for (const entry of normalizedEntries) {
      let workingContent = entry.content;
      let scan = scanAndSanitizeText(entry.path, workingContent, localPrivacyRules, { autoFix: autoSanitizeCopy });
      if (autoSanitizeCopy && scan.changed) {
        workingContent = scan.sanitized;
        scan = scanAndSanitizeText(entry.path, workingContent, localPrivacyRules, { autoFix: false });
      }

      for (const h of scan.secretHits) {
        secretCount += 1;
        findings.push({ file: entry.path, line: h.line, category: 'secret', rule: h.kind, maskedHint: '[REDACTED_SECRET]' });
      }
      for (const h of scan.privacyHits) {
        pathPrivacyCount += 1;
        findings.push({ file: entry.path, line: h.line, category: 'path', rule: h.kind, maskedHint: '<USER>' });
      }
      for (const h of scan.unknownIdHits) {
        idCount += 1;
        findings.push({ file: entry.path, line: h.line, category: 'identity', rule: h.kind, maskedHint: '<ID>' });
      }

      const buf = Buffer.from(workingContent, 'utf8');
      finalTotalBytes += buf.length;
      manifestFiles.push({
        path: entry.path,
        size: buf.length,
        sha256: sha256Hex(buf),
      });
      sanitizedCopies.push({ path: entry.path, content: workingContent });
    }

    const packageDigestSource = manifestFiles.map((m) => `${m.path}:${m.size}:${m.sha256}`).join('\n');
    const packageSha256 = sha256Hex(packageDigestSource);
    const manifest = {
      schemaVersion: 1,
      kind,
      project,
      title,
      declaration: {
        originality,
        license,
        description,
      },
      files: manifestFiles,
      packageSha256,
      scanPolicyVersion: 'v1',
    };

    const clean = findings.length === 0;
    const preflightToken = `pf-${sha256Hex(JSON.stringify(manifest)).slice(0, 32)}`;
    preflightCache.set(preflightToken, {
      manifest,
      packageSha256,
      files: sanitizedCopies,
      clean,
      createdAt: nowFn(),
    });
    if (preflightCache.size > 32) {
      const oldest = preflightCache.keys().next().value;
      if (oldest) preflightCache.delete(oldest);
    }

    return {
      ok: true,
      clean,
      blocked: !clean,
      preflightToken,
      fileCount: manifestFiles.length,
      totalBytes: finalTotalBytes,
      checks: {
        formatAndSize: { passed: true, totalBytes: finalTotalBytes, limitBytes: MAX_SUBMISSION_PACKAGE_BYTES },
        secrets: { passed: secretCount === 0, count: secretCount },
        localPaths: { passed: pathPrivacyCount === 0, count: pathPrivacyCount },
        sensitiveIds: { passed: idCount === 0, count: idCount },
      },
      findings,
      manifest,
    };
  }

  async function submitArtifact(body = {}) {
    if (flowState === DEVICE_FLOW_STATES.REVOKED) {
      return {
        ok: false,
        status: 403,
        code: 'ACCOUNT_REVOKED',
        error: '账号已被吊销或停用，投稿操作已冻结',
      };
    }

    const ensured = await ensureFreshAccessToken();
    if (!ensured.ok) {
      return { ok: false, status: ensured.status, code: ensured.code, error: ensured.error };
    }

    const user = sanitizeUserView(ensured.session.user);
    if (!user || !user.canSubmit) {
      return {
        ok: false,
        status: 403,
        code: 'DEVELOPER_ROLE_REQUIRED',
        error: '当前账号无开发者投稿权限',
      };
    }

    const preflightToken = String(body.preflightToken || '').trim();
    if (!preflightToken || !preflightCache.has(preflightToken)) {
      return {
        ok: false,
        status: 422,
        code: 'PREFLIGHT_REQUIRED',
        error: '请先完成隐私预检并取得有效预检回执',
      };
    }
    const cached = preflightCache.get(preflightToken);
    if (!cached.clean) {
      return {
        ok: false,
        status: 422,
        code: 'PRIVACY_SCAN_BLOCKED',
        error: '隐私预检未通过，已阻断提交；请先脱敏或排除命中文件',
      };
    }
    if (body.expectedPackageSha256 && String(body.expectedPackageSha256) !== cached.packageSha256) {
      return {
        ok: false,
        status: 422,
        code: 'PREFLIGHT_STALE',
        error: '文件内容或声明已在预检后发生变化，请重新运行隐私预检',
      };
    }

    const idempotencyKey = typeof body.idempotencyKey === 'string' && body.idempotencyKey.trim()
      ? body.idempotencyKey.trim().slice(0, 128)
      : `sub-${cached.packageSha256.slice(0, 24)}`;
    if (submissionIdempotency.has(idempotencyKey)) {
      return { ...submissionIdempotency.get(idempotencyKey), idempotent: true };
    }

    let createRes;
    try {
      createRes = await cloud.createSubmission({
        accessToken: ensured.session.accessToken,
        idempotencyKey,
        payload: {
          kind: cached.manifest.kind,
          project: cached.manifest.project,
          title: cached.manifest.title,
          declaration: JSON.stringify(cached.manifest.declaration),
          manifest: cached.manifest,
        },
      });
    } catch (err) {
      return {
        ok: false,
        status: 503,
        code: 'SUBMISSION_CREATE_OFFLINE',
        uploadStage: 'create_failed',
        retryable: true,
        error: `创建投稿失败：${String((err && err.message) || err)}`,
      };
    }

    if (createRes.status === 401 || createRes.status === 403) {
      const errCode = String((createRes.data && (createRes.data.code || createRes.data.error)) || '').toLowerCase();
      if (errCode.includes('revok') || errCode.includes('suspend')) {
        await clearSessionRecord();
        flowState = DEVICE_FLOW_STATES.REVOKED;
      }
      return {
        ok: false,
        status: createRes.status,
        code: errCode || 'SUBMISSION_FORBIDDEN',
        error: String((createRes.data && createRes.data.error) || '云端拒绝提交请求'),
      };
    }
    if (!createRes.ok || !createRes.data || !createRes.data.id) {
      return {
        ok: false,
        status: createRes.status || 502,
        code: 'SUBMISSION_CREATE_FAILED',
        uploadStage: 'create_failed',
        error: String((createRes.data && createRes.data.error) || '云端创建投稿失败'),
      };
    }

    const submissionId = String(createRes.data.id);
    const uploadUrl = createRes.data.uploadUrl || createRes.data.upload_url || null;
    if (uploadUrl) {
      const archivePayload = Buffer.from(JSON.stringify({
        manifest: cached.manifest,
        files: cached.files,
      }), 'utf8');
      try {
        const uploadRes = await cloud.uploadArtifact({
          uploadUrl: String(uploadUrl),
          contentBuffer: archivePayload,
          contentType: 'application/json; charset=utf-8',
        });
        if (!uploadRes.ok) {
          return {
            ok: false,
            status: 502,
            code: 'ARTIFACT_UPLOAD_FAILED',
            submissionId,
            uploadStage: 'upload_failed',
            retryable: true,
            error: `产物包上传失败（HTTP ${uploadRes.status}）`,
          };
        }
      } catch (err) {
        return {
          ok: false,
          status: 503,
          code: 'ARTIFACT_UPLOAD_OFFLINE',
          submissionId,
          uploadStage: 'upload_failed',
          retryable: true,
          error: `产物包上传中断：${String((err && err.message) || err)}`,
        };
      }
    }

    let finalRes;
    try {
      finalRes = await cloud.finalizeSubmission({
        accessToken: ensured.session.accessToken,
        submissionId,
        packageSha256: cached.packageSha256,
        idempotencyKey,
      });
    } catch (err) {
      return {
        ok: false,
        status: 503,
        code: 'SUBMISSION_FINALIZE_OFFLINE',
        submissionId,
        uploadStage: 'finalize_failed',
        retryable: true,
        error: `确认提交失败：${String((err && err.message) || err)}`,
      };
    }

    if (!finalRes.ok) {
      return {
        ok: false,
        status: finalRes.status || 502,
        code: String((finalRes.data && finalRes.data.code) || 'SUBMISSION_FINALIZE_FAILED'),
        submissionId,
        uploadStage: 'finalize_failed',
        error: String((finalRes.data && finalRes.data.error) || '服务端复检或创建 PR 失败'),
      };
    }

    const fData = finalRes.data || {};
    const receipt = {
      ok: true,
      idempotent: false,
      submissionId,
      kind: cached.manifest.kind,
      project: cached.manifest.project,
      title: cached.manifest.title,
      status: String(fData.status || 'received'),
      prUrl: fData.prUrl || fData.pr_url || null,
      uploadStage: 'finalized',
      packageSha256: cached.packageSha256,
      createdAt: Number(fData.createdAt || fData.created_at) || nowFn(),
    };
    submissionIdempotency.set(idempotencyKey, receipt);
    return receipt;
  }

  async function listSubmissions() {
    if (flowState === DEVICE_FLOW_STATES.REVOKED) {
      return {
        ok: false,
        status: 403,
        code: 'ACCOUNT_REVOKED',
        error: '账号状态受限，无法拉取提交历史',
      };
    }
    const ensured = await ensureFreshAccessToken();
    if (!ensured.ok) {
      return { ok: false, status: ensured.status, code: ensured.code, error: ensured.error };
    }
    try {
      const res = await cloud.listSubmissions({ accessToken: ensured.session.accessToken });
      if (!res.ok) {
        return {
          ok: false,
          status: res.status || 502,
          code: 'SUBMISSIONS_LIST_FAILED',
          error: String((res.data && res.data.error) || '获取提交历史失败'),
        };
      }
      const rawList = Array.isArray(res.data && res.data.submissions)
        ? res.data.submissions
        : (Array.isArray(res.data) ? res.data : []);
      const submissions = rawList.map((s) => ({
        id: String(s.id || ''),
        kind: String(s.kind || 'code'),
        project: String(s.project || ''),
        title: String(s.title || ''),
        status: String(s.status || 'received'),
        prUrl: s.prUrl || s.pr_url || null,
        createdAt: Number(s.createdAt || s.created_at) || 0,
      }));
      return { ok: true, count: submissions.length, submissions };
    } catch (err) {
      return {
        ok: false,
        status: 503,
        code: 'OFFLINE',
        error: `无法连接云端查询提交历史：${String((err && err.message) || err)}`,
      };
    }
  }

  return {
    getStatus,
    getMe,
    applyForDeveloper,
    loginWithCredentials,
    postHubMessage,
    startDeviceFlow,
    pollDeviceFlow,
    cancelDeviceFlow,
    logout,
    setDeveloperMode,
    setHighestDebugMode,
    startEmailActivation,
    preflightSubmission,
    submitArtifact,
    listSubmissions,
    listWorkshopPlugins,
    installWorkshopPlugin,
    submitWorkshopPlugin,
  };
}

let defaultService = null;

function resolveService(deps) {
  if (deps && deps.service) return deps.service;
  if (!defaultService) {
    defaultService = createDevAccountService({
      secretStore: deps && deps.secretStore,
      cloudClient: deps && deps.cloudClient,
      cloudBaseUrl: deps && deps.cloudBaseUrl,
      fetchImpl: deps && deps.fetchImpl,
      startEmailActivation: deps && deps.startEmailActivation,
      installPlugin: deps && deps.installPlugin,
      nowFn: deps && deps.nowFn,
    });
  }
  return defaultService;
}

export async function handleDevAccountApi(req, res, urlOrPathname, deps = {}) {
  const url = typeof urlOrPathname === 'string'
    ? new URL((req && req.url) || urlOrPathname, 'http://127.0.0.1')
    : (urlOrPathname || new URL((req && req.url) || '/', 'http://127.0.0.1'));
  const pathname = (url && url.pathname) ? url.pathname.replace(/\/+$/, '') || '/' : '/';
  if (!isDevAccountPath(pathname)) return false;

  const method = String((req && req.method) || 'GET').toUpperCase();
  const isHead = method === 'HEAD';
  const isRead = method === 'GET' || isHead;

  const isLoopback = (deps && typeof deps.isLoopbackReq === 'function')
    ? deps.isLoopbackReq(req)
    : defaultIsLoopbackReq(req);
  if (!isLoopback) {
    sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: '开发者账号代理仅允许本机回环访问' }, isHead);
    return true;
  }

  if (!isRead) {
    if (!checkWriteAuth(req, url, deps)) {
      sendJson(res, 401, { ok: false, code: 'UNAUTHORIZED', error: '缺少有效鉴权 token（X-Soul-Token）' });
      return true;
    }
    if (isReadonlyMode(deps)) {
      sendReadonlyRejection(res, `${method} ${pathname}`);
      return true;
    }
  }

  const svc = resolveService(deps);

  let body = {};
  if (!isRead) {
    try {
      body = await readJsonBody(req);
    } catch (err) {
      sendJson(res, err.statusCode || 400, { ok: false, error: String((err && err.message) || err) });
      return true;
    }
    if (hasDangerousKey(body)) {
      sendJson(res, 400, { ok: false, code: 'FORBIDDEN_KEY', error: '请求体包含非法原型键' });
      return true;
    }
  }

  try {
    if (pathname === '/api/dev-account/status') {
      if (!isRead) { sendJson(res, 405, { ok: false, error: '仅支持 GET' }); return true; }
      const out = await svc.getStatus();
      sendJson(res, 200, out, isHead);
      return true;
    }

    if (pathname === '/api/dev-account/me') {
      if (!isRead) { sendJson(res, 405, { ok: false, error: '仅支持 GET' }); return true; }
      const out = await svc.getMe();
      sendJson(res, out.ok ? 200 : (out.status || 401), out, isHead);
      return true;
    }

    if (pathname === '/api/dev-account/apply') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const out = await svc.applyForDeveloper(body);
      sendJson(res, out.ok ? 201 : (out.status || 400), out);
      return true;
    }

    if (pathname === '/api/dev-account/login') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const out = await svc.loginWithCredentials(body);
      sendJson(res, out.ok ? 200 : (out.status || 401), out);
      return true;
    }

    if (pathname === '/api/dev-account/workshop/plugins') {
      if (!isRead) { sendJson(res, 405, { ok: false, error: '仅支持 GET' }); return true; }
      const out = await svc.listWorkshopPlugins({
        q: url.searchParams.get('q') || '',
        category: url.searchParams.get('category') || '',
        verified: url.searchParams.get('verified') || '',
      });
      sendJson(res, out.ok ? 200 : (out.status || 502), out, isHead);
      return true;
    }

    if (pathname === '/api/dev-account/workshop/install') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const out = await svc.installWorkshopPlugin(body);
      sendJson(res, out.ok ? 200 : (out.status || 400), out);
      return true;
    }

    if (pathname === '/api/dev-account/workshop/submit') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const out = await svc.submitWorkshopPlugin(body);
      sendJson(res, out.ok ? 201 : (out.status || 400), out);
      return true;
    }

    if (pathname === '/api/dev-account/device/start') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const out = await svc.startDeviceFlow(body);
      sendJson(res, out.ok ? 200 : (out.status || 400), out);
      return true;
    }

    if (pathname === '/api/dev-account/email/activate') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const out = await svc.startEmailActivation(body);
      sendJson(res, out.ok ? 200 : (out.status || 400), out);
      return true;
    }

    if (pathname === '/api/dev-account/device/poll') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const out = await svc.pollDeviceFlow(body);
      sendJson(res, out.ok ? 200 : (out.status || 400), out);
      return true;
    }

    if (pathname === '/api/dev-account/device/cancel') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const out = svc.cancelDeviceFlow();
      sendJson(res, 200, out);
      return true;
    }

    if (pathname === '/api/dev-account/logout') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const out = await svc.logout();
      sendJson(res, 200, out);
      return true;
    }

    if (pathname === '/api/dev-account/developer-mode') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const out = await svc.setDeveloperMode(body.enabled);
      sendJson(res, out.ok ? 200 : (out.status || 400), out);
      return true;
    }

    if (pathname === '/api/dev-account/highest-debug-mode') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const out = await svc.setHighestDebugMode(body.enabled);
      sendJson(res, out.ok ? 200 : (out.status || 400), out);
      return true;
    }

    if (pathname === '/api/dev-account/submissions/preflight') {
      if (method !== 'POST') { sendJson(res, 405, { ok: false, error: '仅支持 POST' }); return true; }
      const out = svc.preflightSubmission(body);
      sendJson(res, out.ok ? 200 : (out.status || 400), out);
      return true;
    }

    if (pathname === '/api/dev-account/submissions') {
      if (isRead) {
        const out = await svc.listSubmissions();
        sendJson(res, out.ok ? 200 : (out.status || 401), out, isHead);
        return true;
      }
      if (method === 'POST') {
        const out = await svc.submitArtifact(body);
        sendJson(res, out.ok ? 201 : (out.status || 400), out);
        return true;
      }
      sendJson(res, 405, { ok: false, error: '仅支持 GET / POST' });
      return true;
    }

    sendJson(res, 404, { ok: false, error: `未知开发者账号路由: ${pathname}` });
    return true;
  } catch (err) {
    sendJson(res, 500, {
      ok: false,
      code: 'DEV_ACCOUNT_INTERNAL_ERROR',
      error: String((err && err.message) || err || '内部错误').slice(0, 200),
    });
    return true;
  }
}
