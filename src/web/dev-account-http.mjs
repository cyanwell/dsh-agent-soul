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
]);

export const DEV_ACCOUNT_WRITE_ROUTES = Object.freeze({
  'POST /api/dev-account/device/start': '发起 RFC 8628 设备码授权流程',
  'POST /api/dev-account/device/poll': '轮询设备码授权状态并原子换取会话',
  'POST /api/dev-account/device/cancel': '取消当前设备码授权流程',
  'POST /api/dev-account/email/activate': '请求邮箱发送官网激活链接，不接收密码',
  'POST /api/dev-account/highest-debug-mode': '受开发者权限门控切换最高级调试模式',
  'POST /api/dev-account/logout': '登出开发者账号并清理本地 SecretStore',
  'POST /api/dev-account/developer-mode': '切换本机开发者模式状态',
  'POST /api/dev-account/submissions/preflight': '执行本地隐私预检并生成规范化 Manifest',
  'POST /api/dev-account/submissions': '通过 agentsoul.ink 代理提交产物并创建审核 PR',
});

const DEV_ACCOUNT_PATH_SET = new Set([
  '/api/dev-account/status',
  '/api/dev-account/me',
  '/api/dev-account/device/start',
  '/api/dev-account/device/poll',
  '/api/dev-account/device/cancel',
  '/api/dev-account/email/activate',
  '/api/dev-account/logout',
  '/api/dev-account/developer-mode',
  '/api/dev-account/highest-debug-mode',
  '/api/dev-account/submissions/preflight',
  '/api/dev-account/submissions',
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

function buildDefaultCloudClient({ cloudBaseUrl, fetchImpl }) {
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
    async startEmailActivation({ email, endpointPath = '/api/dev/apply' } = {}) {
      const targetPath = String(endpointPath || '/api/dev/apply').startsWith('/')
        ? String(endpointPath || '/api/dev/apply')
        : '/' + String(endpointPath || 'api/dev/apply');
      return requestJson('POST', targetPath, {
        body: { email, mode: 'activation', source: 'agentsoul-core' },
      });
    },
    async startDeviceAuth({ client = 'webui' } = {}) {
      return requestJson('POST', '/api/auth/device/start', { body: { client } });
    },
    async pollDeviceAuth({ deviceCode }) {
      return requestJson('POST', '/api/auth/device/poll', { body: { device_code: deviceCode } });
    },
    async refreshSession({ refreshToken }) {
      return requestJson('POST', '/api/auth/refresh', { body: { refresh_token: refreshToken } });
    },
    async logout({ refreshToken, accessToken }) {
      return requestJson('POST', '/api/auth/logout', {
        body: refreshToken ? { refresh_token: refreshToken } : {},
        accessToken,
      });
    },
    async getMe({ accessToken }) {
      return requestJson('GET', '/api/dev/me', { accessToken });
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
  const cloud = opts.cloudClient || buildDefaultCloudClient({ cloudBaseUrl, fetchImpl: opts.fetchImpl });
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
    };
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
    highestDebugEnabled = false;
    preflightCache.clear();
    lastErrorCode = null;
    lastErrorMessage = null;
    return {
      ok: true,
      authenticated: false,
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
