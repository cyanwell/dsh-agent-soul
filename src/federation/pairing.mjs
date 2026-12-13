// src/federation/pairing.mjs —— AgentSoul v4 Wave 7 原生 Ed25519 宿主配对注册表
// ============================================================================
// 核心纪律：
//   1. Core 为每个配对宿主实例分配不透明 hostInstanceId 与 keyId；
//   2. 严格区分 begin / confirm / rotate / revoke 四种动作，拒绝一切未知动作（fail-closed）；
//   3. 绝不存储、绝不接受、绝不返回私钥（仅登记公钥 PEM/SPKI、keyId、SHA-256 短指纹与状态）；
//   4. 旧 peers.json 仅允许导入展示信息（imported_unverified），绝不自动信任；
//   5. 轮换须同时验证旧钥与新钥持有 + 本地用户确认；吊销立即落盘并触发断连与审批作废回调。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { redactHome } from '../util/redact-home.mjs';

export const PAIRING_PROTOCOL_VERSION = 'pair-v1';

export const PAIRING_ACTIONS = Object.freeze([
  'begin',
  'confirm',
  'rotate',
  'revoke',
]);

const PAIRING_ACTION_SET = new Set(PAIRING_ACTIONS);

export const PAIRING_STATUSES = Object.freeze([
  'pending',
  'active',
  'rotated',
  'revoked',
  'imported_unverified',
]);

export const DEFAULT_CHALLENGE_TTL_MS = 5 * 60 * 1000;
export const MAX_CHALLENGE_TTL_MS = 15 * 60 * 1000;
const MAX_STORED_CHALLENGES = 256;

const PRIVATE_KEY_HEADER_RE = /-----\s*BEGIN\b[^-\r\n]*PRIVATE\s+KEY\s*-----/i;

/**
 * RFC 8785 (JCS) 兼容的确定性规范 JSON 序列化。
 * - 对象属性按 UTF-16 code unit 字典序升序排列；
 * - 拒绝非有限数值（NaN/Infinity）与非法类型；
 * - -0 归一为 0。
 */
export function canonicalJson(value) {
  if (value === null) return 'null';
  const t = typeof value;
  if (t === 'boolean') return value ? 'true' : 'false';
  if (t === 'number') {
    if (!Number.isFinite(value)) {
      throw new TypeError('canonicalJson cannot serialize non-finite number');
    }
    return Object.is(value, -0) ? '0' : JSON.stringify(value);
  }
  if (t === 'string') return JSON.stringify(value);
  if (Array.isArray(value)) {
    const items = [];
    for (let i = 0; i < value.length; i += 1) {
      if (value[i] === undefined) {
        items.push('null');
      } else {
        items.push(canonicalJson(value[i]));
      }
    }
    return '[' + items.join(',') + ']';
  }
  if (t === 'object') {
    const keys = Object.keys(value)
      .filter((k) => value[k] !== undefined)
      .sort((a, b) => (a < b ? -1 : (a > b ? 1 : 0)));
    const parts = [];
    for (const k of keys) {
      parts.push(JSON.stringify(k) + ':' + canonicalJson(value[k]));
    }
    return '{' + parts.join(',') + '}';
  }
  throw new TypeError(`canonicalJson unsupported type: ${t}`);
}

