// src/presence/http.mjs —— AgentSoul v4 Wave 8 原生 Presence（「灵犀」）规范 HTTP API 与旧 /api/aurabot 只读兼容层
// ============================================================================
// 核心保障：
//   1. P2-01 严格认证与回环守卫：缺少 socket.remoteAddress 一律拒（403），禁止 URL query 携带 token（400），
//      严格 await 异步 auth 且要求显式 === true，严格 Origin(scheme+host+port) 校验；
//   2. P0-04 零凭据与零绝对路径出口：顶层 try/catch 封死异常外泄，所有错误仅返回固定 code 与固定文案；
//      公开事件与 Outbox 视图只含服务端不可逆 ID、类型、时间与状态枚举，无自由文本与客户端 rawPtr；
//   3. P1-02 GET 100% 纯只读零写盘：status / leases / aurabot 绝不修改 leases.json；
//   4. P1-03 / P1-08 / P1-09 Webhook 生产化：总开关与限流在读体前生效、原始 Buffer 验签 + 持久有界防重放、
//      单一体积上限先回 413 再关连接、强制落盘持久事件账（无持久存储返 503，绝不静默 202）；
//   5. P1-07 陪伴评估全服务端派生策略、身份域与时钟；P1-14 诚实 running 判定。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { clampInt } from '../util/clamp-int.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import {
  PRESENCE_BRAND,
  PRESENCE_CONFIG_SCHEMA,
  loadPresenceConfig,
  savePresenceConfig,
  toPublicPresenceConfig,
  migrateLegacyAurabotConfig,
  rollbackPresenceMigration,
  resolvePresenceState,
  scanForSecretLeak,
} from './config.mjs';
import {
  normalizePresenceEnvelope,
  createWebhookVerifier,
  DEFAULT_WEBHOOK_MAX_BODY_BYTES,
  WEBHOOK_SIGNATURE_VERSION,
} from './envelope.mjs';
import { createPersistentPresenceEventStore } from './lease.mjs';
import { ACT_ACTIONS } from '../adapters/outbox.mjs';

export const PRESENCE_READ_ROUTES = Object.freeze([
  'GET /api/presence/status',
  'GET /api/presence/config',
  'GET /api/presence/leases',
  'GET /api/presence/events',
  'GET /api/presence/outbox',
  'GET /api/presence/proposals',
  'GET /api/aurabot',
]);

export const PRESENCE_WRITE_ROUTES = Object.freeze([
  'PUT /api/presence/config',
  'POST /api/presence/migrate',
  'POST /api/presence/leases/acquire',
  'POST /api/presence/leases/renew',
  'POST /api/presence/leases/release',
  'POST /api/presence/webhook/:channelId',
  'POST /api/presence/companion/evaluate',
  'POST /api/presence/proposals/:id/approve',
  'POST /api/presence/outbox/dispatch',
]);

const MAX_JSON_BODY_BYTES = 1024 * 1024;
const MAX_OUTBOX_DISPATCH_BODY_BYTES = 16 * 1024 * 1024;
const WEBHOOK_ROUTE_RE = /^\/api\/presence\/webhook\/([^/]+)$/;
const PROPOSAL_APPROVE_RE = /^\/api\/presence\/proposals\/([^/]+)\/approve$/;
const SAFE_CHANNEL_ID_RE = /^[a-zA-Z0-9._-]{1,64}$/;
const SAFE_PROPOSAL_ID_RE = /^[a-zA-Z0-9._-]{4,64}$/;
const OUTBOX_ALLOWED_ONEBOT_ACTIONS = new Set([...ACT_ACTIONS, 'send_poke']);
const OUTBOX_ALLOWED_MESSAGE_ACTIONS = new Set(['', 'send_message', 'send_group_msg', 'send_private_msg']);
const FORBIDDEN_QUERY_AUTH_KEYS = new Set(['token', 'access_token', 'auth_token', 'soul_token', 'api_key', 'apikey']);
const REJECTED_OUTBOX_FILE = 'outbox-rejected.jsonl';

function persistRejectedOutbox(dataDir, event) {
  if (!dataDir) return false;
  const dir = path.join(dataDir, 'presence');
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  const file = path.join(dir, REJECTED_OUTBOX_FILE);
  fs.appendFileSync(file, JSON.stringify(event) + '\n', { mode: 0o600 });
  try { fs.chmodSync(file, 0o600); } catch {}
  return true;
}

function readRejectedOutbox(dataDir, limit = 50) {
  if (!dataDir) return [];
  const file = path.join(dataDir, 'presence', REJECTED_OUTBOX_FILE);
  try {
    return fs.readFileSync(file, 'utf8').split(/\r?\n/u).filter(Boolean).slice(-limit).reverse()
      .map((line) => JSON.parse(line));
  } catch (err) {
    if (err && err.code === 'ENOENT') return [];
    throw new Error('拒收审计账本损坏');
  }
}

function getHeaderValue(req, name) {
  const headers = (req && req.headers) || {};
  const raw = headers[name.toLowerCase()];
  if (raw == null) return '';
  return String(Array.isArray(raw) ? raw[0] : raw).trim();
}

function parseUrl(req, pathname) {
  try {
    return new URL(req && req.url ? req.url : pathname, 'http://127.0.0.1');
  } catch {
    return new URL(pathname || '/api/presence/status', 'http://127.0.0.1');
  }
}

function hasForbiddenQueryToken(urlObj) {
  if (!urlObj || !urlObj.searchParams) return false;
  for (const key of urlObj.searchParams.keys()) {
    if (FORBIDDEN_QUERY_AUTH_KEYS.has(String(key || '').trim().toLowerCase())) {
      return true;
    }
  }
  return false;
}

function isLoopbackHost(hostname) {
  const h = String(hostname || '').trim().toLowerCase().replace(/^\[|\]$/g, '');
  return h === '127.0.0.1' || h === 'localhost' || h === '::1';
}

function isLoopbackRemoteAddress(addr) {
  // P2-01：缺少 remoteAddress 一律 fail-closed 拒绝，绝不默认放行
  if (!addr || typeof addr !== 'string' || !addr.trim()) return false;
  const a = addr.trim().toLowerCase();
  return a === '127.0.0.1' || a === '::1' || a === '::ffff:127.0.0.1';
}

function effectivePort(urlObj) {
  if (urlObj.port) return String(urlObj.port);
  return urlObj.protocol === 'https:' ? '443' : '80';
}

function parseOriginTuple(raw) {
  try {
    const u = new URL(String(raw || '').trim());
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return null;
    const hostname = u.hostname.toLowerCase().replace(/^\[|\]$/g, '');
    return { protocol: u.protocol.toLowerCase(), hostname, port: effectivePort(u) };
  } catch {
    return null;
  }
}

function isLoopbackRequest(req) {
  const remoteAddr = req && req.socket && req.socket.remoteAddress;
  if (!isLoopbackRemoteAddress(remoteAddr)) return false;

  const hostHeader = getHeaderValue(req, 'host');
  if (hostHeader) {
    const scheme = (req && req.socket && req.socket.encrypted) ? 'https:' : 'http:';
    const parsedHost = parseOriginTuple(`${scheme}//${hostHeader}`);
    if (!parsedHost || !isLoopbackHost(parsedHost.hostname)) return false;
  }
  return true;
}

