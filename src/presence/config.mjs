// src/presence/config.mjs —— AgentSoul v4 Wave 8 原生 Presence（「灵犀」）统一配置、无损迁移、受限密钥引用与零凭据 Public DTO
// ============================================================================
// 核心保障：
//   1. 规范配置落盘于 <dataDir>/presence/config.json（schema: agentsoul.presence.config/v1），全程原子写；
//   2. 零明文秘密扩散（P0-07）：规范配置绝不保存明文 token/signingSecret/accessToken/apiKey/password/cookie
//      或带认证信息的端点 URL；所有秘密仅以 secretRef（env:<VAR> 或 0o600 私有 file:<id>）形式引用，
//      通过统一 resolveSecretRef() 读取；
//   3. 一次性无损迁移与事务化回滚（P1-11）：迁移前在 0o700 备份目录写 0o600 原字节备份与 SHA-256 校验，
//      识别 Rust/JS 全部凭据字段（含 accessToken）并剔除明文，配置与迁移状态顺序安全提交；
//      回滚前完整核验备份、校验和与旧原件可恢复性，全部通过后才原子归档并移除规范配置；
//   4. 零凭据与零绝对路径出口（P0-04）：所有错误仅返回固定错误码与固定脱敏文案；
//      toPublicPresenceConfig() 采用严格逐字段结构化白名单投影；
//   5. 诚实 6 态状态机（P1-14）：仅当已启用通道同时具备新鲜活跃租约与真实连接健康信号时才判 running。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

export const PRESENCE_CONFIG_SCHEMA = 'agentsoul.presence.config/v1';
export const PRESENCE_MIGRATION_VERSION = 1;

export const PRESENCE_BRAND = Object.freeze({
  name: '灵犀',
  subtitle: '原生事件与存在感',
  module: 'presence',
  crate: 'agent-soul-presence',
  apiPrefix: '/api/presence',
});

export const PRESENCE_STATES = Object.freeze([
  'unconfigured',
  'offline',
  'disabled',
  'running',
  'stale',
  'error',
]);

export const SOCIAL_ISOLATED_ECHO_TOOLS = Object.freeze([
  'soul_echo_search',
  'soul_echo_graph',
  'soul_echo_open',
  'soul_echo_stats',
]);

export const PRIVATE_DIR_MODE = 0o700;
export const PRIVATE_FILE_MODE = 0o600;

const SAFE_LABEL_RE = /^[a-zA-Z0-9\u4e00-\u9fa5 ._-]{1,32}$/;
const SAFE_SOURCE_RE = /^[a-zA-Z0-9._:@/-]{1,64}$/;
const SAFE_SECRET_ID_RE = /^[a-zA-Z0-9._-]{1,64}$/;
const SAFE_ENV_NAME_RE = /^[A-Z][A-Z0-9_]{2,63}$/;