export function sha256Hex(input) {
  const buf = Buffer.isBuffer(input) ? input : Buffer.from(String(input), 'utf8');
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function computeConfirmationTokenHash({ challengeId, publicKeyFingerprint, purpose, token }) {
  return sha256Hex(Buffer.from(canonicalJson([
    String(challengeId || ''),
    String(publicKeyFingerprint || ''),
    String(purpose || ''),
    String(token || ''),
  ]), 'utf8'));
}

function timingSafeHexEqual(a, b) {
  if (typeof a !== 'string' || typeof b !== 'string' || !a || a.length !== b.length) return false;
  try {
    return crypto.timingSafeEqual(Buffer.from(a, 'utf8'), Buffer.from(b, 'utf8'));
  } catch {
    return false;
  }
}

function normalizePlatformId(raw) {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (!s) return '';
  if (s === 'agy') return 'antigravity';
  if (s === 'claude' || s === 'claudecode') return 'claude-code';
  return s.replace(/[^a-z0-9._-]+/g, '-').slice(0, 64);
}

function containsForbiddenPrivateKeyField(obj) {
  if (!obj || typeof obj !== 'object') return false;
  const forbiddenKeys = ['privateKey', 'privateKeyPem', 'secretKey', 'privKey', 'private_key', 'secret_key'];
  for (const k of forbiddenKeys) {
    if (Object.prototype.hasOwnProperty.call(obj, k) && obj[k] !== undefined && obj[k] !== null) {
      return true;
    }
  }
  for (const v of Object.values(obj)) {
    if (typeof v === 'string' && PRIVATE_KEY_HEADER_RE.test(v)) return true;
    if (v && typeof v === 'object' && v.type === 'private') return true;
  }
  return false;
}

/**
 * 解析并严格校验 Ed25519 公钥（PEM SPKI 或 KeyObject 或 DER base64）。
 * 严拒私钥或非 Ed25519 密钥。
 */
export function parseEd25519PublicKey(input) {
  if (!input) {
    return { ok: false, code: 'MISSING_PUBLIC_KEY', error: '缺少 Ed25519 公钥' };
  }
  if (typeof input === 'string' && PRIVATE_KEY_HEADER_RE.test(input)) {
    return { ok: false, code: 'PRIVATE_KEY_FORBIDDEN', error: '禁止提交私钥，仅允许登记 Ed25519 公钥' };
  }
  if (typeof input === 'object' && input.type === 'private') {
    return { ok: false, code: 'PRIVATE_KEY_FORBIDDEN', error: '禁止提交私钥 KeyObject，仅允许登记 Ed25519 公钥' };
  }

  let keyObj = null;
  try {
    if (typeof input === 'object' && input.type === 'public' && typeof input.export === 'function') {
      keyObj = input;
    } else if (typeof input === 'string') {
      const trimmed = input.trim();
      if (trimmed.includes('BEGIN PUBLIC KEY')) {
        keyObj = crypto.createPublicKey({ key: trimmed, format: 'pem' });
      } else {
        const der = Buffer.from(trimmed, 'base64');
        if (!der.length) {
          return { ok: false, code: 'INVALID_PUBLIC_KEY', error: '无法解析 Ed25519 公钥' };
        }
        keyObj = crypto.createPublicKey({ key: der, format: 'der', type: 'spki' });
      }
    } else if (Buffer.isBuffer(input)) {
      keyObj = crypto.createPublicKey({ key: input, format: 'der', type: 'spki' });
    } else {
      return { ok: false, code: 'INVALID_PUBLIC_KEY', error: '不支持的公钥输入格式' };
    }
  } catch {
    return { ok: false, code: 'INVALID_PUBLIC_KEY', error: 'Ed25519 公钥格式无效（需要 SPKI PEM/DER）' };
  }

  if (!keyObj || keyObj.type !== 'public') {
    return { ok: false, code: 'PRIVATE_KEY_FORBIDDEN', error: '仅允许提供公钥对象' };
  }
  if (keyObj.asymmetricKeyType !== 'ed25519') {
    return {
      ok: false,
      code: 'UNSUPPORTED_KEY_ALGORITHM',
      error: `仅支持 Ed25519 公钥，当前算法为 ${String(keyObj.asymmetricKeyType || 'unknown')}`,
    };
  }

  const publicKeyPem = String(keyObj.export({ type: 'spki', format: 'pem' })).trim() + '\n';
  const spkiDer = keyObj.export({ type: 'spki', format: 'der' });
  const fingerprintFull = sha256Hex(spkiDer);
  const shortFingerprint = fingerprintFull.slice(0, 16);

  return {
    ok: true,
    keyObj,
    publicKeyPem,
    fingerprintFull,
    shortFingerprint,
    fingerprint: `sha256:${shortFingerprint}`,
  };
}

/**
 * 解码 Ed25519 签名（恰好 64 字节，支持 Buffer / base64 / base64url / 128-hex）。
 */
export function decodeEd25519Signature(sig) {
  if (Buffer.isBuffer(sig)) {
    return sig.length === 64 ? sig : null;
  }
  if (typeof sig !== 'string') return null;
  const s = sig.trim();
  if (!s) return null;
  if (/^[0-9a-f]{128}$/i.test(s)) {
    const buf = Buffer.from(s, 'hex');
    return buf.length === 64 ? buf : null;
  }
  if (/^[A-Za-z0-9+/_=-]+$/.test(s)) {
    const normalized = s.replace(/-/g, '+').replace(/_/g, '/');
    const pad = normalized.length % 4 === 0 ? '' : '='.repeat(4 - (normalized.length % 4));
    const buf = Buffer.from(normalized + pad, 'base64');
    return buf.length === 64 ? buf : null;
  }
  return null;
}

/**
 * 校验 Ed25519 签名（算法参数严格为 null）。
 */
export function verifyEd25519Signature({ publicKeyPem, message, signature }) {
  const parsed = parseEd25519PublicKey(publicKeyPem);
  if (!parsed.ok) return false;
  const sigBuf = decodeEd25519Signature(signature);
  if (!sigBuf) return false;
  const msgBuf = Buffer.isBuffer(message) ? message : Buffer.from(String(message), 'utf8');
  try {
    return crypto.verify(null, msgBuf, parsed.keyObj, sigBuf);
  } catch {
    return false;
  }
}

/**
 * 构造配对/轮换挑战的确定性规范字节载荷。
 */
export function buildPairingChallengePayload({
  protocolVersion = PAIRING_PROTOCOL_VERSION,
  purpose = 'pair',
  coreInstanceId,
  platformId,
  hostInstanceId,
  keyId = '',
  oldKeyId = '',
  publicKeyFingerprint,
  nonce,
  expiresAt,
}) {
  const arr = [
    String(protocolVersion || PAIRING_PROTOCOL_VERSION),
    String(purpose || 'pair'),
    String(coreInstanceId || ''),
    String(platformId || ''),
    String(hostInstanceId || ''),
    String(keyId || ''),
    String(oldKeyId || ''),
    String(publicKeyFingerprint || ''),
    String(nonce || ''),
    String(expiresAt || ''),
  ];
  return Buffer.from(canonicalJson(arr), 'utf8');
}

function atomicWriteJson(filePath, data) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  const tmp = filePath + '.tmp-' + process.pid + '-' + crypto.randomBytes(4).toString('hex');
  fs.writeFileSync(tmp, JSON.stringify(data, null, 2) + '\n', 'utf8');
  fs.renameSync(tmp, filePath);
}

function sanitizeLabel(raw, fallback) {
  const s = String(raw == null ? '' : raw).trim();
  if (!s) return fallback;
  return redactHome(s).slice(0, 80);
}