function isStrictAllowedOrigin(req, allowedOrigins = null) {
  const rawOrigin = getHeaderValue(req, 'origin');
  if (!rawOrigin) return true;
  const originTuple = parseOriginTuple(rawOrigin);
  if (!originTuple || !isLoopbackHost(originTuple.hostname)) return false;

  if (Array.isArray(allowedOrigins) && allowedOrigins.length > 0) {
    return allowedOrigins.some((allowed) => {
      const a = parseOriginTuple(allowed);
      return Boolean(a && a.protocol === originTuple.protocol && a.hostname === originTuple.hostname && a.port === originTuple.port);
    });
  }

  const hostHeader = getHeaderValue(req, 'host');
  if (!hostHeader) return false;
  const scheme = (req && req.socket && req.socket.encrypted) ? 'https:' : 'http:';
  const expected = parseOriginTuple(`${scheme}//${hostHeader}`);
  if (!expected) return false;

  return (
    originTuple.protocol === expected.protocol
    && originTuple.hostname === expected.hostname
    && originTuple.port === expected.port
  );
}

/**
 * P2-01：严格异步鉴权 —— 必须 await 结果并显式等于 true；传入剥离 query 的 URL，禁止 query token。
 */
async function verifyAuth(auth, req, url) {
  if (!auth) return false;
  if (typeof auth === 'object' && typeof auth.ok === 'function') {
    const cleanUrl = new URL(url.pathname, 'http://127.0.0.1');
    const result = await auth.ok(req, cleanUrl);
    return result === true;
  }
  if (typeof auth === 'string' && auth.length > 0) {
    const raw = getHeaderValue(req, 'x-soul-token') || getHeaderValue(req, 'authorization');
    const presented = raw.replace(/^Bearer\s+/i, '').trim();
    const a = Buffer.from(presented, 'utf8');
    const b = Buffer.from(auth, 'utf8');
    if (a.length !== b.length) return false;
    try { return crypto.timingSafeEqual(a, b); } catch { return false; }
  }
  return false;
}

/**
 * P1-09：超限读体不提前销毁 socket（避免客户端拿不到 413）；
 * 一旦超出 maxBytes 立即标记 overflow 并停止缓存，等流结束或直接返回 overflow 让路由先回 413 再安全关连接。
 */
function readRawBodyBounded(req, maxBytes = MAX_JSON_BODY_BYTES) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    let overflow = false;
    let settled = false;

    const finish = (err, val) => {
      if (settled) return;
      settled = true;
      if (err) reject(err);
      else resolve(val);
    };

    req.on('data', (chunk) => {
      if (settled) return;
      total += chunk.length;
      if (total > maxBytes) {
        overflow = true;
        chunks.length = 0;
        // 停止继续接收大负载，但让响应侧先把 413 写回后再关闭连接
        try { req.pause(); } catch {}
        finish(null, { overflow: true, buffer: Buffer.alloc(0) });
        return;
      }
      if (!overflow) chunks.push(chunk);
    });
    req.on('end', () => {
      if (!overflow) finish(null, { overflow: false, buffer: Buffer.concat(chunks) });
    });
    req.on('error', () => {
      const err = new Error('REQUEST_READ_FAILED');
      err.code = 'REQUEST_READ_FAILED';
      err.statusCode = 400;
      finish(err);
    });
  });
}

async function readJsonBody(req, maxBytes = MAX_JSON_BODY_BYTES) {
  const { overflow, buffer } = await readRawBodyBounded(req, maxBytes);
  if (overflow) {
    const err = new Error('请求体超过体积上限');
    err.code = 'BODY_TOO_LARGE';
    err.statusCode = 413;
    throw err;
  }
  if (!buffer.length) return {};
  try {
    const parsed = JSON.parse(buffer.toString('utf8'));
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      const err = new Error('请求体必须为 JSON 对象');
      err.code = 'INVALID_JSON';
      err.statusCode = 400;
      throw err;
    }
    return parsed;
  } catch (e) {
    if (e && e.code === 'INVALID_JSON') throw e;
    const err = new Error('请求体 JSON 解析失败');
    err.code = 'INVALID_JSON';
    err.statusCode = 400;
    throw err;
  }
}

function sendSafeJson(res, statusCode, payload, { closeAfter = false } = {}) {
  const leaks = scanForSecretLeak(payload);
  const safePayload = leaks.length > 0
    ? {
      ok: false,
      code: 'SECRET_LEAK_BLOCKED',
      error: '响应体命中零凭据与零路径出口门禁，已阻断输出',
    }
    : payload;
  const finalStatus = leaks.length > 0 ? 500 : statusCode;
  const body = JSON.stringify(safePayload);
  const headers = {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  };
  if (closeAfter) headers.Connection = 'close';
  res.writeHead(finalStatus, headers);
  res.end(body, () => {
    if (closeAfter && res.socket && typeof res.socket.destroy === 'function') {
      try { res.socket.destroy(); } catch {}
    }
  });
}

export function isPresenceApiPath(pathname) {
  const p = String(pathname || '');
  return (
    p === '/api/presence/status'
    || p === '/api/presence/config'
    || p === '/api/presence/migrate'
    || p === '/api/presence/leases'
    || p === '/api/presence/leases/acquire'
    || p === '/api/presence/leases/renew'
    || p === '/api/presence/leases/release'
    || p === '/api/presence/events'
    || p === '/api/presence/outbox'
    || p === '/api/presence/outbox/dispatch'
    || p === '/api/presence/proposals'
    || p === '/api/presence/companion/evaluate'
    || p === '/api/aurabot'
    || WEBHOOK_ROUTE_RE.test(p)
    || PROPOSAL_APPROVE_RE.test(p)
  );
}

/**
 * 旧 GET /api/aurabot 只读兼容脱敏投影（零密钥、零绝对路径、固定错误文案）。
 */
export function buildLegacyAurabotCompatPayload({
  configExists = false,
  config = null,
  statusInfo = null,
  configError = null,
} = {}) {
  const pub = config ? toPublicPresenceConfig(config) : null;
  const state = (statusInfo && statusInfo.state) || (configExists ? 'offline' : 'unconfigured');
  const unconfigured = state === 'unconfigured';

  return {
    ok: !configError && !unconfigured,
    deprecated: true,
    canonicalPath: '/api/presence/status',
    brand: PRESENCE_BRAND.name,
    state,
    unconfigured,
    configExists: Boolean(configExists),
    config: pub
      ? {
        enabled: pub.enabled,
        dryRun: pub.dryRun,
        setupDone: pub.setupDone,
        ownerName: pub.ownerName,
        ownerLevel: pub.ownerLevel,
        ownerIdsCount: pub.ownerIdsCount,
        botIdsCount: pub.botIdsCount,
      }
      : null,
    configured: {
      onebot: Boolean(pub && pub.channels && pub.channels.qq_onebot && pub.channels.qq_onebot.credentialsConfigured),
      channelsCount: pub ? Object.keys(pub.channels).length : 0,
    },
    migration: pub ? pub.migration : null,
    error: configError ? '规范配置读取或解析失败' : (unconfigured ? '未配置灵犀（Presence）' : null),
  };
}