const SENSITIVE_KEY_RE = /(?:^|[_-])(?:token|apikey|api_key|secret|cookie|authorization|password|passwd|private_key|privatekey|credential|cred|httptoken|wstoken|accesstoken|access_token|authtoken|clientsecret|signingsecret|signing_secret)(?:$|[_-])/i;
const SENSITIVE_SUBSTR_KEY_RE = /(?:token|apikey|api_key|secret|cookie|authorization|password|passwd|privatekey|private_key|credentialpath|credential_path|accesstoken|access_token)/i;
const SENSITIVE_VALUE_RE = /(?:\bsk-[A-Za-z0-9_-]{16,}|\bsk-ant-[A-Za-z0-9_-]{16,}|\bgh[pousr]_[A-Za-z0-9]{20,}|\bAKIA[0-9A-Z]{16}|\bBearer\s+[A-Za-z0-9._-]{8,}|-----BEGIN [A-Z ]*PRIVATE KEY-----)/i;
const ABS_PATH_RE = /(?:[A-Za-z]:\\[^\s"'`]+|\/(?:Users|home|etc|var|opt|tmp|root|proc|sys)\/[^\s"'`]+)/i;

const KNOWN_LEGACY_KEYS = new Set([
  'enabled',
  'dryRun',
  'setupDone',
  'botQQ',
  'botQq',
  'ownerQQ',
  'ownerQq',
  'ownerName',
  'ownerLevel',
  'gateway',
  'onebot',
  'snowluma',
  'imageGen',
  'companion',
  'groupPolicy',
  'group_policy',
  'groups',
  'longTasks',
  'workspaceDir',
  'webhook',
  'channels',
]);

function sha256Buffer(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function safeTimestampTag(nowMs = Date.now()) {
  return new Date(nowMs).toISOString().replace(/[:.]/g, '-');
}

function isPlainObject(v) {
  return Boolean(v && typeof v === 'object' && !Array.isArray(v));
}

function toStringArray(input) {
  if (!Array.isArray(input)) return [];
  const seen = new Set();
  const out = [];
  for (const item of input) {
    const s = String(item == null ? '' : item).trim();
    if (s && !seen.has(s)) {
      seen.add(s);
      out.push(s);
    }
  }
  return out;
}

function toSafeSourceArray(input) {
  if (!Array.isArray(input)) return [];
  const seen = new Set();
  const out = [];
  for (const item of input) {
    const s = String(item == null ? '' : item).trim();
    if (s && SAFE_SOURCE_RE.test(s) && !seen.has(s)) {
      seen.add(s);
      out.push(s);
    }
  }
  return out;
}

function toSafeLabel(raw, fallback = 'channel') {
  const s = String(raw == null ? '' : raw).trim().slice(0, 32);
  if (s && SAFE_LABEL_RE.test(s) && !SENSITIVE_VALUE_RE.test(s) && !ABS_PATH_RE.test(s)) {
    return s;
  }
  return fallback;
}

function toBoundedInt(v, fallback, min, max) {
  const n = Number(v);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, Math.floor(n)));
}

function ensurePrivateDir(dirPath) {
  fs.mkdirSync(dirPath, { recursive: true, mode: PRIVATE_DIR_MODE });
  try {
    fs.chmodSync(dirPath, PRIVATE_DIR_MODE);
  } catch { /* Windows ACL 场景下静默容忍 POSIX chmod */ }
}

const WINDOWS_TRANSIENT_FS_CODES = new Set(['EPERM', 'EBUSY', 'EACCES']);

function shortSleepSync(ms) {
  try {
    const sab = new SharedArrayBuffer(4);
    const ia = new Int32Array(sab);
    Atomics.wait(ia, 0, 0, ms);
  } catch { /* ignore */ }
}

export function atomicWriteFile(filePath, content, { mode = PRIVATE_FILE_MODE, durable = true, renameRetries = 4 } = {}) {
  const dir = path.dirname(filePath);
  ensurePrivateDir(dir);
  const tmp = `${filePath}.tmp-${process.pid}-${crypto.randomBytes(4).toString('hex')}`;
  const buf = Buffer.isBuffer(content) ? content : Buffer.from(String(content), 'utf8');
  let fd = null;
  try {
    fd = fs.openSync(tmp, 'w', mode);
    fs.writeFileSync(fd, buf);
    if (durable !== false) {
      try {
        fs.fsyncSync(fd);
      } catch { /* ignore on virtual/in-memory filesystems without fsync */ }
    }
  } catch (err) {
    if (fd !== null) {
      try { fs.closeSync(fd); } catch {}
      fd = null;
    }
    try { fs.unlinkSync(tmp); } catch {}
    throw err;
  } finally {
    if (fd !== null) {
      try { fs.closeSync(fd); } catch {}
    }
  }
  try {
    fs.chmodSync(tmp, mode);
  } catch { /* ignore on platforms without POSIX mode bits */ }
  const maxAttempts = Math.max(1, Math.min(8, Math.floor(Number(renameRetries) || 1)));
  let lastErr = null;
  for (let attempt = 0; attempt < maxAttempts; attempt++) {
    try {
      fs.renameSync(tmp, filePath);
      lastErr = null;
      break;
    } catch (err) {
      lastErr = err;
      const code = String((err && err.code) || '').toUpperCase();
      if (attempt + 1 < maxAttempts && WINDOWS_TRANSIENT_FS_CODES.has(code)) {
        shortSleepSync(4 * (attempt + 1));
        continue;
      }
      break;
    }
  }
  if (lastErr) {
    try { fs.unlinkSync(tmp); } catch {}
    throw lastErr;
  }
}

export function atomicWriteJson(filePath, data, { mode = PRIVATE_FILE_MODE, durable = true } = {}) {
  atomicWriteFile(filePath, JSON.stringify(data, null, 2) + '\n', { mode, durable });
}

export function presenceDirOf(dataDir) {
  if (!dataDir || typeof dataDir !== 'string' || !dataDir.trim()) {
    throw new Error('DATA_DIR_REQUIRED');
  }
  return path.join(path.resolve(dataDir), 'presence');
}

export function presenceConfigPathOf(dataDir) {
  return path.join(presenceDirOf(dataDir), 'config.json');
}

export function presenceMigrationStatePathOf(dataDir) {
  return path.join(presenceDirOf(dataDir), 'migration-state.json');
}

export function presenceBackupsDirOf(dataDir) {
  return path.join(presenceDirOf(dataDir), 'backups');
}

export function presenceSecretsDirOf(dataDir) {
  return path.join(presenceDirOf(dataDir), '.secrets');
}

// ═══════════════════════════════════════════════════════════════════════════
// 一 · 受限密钥引用管理（P0-07：规范配置绝不存明文秘密）
// ═══════════════════════════════════════════════════════════════════════════

export function isValidSecretRef(ref) {
  const s = String(ref == null ? '' : ref).trim();
  if (!s) return false;
  if (s.startsWith('env:')) {
    return SAFE_ENV_NAME_RE.test(s.slice(4));
  }
  if (s.startsWith('file:')) {
    return SAFE_SECRET_ID_RE.test(s.slice(5));
  }
  if (s.startsWith('legacy:')) {
    return /^[a-zA-Z0-9:._-]{3,80}$/.test(s);
  }
  return false;
}

export function storePresenceSecret({ dataDir, secretId, secretValue } = {}) {
  if (!dataDir || typeof dataDir !== 'string' || !dataDir.trim()) {
    return { ok: false, code: 'DATA_DIR_REQUIRED', error: '未配置数据目录，无法保存受限密钥' };
  }
  const id = String(secretId || '').trim();
  if (!SAFE_SECRET_ID_RE.test(id)) {
    return { ok: false, code: 'INVALID_SECRET_ID', error: '密钥标识不合法' };
  }
  const val = String(secretValue == null ? '' : secretValue).trim();
  if (!val || val.length > 4096) {
    return { ok: false, code: 'INVALID_SECRET_VALUE', error: '密钥内容为空或超出上限' };
  }
  try {
    const dir = presenceSecretsDirOf(dataDir);
    ensurePrivateDir(dir);
    const target = path.join(dir, `${id}.key`);
    atomicWriteFile(target, val, { mode: PRIVATE_FILE_MODE });
    return { ok: true, secretRef: `file:${id}` };
  } catch {
    return { ok: false, code: 'SECRET_WRITE_FAILED', error: '受限密钥保存失败' };
  }
}

/**
 * 统一受控密钥引用解析器：
 *   - env:<ENV_NAME> -> 从环境变量读取
 *   - file:<id>      -> 从 <dataDir>/presence/.secrets/<id>.key (0o600) 读取
 * 拒绝任何明文直传或越界路径。
 */
export function resolveSecretRef({ secretRef, dataDir = null, env = process.env } = {}) {
  const ref = String(secretRef == null ? '' : secretRef).trim();
  if (!ref) {
    return { ok: false, code: 'SECRET_REF_MISSING', error: '缺少密钥引用' };
  }
  if (ref.startsWith('env:')) {
    const envName = ref.slice(4);
    if (!SAFE_ENV_NAME_RE.test(envName)) {
      return { ok: false, code: 'SECRET_REF_INVALID', error: '环境变量引用名不合法' };
    }
    const raw = env && typeof env === 'object' ? env[envName] : undefined;
    const val = String(raw == null ? '' : raw).trim();
    if (!val) {
      return { ok: false, code: 'SECRET_NOT_FOUND', error: '引用的环境变量未设置' };
    }
    return { ok: true, value: val, source: 'env' };
  }
  if (ref.startsWith('file:')) {
    const id = ref.slice(5);
    if (!SAFE_SECRET_ID_RE.test(id)) {
      return { ok: false, code: 'SECRET_REF_INVALID', error: '受限密钥文件引用名不合法' };
    }
    if (!dataDir) {
      return { ok: false, code: 'DATA_DIR_REQUIRED', error: '缺少数据目录，无法解析私有密钥文件' };
    }
    try {
      const secretsRoot = path.resolve(presenceSecretsDirOf(dataDir));
      const candidate = path.resolve(secretsRoot, `${id}.key`);
      const rootNorm = process.platform === 'win32' ? secretsRoot.toLowerCase() : secretsRoot;
      const candNorm = process.platform === 'win32' ? candidate.toLowerCase() : candidate;
      if (!candNorm.startsWith(rootNorm + path.sep)) {
        return { ok: false, code: 'SECRET_REF_INVALID', error: '密钥引用越界' };
      }
      if (!fs.existsSync(candidate) || !fs.statSync(candidate).isFile()) {
        return { ok: false, code: 'SECRET_NOT_FOUND', error: '受限密钥文件不存在' };
      }
      const val = fs.readFileSync(candidate, 'utf8').trim();
      if (!val) {
        return { ok: false, code: 'SECRET_NOT_FOUND', error: '受限密钥文件为空' };
      }
      return { ok: true, value: val, source: 'file' };
    } catch {
      return { ok: false, code: 'SECRET_READ_FAILED', error: '受限密钥读取失败' };
    }
  }
  return { ok: false, code: 'SECRET_REF_INVALID', error: '不支持的密钥引用格式（仅允许 env: 或 file:）' };
}

/**
 * 脱敏 URL 端点：仅保留 scheme://host[:port]，去除 userinfo、path、query、hash；
 * 禁止透出或落盘任何本地文件路径与嵌入式认证信息。
 */
export function sanitizePublicEndpoint(raw) {
  const s = String(raw == null ? '' : raw).trim();
  if (!s) return null;
  if (ABS_PATH_RE.test(s) || /^[A-Za-z]:[\\/]/.test(s) || s.startsWith('/')) {
    return null;
  }
  try {
    const u = new URL(s);
    const proto = u.protocol.toLowerCase();
    if (proto !== 'http:' && proto !== 'https:' && proto !== 'ws:' && proto !== 'wss:') {
      return null;
    }
    const host = u.hostname.toLowerCase();
    if (!host) return null;
    const portPart = u.port ? `:${u.port}` : '';
    return `${proto}//${host}${portPart}`;
  } catch {
    return null;
  }
}

const SAFE_OWNER_LEVEL_RE = /^[a-zA-Z0-9_-]{1,32}$/;

function normalizeOwnerLevel(v) {
  if (typeof v === 'number' && Number.isFinite(v)) {
    return Math.max(0, Math.min(10, Math.floor(v)));
  }
  if (typeof v === 'string') {
    const s = v.trim();
    if (!s) return 0;
    if (/^-?\d+$/.test(s)) {
      return toBoundedInt(Number(s), 0, 0, 10);
    }
    if (SAFE_OWNER_LEVEL_RE.test(s) && !SENSITIVE_VALUE_RE.test(s) && !ABS_PATH_RE.test(s)) {
      return s;
    }
  }
  return 0;
}

/**
 * 脱敏未知字段中的 URL：仅去除 userinfo、hash 与含敏感键/值的 query 参数，
 * 保留正常 API 路径（如 https://api2.ssll.asia/v1 的 /v1 不再被误截断）。
 */
function sanitizeUnknownUrl(raw) {
  const s = String(raw == null ? '' : raw).trim();
  if (!s) return null;
  if (ABS_PATH_RE.test(s) || /^[A-Za-z]:[\\/]/.test(s) || s.startsWith('/')) {
    return null;
  }
  try {
    const u = new URL(s);
    const proto = u.protocol.toLowerCase();
    if (proto !== 'http:' && proto !== 'https:' && proto !== 'ws:' && proto !== 'wss:') {
      return null;
    }
    const host = u.hostname.toLowerCase();
    if (!host) return null;
    const portPart = u.port ? `:${u.port}` : '';
    const pathname = u.pathname && u.pathname !== '/'
      ? (SENSITIVE_VALUE_RE.test(u.pathname) || ABS_PATH_RE.test(u.pathname) ? '' : u.pathname)
      : '';
    const cleanParams = new URLSearchParams();
    for (const [k, v] of u.searchParams.entries()) {
      if (SENSITIVE_KEY_RE.test(k) || SENSITIVE_SUBSTR_KEY_RE.test(k) || SENSITIVE_VALUE_RE.test(v)) {
        continue;
      }
      cleanParams.append(k, v);
    }
    const qs = cleanParams.toString();
    return `${proto}//${host}${portPart}${pathname}${qs ? `?${qs}` : ''}`;
  } catch {
    return null;
  }
}

/**
 * 深度净化未知旧配置对象：移除所有敏感键及含凭据的 URL，绝不把明文秘密扩散到规范配置 JSON。
 */
function stripSecretsFromUnknown(value, depth = 0) {
  if (depth > 8 || value == null) return value;
  if (typeof value === 'string') {
    if (SENSITIVE_VALUE_RE.test(value) || ABS_PATH_RE.test(value)) {
      return '[REDACTED_REF]';
    }
    // 剔除带 userinfo 或敏感 query 参数的 URL，同时保留正常路径（如 /v1）
    if (/^(?:https?|wss?):\/\//i.test(value)) {
      const safe = sanitizeUnknownUrl(value);
      return safe || '[REDACTED_ENDPOINT]';
    }
    return value;
  }
  if (Array.isArray(value)) {
    return value.slice(0, 64).map((item) => stripSecretsFromUnknown(item, depth + 1));
  }
  if (typeof value === 'object') {
    const out = {};
    for (const [k, v] of Object.entries(value)) {
      if (SENSITIVE_KEY_RE.test(k) || SENSITIVE_SUBSTR_KEY_RE.test(k)) {
        out[k] = { redactedRef: true };
      } else {
        out[k] = stripSecretsFromUnknown(v, depth + 1);
      }
    }
    return out;
  }
  return value;
}

export function createDefaultPresenceConfig(nowMs = Date.now()) {
  const iso = new Date(nowMs).toISOString();
  return {
    schema: PRESENCE_CONFIG_SCHEMA,
    configVersion: 1,
    updatedAt: iso,
    enabled: false,
    dryRun: false,
    setupDone: false,
    ownerName: '',
    ownerLevel: 0,
    ownerIds: [],
    ownerIdsByChannel: {
      onebot_qq: [],
      telegram: [],
      discord: [],
    },
    botIds: [],
    runtime: {
      preferredOwner: 'core_direct_ws',
      leaseTtlMs: 30_000,
      heartbeatMs: 10_000,
      staleGraceMs: 45_000,
    },
    channels: {},
    groupPolicy: {
      enabled: false,
      allowGroups: [],
      requireMention: true,
    },
    companion: {
      enabled: false,
      timezone: 'UTC',
      quietHours: { start: 23, end: 8 },
      disturbBudgetPerHour: 2,
      minIntervalMs: 30 * 60 * 1000,
    },
    safety: {
      socialIsolatedDefault: true,
      echoRecallTrack: false,
      echoRecallRedact: true,
      socialToolWhitelist: [...SOCIAL_ISOLATED_ECHO_TOOLS],
    },
    migration: null,
    legacyUnknownFields: {},
  };
}

function hasAnyCredentialInRawChannel(ch) {
  if (!isPlainObject(ch)) return false;
  if (ch.hasCredentials === true) return true;
  if (typeof ch.secretRef === 'string' && isValidSecretRef(ch.secretRef)) return true;
  for (const [k, v] of Object.entries(ch)) {
    if (SENSITIVE_SUBSTR_KEY_RE.test(k) && v != null && String(v).trim().length > 0) {
      return true;
    }
  }
  return false;
}

/**
 * 规范化通道配置：强制剔除任何明文 signingSecret / token / accessToken / apiKey，
 * 端点只保存去除 userinfo 与 query 后的 scheme://host[:port]，仅保留受控 secretRef。
 */
function normalizeChannelConfig(channelId, raw) {
  const r = isPlainObject(raw) ? raw : {};
  const kind = String(r.kind || 'onebot_qq').trim().toLowerCase();
  const enabled = kind === 'webhook' ? r.enabled === true : Boolean(r.enabled);
  const rawSecretRef = typeof r.secretRef === 'string' ? r.secretRef.trim() : '';
  const secretRef = isValidSecretRef(rawSecretRef) ? rawSecretRef : '';

  return {
    id: String(r.id || channelId).trim(),
    kind,
    enabled,
    label: toSafeLabel(r.label || channelId, 'channel'),
    endpoint: sanitizePublicEndpoint(r.endpoint) || '',
    secretRef,
    hasCredentials: Boolean(secretRef) || hasAnyCredentialInRawChannel(r),
    allowSources: toSafeSourceArray(r.allowSources),
    maxBodyBytes: toBoundedInt(r.maxBodyBytes, 256 * 1024, 1024, 1024 * 1024),
    rateLimitPerMin: toBoundedInt(r.rateLimitPerMin, 60, 1, 6000),
  };
}

function normalizeOwnerIdsByChannel(rawMap, fallbackOnebotOwnerIds = []) {
  const src = isPlainObject(rawMap) ? rawMap : {};
  const onebot = toStringArray(src.onebot_qq != null ? src.onebot_qq : fallbackOnebotOwnerIds);
  const telegram = toStringArray(src.telegram);
  const discord = toStringArray(src.discord);
  return {
    onebot_qq: onebot,
    telegram,
    discord,
  };
}

export function normalizePresenceConfig(raw, nowMs = Date.now()) {
  const base = createDefaultPresenceConfig(nowMs);
  const r = isPlainObject(raw) ? raw : {};

  const channels = {};
  if (isPlainObject(r.channels)) {
    for (const [cid, ch] of Object.entries(r.channels)) {
      const cleanId = String(cid || '').trim();
      if (!cleanId) continue;
      channels[cleanId] = normalizeChannelConfig(cleanId, ch);
    }
  }

  const runtimeRaw = isPlainObject(r.runtime) ? r.runtime : {};
  const preferredOwner = runtimeRaw.preferredOwner === 'rust_connector' ? 'rust_connector' : 'core_direct_ws';
  const compRaw = isPlainObject(r.companion) ? r.companion : {};
  const qhRaw = isPlainObject(compRaw.quietHours) ? compRaw.quietHours : {};
  const gpRaw = isPlainObject(r.groupPolicy) ? r.groupPolicy : {};

  const ownerIds = toStringArray(r.ownerIds);
  const ownerIdsByChannel = normalizeOwnerIdsByChannel(r.ownerIdsByChannel, ownerIds);

  return {
    schema: PRESENCE_CONFIG_SCHEMA,
    configVersion: toBoundedInt(r.configVersion, base.configVersion, 1, 1_000_000),
    updatedAt: typeof r.updatedAt === 'string' && r.updatedAt.trim() ? r.updatedAt : base.updatedAt,
    enabled: Boolean(r.enabled),
    dryRun: Boolean(r.dryRun),
    setupDone: Boolean(r.setupDone),
    ownerName: toSafeLabel(r.ownerName, ''),
    ownerLevel: normalizeOwnerLevel(r.ownerLevel),
    ownerIds,
    ownerIdsByChannel,
    botIds: toStringArray(r.botIds),
    runtime: {
      preferredOwner,
      leaseTtlMs: toBoundedInt(runtimeRaw.leaseTtlMs, base.runtime.leaseTtlMs, 5_000, 300_000),
      heartbeatMs: toBoundedInt(runtimeRaw.heartbeatMs, base.runtime.heartbeatMs, 1_000, 120_000),
      staleGraceMs: toBoundedInt(runtimeRaw.staleGraceMs, base.runtime.staleGraceMs, 5_000, 600_000),
    },
    channels,
    groupPolicy: {
      enabled: Boolean(gpRaw.enabled),
      allowGroups: toStringArray(gpRaw.allowGroups),
      requireMention: gpRaw.requireMention !== false,
    },
    companion: {
      enabled: Boolean(compRaw.enabled),
      timezone: String(compRaw.timezone || 'UTC').trim().slice(0, 64),
      quietHours: {
        start: toBoundedInt(qhRaw.start, 23, 0, 23),
        end: toBoundedInt(qhRaw.end, 8, 0, 23),
      },
      disturbBudgetPerHour: toBoundedInt(compRaw.disturbBudgetPerHour, 2, 0, 30),
      minIntervalMs: toBoundedInt(compRaw.minIntervalMs, 30 * 60 * 1000, 60_000, 24 * 60 * 60 * 1000),
    },
    // 安全底线永久硬锁定
    safety: {
      socialIsolatedDefault: true,
      echoRecallTrack: false,
      echoRecallRedact: true,
      socialToolWhitelist: [...SOCIAL_ISOLATED_ECHO_TOOLS],
    },
    migration: isPlainObject(r.migration) ? {
      migrated: Boolean(r.migration.migrated),
      version: Number(r.migration.version) || PRESENCE_MIGRATION_VERSION,
      migratedAt: typeof r.migration.migratedAt === 'string' ? r.migration.migratedAt : null,
      sourceKind: typeof r.migration.sourceKind === 'string' ? r.migration.sourceKind : 'legacy_aurabot',
      sourceSha256: typeof r.migration.sourceSha256 === 'string' ? r.migration.sourceSha256 : null,
      preservedUnknownKeys: toStringArray(r.migration.preservedUnknownKeys),
      rolledBackAt: typeof r.migration.rolledBackAt === 'string' ? r.migration.rolledBackAt : null,
    } : null,
    legacyUnknownFields: isPlainObject(r.legacyUnknownFields)
      ? stripSecretsFromUnknown(r.legacyUnknownFields)
      : {},
  };
}

/**
 * 严格编译期风格结构化白名单 Public DTO（P0-04）：
 * 只从受控字段投影构造全新对象，不依赖事后正则扫描作为保密边界。
 */
export function toPublicPresenceConfig(cfg) {
  const c = normalizePresenceConfig(cfg);
  const publicChannels = {};

  for (const [cid, ch] of Object.entries(c.channels)) {
    const safeEndpoint = sanitizePublicEndpoint(ch.endpoint);
    publicChannels[cid] = {
      id: ch.id,
      kind: ch.kind,
      enabled: Boolean(ch.enabled),
      label: toSafeLabel(ch.label, 'channel'),
      endpoint: safeEndpoint,
      endpointConfigured: Boolean(safeEndpoint),
      credentialsConfigured: Boolean(ch.hasCredentials || ch.secretRef),
      allowSources: toSafeSourceArray(ch.allowSources),
      maxBodyBytes: ch.maxBodyBytes,
      rateLimitPerMin: ch.rateLimitPerMin,
    };
  }

  let publicMigration = null;
  if (c.migration) {
    publicMigration = {
      migrated: Boolean(c.migration.migrated),
      version: Number(c.migration.version) || PRESENCE_MIGRATION_VERSION,
      migratedAt: typeof c.migration.migratedAt === 'string' ? c.migration.migratedAt : null,
      sourceKind: typeof c.migration.sourceKind === 'string' ? c.migration.sourceKind : 'legacy_aurabot',
      sourceSha256Prefix: typeof c.migration.sourceSha256 === 'string' ? c.migration.sourceSha256.slice(0, 12) : null,
      preservedUnknownKeyCount: Array.isArray(c.migration.preservedUnknownKeys)
        ? c.migration.preservedUnknownKeys.length
        : 0,
      rolledBackAt: typeof c.migration.rolledBackAt === 'string' ? c.migration.rolledBackAt : null,
    };
  }

  return {
    schema: PRESENCE_CONFIG_SCHEMA,
    brand: {
      name: PRESENCE_BRAND.name,
      module: PRESENCE_BRAND.module,
      apiPrefix: PRESENCE_BRAND.apiPrefix,
    },
    configVersion: c.configVersion,
    updatedAt: c.updatedAt,
    enabled: c.enabled,
    dryRun: c.dryRun,
    setupDone: c.setupDone,
    ownerName: toSafeLabel(c.ownerName, ''),
    ownerLevel: c.ownerLevel,
    ownerIdsCount: c.ownerIds.length,
    ownerChannelCounts: {
      onebot_qq: c.ownerIdsByChannel.onebot_qq.length,
      telegram: c.ownerIdsByChannel.telegram.length,
      discord: c.ownerIdsByChannel.discord.length,
    },
    botIdsCount: c.botIds.length,
    runtime: {
      preferredOwner: c.runtime.preferredOwner,
      leaseTtlMs: c.runtime.leaseTtlMs,
      heartbeatMs: c.runtime.heartbeatMs,
      staleGraceMs: c.runtime.staleGraceMs,
    },
    channels: publicChannels,
    groupPolicy: {
      enabled: Boolean(c.groupPolicy.enabled),
      allowGroupsCount: c.groupPolicy.allowGroups.length,
      requireMention: Boolean(c.groupPolicy.requireMention),
    },
    companion: {
      enabled: c.companion.enabled,
      timezone: c.companion.timezone,
      quietHours: {
        start: c.companion.quietHours.start,
        end: c.companion.quietHours.end,
      },
      disturbBudgetPerHour: c.companion.disturbBudgetPerHour,
      minIntervalMs: c.companion.minIntervalMs,
    },
    safety: {
      socialIsolatedDefault: true,
      echoRecallTrack: false,
      echoRecallRedact: true,
      socialToolWhitelist: [...SOCIAL_ISOLATED_ECHO_TOOLS],
    },
    migration: publicMigration,
  };
}

/**
 * 纵深第二道防线：扫描响应对象是否意外包含敏感键、凭据字面量或绝对路径。
 */
export function scanForSecretLeak(obj, trail = '$') {
  const hits = [];
  const walk = (val, currentPath) => {
    if (val == null) return;
    if (typeof val === 'string') {
      if (SENSITIVE_VALUE_RE.test(val)) {
        hits.push({ path: currentPath, reason: 'sensitive_value_pattern' });
      }
      if (ABS_PATH_RE.test(val)) {
        hits.push({ path: currentPath, reason: 'absolute_path_pattern' });
      }
      return;
    }
    if (Array.isArray(val)) {
      for (let i = 0; i < val.length; i++) {
        walk(val[i], `${currentPath}[${i}]`);
      }
      return;
    }
    if (typeof val === 'object') {
      for (const [k, v] of Object.entries(val)) {
        const nextPath = `${currentPath}.${k}`;
        if (SENSITIVE_KEY_RE.test(k) || SENSITIVE_SUBSTR_KEY_RE.test(k)) {
          hits.push({ path: nextPath, reason: 'sensitive_key_name' });
        }
        walk(v, nextPath);
      }
    }
  };
  walk(obj, trail);
  return hits;
}

export function assertNoSecretLeak(obj, context = 'public_dto') {
  const hits = scanForSecretLeak(obj);
  if (hits.length > 0) {
    const err = new Error(`SECRET_LEAK_BLOCKED (${context})`);
    err.code = 'SECRET_LEAK_BLOCKED';
    err.hits = hits;
    throw err;
  }
  return true;
}

export function loadPresenceConfig({ dataDir } = {}) {
  if (!dataDir) {
    return { exists: false, config: null, publicConfig: null, errorCode: null, error: null };
  }
  const cfgPath = presenceConfigPathOf(dataDir);
  if (!fs.existsSync(cfgPath)) {
    return { exists: false, config: null, publicConfig: null, errorCode: null, error: null };
  }
  try {
    const raw = JSON.parse(fs.readFileSync(cfgPath, 'utf8').replace(/^\uFEFF/, ''));
    if (!isPlainObject(raw)) {
      return { exists: true, config: null, publicConfig: null, errorCode: 'CONFIG_CORRUPT', error: '规范配置格式损坏' };
    }
    const config = normalizePresenceConfig(raw);
    return {
      exists: true,
      config,
      publicConfig: toPublicPresenceConfig(config),
      errorCode: null,
      error: null,
    };
  } catch {
    // P0-04：绝不把底层 fs/JSON 错误中的盘符与绝对路径带出
    return {
      exists: true,
      config: null,
      publicConfig: null,
      errorCode: 'CONFIG_READ_FAILED',
      error: '规范配置读取或解析失败',
    };
  }
}

/**
 * 原子保存规范配置（P0-07：严禁把明文 signingSecret/token 写入 config.json）。
 * 如调用方在 patch.channels[id] 中传入 signingSecret，须显式拒绝或仅由受控私有 0o600 文件转存为 secretRef。
 */
export function savePresenceConfig({
  dataDir,
  patch = {},
  replace = false,
  allowSecretStorage = false,
  now = () => Date.now(),
} = {}) {
  if (!dataDir) {
    return { ok: false, code: 'DATA_DIR_REQUIRED', error: '未配置数据目录' };
  }
  const nowMs = now();
  const existing = loadPresenceConfig({ dataDir });
  if (existing.exists && existing.errorCode) {
    return { ok: false, code: 'CONFIG_CORRUPT', error: '现有规范配置损坏，拒绝覆盖写入' };
  }
  const current = (!replace && existing.exists && existing.config)
    ? existing.config
    : createDefaultPresenceConfig(nowMs);

  const mergedChannels = { ...(replace ? {} : current.channels) };
  if (isPlainObject(patch.channels)) {
    for (const [cid, chPatch] of Object.entries(patch.channels)) {
      if (chPatch === null) {
        delete mergedChannels[cid];
        continue;
      }
      if (!isPlainObject(chPatch)) {
        return { ok: false, code: 'INVALID_CHANNEL_CONFIG', error: '通道配置格式不合法' };
      }

      // P0-07：禁止在配置写接口直接落盘明文秘密；仅允许传合法 secretRef，或由显式 allowSecretStorage 转存为 0o600 私有文件
      const hasPlaintextSecret = Boolean(
        (chPatch.signingSecret != null && String(chPatch.signingSecret).trim() !== '')
        || (chPatch.token != null && String(chPatch.token).trim() !== '')
        || (chPatch.accessToken != null && String(chPatch.accessToken).trim() !== '')
        || (chPatch.apiKey != null && String(chPatch.apiKey).trim() !== '')
      );
      let nextPatch = { ...chPatch };
      if (hasPlaintextSecret) {
        if (!allowSecretStorage) {
          return {
            ok: false,
            code: 'PLAINTEXT_SECRET_FORBIDDEN',
            error: '规范配置禁止写入明文密钥，请改用受控 secretRef（env: 或 file:）',
          };
        }
        const rawSec = String(chPatch.signingSecret || chPatch.accessToken || chPatch.token || chPatch.apiKey).trim();
        const stored = storePresenceSecret({ dataDir, secretId: `ch_${cid.replace(/[^a-zA-Z0-9._-]/g, '_')}`, secretValue: rawSec });
        if (!stored.ok) return stored;
        delete nextPatch.signingSecret;
        delete nextPatch.token;
        delete nextPatch.accessToken;
        delete nextPatch.apiKey;
        nextPatch.secretRef = stored.secretRef;
        nextPatch.hasCredentials = true;
      }

      if (nextPatch.secretRef != null && String(nextPatch.secretRef).trim() !== '' && !isValidSecretRef(nextPatch.secretRef)) {
        return {
          ok: false,
          code: 'SECRET_REF_INVALID',
          error: '通道 secretRef 格式不合法（仅允许 env:<VAR> 或 file:<id>）',
        };
      }

      const prevCh = mergedChannels[cid] || {};
      mergedChannels[cid] = normalizeChannelConfig(cid, { ...prevCh, ...nextPatch, id: cid });
    }
  }

  const merged = normalizePresenceConfig({
    ...current,
    ...patch,
    runtime: { ...current.runtime, ...(isPlainObject(patch.runtime) ? patch.runtime : {}) },
    groupPolicy: { ...current.groupPolicy, ...(isPlainObject(patch.groupPolicy) ? patch.groupPolicy : {}) },
    companion: {
      ...current.companion,
      ...(isPlainObject(patch.companion) ? patch.companion : {}),
      quietHours: {
        ...current.companion.quietHours,
        ...(isPlainObject(patch.companion && patch.companion.quietHours) ? patch.companion.quietHours : {}),
      },
    },
    channels: mergedChannels,
    migration: patch.migration !== undefined ? patch.migration : current.migration,
    legacyUnknownFields: patch.legacyUnknownFields !== undefined
      ? stripSecretsFromUnknown(patch.legacyUnknownFields)
      : current.legacyUnknownFields,
    configVersion: existing.exists && existing.config ? existing.config.configVersion + 1 : 1,
    updatedAt: new Date(nowMs).toISOString(),
  }, nowMs);

  try {
    atomicWriteJson(presenceConfigPathOf(dataDir), merged, { mode: PRIVATE_FILE_MODE });
  } catch {
    return { ok: false, code: 'CONFIG_WRITE_FAILED', error: '规范配置写入失败' };
  }

  return {
    ok: true,
    config: merged,
    publicConfig: toPublicPresenceConfig(merged),
  };
}

function discoverLegacyAurabotConfigPath({ dataDir, legacyConfigPath }) {
  const candidates = [];
  if (legacyConfigPath) {
    candidates.push({ path: path.resolve(legacyConfigPath), sourceKind: 'explicit_legacy_path' });
  }
  if (dataDir) {
    candidates.push({ path: path.join(path.resolve(dataDir), 'aurabot', 'config.json'), sourceKind: 'data_dir_aurabot' });
  }
  if (process.env.AGENT_SOUL_AURABOT_DIR) {
    candidates.push({ path: path.join(path.resolve(process.env.AGENT_SOUL_AURABOT_DIR), 'config.json'), sourceKind: 'env_agent_soul_aurabot_dir' });
  }
  if (process.env.AURABOT_DATA_DIR) {
    candidates.push({ path: path.join(path.resolve(process.env.AURABOT_DATA_DIR), 'config.json'), sourceKind: 'env_aurabot_data_dir' });
  }
  for (const c of candidates) {
    try {
      if (fs.existsSync(c.path) && fs.statSync(c.path).isFile()) {
        return c;
      }
    } catch { /* ignore inaccessible candidates */ }
  }
  return null;
}

function extractUrlHasSecret(raw) {
  const s = String(raw == null ? '' : raw).trim();
  if (!s) return false;
  try {
    const u = new URL(s);
    if (u.username || u.password) return true;
    for (const k of u.searchParams.keys()) {
      if (SENSITIVE_SUBSTR_KEY_RE.test(k)) return true;
    }
    return false;
  } catch {
    return false;
  }
}

/**
 * 一次性无损迁移旧 AuraBot 配置到规范 <dataDir>/presence/config.json（P0-07 + P1-11）。
 * - 重复启动幂等；
 * - 永不修改或删除旧 config.json 原件；
 * - 0o700 备份目录 + 0o600 原字节备份 + SHA-256 校验；
 * - 识别 Rust 的 accessToken 与全部旧凭据并仅以引用标记记录，绝不把明文秘密写入规范配置；
 * - 映射旧群策略与陪伴设置；
 * - 先落盘可恢复的 migration-state，再原子提交规范配置，最后标为 migrated，防中断半成品。
 */
export function migrateLegacyAurabotConfig({ dataDir, legacyConfigPath = null, now = () => Date.now() } = {}) {
  if (!dataDir) {
    return { ok: false, migrated: false, code: 'DATA_DIR_REQUIRED', error: '未配置数据目录' };
  }
  const nowMs = now();
  const cfgPath = presenceConfigPathOf(dataDir);

  if (fs.existsSync(cfgPath)) {
    const loaded = loadPresenceConfig({ dataDir });
    if (!loaded.config) {
      return { ok: false, migrated: false, code: 'PRESENCE_CONFIG_CORRUPT', error: '规范配置损坏，拒绝迁移覆盖' };
    }
    return {
      ok: true,
      migrated: false,
      alreadyExists: true,
      reason: 'already_migrated',
      config: loaded.config,
      publicConfig: loaded.publicConfig,
      migration: loaded.config.migration,
    };
  }

  const found = discoverLegacyAurabotConfigPath({ dataDir, legacyConfigPath });
  if (!found) {
    return {
      ok: true,
      migrated: false,
      found: false,
      reason: 'legacy_not_found',
      publicConfig: null,
    };
  }

  let rawBuf;
  let legacyJson;
  try {
    rawBuf = fs.readFileSync(found.path);
    legacyJson = JSON.parse(rawBuf.toString('utf8').replace(/^\uFEFF/, ''));
  } catch {
    return { ok: false, migrated: false, code: 'LEGACY_CONFIG_INVALID', error: '旧配置读取或格式解析失败' };
  }
  if (!isPlainObject(legacyJson)) {
    return { ok: false, migrated: false, code: 'LEGACY_CONFIG_INVALID', error: '旧配置根对象必须为 JSON 对象' };
  }

  const sourceSha256 = sha256Buffer(rawBuf);
  const tsTag = safeTimestampTag(nowMs);
  const backupsDir = presenceBackupsDirOf(dataDir);
  const backupPath = path.join(backupsDir, `aurabot-config.${tsTag}.bak.json`);

  try {
    ensurePrivateDir(backupsDir);
    atomicWriteFile(backupPath, rawBuf, { mode: PRIVATE_FILE_MODE });
  } catch {
    return { ok: false, migrated: false, code: 'BACKUP_WRITE_FAILED', error: '迁移备份写入失败' };
  }

  const ownerIds = [];
  if (legacyJson.ownerQQ != null && String(legacyJson.ownerQQ).trim()) ownerIds.push(String(legacyJson.ownerQQ).trim());
  if (legacyJson.ownerQq != null && String(legacyJson.ownerQq).trim()) ownerIds.push(String(legacyJson.ownerQq).trim());
  const botIds = [];
  if (legacyJson.botQQ != null && String(legacyJson.botQQ).trim()) botIds.push(String(legacyJson.botQQ).trim());
  if (legacyJson.botQq != null && String(legacyJson.botQq).trim()) botIds.push(String(legacyJson.botQq).trim());

  const channels = {};
  const gw = isPlainObject(legacyJson.gateway) ? legacyJson.gateway : {};
  const ob = isPlainObject(legacyJson.onebot) ? legacyJson.onebot : {};
  const sl = isPlainObject(legacyJson.snowluma) ? legacyJson.snowluma : {};
  const hasOnebotLike = Boolean(
    botIds.length > 0
    || Object.keys(gw).length > 0
    || Object.keys(ob).length > 0
    || Object.keys(sl).length > 0
  );
  if (hasOnebotLike) {
    const rawEndpoint = String(ob.wsUrl || ob.httpUrl || gw.wsUrl || gw.url || sl.wsUrl || sl.httpUrl || '').trim();
    const hasCreds = Boolean(
      sl.httpToken || sl.wsToken || sl.accessToken
      || ob.token || ob.accessToken || ob.httpToken || ob.wsToken
      || gw.token || gw.accessToken
      || legacyJson.accessToken || legacyJson.token
      || extractUrlHasSecret(rawEndpoint)
    );
    channels.qq_onebot = normalizeChannelConfig('qq_onebot', {
      id: 'qq_onebot',
      kind: 'onebot_qq',
      enabled: Boolean(legacyJson.enabled),
      label: 'OneBot QQ',
      endpoint: sanitizePublicEndpoint(rawEndpoint) || '',
      secretRef: hasCreds ? 'legacy:aurabot:onebot_credentials' : '',
      hasCredentials: hasCreds,
    });
  }

  // 映射旧群策略（兼容 groupPolicy / group_policy / allow.groups / allowedGroups / groups）
  const rawGp = isPlainObject(legacyJson.groupPolicy)
    ? legacyJson.groupPolicy
    : (isPlainObject(legacyJson.group_policy) ? legacyJson.group_policy : {});
  const rawAllow = isPlainObject(legacyJson.allow) ? legacyJson.allow : {};
  const allowGroups = toStringArray(
    rawGp.allowGroups
    || rawGp.allow_groups
    || rawAllow.groups
    || legacyJson.allowedGroups
    || legacyJson.allowed_groups
    || legacyJson.groups
  );
  const groupPolicyEnabled = rawGp.enabled !== undefined
    ? Boolean(rawGp.enabled)
    : Boolean(rawAllow.enabled || rawAllow.all || allowGroups.length > 0);
  const groupPolicy = {
    enabled: groupPolicyEnabled,
    allowGroups,
    requireMention: rawGp.requireMention !== false && rawGp.require_mention !== false,
  };

  // 当旧配置显式启用 rustDirectWs 时，将首选所有权迁为 rust_connector
  const preferredOwner = (
    legacyJson.rustDirectWs === true
    || (isPlainObject(sl) && sl.rustDirectWs === true)
    || (isPlainObject(ob) && ob.rustDirectWs === true)
  ) ? 'rust_connector' : 'core_direct_ws';

  // 保留所有未知字段（但彻底剥离其中任何明文凭据与认证 URL，完整原件已保存在 0o600 备份中）
  const legacyUnknownFields = {};
  for (const [k, v] of Object.entries(legacyJson)) {
    if (!KNOWN_LEGACY_KEYS.has(k)) {
      if (SENSITIVE_KEY_RE.test(k) || SENSITIVE_SUBSTR_KEY_RE.test(k)) {
        legacyUnknownFields[k] = { redactedRef: true };
      } else {
        legacyUnknownFields[k] = stripSecretsFromUnknown(v);
      }
    }
  }
  const preservedUnknownKeys = Object.keys(legacyUnknownFields);

  const migrationMeta = {
    migrated: true,
    version: PRESENCE_MIGRATION_VERSION,
    migratedAt: new Date(nowMs).toISOString(),
    sourceKind: found.sourceKind,
    sourceSha256,
    preservedUnknownKeys,
    rolledBackAt: null,
  };

  const uniqueOwners = toStringArray(ownerIds);
  const defaultCfg = createDefaultPresenceConfig(nowMs);
  const migratedConfig = normalizePresenceConfig({
    ...defaultCfg,
    enabled: Boolean(legacyJson.enabled),
    dryRun: Boolean(legacyJson.dryRun),
    setupDone: Boolean(legacyJson.setupDone),
    ownerName: String(legacyJson.ownerName || '').trim(),
    ownerLevel: legacyJson.ownerLevel ?? 0,
    ownerIds: uniqueOwners,
    ownerIdsByChannel: {
      onebot_qq: uniqueOwners,
      telegram: [],
      discord: [],
    },
    botIds: toStringArray(botIds),
    runtime: {
      ...defaultCfg.runtime,
      preferredOwner,
    },
    channels,
    groupPolicy,
    companion: isPlainObject(legacyJson.companion) ? legacyJson.companion : undefined,
    migration: migrationMeta,
    legacyUnknownFields,
    configVersion: 1,
    updatedAt: new Date(nowMs).toISOString(),
  }, nowMs);

  const stateRecord = {
    version: PRESENCE_MIGRATION_VERSION,
    status: 'pending_commit',
    migratedAt: migrationMeta.migratedAt,
    sourceKind: found.sourceKind,
    sourcePath: found.path,
    backupPath,
    sourceSha256,
    preservedUnknownKeys,
    rolledBackAt: null,
  };

  try {
    // 事务顺序：先写状态索引（pending_commit）-> 原子提交规范配置 -> 状态置 migrated
    atomicWriteJson(presenceMigrationStatePathOf(dataDir), stateRecord, { mode: PRIVATE_FILE_MODE });
    atomicWriteJson(cfgPath, migratedConfig, { mode: PRIVATE_FILE_MODE });
    atomicWriteJson(presenceMigrationStatePathOf(dataDir), { ...stateRecord, status: 'migrated' }, { mode: PRIVATE_FILE_MODE });
  } catch {
    return { ok: false, migrated: false, code: 'MIGRATION_COMMIT_FAILED', error: '迁移提交失败' };
  }

  return {
    ok: true,
    migrated: true,
    alreadyExists: false,
    config: migratedConfig,
    publicConfig: toPublicPresenceConfig(migratedConfig),
    migration: migrationMeta,
  };
}

/**
 * 将 AuraBot 权威配置（aurabot/config.json）的关键控制面状态单向增量同步至规范 <dataDir>/presence/config.json：
 * - 解决用户在 AuraBot 面板开启/关闭总开关、修改试运行/群策略/端点后，presence/config.json 仍停留在首启迁移旧值
 *   导致 Core Outbox 持续返回 403 PRESENCE_DISABLED 的双轨失步问题；
 * - 严格保持零明文写盘（不写入任何 token / accessToken / 带认证信息的 URL）；
 * - 绝不覆盖非 QQ 通道（telegram/discord/webhook 等）或 migration 元数据；
 * - 幂等：字段无实质变化时跳过落盘，不空转 configVersion。
 */
export function syncPresenceConfigFromAurabot({
  dataDir,
  aurabotConfig = null,
  legacyConfigPath = null,
  onlyIfNewer = false,
  now = () => Date.now(),
} = {}) {
  if (!dataDir) {
    return { ok: false, synced: false, changed: false, code: 'DATA_DIR_REQUIRED', error: '未配置数据目录' };
  }
  const cfgPath = presenceConfigPathOf(dataDir);
  const existing = loadPresenceConfig({ dataDir });
  if (existing.exists && existing.errorCode) {
    return { ok: false, synced: false, changed: false, code: 'PRESENCE_CONFIG_CORRUPT', error: '规范配置损坏，拒绝同步覆盖' };
  }

  let abCfg = isPlainObject(aurabotConfig) ? aurabotConfig : null;
  let sourcePath = null;
  if (!abCfg) {
    const found = discoverLegacyAurabotConfigPath({ dataDir, legacyConfigPath });
    if (!found) {
      return { ok: true, synced: false, changed: false, reason: 'aurabot_config_not_found' };
    }
    sourcePath = found.path;
    if (onlyIfNewer && existing.exists) {
      try {
        const srcStat = fs.statSync(sourcePath);
        const dstStat = fs.statSync(cfgPath);
        if (srcStat.mtimeMs <= dstStat.mtimeMs) {
          return {
            ok: true,
            synced: false,
            changed: false,
            reason: 'presence_newer_or_equal',
            config: existing.config,
            publicConfig: existing.publicConfig,
          };
        }
      } catch { /* ignore stat errors and fall through */ }
    }
    try {
      const rawBuf = fs.readFileSync(sourcePath);
      const parsed = JSON.parse(rawBuf.toString('utf8').replace(/^\uFEFF/, ''));
      if (!isPlainObject(parsed)) {
        return { ok: false, synced: false, changed: false, code: 'AURABOT_CONFIG_INVALID', error: 'AuraBot 配置根对象必须为 JSON 对象' };
      }
      abCfg = parsed;
    } catch {
      return { ok: false, synced: false, changed: false, code: 'AURABOT_CONFIG_INVALID', error: 'AuraBot 配置读取或解析失败' };
    }
  }

  if (!existing.exists && sourcePath) {
    const mig = migrateLegacyAurabotConfig({ dataDir, legacyConfigPath: sourcePath, now });
    return {
      ok: Boolean(mig && mig.ok),
      synced: Boolean(mig && mig.migrated),
      changed: Boolean(mig && mig.migrated),
      migrated: Boolean(mig && mig.migrated),
      config: mig ? mig.config : null,
      publicConfig: mig ? mig.publicConfig : null,
      ...(mig && mig.code ? { code: mig.code } : {}),
      ...(mig && mig.error ? { error: mig.error } : {}),
    };
  }

  const current = (existing.exists && existing.config)
    ? existing.config
    : createDefaultPresenceConfig(now());

  const patch = {};
  let changed = !existing.exists;

  const nextEnabled = Boolean(abCfg.enabled);
  if (current.enabled !== nextEnabled) {
    patch.enabled = nextEnabled;
    changed = true;
  }

  if (abCfg.dryRun !== undefined) {
    const nextDryRun = Boolean(abCfg.dryRun);
    if (current.dryRun !== nextDryRun) {
      patch.dryRun = nextDryRun;
      changed = true;
    }
  }

  if (abCfg.setupDone !== undefined) {
    const nextSetupDone = Boolean(abCfg.setupDone);
    if (current.setupDone !== nextSetupDone) {
      patch.setupDone = nextSetupDone;
      changed = true;
    }
  }

  if (abCfg.ownerName != null) {
    const nextOwnerName = String(abCfg.ownerName).trim();
    if (nextOwnerName && current.ownerName !== nextOwnerName) {
      patch.ownerName = nextOwnerName;
      changed = true;
    }
  }

  const nextQqOwners = [];
  if (abCfg.ownerQQ != null && String(abCfg.ownerQQ).trim()) nextQqOwners.push(String(abCfg.ownerQQ).trim());
  if (abCfg.ownerQq != null && String(abCfg.ownerQq).trim()) nextQqOwners.push(String(abCfg.ownerQq).trim());
  const uniqueQqOwners = toStringArray(nextQqOwners);
  if (uniqueQqOwners.length > 0) {
    const curQqOwners = Array.isArray(current.ownerIdsByChannel?.onebot_qq) ? current.ownerIdsByChannel.onebot_qq : [];
    if (JSON.stringify(curQqOwners) !== JSON.stringify(uniqueQqOwners)) {
      patch.ownerIdsByChannel = {
        ...(current.ownerIdsByChannel || {}),
        onebot_qq: uniqueQqOwners,
      };
      changed = true;
    }
    const mergedOwners = toStringArray([...(Array.isArray(current.ownerIds) ? current.ownerIds : []), ...uniqueQqOwners]);
    if (JSON.stringify(current.ownerIds || []) !== JSON.stringify(mergedOwners)) {
      patch.ownerIds = mergedOwners;
      changed = true;
    }
  }

  const nextBots = [];
  if (abCfg.botQQ != null && String(abCfg.botQQ).trim()) nextBots.push(String(abCfg.botQQ).trim());
  if (abCfg.botQq != null && String(abCfg.botQq).trim()) nextBots.push(String(abCfg.botQq).trim());
  const uniqueBots = toStringArray(nextBots);
  if (uniqueBots.length > 0 && JSON.stringify(current.botIds || []) !== JSON.stringify(uniqueBots)) {
    patch.botIds = uniqueBots;
    changed = true;
  }

  const gw = isPlainObject(abCfg.gateway) ? abCfg.gateway : {};
  const ob = isPlainObject(abCfg.onebot) ? abCfg.onebot : {};
  const sl = isPlainObject(abCfg.snowluma) ? abCfg.snowluma : {};
  const curQqCh = current.channels && current.channels.qq_onebot;
  const hasOnebotLike = Boolean(
    curQqCh
    || uniqueBots.length > 0
    || Object.keys(gw).length > 0
    || Object.keys(ob).length > 0
    || Object.keys(sl).length > 0
    || typeof abCfg.gateway === 'string'
  );
  if (hasOnebotLike) {
    const gwKind = typeof abCfg.gateway === 'string' ? abCfg.gateway.trim().toLowerCase() : '';
    const rawEndpoint = gwKind === 'onebot'
      ? String(ob.wsUrl || ob.httpUrl || gw.wsUrl || gw.url || sl.wsUrl || sl.httpUrl || '').trim()
      : String(sl.wsUrl || sl.httpUrl || ob.wsUrl || ob.httpUrl || gw.wsUrl || gw.url || '').trim();
    const sanitizedEp = sanitizePublicEndpoint(rawEndpoint) || '';
    const hasCreds = Boolean(
      sl.httpToken || sl.wsToken || sl.accessToken
      || ob.token || ob.accessToken || ob.httpToken || ob.wsToken
      || gw.token || gw.accessToken
      || abCfg.accessToken || abCfg.token
      || extractUrlHasSecret(rawEndpoint)
    );
    const nextQqCh = {
      id: 'qq_onebot',
      kind: (curQqCh && curQqCh.kind) || 'onebot_qq',
      enabled: nextEnabled,
      label: (curQqCh && curQqCh.label) || 'OneBot QQ',
      endpoint: sanitizedEp || (curQqCh && curQqCh.endpoint) || '',
      secretRef: (curQqCh && curQqCh.secretRef) || (hasCreds ? 'legacy:aurabot:onebot_credentials' : ''),
      hasCredentials: Boolean((curQqCh && curQqCh.hasCredentials) || hasCreds),
    };
    const chChanged = !curQqCh
      || curQqCh.enabled !== nextQqCh.enabled
      || (sanitizedEp && curQqCh.endpoint !== nextQqCh.endpoint)
      || curQqCh.hasCredentials !== nextQqCh.hasCredentials
      || curQqCh.secretRef !== nextQqCh.secretRef;
    if (chChanged) {
      patch.channels = { qq_onebot: nextQqCh };
      changed = true;
    }
  }

  const hasGroupPolicyFields = Boolean(
    isPlainObject(abCfg.groupPolicy)
    || isPlainObject(abCfg.group_policy)
    || isPlainObject(abCfg.allow)
    || Array.isArray(abCfg.allowedGroups)
    || Array.isArray(abCfg.allowed_groups)
    || Array.isArray(abCfg.groups)
  );
  if (hasGroupPolicyFields) {
    const rawGp = isPlainObject(abCfg.groupPolicy)
      ? abCfg.groupPolicy
      : (isPlainObject(abCfg.group_policy) ? abCfg.group_policy : {});
    const rawAllow = isPlainObject(abCfg.allow) ? abCfg.allow : {};
    const allowGroups = toStringArray(
      rawGp.allowGroups
      || rawGp.allow_groups
      || rawAllow.groups
      || abCfg.allowedGroups
      || abCfg.allowed_groups
      || abCfg.groups
    );
    const gpEnabled = rawGp.enabled !== undefined
      ? Boolean(rawGp.enabled)
      : Boolean(rawAllow.enabled || rawAllow.all || allowGroups.length > 0);
    const nextGp = {
      enabled: gpEnabled,
      allowGroups,
      requireMention: rawGp.requireMention !== false && rawGp.require_mention !== false,
    };
    const curGp = current.groupPolicy || {};
    if (
      Boolean(curGp.enabled) !== nextGp.enabled
      || Boolean(curGp.requireMention) !== nextGp.requireMention
      || JSON.stringify(curGp.allowGroups || []) !== JSON.stringify(nextGp.allowGroups)
    ) {
      patch.groupPolicy = nextGp;
      changed = true;
    }
  }

  const hasExplicitRustDirect = (
    typeof abCfg.rustDirectWs === 'boolean'
    || typeof sl.rustDirectWs === 'boolean'
    || typeof ob.rustDirectWs === 'boolean'
  );
  if (hasExplicitRustDirect) {
    const nextOwner = (abCfg.rustDirectWs === true || sl.rustDirectWs === true || ob.rustDirectWs === true)
      ? 'rust_connector'
      : 'core_direct_ws';
    if ((current.runtime && current.runtime.preferredOwner) !== nextOwner) {
      patch.runtime = { preferredOwner: nextOwner };
      changed = true;
    }
  }

  if (!changed) {
    return {
      ok: true,
      synced: false,
      changed: false,
      reason: 'already_in_sync',
      config: current,
      publicConfig: existing.publicConfig || toPublicPresenceConfig(current),
    };
  }

  const saved = savePresenceConfig({
    dataDir,
    patch,
    allowSecretStorage: false,
    now,
  });
  if (!saved.ok) {
    return {
      ok: false,
      synced: false,
      changed: false,
      code: saved.code || 'SYNC_WRITE_FAILED',
      error: saved.error || '同步写入规范配置失败',
    };
  }
  return {
    ok: true,
    synced: true,
    changed: true,
    config: saved.config,
    publicConfig: saved.publicConfig,
  };
}

/**
 * 事务化安全回滚（P1-11）：
 * 必须在做任何删除或修改之前完整核验：
 *   1. migration-state 与原字节备份存在且 SHA-256 严格一致；
 *   2. 旧配置原件完好，或缺失且 allowRestoreLegacy === true；
 * 任何核验未通过均零副作用拒绝，绝不先删规范配置再报告失败或假成功！
 */
export function rollbackPresenceMigration({
  dataDir,
  allowRestoreLegacy = true,
  forceOverwriteModifiedLegacy = false,
  now = () => Date.now(),
} = {}) {
  if (!dataDir) {
    return { ok: false, rolledBack: false, code: 'DATA_DIR_REQUIRED', error: '未配置数据目录' };
  }
  const statePath = presenceMigrationStatePathOf(dataDir);
  if (!fs.existsSync(statePath)) {
    return { ok: false, rolledBack: false, code: 'NO_MIGRATION_STATE', error: '没有可回滚的迁移记录' };
  }

  let state;
  try {
    state = JSON.parse(fs.readFileSync(statePath, 'utf8').replace(/^\uFEFF/, ''));
  } catch {
    return { ok: false, rolledBack: false, code: 'MIGRATION_STATE_CORRUPT', error: '迁移状态记录损坏，拒绝回滚' };
  }

  if (!state || !state.backupPath || !fs.existsSync(state.backupPath)) {
    return { ok: false, rolledBack: false, code: 'BACKUP_MISSING', error: '迁移备份文件缺失，拒绝破坏性回滚' };
  }

  let backupBuf;
  try {
    backupBuf = fs.readFileSync(state.backupPath);
  } catch {
    return { ok: false, rolledBack: false, code: 'BACKUP_READ_FAILED', error: '迁移备份不可读，中止回滚' };
  }

  const backupSha = sha256Buffer(backupBuf);
  if (!state.sourceSha256 || backupSha !== state.sourceSha256) {
    return { ok: false, rolledBack: false, code: 'BACKUP_CHECKSUM_MISMATCH', error: '备份校验和不匹配，中止回滚' };
  }

  if (!state.sourcePath) {
    return { ok: false, rolledBack: false, code: 'LEGACY_SOURCE_UNKNOWN', error: '迁移记录缺少原件目标，中止回滚' };
  }

  // 前置校验旧原件完整性与可恢复性（此时尚未触碰 presence/config.json！）
  let needRestoreLegacy = false;
  if (fs.existsSync(state.sourcePath)) {
    let curSha;
    try {
      curSha = sha256Buffer(fs.readFileSync(state.sourcePath));
    } catch {
      return { ok: false, rolledBack: false, code: 'LEGACY_SOURCE_UNREADABLE', error: '旧配置原件不可读，中止回滚' };
    }
    if (curSha !== state.sourceSha256) {
      if (!forceOverwriteModifiedLegacy) {
        return {
          ok: false,
          rolledBack: false,
          code: 'LEGACY_SOURCE_MODIFIED',
          error: '旧配置原件在迁移后已被修改，拒绝破坏性回滚',
        };
      }
      needRestoreLegacy = true;
    }
  } else {
    if (!allowRestoreLegacy) {
      return {
        ok: false,
        rolledBack: false,
        code: 'LEGACY_SOURCE_MISSING',
        error: '旧配置原件缺失且未允许从备份恢复，中止回滚并保留现规范配置',
      };
    }
    needRestoreLegacy = true;
  }

  // 全部核验通过后再按可恢复顺序执行：先恢复旧件并复核 -> 再归档现配 -> 最后移除现配并写状态
  const nowMs = now();
  const tsTag = safeTimestampTag(nowMs);
  let legacyRestored = false;

  if (needRestoreLegacy) {
    try {
      atomicWriteFile(state.sourcePath, backupBuf, { mode: PRIVATE_FILE_MODE });
      const verifiedSha = sha256Buffer(fs.readFileSync(state.sourcePath));
      if (verifiedSha !== state.sourceSha256) {
        return { ok: false, rolledBack: false, code: 'LEGACY_RESTORE_VERIFY_FAILED', error: '旧配置恢复后校验失败，保留现规范配置' };
      }
      legacyRestored = true;
    } catch {
      return { ok: false, rolledBack: false, code: 'LEGACY_RESTORE_FAILED', error: '旧配置恢复写入失败，保留现规范配置' };
    }
  }

  const cfgPath = presenceConfigPathOf(dataDir);
  let archivedPresencePath = null;
  if (fs.existsSync(cfgPath)) {
    try {
      const backupsDir = presenceBackupsDirOf(dataDir);
      ensurePrivateDir(backupsDir);
      archivedPresencePath = path.join(backupsDir, `presence-config.pre-rollback.${tsTag}.json`);
      const currentBuf = fs.readFileSync(cfgPath);
      atomicWriteFile(archivedPresencePath, currentBuf, { mode: PRIVATE_FILE_MODE });
      fs.unlinkSync(cfgPath);
    } catch {
      return { ok: false, rolledBack: false, code: 'ROLLBACK_ARCHIVE_FAILED', error: '归档或移除规范配置失败' };
    }
  }

  const rolledBackAt = new Date(nowMs).toISOString();
  try {
    atomicWriteJson(statePath, {
      ...state,
      status: 'rolled_back',
      rolledBackAt,
      archivedPresencePath,
      legacyIntact: true,
      legacyRestored,
    }, { mode: PRIVATE_FILE_MODE });
  } catch {
    return { ok: false, rolledBack: false, code: 'ROLLBACK_STATE_WRITE_FAILED', error: '回滚状态记录写入失败' };
  }

  return {
    ok: true,
    rolledBack: true,
    rolledBackAt,
    legacyIntact: true,
    legacyRestored,
    sourceSha256Prefix: backupSha.slice(0, 12),
  };
}

/**
 * 诚实 6 态状态机解析（P1-14）：
 *   unconfigured | offline | disabled | running | stale | error
 * - 仅考察在规范配置中处于 enabled === true 的通道对应的租约；
 * - 仅当至少一个已启用通道同时具备「新鲜活跃租约」与「真实连接健康信号（connected === true）」时才判 running。
 */
export function resolvePresenceState({
  configExists = false,
  config = null,
  configError = null,
  leases = [],
  channelHealth = null,
  lastError = null,
  nowMs = Date.now(),
} = {}) {
  if (configError || lastError) {
    return {
      state: 'error',
      reason: '配置读取异常或运行时存在未恢复错误',
    };
  }
  if (!configExists || !config) {
    return {
      state: 'unconfigured',
      reason: '未发现规范灵犀配置',
    };
  }
  const c = normalizePresenceConfig(config, nowMs);
  if (!c.enabled) {
    return {
      state: 'disabled',
      reason: '灵犀总开关处于关闭状态',
    };
  }

  const enabledChannelIds = new Set(
    Object.values(c.channels)
      .filter((ch) => ch && ch.enabled === true)
      .map((ch) => ch.id),
  );
  if (enabledChannelIds.size === 0) {
    return {
      state: 'disabled',
      reason: '尚未启用任何外部接入通道',
    };
  }

  const list = Array.isArray(leases) ? leases : [];
  // 只匹配已启用通道的租约，避免未启用/孤儿通道误把整体状态抬成 running
  const relevantLeases = list.filter((l) => l && enabledChannelIds.has(l.channelId));
  const activeLeases = relevantLeases.filter((l) => l.state === 'active' && l.active === true);
  const staleLeases = relevantLeases.filter((l) => l.state === 'stale');

  if (activeLeases.length > 0) {
    const staleGrace = c.runtime.staleGraceMs;
    const freshLeases = activeLeases.filter((l) => {
      const hb = Number(l.lastHeartbeatAtMs || l.acquiredAtMs || 0);
      const exp = Number(l.expiresAtMs || 0);
      return hb > 0 && (nowMs - hb) <= staleGrace && (exp === 0 || nowMs < exp);
    });
    if (freshLeases.length === 0) {
      return { state: 'stale', reason: '已启用通道租约心跳已超过宽限窗' };
    }

    // 检查真实传输连接健康信号（外部 channelHealth 映射或租约本身上报的 transportConnected）
    const healthMap = isPlainObject(channelHealth) ? channelHealth : {};
    const anyConnected = freshLeases.some((l) => {
      const h = healthMap[l.channelId];
      if (isPlainObject(h)) {
        const freshCheck = h.checkedAtMs == null || (nowMs - Number(h.checkedAtMs)) <= staleGrace;
        return h.connected === true && freshCheck;
      }
      return l.transportConnected === true;
    });

    if (anyConnected) {
      return { state: 'running', reason: '已启用通道租约新鲜且传输连接健康' };
    }
    return { state: 'offline', reason: '已启用通道持有租约，但尚未收到真实连接健康确认' };
  }

  if (staleLeases.length > 0) {
    return { state: 'stale', reason: '已启用通道存在已过期租约，等待接管或恢复' };
  }

  return { state: 'offline', reason: '已配置启用，但当前无已启用通道的活跃租约' };
}