function publicHostView(rec) {
  if (!rec) return null;
  return {
    hostInstanceId: rec.hostInstanceId,
    platformId: rec.platformId,
    label: rec.label || rec.platformId,
    keyId: rec.keyId || null,
    publicKeyPem: rec.publicKeyPem || null,
    fingerprint: rec.fingerprint || null,
    shortFingerprint: rec.shortFingerprint || null,
    fingerprintFull: rec.fingerprintFull || null,
    status: rec.status,
    trusted: Boolean(rec.trusted && rec.status === 'active'),
    legacyImported: Boolean(rec.legacyImported),
    pairedAt: rec.pairedAt || null,
    updatedAt: rec.updatedAt || null,
    rotatedAt: rec.rotatedAt || null,
    revokedAt: rec.revokedAt || null,
    revokeReason: rec.revokeReason || null,
    keyHistory: Array.isArray(rec.keyHistory)
      ? rec.keyHistory.map((k) => ({
          keyId: k.keyId,
          fingerprint: k.fingerprint,
          shortFingerprint: k.shortFingerprint,
          status: k.status,
          pairedAt: k.pairedAt || null,
          rotatedAt: k.rotatedAt || null,
          revokedAt: k.revokedAt || null,
        }))
      : [],
  };
}

/**
 * 创建原生 Ed25519 宿主配对注册表。
 */