/**
 * P0-04：公开事件视图只输出服务端生成的不可逆标识、类型、时间与状态枚举；
 * 彻底移除自由文本预览与客户端提交的 rawPtr / 外部标识符。
 */
function projectEventMetadata(ev) {
  return {
    eventId: ev.eventId,
    idempotencyKey: ev.idempotencyKey,
    channelKind: ev.channelKind,
    channelId: ev.channelId,
    eventType: ev.eventType,
    chatType: ev.chatType,
    domain: ev.domain,
    privacyClass: ev.privacyClass,
    adapterVersion: ev.adapterVersion || 'presence-v4.0',
    traceId: ev.traceId || null,
    sourceAt: ev.sourceAt || null,
    timestamp: ev.timestamp,
    receivedAt: ev.receivedAt,
    payloadHash: ev.payloadHash,
    mediaCount: Number.isFinite(Number(ev.mediaCount))
      ? Number(ev.mediaCount)
      : (Array.isArray(ev.mediaRefs) ? ev.mediaRefs.length : 0),
    rejectedMediaCount: Number.isFinite(Number(ev.rejectedMediaCount))
      ? Number(ev.rejectedMediaCount)
      : (Array.isArray(ev.rejectedMediaRefs) ? ev.rejectedMediaRefs.length : 0),
    safety: ev.safety
      ? {
        domain: ev.safety.domain,
        allowHostExecution: Boolean(ev.safety.allowHostExecution),
        echoRecallTrack: Boolean(ev.safety.echoRecallTrack),
        echoRecallRedact: Boolean(ev.safety.echoRecallRedact),
      }
      : null,
  };
}

/**
 * 服务端根据规范配置判定目标是否属于认证主人私聊（P1-07）。
 */
function deriveCompanionSafetyDomain(config, channelId, targetId) {
  if (!config || !targetId) return 'social_isolated';
  const ch = config.channels && config.channels[channelId];
  if (!ch || ch.enabled !== true) return 'social_isolated';
  const kind = ch.kind;
  if (kind === 'webhook') return 'social_isolated';
  const cleanTarget = String(targetId).trim();
  // 群目标或非主人目标一律归 social_isolated
  if (cleanTarget.startsWith('group:')) return 'social_isolated';
  const rawUid = cleanTarget.startsWith('private:') ? cleanTarget.slice('private:'.length) : cleanTarget;
  const scopedOwners = (config.ownerIdsByChannel && Array.isArray(config.ownerIdsByChannel[kind]))
    ? config.ownerIdsByChannel[kind]
    : [];
  if (scopedOwners.includes(rawUid)) {
    return 'owner_private';
  }
  return 'social_isolated';
}

function projectProposalMetadata(prop) {
  if (!prop || typeof prop !== 'object') return null;
  return {
    proposalId: prop.proposalId,
    wakerKey: prop.wakerKey,
    eventId: prop.eventId,
    channelId: prop.channelId,
    channelKind: prop.channelKind,
    domain: prop.domain,
    urgency: prop.urgency,
    recommendedHost: prop.recommendedHost,
    executionEligible: Boolean(prop.executionEligible),
    status: prop.status,
    charter: prop.charter,
    dispatched: Boolean(prop.dispatched),
    originDecisionVerified: Boolean(prop.originDecisionVerified),
    receiptId: prop.receiptId || null,
    createdAt: prop.createdAt || null,
    decidedAt: prop.decidedAt || null,
    dispatchedAt: prop.dispatchedAt || null,
  };
}

export async function handlePresenceApi(
  req,
  res,
  pathname,
  {
    dataDir = null,
    leaseManager = null,
    bridge = null,
    webhookVerifier = null,
    eventStore = null,
    proposalDispatchFn = null,
    channelHealth = null,
    lastError = null,
    auth = null,
    requireAuth = true,
    readonly = undefined,
    allowedOrigins = null,
    now = () => Date.now(),
  } = {},
) {
  const p = String(pathname || '');
  if (!isPresenceApiPath(p)) return false;

  // P0-04：顶层安全兜底，绝不让任何底层异常或绝对路径泄漏到通用 500 响应
  try {
    const method = String((req && req.method) || 'GET').toUpperCase();
    const url = parseUrl(req, p);
    const isReadonly = typeof readonly === 'boolean' ? readonly : readonlyEnabled();
    const webhookMatch = WEBHOOK_ROUTE_RE.exec(p);
    const proposalApproveMatch = PROPOSAL_APPROVE_RE.exec(p);

    // 1. 强制本机 loopback 校验（缺 remoteAddress 同样 fail-closed 拒绝）
    if (!isLoopbackRequest(req)) {
      sendSafeJson(res, 403, {
        ok: false,
        code: 'FORBIDDEN_NON_LOOPBACK',
        error: '灵犀 Presence 接口仅允许本机 loopback 访问',
      });
      return true;
    }

    // 2. 严格 Origin 校验（scheme + host + port）
    if (!isStrictAllowedOrigin(req, allowedOrigins)) {
      sendSafeJson(res, 403, {
        ok: false,
        code: 'FORBIDDEN_ORIGIN',
        error: 'Origin 未通过严格同源校验',
      });
      return true;
    }

    // 3. P2-01：禁止通过 URL query 传递凭据
    if (hasForbiddenQueryToken(url)) {
      sendSafeJson(res, 400, {
        ok: false,
        code: 'QUERY_TOKEN_FORBIDDEN',
        error: '禁止在 URL 查询参数中传递认证凭据，请使用请求头',
      });
      return true;
    }

    // 4. Legacy GET /api/aurabot 只读兼容路由
    if (p === '/api/aurabot') {
      if (method !== 'GET') {
        sendSafeJson(res, 405, {
          ok: false,
          code: 'METHOD_NOT_ALLOWED',
          error: '旧兼容路由 /api/aurabot 仅支持只读 GET',
        });
        return true;
      }
      const authed = auth ? await verifyAuth(auth, req, url) : false;
      if ((requireAuth && !auth) || (auth && !authed)) {
        sendSafeJson(res, 401, { ok: false, code: 'UNAUTHORIZED', error: '认证凭据缺失或无效' });
        return true;
      }
      const loaded = loadPresenceConfig({ dataDir });
      const leases = leaseManager && typeof leaseManager.listLeases === 'function' ? leaseManager.listLeases() : [];
      const leaseHealth = leaseManager && typeof leaseManager.getStoreHealth === 'function' ? leaseManager.getStoreHealth() : { ok: true };
      const liveChannelHealth = typeof channelHealth === 'function' ? channelHealth({ leases, nowMs: now() }) : channelHealth;
      const statusInfo = resolvePresenceState({
        configExists: loaded.exists,
        config: loaded.config,
        configError: loaded.errorCode || (!leaseHealth.ok ? leaseHealth.code : null),
        leases,
        channelHealth: liveChannelHealth,
        lastError,
        nowMs: now(),
      });
      sendSafeJson(res, 200, buildLegacyAurabotCompatPayload({
        configExists: loaded.exists,
        config: loaded.config,
        statusInfo,
        configError: loaded.errorCode,
      }));
      return true;
    }

    // 5. 鉴权与只读门禁
    const isWriteMethod = method !== 'GET' && method !== 'HEAD';
    if (webhookMatch) {
      if (method !== 'POST') {
        sendSafeJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: 'Webhook 入站仅支持 POST' });
        return true;
      }
      if (isReadonly) {
        sendSafeJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: '只读模式下禁止接收 Webhook 写入事件' });
        return true;
      }
      const hasLocalAuth = auth ? await verifyAuth(auth, req, url) : false;
      const hasWebhookSig = Boolean(getHeaderValue(req, 'x-presence-signature'));
      if (requireAuth && !hasLocalAuth && !hasWebhookSig) {
        sendSafeJson(res, 401, { ok: false, code: 'UNAUTHORIZED', error: '认证凭据缺失或无效' });
        return true;
      }
    } else {
      const authed = auth ? await verifyAuth(auth, req, url) : false;
      if ((requireAuth && !auth) || (auth && !authed)) {
        sendSafeJson(res, 401, { ok: false, code: 'UNAUTHORIZED', error: '认证凭据缺失或无效' });
        return true;
      }
      if (isWriteMethod && isReadonly) {
        sendSafeJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: '只读模式下禁止灵犀写操作' });
        return true;
      }
    }

    // 解析持久事件存储（用于 events 查询与 Webhook 强制落盘）
    const persistentStore = (eventStore && eventStore.persistent === true)
      ? eventStore
      : (dataDir ? createPersistentPresenceEventStore({ dataDir, now }) : null);

    // 6. GET /api/presence/status（P1-02 纯只读零写盘 + P1-14 诚实 running 判定）
    if (p === '/api/presence/status') {
      if (method !== 'GET') {
        sendSafeJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET' });
        return true;
      }
      const nowMs = now();
      const loaded = loadPresenceConfig({ dataDir });
      const leases = leaseManager && typeof leaseManager.listLeases === 'function' ? leaseManager.listLeases() : [];
      const leaseHealth = leaseManager && typeof leaseManager.getStoreHealth === 'function' ? leaseManager.getStoreHealth() : { ok: true };
      const liveChannelHealth = typeof channelHealth === 'function' ? channelHealth({ leases, nowMs }) : channelHealth;
      const statusInfo = resolvePresenceState({
        configExists: loaded.exists,
        config: loaded.config,
        configError: loaded.errorCode || (!leaseHealth.ok ? leaseHealth.code : null),
        leases,
        channelHealth: liveChannelHealth,
        lastError,
        nowMs,
      });
      const outboxSummary = bridge && typeof bridge.listOutboxRecords === 'function'
        ? bridge.listOutboxRecords({ limit: 1 })
        : { total: 0, counts: { queued: 0, sent: 0, unconfirmed: 0, failed: 0 } };
      const eventItems = persistentStore
        ? persistentStore.list({ limit: 5 })
        : (eventStore && typeof eventStore.list === 'function' ? eventStore.list({ limit: 5 }) : []);

      sendSafeJson(res, 200, {
        ok: statusInfo.state !== 'error',
        schema: PRESENCE_CONFIG_SCHEMA,
        brand: PRESENCE_BRAND,
        state: statusInfo.state,
        reason: statusInfo.reason,
        configExists: loaded.exists,
        configVersion: loaded.config ? loaded.config.configVersion : null,
        leases: {
          total: leases.length,
          active: leases.filter((l) => l.state === 'active').length,
          stale: leases.filter((l) => l.state === 'stale').length,
          items: leases,
        },
        events: {
          persistent: Boolean(persistentStore),
          recentCount: eventItems.length,
        },
        outbox: {
          total: outboxSummary.total,
          counts: outboxSummary.counts,
        },
        migration: loaded.publicConfig ? loaded.publicConfig.migration : null,
        checkedAt: new Date(nowMs).toISOString(),
      });
      return true;
    }

    // 7. GET / PUT /api/presence/config
    if (p === '/api/presence/config') {
      if (method === 'GET') {
        const loaded = loadPresenceConfig({ dataDir });
        if (loaded.errorCode) {
          sendSafeJson(res, 500, { ok: false, code: loaded.errorCode, error: loaded.error });
          return true;
        }
        sendSafeJson(res, 200, { ok: true, exists: loaded.exists, config: loaded.publicConfig });
        return true;
      }
      if (method === 'PUT') {
        if (!dataDir) {
          sendSafeJson(res, 503, { ok: false, code: 'DATA_DIR_UNAVAILABLE', error: '未配置数据目录' });
          return true;
        }
        let body;
        try { body = await readJsonBody(req); }
        catch (e) {
          const isTooLarge = e && e.code === 'BODY_TOO_LARGE';
          sendSafeJson(res, isTooLarge ? 413 : 400, {
            ok: false,
            code: isTooLarge ? 'BODY_TOO_LARGE' : 'INVALID_JSON',
            error: isTooLarge ? '请求体超过上限' : '请求体 JSON 解析失败',
          }, { closeAfter: isTooLarge });
          return true;
        }

        const saved = savePresenceConfig({
          dataDir,
          patch: body,
          replace: body.replace === true,
          allowSecretStorage: true, // 自动将输入密钥隔离存入 0o600 .secrets 文件，规范 config.json 绝不存明文
          now,
        });
        if (!saved.ok) {
          const codeStatus = saved.code === 'PLAINTEXT_SECRET_FORBIDDEN' || saved.code === 'SECRET_REF_INVALID' || saved.code === 'INVALID_CHANNEL_CONFIG'
            ? 400
            : 500;
          sendSafeJson(res, codeStatus, { ok: false, code: saved.code, error: saved.error });
          return true;
        }
        sendSafeJson(res, 200, { ok: true, config: saved.publicConfig });
        return true;
      }
      sendSafeJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET 或 PUT' });
      return true;
    }

    // 8. POST /api/presence/migrate
    if (p === '/api/presence/migrate') {
      if (method !== 'POST') {
        sendSafeJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
        return true;
      }
      if (!dataDir) {
        sendSafeJson(res, 503, { ok: false, code: 'DATA_DIR_UNAVAILABLE', error: '未配置数据目录' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) {
        const isTooLarge = e && e.code === 'BODY_TOO_LARGE';
        sendSafeJson(res, isTooLarge ? 413 : 400, {
          ok: false,
          code: isTooLarge ? 'BODY_TOO_LARGE' : 'INVALID_JSON',
          error: isTooLarge ? '请求体超过上限' : '请求体 JSON 解析失败',
        }, { closeAfter: isTooLarge });
        return true;
      }

      const action = String(body.action || 'migrate').trim().toLowerCase();
      if (action === 'rollback') {
        const rb = rollbackPresenceMigration({ dataDir, allowRestoreLegacy: body.allowRestoreLegacy !== false, now });
        sendSafeJson(res, rb.ok ? 200 : 400, rb);
        return true;
      }

      const resMig = migrateLegacyAurabotConfig({ dataDir, now });
      sendSafeJson(res, resMig.ok ? 200 : 400, {
        ok: resMig.ok,
        migrated: Boolean(resMig.migrated),
        alreadyExists: Boolean(resMig.alreadyExists),
        reason: resMig.reason || null,
        code: resMig.code || null,
        error: resMig.error || null,
        config: resMig.publicConfig || null,
      });
      return true;
    }

    // 9. GET /api/presence/leases（P1-02 纯只读零写盘）
    if (p === '/api/presence/leases') {
      if (method !== 'GET') {
        sendSafeJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET' });
        return true;
      }
      if (!leaseManager || typeof leaseManager.listLeases !== 'function') {
        sendSafeJson(res, 503, { ok: false, code: 'LEASE_MANAGER_UNAVAILABLE', error: '通道租约管理器未初始化' });
        return true;
      }
      const health = typeof leaseManager.getStoreHealth === 'function' ? leaseManager.getStoreHealth() : { ok: true };
      if (!health.ok) {
        sendSafeJson(res, 503, { ok: false, code: health.code || 'LEASE_STORE_CORRUPT', error: '通道租约账本损坏' });
        return true;
      }
      const items = leaseManager.listLeases();
      sendSafeJson(res, 200, { ok: true, total: items.length, items });
      return true;
    }

    // 10. POST /api/presence/leases/acquire | renew | release
    if (p === '/api/presence/leases/acquire' || p === '/api/presence/leases/renew' || p === '/api/presence/leases/release') {
      if (method !== 'POST') {
        sendSafeJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
        return true;
      }
      if (!leaseManager) {
        sendSafeJson(res, 503, { ok: false, code: 'LEASE_MANAGER_UNAVAILABLE', error: '通道租约管理器未初始化' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) {
        const isTooLarge = e && e.code === 'BODY_TOO_LARGE';
        sendSafeJson(res, isTooLarge ? 413 : 400, {
          ok: false,
          code: isTooLarge ? 'BODY_TOO_LARGE' : 'INVALID_JSON',
          error: isTooLarge ? '请求体超过上限' : '请求体 JSON 解析失败',
        }, { closeAfter: isTooLarge });
        return true;
      }

      let result;
      const leasePayload = { ...body };
      if (p.endsWith('/acquire')) leasePayload.recoverMismatchedHandle = true;
      if (body.transportConnected === undefined && body.transport_connected !== undefined) {
        leasePayload.transportConnected = Boolean(body.transport_connected);
      } else if (body.transportConnected !== undefined) {
        leasePayload.transportConnected = Boolean(body.transportConnected);
      }
      if (p.endsWith('/acquire')) result = leaseManager.acquire(leasePayload);
      else if (p.endsWith('/renew')) result = leaseManager.renew(leasePayload);
      else result = leaseManager.release(leasePayload);

      sendSafeJson(res, result.statusCode || (result.ok ? 200 : 400), result);
      return true;
    }

    // 11. GET /api/presence/events
    if (p === '/api/presence/events') {
      if (method !== 'GET') {
        sendSafeJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET' });
        return true;
      }
      const limit = clampInt(url.searchParams.get('limit'), 50, 1, 200);
      const channelId = String(url.searchParams.get('channelId') || '').trim();
      const domain = String(url.searchParams.get('domain') || '').trim();
      const reader = persistentStore || eventStore;
      const rawItems = reader && typeof reader.list === 'function'
        ? reader.list({ limit, channelId, domain })
        : [];
      sendSafeJson(res, 200, {
        ok: true,
        persistent: Boolean(persistentStore),
        total: rawItems.length,
        items: rawItems.map(projectEventMetadata),
      });
      return true;
    }

    // 12. POST /api/presence/webhook/:channelId（P1-03 + P1-08 + P1-09）
    if (webhookMatch) {
      let channelId;
      try {
        channelId = decodeURIComponent(webhookMatch[1]);
      } catch {
        sendSafeJson(res, 400, { ok: false, code: 'INVALID_CHANNEL_ID', error: 'Webhook 通道标识编码非法' });
        return true;
      }
      if (!SAFE_CHANNEL_ID_RE.test(channelId)) {
        sendSafeJson(res, 400, { ok: false, code: 'INVALID_CHANNEL_ID', error: 'Webhook 通道标识不合法' });
        return true;
      }

      // 读体前前置校验 1：Presence 总开关必须开启
      const loaded = loadPresenceConfig({ dataDir });
      if (loaded.errorCode) {
        sendSafeJson(res, 503, { ok: false, code: loaded.errorCode, error: loaded.error });
        return true;
      }
      if (!loaded.config || loaded.config.enabled !== true) {
        sendSafeJson(res, 403, { ok: false, code: 'PRESENCE_DISABLED', error: '灵犀总开关未开启，拒绝接收 Webhook' });
        return true;
      }

      // 读体前前置校验 2：Webhook 通道必须显式启用
      const channelCfg = loaded.config.channels && loaded.config.channels[channelId]
        ? loaded.config.channels[channelId]
        : null;
      if (!channelCfg || channelCfg.kind !== 'webhook' || channelCfg.enabled !== true) {
        sendSafeJson(res, 403, { ok: false, code: 'WEBHOOK_DISABLED', error: 'Webhook 通道未配置或处于关闭状态' });
        return true;
      }

      // 读体前前置校验 3：必须具备持久化事件存储（绝不静默返回 202）
      if (!persistentStore || typeof persistentStore.ingest !== 'function') {
        sendSafeJson(res, 503, { ok: false, code: 'EVENT_STORE_UNAVAILABLE', error: '持久化事件账不可用，拒绝接收 Webhook' });
        return true;
      }

      const verifier = webhookVerifier || createWebhookVerifier({ dataDir, now });

      // 读体前前置校验 4：执行通道 rateLimitPerMin 限流
      if (typeof verifier.checkRateLimit === 'function') {
        const rl = verifier.checkRateLimit(channelId, channelCfg.rateLimitPerMin);
        if (!rl.ok) {
          sendSafeJson(res, 429, rl);
          return true;
        }
      }

      // 统一单一体积上限：先安全读取，超限先回 413 再关闭连接
      const effectiveCap = Math.min(channelCfg.maxBodyBytes || DEFAULT_WEBHOOK_MAX_BODY_BYTES, MAX_JSON_BODY_BYTES);
      let readRes;
      try {
        readRes = await readRawBodyBounded(req, effectiveCap);
      } catch {
        sendSafeJson(res, 400, { ok: false, code: 'REQUEST_READ_FAILED', error: '请求体读取失败' });
        return true;
      }
      if (readRes.overflow) {
        sendSafeJson(res, 413, { ok: false, code: 'WEBHOOK_BODY_TOO_LARGE', error: 'Webhook 请求体超过通道体积上限' }, { closeAfter: true });
        return true;
      }

      const rawBuf = readRes.buffer;
      const verifyRes = verifier.verify({
        channelId,
        channelConfig: channelCfg,
        rawBody: rawBuf,
        signature: getHeaderValue(req, 'x-presence-signature'),
        timestamp: getHeaderValue(req, 'x-presence-timestamp'),
        nonce: getHeaderValue(req, 'x-presence-nonce'),
        source: getHeaderValue(req, 'x-presence-source'),
        version: getHeaderValue(req, 'x-presence-version') || WEBHOOK_SIGNATURE_VERSION,
        skipRateLimit: true, // 已在读体前扣减
      });
      if (!verifyRes.ok) {
        sendSafeJson(res, verifyRes.statusCode || 401, verifyRes);
        return true;
      }

      let parsed;
      try {
        parsed = rawBuf.length ? JSON.parse(rawBuf.toString('utf8')) : {};
        if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
          sendSafeJson(res, 400, { ok: false, code: 'INVALID_JSON', error: 'Webhook 负载必须为 JSON 对象' });
          return true;
        }
      } catch {
        sendSafeJson(res, 400, { ok: false, code: 'INVALID_JSON', error: 'Webhook 负载 JSON 解析失败' });
        return true;
      }

      let envelope;
      try {
        envelope = normalizePresenceEnvelope(
          {
            ...parsed,
            channelKind: 'webhook',
            channelId,
          },
          {
            ownerIdsByChannel: loaded.config.ownerIdsByChannel,
            channelAuthenticated: true,
            now,
          },
        );
      } catch (e) {
        const code = e && e.code ? String(e.code) : 'INVALID_WEBHOOK_PAYLOAD';
        sendSafeJson(res, 400, { ok: false, code, error: 'Webhook 事件负载字段校验失败' });
        return true;
      }

      // P1-06：先判定是否为紧急唤醒事件；若缺提案桥接，落盘前直接 fail-closed 返回 503（绝不产生无提案孤儿事件）
      const priorityNorm = String(parsed.priority || '').trim().toLowerCase();
      const isUrgentWake = Boolean(
        parsed.urgent === true
        || envelope.urgent === true
        || priorityNorm === 'high'
        || priorityNorm === 'critical'
        || envelope.eventType === 'urgent_wake'
      );
      if (isUrgentWake && (!bridge || typeof bridge.proposeUrgentWake !== 'function')) {
        sendSafeJson(res, 503, {
          ok: false,
          accepted: false,
          persisted: false,
          proposalCreated: false,
          code: 'PROPOSAL_BRIDGE_UNAVAILABLE',
          error: '紧急唤醒事件需要六层协同桥接生成审批提案，当前桥接未初始化',
        });
        return true;
      }

      // 原子写入持久事件账与有界时间窗游标，成功后才返回 202
      const ingestRes = persistentStore.ingest(envelope, { seq: parsed.seq });
      if (!ingestRes.ok) {
        sendSafeJson(res, ingestRes.statusCode || 503, {
          ok: false,
          code: ingestRes.code || 'EVENT_PERSIST_FAILED',
          error: ingestRes.error || '事件持久化入账失败',
        });
        return true;
      }
      if (ingestRes.duplicate) {
        sendSafeJson(res, 409, {
          ok: false,
          duplicate: true,
          code: 'EVENT_DUPLICATE_IGNORED',
          error: '事件幂等键重复，已拦截',
        });
        return true;
      }
      // 镜像给可选内存观察者（如 server.mjs 内存环），不影响权威持久账
      if (eventStore && eventStore !== persistentStore && typeof eventStore.append === 'function') {
        try { eventStore.append(envelope); } catch { /* ignore non-authoritative observer */ }
      }

      // P1-06：若事件标明紧急唤醒，必须成功生成 pending_approval 提案（绝不自动派发，失败绝不返回 202）
      let proposalId = null;
      let proposalStatus = null;
      if (isUrgentWake) {
        let propRes = null;
        try {
          propRes = bridge.proposeUrgentWake({
            envelope,
            urgency: priorityNorm || 'high',
            summary: envelope.content,
            requestedAction: typeof parsed.requestedAction === 'string' ? parsed.requestedAction : '',
          });
        } catch {
          propRes = null;
        }
        if (!(propRes && propRes.ok && propRes.proposal && propRes.proposal.proposalId)) {
          sendSafeJson(res, 503, {
            ok: false,
            accepted: false,
            persisted: true,
            proposalCreated: false,
            code: (propRes && propRes.code) || 'PROPOSAL_CREATION_FAILED',
            error: '紧急唤醒事件已落盘，但审批提案生成失败',
            event: projectEventMetadata(envelope),
          });
          return true;
        }
        proposalId = propRes.proposal.proposalId;
        proposalStatus = propRes.proposal.status;
      }

      const webhookResponse = {
        ok: true,
        accepted: true,
        persisted: true,
        event: projectEventMetadata(envelope),
      };
      if (proposalId) {
        webhookResponse.proposalId = proposalId;
        webhookResponse.proposalStatus = proposalStatus;
      }

      sendSafeJson(res, 202, webhookResponse);
      return true;
    }

    // 13. GET /api/presence/proposals（P1-06：只读返回待审/已处理提案列表）
    if (p === '/api/presence/proposals') {
      if (method !== 'GET') {
        sendSafeJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET' });
        return true;
      }
      if (!bridge || typeof bridge.listProposals !== 'function') {
        sendSafeJson(res, 503, { ok: false, code: 'BRIDGE_UNAVAILABLE', error: '六层协同桥接未初始化' });
        return true;
      }
      const status = String(url.searchParams.get('status') || '').trim();
      const items = bridge.listProposals({ status }).map(projectProposalMetadata).filter(Boolean);
      sendSafeJson(res, 200, { ok: true, total: items.length, items });
      return true;
    }

    // 14. POST /api/presence/proposals/:id/approve（P1-06：Waker + Wave 7 双闸审批派发）
    if (proposalApproveMatch) {
      if (method !== 'POST') {
        sendSafeJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
        return true;
      }
      if (!bridge || typeof bridge.approveAndDispatchProposal !== 'function') {
        sendSafeJson(res, 503, { ok: false, code: 'BRIDGE_UNAVAILABLE', error: '六层协同桥接未初始化' });
        return true;
      }
      let proposalId;
      try {
        proposalId = decodeURIComponent(proposalApproveMatch[1]);
      } catch {
        sendSafeJson(res, 400, { ok: false, code: 'INVALID_PROPOSAL_ID', error: '提案 ID 编码非法' });
        return true;
      }
      if (!SAFE_PROPOSAL_ID_RE.test(proposalId)) {
        sendSafeJson(res, 400, { ok: false, code: 'INVALID_PROPOSAL_ID', error: '提案 ID 格式非法' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) {
        const isTooLarge = e && e.code === 'BODY_TOO_LARGE';
        sendSafeJson(res, isTooLarge ? 413 : 400, {
          ok: false,
          code: isTooLarge ? 'BODY_TOO_LARGE' : 'INVALID_JSON',
          error: isTooLarge ? '请求体超过上限' : '请求体 JSON 解析失败',
        }, { closeAfter: isTooLarge });
        return true;
      }

      const dispatchRes = await bridge.approveAndDispatchProposal({
        proposalId,
        federationDecision: body.federationDecision || null,
        dispatchFn: proposalDispatchFn,
      });
      const outPayload = {
        ok: Boolean(dispatchRes && dispatchRes.ok),
        dispatched: Boolean(dispatchRes && dispatchRes.dispatched),
        code: (dispatchRes && dispatchRes.code) || null,
        error: (dispatchRes && dispatchRes.error) || null,
        receiptId: (dispatchRes && dispatchRes.receiptId) || null,
        proposal: dispatchRes && dispatchRes.proposal ? projectProposalMetadata(dispatchRes.proposal) : null,
      };
      sendSafeJson(res, (dispatchRes && dispatchRes.statusCode) || (outPayload.ok ? 200 : 403), outPayload);
      return true;
    }

    // 15. GET /api/presence/outbox
    if (p === '/api/presence/outbox') {
      if (method !== 'GET') {
        sendSafeJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 GET' });
        return true;
      }
      const limit = clampInt(url.searchParams.get('limit'), 50, 1, 200);
      const state = String(url.searchParams.get('state') || '').trim();
      const includeRejected = url.searchParams.get('includeRejected') === '1';
      const out = bridge && typeof bridge.listOutboxRecords === 'function'
        ? bridge.listOutboxRecords({ limit, state })
        : { total: 0, counts: { queued: 0, sent: 0, unconfirmed: 0, failed: 0 }, items: [] };
      sendSafeJson(res, 200, { ok: true, ...out, ...(includeRejected ? { rejected: readRejectedOutbox(dataDir, limit) } : {}) });
      return true;
    }

    // 16. POST /api/presence/outbox/dispatch（P0-02：唯一 Core Outbox 出站入口，校验通道、动作白名单与有效租约 epoch）
    if (p === '/api/presence/outbox/dispatch') {
      if (method !== 'POST') {
        sendSafeJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
        return true;
      }
      if (!bridge || typeof bridge.dispatchOutbound !== 'function') {
        sendSafeJson(res, 503, { ok: false, code: 'BRIDGE_UNAVAILABLE', error: '六层协同桥接未初始化' });
        return true;
      }
      if (!leaseManager || typeof leaseManager.renew !== 'function') {
        sendSafeJson(res, 503, { ok: false, code: 'LEASE_MANAGER_UNAVAILABLE', error: '通道租约管理器未初始化' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req, MAX_OUTBOX_DISPATCH_BODY_BYTES); }
      catch (e) {
        const isTooLarge = e && e.code === 'BODY_TOO_LARGE';
        sendSafeJson(res, isTooLarge ? 413 : 400, {
          ok: false,
          code: isTooLarge ? 'BODY_TOO_LARGE' : 'INVALID_JSON',
          error: isTooLarge ? '请求体超过上限' : '请求体 JSON 解析失败',
        }, { closeAfter: isTooLarge });
        return true;
      }

      const channelId = String(body.channelId || '').trim();
      if (!SAFE_CHANNEL_ID_RE.test(channelId)) {
        sendSafeJson(res, 400, { ok: false, code: 'INVALID_CHANNEL_ID', error: '出站通道标识不合法' });
        return true;
      }
      const auditReject = (code, statusCode, expected = {}) => {
        const requestId = String(body.requestId || getHeaderValue(req, 'x-request-id') || '').slice(0, 96);
        const current = leaseManager && typeof leaseManager.listLeases === 'function'
          ? leaseManager.listLeases().find((lease) => lease.channelId === channelId) : null;
        const instance = String(current?.instanceId || '').trim();
        persistRejectedOutbox(dataDir, {
          eventId: crypto.randomUUID(), at: new Date(now()).toISOString(), channelId,
          runtime: String(body.runtime || body.source || '').slice(0, 64),
          instanceIdPrefix: body.instanceId ? crypto.createHash('sha256').update(String(body.instanceId)).digest('hex').slice(0, 12) : null,
          leaseEpoch: Number.isSafeInteger(Number(body.leaseEpoch)) ? Number(body.leaseEpoch) : null,
          code, statusCode, requestId,
          ...(code === 'LEASE_OWNERSHIP_MISMATCH' ? {
            expectedEpoch: Number.isSafeInteger(Number(expected.expectedEpoch)) ? Number(expected.expectedEpoch) : null,
            expectedInstancePrefix: instance ? crypto.createHash('sha256').update(instance).digest('hex').slice(0, 12) : null,
          } : {}),
        });
      };

      // 校验规范配置总开关与目标通道已启用
      const loaded = loadPresenceConfig({ dataDir });
      if (loaded.errorCode) {
        sendSafeJson(res, 503, { ok: false, code: loaded.errorCode, error: loaded.error });
        return true;
      }
      if (!loaded.config || loaded.config.enabled !== true) {
        auditReject('PRESENCE_DISABLED', 403);
        sendSafeJson(res, 403, { ok: false, code: 'PRESENCE_DISABLED', error: '灵犀总开关未开启，禁止出站投递' });
        return true;
      }
      const chCfg = loaded.config.channels && loaded.config.channels[channelId];
      if (!chCfg || chCfg.enabled !== true) {
        auditReject('CHANNEL_DISABLED', 403);
        sendSafeJson(res, 403, { ok: false, code: 'CHANNEL_DISABLED', error: '目标出站通道未配置或未启用' });
        return true;
      }

      // 动作白名单严格校验（与 Core Outbox OUTBOX_PORT 唯一真相源对齐，兼容 Rust CoreOutboxEnvelope 省略 kind）
      const action = String(body.action || '').trim();
      if (body.kind !== undefined && body.kind !== null && typeof body.kind !== 'string') {
        auditReject('OUTBOX_KIND_INVALID', 400);
        sendSafeJson(res, 400, { ok: false, code: 'OUTBOX_KIND_INVALID', error: '出站类型 kind 字段不合法' });
        return true;
      }
      const explicitKind = typeof body.kind === 'string' ? body.kind.trim() : '';
      let kind;
      if (explicitKind === 'onebot_action') {
        kind = 'onebot_action';
      } else if (explicitKind === 'message') {
        kind = 'message';
      } else if (explicitKind === '') {
        kind = OUTBOX_ALLOWED_ONEBOT_ACTIONS.has(action) ? 'onebot_action' : 'message';
      } else {
        auditReject('OUTBOX_KIND_INVALID', 400);
        sendSafeJson(res, 400, { ok: false, code: 'OUTBOX_KIND_INVALID', error: '出站类型 kind 不合法' });
        return true;
      }
      if (kind === 'onebot_action') {
        if (!OUTBOX_ALLOWED_ONEBOT_ACTIONS.has(action)) {
          auditReject('OUTBOX_ACTION_NOT_ALLOWED', 403);
          sendSafeJson(res, 403, { ok: false, code: 'OUTBOX_ACTION_NOT_ALLOWED', error: '请求的 OneBot 动作不在 Core Outbox 白名单中' });
          return true;
        }
      } else if (!OUTBOX_ALLOWED_MESSAGE_ACTIONS.has(action)) {
        auditReject('OUTBOX_ACTION_NOT_ALLOWED', 403);
        sendSafeJson(res, 403, { ok: false, code: 'OUTBOX_ACTION_NOT_ALLOWED', error: '消息出站动作不合法' });
        return true;
      }

      // 严格核验调用方持有该通道当前活跃租约、精确 leaseEpoch 与有效 leaseHandle
      const leaseEpoch = Number(body.leaseEpoch);
      const runtime = String(body.runtime || body.source || '').trim();
      const instanceId = String(body.instanceId || '').trim();
      const leaseHandle = String(body.leaseHandle || body.leaseToken || '').trim();
      if (!runtime || !instanceId || !Number.isInteger(leaseEpoch) || leaseEpoch <= 0 || !leaseHandle) {
        auditReject('CHANNEL_LEASE_REQUIRED', 403);
        sendSafeJson(res, 403, {
          ok: false,
          code: 'CHANNEL_LEASE_REQUIRED',
          error: '出站投递必须提供有效的通道租约持有者、leaseEpoch 与租约句柄',
        });
        return true;
      }
      const leaseCheck = typeof leaseManager.verifyActiveLease === 'function'
        ? (() => {
            const fast = leaseManager.verifyActiveLease({
              channelId,
              runtime,
              instanceId,
              leaseEpoch,
              leaseHandle,
            });
            if (fast.ok && fast.needsRenew && typeof leaseManager.renew === 'function') {
              return leaseManager.renew({
                channelId,
                runtime,
                instanceId,
                leaseEpoch,
                leaseHandle,
              });
            }
            return fast;
          })()
        : leaseManager.renew({
            channelId,
            runtime,
            instanceId,
            leaseEpoch,
            leaseHandle,
          });
      if (!leaseCheck.ok) {
        auditReject(leaseCheck.code || 'CHANNEL_LEASE_CONFLICT', leaseCheck.statusCode || 409, {
          expectedEpoch: leaseCheck.expectedEpoch,
        });
        sendSafeJson(res, leaseCheck.statusCode || 409, {
          ok: false,
          code: leaseCheck.code || 'CHANNEL_LEASE_CONFLICT',
          error: leaseCheck.error || '通道租约校验失败，拒绝出站投递',
          ...(leaseCheck.code === 'LEASE_OWNERSHIP_MISMATCH' ? {
            expectedEpoch: leaseCheck.expectedEpoch ?? leaseCheck.activeLease?.leaseEpoch ?? null,
            expectedInstancePrefix: leaseCheck.expectedInstancePrefix || null,
          } : {}),
        });
        return true;
      }

      // 兼容 Rust CoreOutboxEnvelope 的 `payload` 字段：
      // - 消息类（send_group_msg / send_private_msg）：从 payload.message / payload.text 提取 segments / content；
      // - 动作类（send_poke / ACT_ACTIONS）：从 params 或 payload 提取动作参数。
      const bodyPayload = body.payload && typeof body.payload === 'object' && !Array.isArray(body.payload)
        ? body.payload
        : null;
      const resolvedParams = body.params && typeof body.params === 'object' && !Array.isArray(body.params)
        ? body.params
        : bodyPayload;

      let resolvedSegments = Array.isArray(body.segments) ? body.segments : null;
      let resolvedContent = typeof body.content === 'string' ? body.content : '';
      if (!resolvedSegments && bodyPayload) {
        if (Array.isArray(bodyPayload.message)) {
          resolvedSegments = bodyPayload.message;
        } else if (typeof bodyPayload.message === 'string' && !resolvedContent) {
          resolvedContent = bodyPayload.message;
        } else if (typeof bodyPayload.text === 'string' && !resolvedContent) {
          resolvedContent = bodyPayload.text;
        }
      }

      let resolvedChatId = body.chatId;
      if (!resolvedChatId && bodyPayload) {
        if (bodyPayload.group_id != null && String(bodyPayload.group_id).trim() !== '') {
          resolvedChatId = `group:${String(bodyPayload.group_id).trim()}`;
        } else if (bodyPayload.user_id != null && String(bodyPayload.user_id).trim() !== '') {
          resolvedChatId = `private:${String(bodyPayload.user_id).trim()}`;
        }
      }

      // 委托唯一 Core Outbox 投递并返回诚实状态（queued | sent | unconfirmed | failed）
      const outRes = await bridge.dispatchOutbound({
        channelId,
        chatId: resolvedChatId,
        targetId: body.targetId,
        targetType: body.targetType,
        kind,
        segments: resolvedSegments,
        content: resolvedContent,
        action: action || (kind === 'message' ? 'send_message' : ''),
        params: resolvedParams,
        idempotencyKey: typeof body.idempotencyKey === 'string' ? body.idempotencyKey : '',
        timeoutMs: body.timeoutMs,
      });

      const externalMessageId = outRes.externalMessageId
        || (outRes.record && outRes.record.externalMessageId)
        || null;
      const messageId = Number.isSafeInteger(outRes.messageId) ? outRes.messageId : null;
      const statusCode = outRes.state === 'sent'
        ? 200
        : (outRes.state === 'queued' || outRes.state === 'unconfirmed'
          ? 202
          : (outRes.statusCode || 502));
      sendSafeJson(res, statusCode, {
        ok: outRes.state === 'sent' || outRes.state === 'queued',
        commandId: outRes.commandId || null,
        state: outRes.state || 'failed',
        delivered: Boolean(outRes.delivered),
        needsReconcile: Boolean(outRes.needsReconcile),
        externalMessageId,
        messageId,
        code: outRes.code || null,
        error: outRes.error || null,
        record: outRes.record || null,
      });
      return true;
    }

    // 17. POST /api/presence/companion/evaluate（P1-07：策略、身份域、时钟全部由服务端派生！）
    if (p === '/api/presence/companion/evaluate') {
      if (method !== 'POST') {
        sendSafeJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '仅支持 POST' });
        return true;
      }
      if (!bridge || typeof bridge.evaluateCompanionIntent !== 'function') {
        sendSafeJson(res, 503, { ok: false, code: 'BRIDGE_UNAVAILABLE', error: '六层协同桥接未初始化' });
        return true;
      }
      let body;
      try { body = await readJsonBody(req); }
      catch (e) {
        const isTooLarge = e && e.code === 'BODY_TOO_LARGE';
        sendSafeJson(res, isTooLarge ? 413 : 400, {
          ok: false,
          code: isTooLarge ? 'BODY_TOO_LARGE' : 'INVALID_JSON',
          error: isTooLarge ? '请求体超过上限' : '请求体 JSON 解析失败',
        }, { closeAfter: isTooLarge });
        return true;
      }

      const loaded = loadPresenceConfig({ dataDir });
      if (loaded.errorCode) {
        sendSafeJson(res, 503, { ok: false, code: loaded.errorCode, error: loaded.error });
        return true;
      }

      const reqChannelId = typeof body.channelId === 'string' ? body.channelId.trim() : 'default';
      const reqTargetId = typeof body.targetId === 'string' ? body.targetId.trim() : '';
      const serverSafetyDomain = deriveCompanionSafetyDomain(loaded.config, reqChannelId, reqTargetId);

      // 彻底忽略请求体里的 companionConfig / nowMs / safetyDomain / cognitiveState 覆写！
      const evalRes = bridge.evaluateCompanionIntent({
        channelId: reqChannelId,
        targetId: reqTargetId,
        mood: body.mood && typeof body.mood === 'object' ? { value: body.mood.value } : {},
        intentHints: Array.isArray(body.intentHints) ? body.intentHints : [],
        recentInteractionMs: Number.isFinite(Number(body.recentInteractionMs)) ? Number(body.recentInteractionMs) : Infinity,
        serverPolicy: loaded.config ? loaded.config.companion : { enabled: false },
        serverSafetyDomain,
        consumeBudget: body.consumeBudget !== false,
      });
      sendSafeJson(res, 200, evalRes);
      return true;
    }

    return false;
  } catch {
    if (!res.headersSent) {
      sendSafeJson(res, 500, {
        ok: false,
        code: 'PRESENCE_INTERNAL_ERROR',
        error: '灵犀服务内部处理失败',
      });
    } else {
      try { res.end(); } catch {}
    }
    return true;
  }
}