export function createPairingRegistry({
  dataDir = null,
  coreInstanceId = null,
  readonly = undefined,
  challengeTtlMs = DEFAULT_CHALLENGE_TTL_MS,
  onRevoke = null,
  onRotate = null,
  onIssueConfirmationToken = null,
  nowFn = Date.now,
  log = () => {},
} = {}) {
  const registryFile = dataDir
    ? path.join(path.resolve(dataDir), 'federation', 'pairing-registry.json')
    : null;

  const isReadonly = () => {
    if (typeof readonly === 'function') return Boolean(readonly());
    if (typeof readonly === 'boolean') return readonly;
    return readonlyEnabled();
  };

  const nowMs = () => {
    const t = Number(nowFn());
    return Number.isFinite(t) ? t : Date.now();
  };
  const nowIso = (ms = nowMs()) => new Date(ms).toISOString();

  let resolvedCoreInstanceId = coreInstanceId
    ? String(coreInstanceId).trim()
    : ('core_' + crypto.randomBytes(8).toString('hex'));

  // hostInstanceId -> record
  const hosts = new Map();
  // challengeId -> challenge record
  const challenges = new Map();
  // 仅内存持有、供受信本地 UI 通道单次领取的 confirmationToken（绝不落盘）
  const pendingUiConfirmationTokens = new Map();
  const revokeListeners = new Set();
  const rotateListeners = new Set();

  if (typeof onRevoke === 'function') revokeListeners.add(onRevoke);
  if (typeof onRotate === 'function') rotateListeners.add(onRotate);

  function loadFromDisk() {
    if (!registryFile || !fs.existsSync(registryFile)) return;
    try {
      const raw = JSON.parse(fs.readFileSync(registryFile, 'utf8').replace(/^\uFEFF/, ''));
      if (raw && typeof raw.coreInstanceId === 'string' && raw.coreInstanceId.trim() && !coreInstanceId) {
        resolvedCoreInstanceId = raw.coreInstanceId.trim();
      }
      if (raw && Array.isArray(raw.hosts)) {
        for (const h of raw.hosts) {
          if (!h || typeof h.hostInstanceId !== 'string' || !h.hostInstanceId.trim()) continue;
          // 落盘加载时绝不信任未带合法 Ed25519 公钥的 active 记录
          let trusted = false;
          let status = PAIRING_STATUSES.includes(h.status) ? h.status : 'imported_unverified';
          if (status === 'active') {
            const check = parseEd25519PublicKey(h.publicKeyPem);
            if (check.ok && h.keyId) {
              trusted = true;
            } else {
              status = 'imported_unverified';
              trusted = false;
            }
          }
          hosts.set(h.hostInstanceId, {
            hostInstanceId: h.hostInstanceId,
            platformId: normalizePlatformId(h.platformId) || 'unknown',
            label: sanitizeLabel(h.label, h.platformId || h.hostInstanceId),
            keyId: h.keyId || null,
            publicKeyPem: h.publicKeyPem || null,
            fingerprint: h.fingerprint || null,
            shortFingerprint: h.shortFingerprint || null,
            fingerprintFull: h.fingerprintFull || null,
            status,
            trusted,
            legacyImported: Boolean(h.legacyImported),
            pairedAt: h.pairedAt || null,
            updatedAt: h.updatedAt || null,
            rotatedAt: h.rotatedAt || null,
            revokedAt: h.revokedAt || null,
            revokeReason: h.revokeReason || null,
            keyHistory: Array.isArray(h.keyHistory) ? h.keyHistory : [],
          });
        }
      }
      if (raw && Array.isArray(raw.challenges)) {
        for (const c of raw.challenges) {
          if (!c || typeof c.challengeId !== 'string' || !c.challengeId.trim()) continue;
          challenges.set(c.challengeId, { ...c });
        }
      }
    } catch (e) {
      log('[pairing] 加载配对注册表失败: ' + redactHome(String((e && e.message) || e)));
    }
  }

  function pruneChallenges() {
    if (challenges.size <= MAX_STORED_CHALLENGES) return;
    const entries = [...challenges.entries()].sort((a, b) => Date.parse(a[1].issuedAt || 0) - Date.parse(b[1].issuedAt || 0));
    while (entries.length > MAX_STORED_CHALLENGES) {
      const [cid] = entries.shift();
      challenges.delete(cid);
    }
  }

  function saveToDisk() {
    if (!registryFile) return false;
    if (isReadonly()) return false;
    pruneChallenges();
    atomicWriteJson(registryFile, {
      version: 1,
      protocolVersion: PAIRING_PROTOCOL_VERSION,
      coreInstanceId: resolvedCoreInstanceId,
      updatedAt: nowIso(),
      hosts: [...hosts.values()].map(publicHostView),
      challenges: [...challenges.values()],
    });
    return true;
  }

  loadFromDisk();

  function emitRevoke(event) {
    for (const fn of revokeListeners) {
      try { fn(event); } catch (e) {
        log('[pairing] onRevoke listener error: ' + redactHome(String((e && e.message) || e)));
      }
    }
  }

  function emitRotate(event) {
    for (const fn of rotateListeners) {
      try { fn(event); } catch (e) {
        log('[pairing] onRotate listener error: ' + redactHome(String((e && e.message) || e)));
      }
    }
  }

  /**
   * 导入旧 peers.json 的展示信息（绝不自动信任，必须重新证明持有并由本地用户确认）。
   */
  function importLegacyPeers(peersInput) {
    if (isReadonly()) {
      return { ok: false, statusCode: 403, code: 'SOUL_READONLY', error: '只读模式下禁止导入配对展示信息' };
    }
    let rows = [];
    if (typeof peersInput === 'string') {
      if (!fs.existsSync(peersInput)) {
        return { ok: false, statusCode: 404, code: 'LEGACY_PEERS_NOT_FOUND', error: '旧 peers.json 文件不存在' };
      }
      try {
        const parsed = JSON.parse(fs.readFileSync(peersInput, 'utf8').replace(/^\uFEFF/, ''));
        rows = Array.isArray(parsed && parsed.peers) ? parsed.peers : (Array.isArray(parsed) ? parsed : []);
      } catch {
        return { ok: false, statusCode: 400, code: 'INVALID_LEGACY_PEERS', error: '旧 peers.json 解析失败' };
      }
    } else if (Array.isArray(peersInput)) {
      rows = peersInput;
    } else if (peersInput && Array.isArray(peersInput.peers)) {
      rows = peersInput.peers;
    } else {
      return { ok: false, statusCode: 400, code: 'INVALID_LEGACY_PEERS', error: '无效的旧 peers 数据源' };
    }

    const imported = [];
    const ts = nowIso();
    for (const r of rows) {
      if (!r || typeof r !== 'object') continue;
      const platformId = normalizePlatformId(r.platform || r.id);
      if (!platformId || platformId === 'broadcast') continue;
      const legacyId = 'legacy_' + sha256Hex(`${platformId}:${String(r.id || '')}`).slice(0, 12);
      if (hosts.has(legacyId)) continue;
      const rec = {
        hostInstanceId: legacyId,
        platformId,
        label: sanitizeLabel(r.label, platformId),
        keyId: null,
        publicKeyPem: null,
        fingerprint: null,
        shortFingerprint: null,
        fingerprintFull: null,
        status: 'imported_unverified',
        trusted: false,
        legacyImported: true,
        pairedAt: null,
        updatedAt: ts,
        rotatedAt: null,
        revokedAt: null,
        revokeReason: null,
        keyHistory: [],
      };
      hosts.set(legacyId, rec);
      imported.push(publicHostView(rec));
    }
    if (imported.length) saveToDisk();
    return {
      ok: true,
      statusCode: 200,
      importedCount: imported.length,
      autoTrusted: false,
      hosts: imported,
    };
  }

  /**
   * 严格动作状态机：POST /api/harnesses/:id/pair
   * 仅接受 begin / confirm / rotate / revoke；未知动作一律 fail-closed 拒绝。
   */
  function handlePairAction(rawPlatformId, body = {}, opts = {}) {
    if (isReadonly() || opts.readonly === true) {
      return {
        ok: false,
        statusCode: 403,
        code: 'SOUL_READONLY',
        error: '只读模式下禁止修改宿主配对注册表',
      };
    }

    const input = body && typeof body === 'object' ? body : {};
    if (containsForbiddenPrivateKeyField(input)) {
      return {
        ok: false,
        statusCode: 400,
        code: 'PRIVATE_KEY_FORBIDDEN',
        error: '安全红线：禁止向配对接口传递或存储私钥',
      };
    }

    const platformId = normalizePlatformId(rawPlatformId || input.platformId);
    if (!platformId) {
      return { ok: false, statusCode: 400, code: 'INVALID_PLATFORM_ID', error: '缺少合法的宿主平台 ID' };
    }

    const action = String(input.action || '').trim().toLowerCase();
    if (!PAIRING_ACTION_SET.has(action)) {
      return {
        ok: false,
        statusCode: 400,
        code: 'UNKNOWN_PAIR_ACTION',
        allowedActions: [...PAIRING_ACTIONS],
        error: `不支持的配对操作：${action || '(empty)'}，仅允许 begin / confirm / rotate / revoke`,
      };
    }

    // ── ACTION 1: begin ────────────────────────────────────────────────────
    if (action === 'begin') {
      const purpose = String(input.purpose || 'pair').trim().toLowerCase();
      if (purpose !== 'pair' && purpose !== 'rotate') {
        return {
          ok: false,
          statusCode: 400,
          code: 'INVALID_CHALLENGE_PURPOSE',
          error: 'begin 仅支持 purpose 为 pair 或 rotate',
        };
      }

      const pubParsed = parseEd25519PublicKey(input.publicKey || input.publicKeyPem || input.newPublicKey);
      if (!pubParsed.ok) {
        return { ok: false, statusCode: 400, code: pubParsed.code, error: pubParsed.error };
      }

      let hostInstanceId = '';
      let oldKeyId = '';
      if (purpose === 'rotate') {
        hostInstanceId = String(input.hostInstanceId || '').trim();
        const existing = hostInstanceId ? hosts.get(hostInstanceId) : null;
        if (!existing) {
          return { ok: false, statusCode: 404, code: 'HOST_NOT_FOUND', error: '找不到要轮换密钥的宿主实例' };
        }
        if (existing.platformId !== platformId) {
          return { ok: false, statusCode: 403, code: 'PLATFORM_MISMATCH', error: '宿主实例与平台不匹配' };
        }
        if (existing.status !== 'active' || !existing.trusted) {
          return { ok: false, statusCode: 409, code: 'HOST_NOT_ACTIVE', error: '仅 active 状态宿主允许密钥轮换，已吊销宿主须重新配对' };
        }
        if (existing.fingerprintFull === pubParsed.fingerprintFull) {
          return { ok: false, statusCode: 409, code: 'SAME_KEY_ROTATION', error: '新公钥与当前公钥相同，无法轮换' };
        }
        oldKeyId = existing.keyId || '';
      } else {
        // 允许升级已导入的未验证展示项（仍分配全新不透明 hostInstanceId 或保留安全 ID）
        hostInstanceId = 'host_' + crypto.randomBytes(8).toString('hex');
      }

      const keyId = 'key_' + crypto.randomBytes(6).toString('hex');
      const challengeId = 'chg_' + crypto.randomBytes(8).toString('hex');
      const nonce = crypto.randomBytes(24).toString('hex');
      const rawTtl = Number(input.ttlMs);
      const effectiveTtl = Number.isFinite(rawTtl) && rawTtl > 0
        ? Math.min(Math.max(1000, Math.floor(rawTtl)), MAX_CHALLENGE_TTL_MS)
        : Math.min(Math.max(1000, Number(challengeTtlMs) || DEFAULT_CHALLENGE_TTL_MS), MAX_CHALLENGE_TTL_MS);

      const issuedMs = nowMs();
      const issuedAt = nowIso(issuedMs);
      const expiresAt = nowIso(issuedMs + effectiveTtl);

      const payloadBuf = buildPairingChallengePayload({
        protocolVersion: PAIRING_PROTOCOL_VERSION,
        purpose,
        coreInstanceId: resolvedCoreInstanceId,
        platformId,
        hostInstanceId,
        keyId,
        oldKeyId,
        publicKeyFingerprint: pubParsed.fingerprintFull,
        nonce,
        expiresAt,
      });

      const confirmationToken = 'cft_' + crypto.randomBytes(24).toString('hex');
      const confirmationTokenHash = computeConfirmationTokenHash({
        challengeId,
        publicKeyFingerprint: pubParsed.fingerprintFull,
        purpose,
        token: confirmationToken,
      });

      const challengeRec = {
        challengeId,
        protocolVersion: PAIRING_PROTOCOL_VERSION,
        purpose,
        coreInstanceId: resolvedCoreInstanceId,
        platformId,
        hostInstanceId,
        label: sanitizeLabel(input.label, platformId),
        keyId,
        oldKeyId: oldKeyId || null,
        publicKeyPem: pubParsed.publicKeyPem,
        fingerprint: pubParsed.fingerprint,
        shortFingerprint: pubParsed.shortFingerprint,
        fingerprintFull: pubParsed.fingerprintFull,
        nonce,
        issuedAt,
        expiresAt,
        confirmationTokenHash,
        confirmationConsumedAt: null,
        consumedAt: null,
        invalidatedAt: null,
      };

      challenges.set(challengeId, challengeRec);
      pendingUiConfirmationTokens.set(challengeId, {
        token: confirmationToken,
        expiresAt,
        purpose,
        publicKeyFingerprint: pubParsed.fingerprintFull,
      });
      saveToDisk();

      if (typeof onIssueConfirmationToken === 'function') {
        try {
          onIssueConfirmationToken({
            challengeId,
            platformId,
            hostInstanceId,
            purpose,
            publicKeyFingerprint: pubParsed.fingerprintFull,
            shortFingerprint: pubParsed.shortFingerprint,
            confirmationToken,
            expiresAt,
          });
        } catch (e) {
          log('[pairing] onIssueConfirmationToken error: ' + redactHome(String((e && e.message) || e)));
        }
      }

      return {
        ok: true,
        statusCode: 200,
        action: 'begin',
        status: 'pending',
        protocolVersion: PAIRING_PROTOCOL_VERSION,
        purpose,
        challengeId,
        coreInstanceId: resolvedCoreInstanceId,
        platformId,
        hostInstanceId,
        keyId,
        ...(oldKeyId ? { oldKeyId } : {}),
        publicKeyFingerprint: pubParsed.fingerprintFull,
        fingerprint: pubParsed.fingerprint,
        shortFingerprint: pubParsed.shortFingerprint,
        nonce,
        issuedAt,
        expiresAt,
        challengePayload: payloadBuf.toString('utf8'),
        uiConfirmationRequired: true,
        ...(opts.trustedLocalUi === true ? { confirmationToken } : {}),
      };
    }

    // ── ACTION 2: confirm ──────────────────────────────────────────────────
    if (action === 'confirm') {
      const challengeId = String(input.challengeId || '').trim();
      if (!challengeId) {
        return { ok: false, statusCode: 400, code: 'MISSING_CHALLENGE_ID', error: '缺少 challengeId' };
      }
      const chg = challenges.get(challengeId);
      if (!chg) {
        return { ok: false, statusCode: 404, code: 'CHALLENGE_NOT_FOUND', error: '配对挑战不存在' };
      }
      if (chg.platformId !== platformId) {
        return { ok: false, statusCode: 403, code: 'PLATFORM_MISMATCH', error: '配对挑战不属于当前平台' };
      }
      if (chg.purpose !== 'pair') {
        return { ok: false, statusCode: 409, code: 'CHALLENGE_PURPOSE_MISMATCH', error: '该挑战仅用于密钥轮换，不能用于 confirm' };
      }
      if (chg.invalidatedAt) {
        return { ok: false, statusCode: 409, code: 'CHALLENGE_INVALIDATED', error: '该配对挑战已被作废' };
      }
      if (chg.consumedAt) {
        return { ok: false, statusCode: 409, code: 'CHALLENGE_ALREADY_CONSUMED', error: '配对挑战为单次使用，已被消费' };
      }
      const expMs = Date.parse(chg.expiresAt);
      if (!Number.isFinite(expMs) || nowMs() >= expMs) {
        return { ok: false, statusCode: 410, code: 'CHALLENGE_EXPIRED', error: '配对挑战已过期，请重新发起 begin' };
      }
      const presentedConfirmToken = typeof input.confirmationToken === 'string'
        ? input.confirmationToken.trim()
        : (typeof opts.confirmationToken === 'string' ? opts.confirmationToken.trim() : '');
      if (!presentedConfirmToken || !chg.confirmationTokenHash || chg.confirmationConsumedAt) {
        return {
          ok: false,
          statusCode: 403,
          code: 'UI_CONFIRMATION_REQUIRED',
          error: '必须提供服务端经受信本地 UI 通道签发的单次 confirmationToken（拒绝仅凭裸布尔自报确认）',
        };
      }
      const presentedHash = computeConfirmationTokenHash({
        challengeId: chg.challengeId,
        publicKeyFingerprint: chg.fingerprintFull,
        purpose: chg.purpose,
        token: presentedConfirmToken,
      });
      if (!timingSafeHexEqual(presentedHash, chg.confirmationTokenHash)) {
        return {
          ok: false,
          statusCode: 403,
          code: 'UI_CONFIRMATION_REQUIRED',
          error: 'confirmationToken 无效或与当前挑战/公钥指纹/用途不匹配',
        };
      }
      if (!input.signature) {
        return { ok: false, statusCode: 401, code: 'SIGNATURE_REQUIRED', error: '缺少对配对挑战的 Ed25519 持有证明签名' };
      }

      const payloadBuf = buildPairingChallengePayload({
        protocolVersion: chg.protocolVersion,
        purpose: chg.purpose,
        coreInstanceId: chg.coreInstanceId,
        platformId: chg.platformId,
        hostInstanceId: chg.hostInstanceId,
        keyId: chg.keyId,
        oldKeyId: chg.oldKeyId || '',
        publicKeyFingerprint: chg.fingerprintFull,
        nonce: chg.nonce,
        expiresAt: chg.expiresAt,
      });

      const sigValid = verifyEd25519Signature({
        publicKeyPem: chg.publicKeyPem,
        message: payloadBuf,
        signature: input.signature,
      });
      if (!sigValid) {
        return { ok: false, statusCode: 401, code: 'INVALID_SIGNATURE', error: 'Ed25519 挑战签名验证失败' };
      }

      const ts = nowIso();
      chg.consumedAt = ts;
      chg.confirmationConsumedAt = ts;
      pendingUiConfirmationTokens.delete(chg.challengeId);

      const hostRec = {
        hostInstanceId: chg.hostInstanceId,
        platformId: chg.platformId,
        label: sanitizeLabel(input.label || chg.label, chg.platformId),
        keyId: chg.keyId,
        publicKeyPem: chg.publicKeyPem,
        fingerprint: chg.fingerprint,
        shortFingerprint: chg.shortFingerprint,
        fingerprintFull: chg.fingerprintFull,
        status: 'active',
        trusted: true,
        legacyImported: false,
        pairedAt: ts,
        updatedAt: ts,
        rotatedAt: null,
        revokedAt: null,
        revokeReason: null,
        keyHistory: [],
      };

      hosts.set(hostRec.hostInstanceId, hostRec);
      saveToDisk();

      return {
        ok: true,
        statusCode: 200,
        action: 'confirm',
        coreInstanceId: resolvedCoreInstanceId,
        ...publicHostView(hostRec),
      };
    }

    // ── ACTION 3: rotate ───────────────────────────────────────────────────
    if (action === 'rotate') {
      const challengeId = String(input.challengeId || '').trim();
      if (!challengeId) {
        return { ok: false, statusCode: 400, code: 'MISSING_CHALLENGE_ID', error: '密钥轮换需要先通过 begin(purpose=rotate) 获取 challengeId' };
      }
      const chg = challenges.get(challengeId);
      if (!chg) {
        return { ok: false, statusCode: 404, code: 'CHALLENGE_NOT_FOUND', error: '轮换挑战不存在' };
      }
      if (chg.platformId !== platformId) {
        return { ok: false, statusCode: 403, code: 'PLATFORM_MISMATCH', error: '轮换挑战不属于当前平台' };
      }
      if (chg.purpose !== 'rotate') {
        return { ok: false, statusCode: 409, code: 'CHALLENGE_PURPOSE_MISMATCH', error: '该挑战用途不是 rotate' };
      }
      if (chg.invalidatedAt) {
        return { ok: false, statusCode: 409, code: 'CHALLENGE_INVALIDATED', error: '该轮换挑战已被作废' };
      }
      if (chg.consumedAt) {
        return { ok: false, statusCode: 409, code: 'CHALLENGE_ALREADY_CONSUMED', error: '轮换挑战已被消费' };
      }
      const expMs = Date.parse(chg.expiresAt);
      if (!Number.isFinite(expMs) || nowMs() >= expMs) {
        return { ok: false, statusCode: 410, code: 'CHALLENGE_EXPIRED', error: '轮换挑战已过期' };
      }

      const existing = hosts.get(chg.hostInstanceId);
      if (!existing) {
        return { ok: false, statusCode: 404, code: 'HOST_NOT_FOUND', error: '目标宿主实例不存在' };
      }
      if (existing.status !== 'active' || !existing.trusted) {
        return { ok: false, statusCode: 409, code: 'HOST_NOT_ACTIVE', error: '宿主当前非 active 状态，无法轮换密钥' };
      }
      if (existing.keyId !== chg.oldKeyId) {
        return { ok: false, statusCode: 409, code: 'OLD_KEY_CHANGED', error: '宿主当前活跃密钥已变化，请重新发起轮换挑战' };
      }
      const presentedConfirmToken = typeof input.confirmationToken === 'string'
        ? input.confirmationToken.trim()
        : (typeof opts.confirmationToken === 'string' ? opts.confirmationToken.trim() : '');
      if (!presentedConfirmToken || !chg.confirmationTokenHash || chg.confirmationConsumedAt) {
        return {
          ok: false,
          statusCode: 403,
          code: 'UI_CONFIRMATION_REQUIRED',
          error: '密钥轮换必须提供服务端经受信本地 UI 通道签发的单次 confirmationToken（拒绝仅凭裸布尔自报确认）',
        };
      }
      const presentedHash = computeConfirmationTokenHash({
        challengeId: chg.challengeId,
        publicKeyFingerprint: chg.fingerprintFull,
        purpose: chg.purpose,
        token: presentedConfirmToken,
      });
      if (!timingSafeHexEqual(presentedHash, chg.confirmationTokenHash)) {
        return {
          ok: false,
          statusCode: 403,
          code: 'UI_CONFIRMATION_REQUIRED',
          error: '轮换 confirmationToken 无效或与当前挑战/新公钥指纹不匹配',
        };
      }
      if (!input.oldSignature || !input.newSignature) {
        return {
          ok: false,
          statusCode: 401,
          code: 'DUAL_SIGNATURE_REQUIRED',
          error: '密钥轮换必须同时提供旧密钥签名（oldSignature）与新密钥签名（newSignature）',
        };
      }

      const payloadBuf = buildPairingChallengePayload({
        protocolVersion: chg.protocolVersion,
        purpose: chg.purpose,
        coreInstanceId: chg.coreInstanceId,
        platformId: chg.platformId,
        hostInstanceId: chg.hostInstanceId,
        keyId: chg.keyId,
        oldKeyId: chg.oldKeyId || '',
        publicKeyFingerprint: chg.fingerprintFull,
        nonce: chg.nonce,
        expiresAt: chg.expiresAt,
      });

      const oldOk = verifyEd25519Signature({
        publicKeyPem: existing.publicKeyPem,
        message: payloadBuf,
        signature: input.oldSignature,
      });
      if (!oldOk) {
        return { ok: false, statusCode: 401, code: 'INVALID_OLD_KEY_SIGNATURE', error: '旧密钥 Ed25519 签名验证失败' };
      }

      const newOk = verifyEd25519Signature({
        publicKeyPem: chg.publicKeyPem,
        message: payloadBuf,
        signature: input.newSignature,
      });
      if (!newOk) {
        return { ok: false, statusCode: 401, code: 'INVALID_NEW_KEY_SIGNATURE', error: '新密钥 Ed25519 签名验证失败' };
      }

      const ts = nowIso();
      chg.consumedAt = ts;
      chg.confirmationConsumedAt = ts;
      pendingUiConfirmationTokens.delete(chg.challengeId);

      const previousKeyId = existing.keyId;
      existing.keyHistory = Array.isArray(existing.keyHistory) ? existing.keyHistory : [];
      existing.keyHistory.push({
        keyId: existing.keyId,
        fingerprint: existing.fingerprint,
        shortFingerprint: existing.shortFingerprint,
        status: 'rotated',
        pairedAt: existing.pairedAt,
        rotatedAt: ts,
      });
      existing.keyId = chg.keyId;
      existing.publicKeyPem = chg.publicKeyPem;
      existing.fingerprint = chg.fingerprint;
      existing.shortFingerprint = chg.shortFingerprint;
      existing.fingerprintFull = chg.fingerprintFull;
      existing.rotatedAt = ts;
      existing.updatedAt = ts;

      saveToDisk();

      const rotateEvent = {
        coreInstanceId: resolvedCoreInstanceId,
        hostInstanceId: existing.hostInstanceId,
        platformId: existing.platformId,
        previousKeyId,
        keyId: existing.keyId,
        shortFingerprint: existing.shortFingerprint,
        rotatedAt: ts,
      };
      emitRotate(rotateEvent);

      return {
        ok: true,
        statusCode: 200,
        action: 'rotate',
        previousKeyId,
        coreInstanceId: resolvedCoreInstanceId,
        ...publicHostView(existing),
      };
    }

    // ── ACTION 4: revoke ───────────────────────────────────────────────────
    const targetHostId = String(input.hostInstanceId || '').trim();
    const targetKeyId = String(input.keyId || '').trim();
    let rec = targetHostId ? hosts.get(targetHostId) : null;
    if (!rec && targetKeyId) {
      for (const h of hosts.values()) {
        if (h.keyId === targetKeyId) {
          rec = h;
          break;
        }
      }
    }
    if (!rec) {
      return { ok: false, statusCode: 404, code: 'HOST_NOT_FOUND', error: '找不到要吊销的宿主实例' };
    }
    if (rec.platformId !== platformId) {
      return { ok: false, statusCode: 403, code: 'PLATFORM_MISMATCH', error: '宿主实例与平台不匹配，拒绝吊销' };
    }

    const ts = nowIso();
    const reason = sanitizeLabel(input.reason, 'user-revoked');
    const revokedKeyId = rec.keyId;
    if (rec.keyId) {
      rec.keyHistory = Array.isArray(rec.keyHistory) ? rec.keyHistory : [];
      rec.keyHistory.push({
        keyId: rec.keyId,
        fingerprint: rec.fingerprint,
        shortFingerprint: rec.shortFingerprint,
        status: 'revoked',
        pairedAt: rec.pairedAt,
        revokedAt: ts,
      });
    }
    rec.status = 'revoked';
    rec.trusted = false;
    rec.revokedAt = ts;
    rec.revokeReason = reason;
    rec.updatedAt = ts;

    // 立即作废该宿主关联的所有未消费挑战
    for (const c of challenges.values()) {
      if (c.hostInstanceId === rec.hostInstanceId && !c.consumedAt && !c.invalidatedAt) {
        c.invalidatedAt = ts;
        pendingUiConfirmationTokens.delete(c.challengeId);
      }
    }

    saveToDisk();

    const revokeEvent = {
      coreInstanceId: resolvedCoreInstanceId,
      hostInstanceId: rec.hostInstanceId,
      platformId: rec.platformId,
      keyId: revokedKeyId,
      revokedAt: ts,
      reason,
    };
    emitRevoke(revokeEvent);

    return {
      ok: true,
      statusCode: 200,
      action: 'revoke',
      coreInstanceId: resolvedCoreInstanceId,
      ...publicHostView(rec),
    };
  }

  /**
   * 诊断宿主密钥状态，供协调引擎严格验签使用。
   */
  function diagnoseHostKey(hostInstanceId, expectedKeyId = null) {
    const id = String(hostInstanceId || '').trim();
    if (!id) return { ok: false, code: 'UNPAIRED_HOST', statusCode: 401, error: '缺少 hostInstanceId' };
    const rec = hosts.get(id);
    if (!rec) {
      return { ok: false, code: 'UNPAIRED_HOST', statusCode: 401, error: '宿主实例未完成配对' };
    }
    if (rec.status === 'revoked') {
      return { ok: false, code: 'KEY_REVOKED', statusCode: 401, error: '宿主配对密钥已吊销', revokedAt: rec.revokedAt };
    }
    if (rec.status !== 'active' || !rec.trusted || !rec.publicKeyPem || !rec.keyId) {
      return {
        ok: false,
        code: 'UNPAIRED_HOST',
        statusCode: 401,
        error: `宿主当前状态为 ${rec.status}，未建立可信 Ed25519 配对`,
      };
    }
    if (expectedKeyId && String(expectedKeyId).trim() !== rec.keyId) {
      return {
        ok: false,
        code: 'KEY_MISMATCH',
        statusCode: 401,
        error: '签名使用的 keyId 与当前活跃配对密钥不匹配（可能已轮换）',
      };
    }
    return {
      ok: true,
      hostInstanceId: rec.hostInstanceId,
      platformId: rec.platformId,
      keyId: rec.keyId,
      publicKeyPem: rec.publicKeyPem,
      fingerprint: rec.fingerprint,
      shortFingerprint: rec.shortFingerprint,
      fingerprintFull: rec.fingerprintFull,
    };
  }

  function getActiveKey(hostInstanceId, expectedKeyId = null) {
    const diag = diagnoseHostKey(hostInstanceId, expectedKeyId);
    return diag.ok ? diag : null;
  }

  function getHost(hostInstanceId) {
    const rec = hosts.get(String(hostInstanceId || '').trim());
    return publicHostView(rec);
  }

  function listHosts({ platformId = null, status = null, includeLegacy = true } = {}) {
    const pFilter = platformId ? normalizePlatformId(platformId) : null;
    const sFilter = status ? String(status).trim().toLowerCase() : null;
    const out = [];
    for (const rec of hosts.values()) {
      if (!includeLegacy && rec.legacyImported) continue;
      if (pFilter && rec.platformId !== pFilter) continue;
      if (sFilter && rec.status !== sFilter) continue;
      out.push(publicHostView(rec));
    }
    return out;
  }

  function addRevokeListener(fn) {
    if (typeof fn === 'function') revokeListeners.add(fn);
    return () => revokeListeners.delete(fn);
  }

  function addRotateListener(fn) {
    if (typeof fn === 'function') rotateListeners.add(fn);
    return () => rotateListeners.delete(fn);
  }

  /**
   * 仅限受信本地 UI 通道领取指定挑战的一次性 confirmationToken（绝不面向外部普通请求开放）。
   */
  function issueUiConfirmationToken(challengeId, { trustedLocalUi = false } = {}) {
    if (trustedLocalUi !== true) {
      return { ok: false, statusCode: 403, code: 'TRUSTED_LOCAL_UI_REQUIRED', error: '仅受信本地 UI 通道可领取确认令牌' };
    }
    const cid = String(challengeId || '').trim();
    const chg = challenges.get(cid);
    const pending = pendingUiConfirmationTokens.get(cid);
    if (!chg || !pending || chg.consumedAt || chg.invalidatedAt || chg.confirmationConsumedAt) {
      return { ok: false, statusCode: 404, code: 'CONFIRMATION_TOKEN_UNAVAILABLE', error: '挑战不存在或确认令牌已失效' };
    }
    const expMs = Date.parse(chg.expiresAt);
    if (!Number.isFinite(expMs) || nowMs() >= expMs) {
      pendingUiConfirmationTokens.delete(cid);
      return { ok: false, statusCode: 410, code: 'CHALLENGE_EXPIRED', error: '配对挑战已过期' };
    }
    return {
      ok: true,
      statusCode: 200,
      challengeId: cid,
      purpose: chg.purpose,
      publicKeyFingerprint: chg.fingerprintFull,
      shortFingerprint: chg.shortFingerprint,
      confirmationToken: pending.token,
      expiresAt: chg.expiresAt,
    };
  }

  return {
    getCoreInstanceId: () => resolvedCoreInstanceId,
    handlePairAction,
    issueUiConfirmationToken,
    importLegacyPeers,
    diagnoseHostKey,
    getActiveKey,
    getHost,
    listHosts,
    addRevokeListener,
    addRotateListener,
    files: Object.freeze({ registryFile }),
  };
}
