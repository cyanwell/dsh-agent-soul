// 能力注册表 —— v4 认识「能力」，不认识「宿主」
//
// ★ 这是整个解耦的核心数据结构。
//   v4 说「有人会换气吗」，DSH 插件举手，Codex 适配器不举手（它没这个能力）。
//   **v4 的主程序里一次都不该出现 'dsh' 这个词。**
//
// ★ 一个宿主连上来的第一件事是 hello，自报能力和状态：
//   {"type":"hello","host":"dsh","caps":["followup","huanqi","pruner"],
//    "meta":{"contextWindow":1048576,"contextTokens":482000,"turnId":"..."}}
//
// ★ 之后它每轮可以再报 state：
//   {"type":"state","contextTokens":...,"contextWindow":...,"turnId":...,"outputTokens":0}
//   **这就是「检测宿主上下文污染」的数据源** —— v4 拿它来判断思考是否在退化。

import crypto from 'node:crypto';

let seq = 0;
let epochSeq = 0;

export const CONTROL_V2_PROTOCOL_VERSION = 'control-v2';
export const CONTROL_V2_SUBPROTOCOL = 'agent-soul.control.v2';
export const CONTROL_V2_MAX_FRAME_BYTES = 65536;
export const DEFAULT_HEARTBEAT_INTERVAL_MS = 15000;
export const DEFAULT_LEASE_TTL_MS = 45000;
const DEFAULT_FIRST_FRAME_TIMEOUT_MS = 5000;
const DEFAULT_AUTH_TIMEOUT_MS = 10000;
const DEFAULT_RATE_WINDOW_MS = 10000;
const DEFAULT_RATE_MAX_FRAMES = 120;
const DEFAULT_NONCE_TTL_MS = 5 * 60 * 1000;
const MAX_USED_NONCES = 4096;

/**
 * 构造 Wave 7 control-v2 挑战响应规范签名载荷（UTF-8 确定性 JSON 数组）。
 * 绑定：[coreInstanceId, serverNonce, clientNonce, connectionEpoch, protocolVersion, hostInstanceId, keyId]
 */
export function buildControlAuthPayload({
  coreInstanceId,
  serverNonce,
  clientNonce,
  connectionEpoch,
  protocolVersion = CONTROL_V2_PROTOCOL_VERSION,
  hostInstanceId,
  keyId,
}) {
  return JSON.stringify([
    String(coreInstanceId || ''),
    String(serverNonce || ''),
    String(clientNonce || ''),
    Number(connectionEpoch),
    String(protocolVersion || ''),
    String(hostInstanceId || ''),
    String(keyId || ''),
  ]);
}

/**
 * 使用 Ed25519 公钥校验 control-v2 hello_auth 签名。
 */
export function verifyControlAuthSignature(params, signatureBase64, publicKeyInput) {
  if (!signatureBase64 || typeof signatureBase64 !== 'string' || !publicKeyInput) return false;
  try {
    const pubKey = typeof publicKeyInput === 'string'
      ? crypto.createPublicKey(publicKeyInput)
      : publicKeyInput;
    const payload = Buffer.from(buildControlAuthPayload(params), 'utf8');
    const sig = Buffer.from(signatureBase64, 'base64');
    if (sig.length === 0) return false;
    return crypto.verify(null, payload, pubKey, sig);
  } catch {
    return false;
  }
}

export function buildCoreWelcomePayload({
  coreInstanceId,
  serverNonce,
  clientNonce,
  connectionEpoch,
  protocolVersion = CONTROL_V2_PROTOCOL_VERSION,
  hostInstanceId,
  keyId,
}) {
  return JSON.stringify([
    'core-welcome',
    String(coreInstanceId || ''),
    String(serverNonce || ''),
    String(clientNonce || ''),
    Number(connectionEpoch),
    String(protocolVersion || ''),
    String(hostInstanceId || ''),
    String(keyId || ''),
  ]);
}

export function signCoreWelcome(params, corePrivateKeyInput) {
  if (!corePrivateKeyInput) return null;
  const privKey = typeof corePrivateKeyInput === 'string'
    ? crypto.createPrivateKey(corePrivateKeyInput)
    : corePrivateKeyInput;
  const payload = Buffer.from(buildCoreWelcomePayload(params), 'utf8');
  return crypto.sign(null, payload, privKey).toString('base64');
}

/** 宿主自报地址的唯一合法形状：本机回环 + 端口。 */
const HOST_ORIGIN_RE = /^http:\/\/127\.0\.0\.1:\d{1,5}$/;

/** 能力名 ↔ 常见等价键的映射（统一校验 hello.capabilities 声明）。 */
const CAP_ALIASES = Object.freeze({
  'events/subscribe': ['events/subscribe', 'eventsSubscribe', 'events'],
  'events': ['events', 'eventsSubscribe', 'events/subscribe'],
  'followup': ['followup', 'activeWake'],
  'activeWake': ['activeWake', 'followup'],
  'pruner': ['pruner', 'contextSurgery', 'context/surgery'],
  'huanqi': ['huanqi', 'contextSurgery'],
  'context/surgery': ['context/surgery', 'contextSurgery', 'pruner'],
  'context/purge': ['context/purge', 'contextSurgery', 'pruner'],
});

function normalizeCapabilitiesMap(raw) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const out = {};
  for (const [k, v] of Object.entries(raw)) {
    const key = String(k || '').trim();
    if (!key) continue;
    if (v === false || v === 'unsupported' || v === 'false' || v === 0) out[key] = false;
    else if (v === true || v === 'supported' || v === 'true' || v === 1) out[key] = true;
  }
  return Object.keys(out).length ? out : null;
}

function capabilityKeysFor(cap, action) {
  const c = String(cap || '').trim();
  const a = String(action || '').trim();
  const full = a ? c + '/' + a : c;
  const keys = [];
  if (a) keys.push(full);
  if (c) keys.push(c);
  if (CAP_ALIASES[full]) keys.push(...CAP_ALIASES[full]);
  if (CAP_ALIASES[c]) keys.push(...CAP_ALIASES[c]);
  return [...new Set(keys)];
}

/**
 * 判断某个宿主是否显式声明了「不支持」该能力（false / 'unsupported'）。
 * ★ 显式不支持 ≠ 故障：返回 true 时直接回 { ok:false, unsupported:true, reason:'capability_unsupported' }，不计入 failures。
 */
function isCapabilityExplicitlyUnsupported(rec, cap, action) {
  if (!rec || !rec.capabilities) return false;
  const keys = capabilityKeysFor(cap, action);
  for (const k of keys) {
    if (Object.prototype.hasOwnProperty.call(rec.capabilities, k)) {
      if (rec.capabilities[k] === false) return true;
      if (rec.capabilities[k] === true) return false;
    }
  }
  return false;
}

export class ControlHub {
  constructor(opts) {
    const o = opts || {};
    this.hosts = new Map();      // id → { id, host, caps:Set, meta, conn, at, state, ... }
    this.pending = new Map();    // 指令 id → { resolve, reject, timer, hostRecordId, hostInstanceId, connectionEpoch, cap, action }
    // ★★★ 2026-11-14（第 14 代）：**反向调用表**（宿主 → v4）。
    //   为什么需要：aurabot 的工具实现活在 v4 进程里，而工具必须挂在 DSH 的 agent 上 ——
    //   函数跨不了进程，所以 DSH 侧挂一个「转发器」，真实现登记在这里。
    //   协议从原来的三型（hello/welcome/exec/result）扩一个 invoke/invoke-result。
    this.invokers = new Map();
    // ★★★ 2026-11-14（第 14 代 · bridge 协议 v2）：**推的方向**（宿主 → v4）。
    //
    //   为什么要有这一段：aurabot 的 `ctx.on('session/event', (session, event) => …)`
    //   在 v4 里**一直没有人调 emit** —— 订阅存在、事件从不发生。于是「她的话回不到 QQ」。
    //   事件源在 DSH 那边（它自己的 `ctx.on('session/event')`），跨进程只能由宿主 push 过来。
    //
    //   ★ 四样状态各有各的用途，别混（混了就会出现「确认了没收到的东西」）：
    //     subs      topic → Set<fn>        本地订阅者（bridge-events 挂在这里）
    //     subSeq    sub   → 已见的最大 seq  ★ 断线重连的 resumeFrom 就从这里取（按订阅分别记）
    //     subOwner  sub   → hostId         ack 必须发回**拥有这个订阅的那条连接**，不是随便一条
    //     ackQueue  sub   → 待确认的最大 seq 500ms 合并，只发最大的（见 ack()）
    this.subs = new Map();
    this.subSeq = new Map();
    this.subOwner = new Map();
    this.ackQueue = new Map();
    this.ackTimer = null;
    this.ackDelayMs = Number.isFinite(o.ackDelayMs) && o.ackDelayMs >= 0 ? o.ackDelayMs : 500;
    // ★ push 的账：面板要能回答「到底推过来了没有」。只写在注释里不算数。
    this.pushStats = { frames: 0, dispatched: 0, noListener: 0, acked: 0, ackFailed: 0 };
    this.warnedTopics = new Set();
    // ★ 宿主连接断开的回调集合（可后注册）—— bridge-events 靠它立刻知道「该重连了」，
    //   不必干等 3 秒轮询。轮询仍然保留：换宿主、静默掉线时它是唯一的信号。
    this.hostCloseHooks = new Set();
    if (typeof o.onHostClose === 'function') this.hostCloseHooks.add(o.onHostClose);
    this.log = o.log || (() => {});
    this.onState = o.onState || (() => {});   // 宿主上报状态时回调（给换气/思考退化判断用）

    // ── Wave 7 control-v2 加固配置（完全向后兼容旧构造参数）────────────────
    this.coreInstanceId = String(o.coreInstanceId || ('core-' + crypto.randomBytes(8).toString('hex')));
    this.maxFrameBytesV2 = Number.isFinite(Number(o.maxFrameBytesV2)) && Number(o.maxFrameBytesV2) > 0
      ? Math.min(Math.floor(Number(o.maxFrameBytesV2)), CONTROL_V2_MAX_FRAME_BYTES)
      : CONTROL_V2_MAX_FRAME_BYTES;
    this.firstFrameTimeoutMs = Number.isFinite(Number(o.firstFrameTimeoutMs)) && Number(o.firstFrameTimeoutMs) > 0
      ? Number(o.firstFrameTimeoutMs)
      : DEFAULT_FIRST_FRAME_TIMEOUT_MS;
    this.authTimeoutMs = Number.isFinite(Number(o.authTimeoutMs)) && Number(o.authTimeoutMs) > 0
      ? Number(o.authTimeoutMs)
      : DEFAULT_AUTH_TIMEOUT_MS;
    this.rateLimitWindowMs = Number.isFinite(Number(o.rateLimitWindowMs)) && Number(o.rateLimitWindowMs) > 0
      ? Number(o.rateLimitWindowMs)
      : DEFAULT_RATE_WINDOW_MS;
    this.rateLimitMaxFrames = Number.isFinite(Number(o.rateLimitMaxFrames)) && Number(o.rateLimitMaxFrames) > 0
      ? Math.floor(Number(o.rateLimitMaxFrames))
      : DEFAULT_RATE_MAX_FRAMES;
    this.heartbeatIntervalMs = Number.isFinite(Number(o.heartbeatIntervalMs)) && Number(o.heartbeatIntervalMs) > 0
      ? Number(o.heartbeatIntervalMs)
      : DEFAULT_HEARTBEAT_INTERVAL_MS;
    this.leaseTtlMs = Number.isFinite(Number(o.leaseTtlMs)) && Number(o.leaseTtlMs) > 0
      ? Number(o.leaseTtlMs)
      : DEFAULT_LEASE_TTL_MS;
    this.leaseSweepIntervalMs = Number.isFinite(Number(o.leaseSweepIntervalMs)) && Number(o.leaseSweepIntervalMs) > 0
      ? Number(o.leaseSweepIntervalMs)
      : Math.min(5000, Math.max(50, Math.floor(this.leaseTtlMs / 3)));
    this.nonceTtlMs = Number.isFinite(Number(o.nonceTtlMs)) && Number(o.nonceTtlMs) > 0
      ? Number(o.nonceTtlMs)
      : DEFAULT_NONCE_TTL_MS;
    this.pairingStore = o.pairingStore || null;
    this.corePrivateKey = o.corePrivateKey
      ? (typeof o.corePrivateKey === 'string' ? crypto.createPrivateKey(o.corePrivateKey) : o.corePrivateKey)
      : null;
    this.resolvePublicKey = typeof o.resolvePublicKey === 'function'
      ? o.resolvePublicKey
      : (typeof o.keyVerifier === 'function' ? o.keyVerifier : null);
    this.onEvidenceChange = typeof o.onEvidenceChange === 'function' ? o.onEvidenceChange : null;

    /** keyId -> { keyId, hostInstanceId, platformId, publicKey, revoked, revokedAt } */
    this.trustedKeys = new Map();
    /** nonceKey -> expiresAtMs（防重放表） */
    this.usedNonces = new Map();
    this.leaseSweepTimer = null;
  }

  /** 注册一个受信任的宿主 Ed25519 公钥（供独立使用或测试使用）。 */
  registerTrustedKey({ keyId, hostInstanceId, platformId = null, publicKeyPem = null, publicKey = null } = {}) {
    const kid = String(keyId || '').trim();
    const hid = String(hostInstanceId || '').trim();
    const keyMaterial = publicKey || publicKeyPem;
    if (!kid || !hid || !keyMaterial) {
      throw new Error('registerTrustedKey requires keyId, hostInstanceId, and publicKey/publicKeyPem');
    }
    const rec = {
      keyId: kid,
      hostInstanceId: hid,
      platformId: platformId ? String(platformId).trim().toLowerCase() : null,
      publicKey: typeof keyMaterial === 'string' ? crypto.createPublicKey(keyMaterial) : keyMaterial,
      revoked: false,
      revokedAt: null,
    };
    this.trustedKeys.set(kid, rec);
    return rec;
  }

  /** 吊销公钥并立刻断开匹配连接、废止其控制证据。 */
  revokeTrustedKey(keyId) {
    const kid = String(keyId || '').trim();
    if (!kid) return 0;
    const entry = this.trustedKeys.get(kid);
    if (entry) {
      entry.revoked = true;
      entry.revokedAt = Date.now();
    }
    let evicted = 0;
    for (const rec of [...this.hosts.values()]) {
      if (rec.keyId === kid) {
        this.#evictConnection(rec, 4003, 'key_revoked');
        evicted += 1;
      }
    }
    return evicted;
  }

  /** 按 hostInstanceId 立刻断开并废止其在线控制连接。 */
  revokeHostInstance(hostInstanceId, reason = 'instance_revoked') {
    const hid = String(hostInstanceId || '').trim();
    if (!hid) return 0;
    let evicted = 0;
    for (const rec of [...this.hosts.values()]) {
      if (rec.hostInstanceId === hid) {
        this.#evictConnection(rec, 4003, reason);
        evicted += 1;
      }
    }
    return evicted;
  }

  #lookupKeyRecord({ keyId, hostInstanceId, platformId }) {
    if (this.resolvePublicKey) {
      const r = this.resolvePublicKey({ keyId, hostInstanceId, platformId });
      if (r) return r;
    }
    if (this.pairingStore) {
      if (typeof this.pairingStore.resolveKey === 'function') {
        const r = this.pairingStore.resolveKey({ keyId, hostInstanceId, platformId });
        if (r) return r;
      } else if (typeof this.pairingStore.getKey === 'function') {
        const r = this.pairingStore.getKey(keyId);
        if (r) return r;
      }
    }
    return this.trustedKeys.get(keyId) || null;
  }

  #pruneNonces(now) {
    if (this.usedNonces.size === 0) return;
    for (const [k, exp] of this.usedNonces) {
      if (exp <= now) this.usedNonces.delete(k);
    }
    while (this.usedNonces.size > MAX_USED_NONCES) {
      const oldest = this.usedNonces.keys().next().value;
      if (oldest === undefined) break;
      this.usedNonces.delete(oldest);
    }
  }

  #recordNonce(nonceKey, now) {
    this.#pruneNonces(now);
    this.usedNonces.set(nonceKey, now + this.nonceTtlMs);
  }

  #isNonceUsed(nonceKey, now) {
    const exp = this.usedNonces.get(nonceKey);
    if (exp === undefined) return false;
    if (exp <= now) {
      this.usedNonces.delete(nonceKey);
      return false;
    }
    return true;
  }

  #clearRecTimers(rec) {
    if (rec.firstFrameTimer) { clearTimeout(rec.firstFrameTimer); rec.firstFrameTimer = null; }
    if (rec.authTimer) { clearTimeout(rec.authTimer); rec.authTimer = null; }
  }

  #rejectPendingForHost(rec, reason) {
    for (const [cmdId, p] of [...this.pending.entries()]) {
      if (p.hostRecordId === rec.id) {
        clearTimeout(p.timer);
        this.pending.delete(cmdId);
        const err = new Error(reason || 'control_connection_closed');
        err.code = reason || 'control_connection_closed';
        try { p.reject(err); } catch {}
      }
    }
  }

  #emitEvidenceChange(type, rec, detail = null) {
    if (!this.onEvidenceChange) return;
    try {
      this.onEvidenceChange({
        type,
        at: Date.now(),
        coreInstanceId: this.coreInstanceId,
        hostRecordId: rec.id,
        hostInstanceId: rec.hostInstanceId || null,
        platformId: rec.platformId || null,
        keyId: rec.keyId || null,
        protocolVersion: rec.protocolVersion,
        connectionEpoch: rec.connectionEpoch,
        verifiedControl: Boolean(rec.verifiedControl),
        detail,
      });
    } catch {}
  }

  #evictConnection(rec, code = 4001, reason = 'lease_expired') {
    this.#clearRecTimers(rec);
    rec.verifiedControl = false;
    rec.authState = 'evicted';
    rec.evictedReason = reason;
    rec.leaseExpiresAt = 0;
    this.#rejectPendingForHost(rec, reason);
    this.hosts.delete(rec.id);
    this.#emitEvidenceChange('evicted', rec, reason);
    try {
      if (rec.conn && rec.conn.open && typeof rec.conn.send === 'function') {
        rec.conn.send({ type: 'error', code: reason, reason });
      }
    } catch {}
    try {
      if (rec.conn && typeof rec.conn.close === 'function') {
        rec.conn.close(code, reason);
      }
    } catch {}
  }

  #ensureLeaseSweepTimer() {
    if (this.leaseSweepTimer) return;
    this.leaseSweepTimer = setInterval(() => {
      this.sweepExpiredLeases(Date.now());
    }, this.leaseSweepIntervalMs);
    if (this.leaseSweepTimer.unref) this.leaseSweepTimer.unref();
  }

  #maybeStopLeaseSweepTimer() {
    if (!this.leaseSweepTimer) return;
    for (const rec of this.hosts.values()) {
      if (rec.protocolVersion === CONTROL_V2_PROTOCOL_VERSION) return;
    }
    clearInterval(this.leaseSweepTimer);
    this.leaseSweepTimer = null;
  }

  /**
   * 扫描并剔除所有应用层心跳租约过期的 control-v2 连接，立刻废止其控制证据。
   * @param {number} [now]
   * @returns {string[]} 被剔除的 hostRecordId 列表
   */
  sweepExpiredLeases(now = Date.now()) {
    const evicted = [];
    for (const rec of [...this.hosts.values()]) {
      if (rec.protocolVersion !== CONTROL_V2_PROTOCOL_VERSION) continue;
      if (rec.verifiedControl && (
        (rec.leaseExpiresAt && now > rec.leaseExpiresAt)
        || (rec.lastAppHeartbeatAt != null && (now - rec.lastAppHeartbeatAt) > this.leaseTtlMs)
      )) {
        evicted.push(rec.id);
        this.log('控制租约超时剔除：' + (rec.hostInstanceId || rec.id));
        this.#evictConnection(rec, 4001, 'lease_expired');
      } else if (!rec.verifiedControl && rec.pendingChallenge && now > rec.pendingChallenge.expiresAt) {
        evicted.push(rec.id);
        this.log('控制挑战过期剔除：' + rec.id);
        this.#evictConnection(rec, 4002, 'auth_timeout');
      }
    }
    this.#maybeStopLeaseSweepTimer();
    return evicted;
  }

  #issueV2Challenge(rec) {
    const now = Date.now();
    rec.protocolVersion = CONTROL_V2_PROTOCOL_VERSION;
    rec.authState = 'awaiting_auth';
    rec.verifiedControl = false;
    rec.connectionEpoch = ++epochSeq;
    if (rec.conn && typeof rec.conn.setMaxFrameBytes === 'function') {
      rec.conn.setMaxFrameBytes(this.maxFrameBytesV2);
    }
    const serverNonce = crypto.randomBytes(24).toString('base64url');
    const expiresAt = now + this.authTimeoutMs;
    rec.pendingChallenge = { serverNonce, issuedAt: now, expiresAt };

    this.#clearRecTimers(rec);
    rec.firstFrameTimer = setTimeout(() => {
      if (!rec.gotFirstFrame && this.hosts.has(rec.id)) {
        this.#evictConnection(rec, 4008, 'first_frame_timeout');
      }
    }, this.firstFrameTimeoutMs);
    if (rec.firstFrameTimer.unref) rec.firstFrameTimer.unref();

    rec.authTimer = setTimeout(() => {
      if (!rec.verifiedControl && this.hosts.has(rec.id)) {
        this.#evictConnection(rec, 4002, 'auth_timeout');
      }
    }, this.authTimeoutMs);
    if (rec.authTimer.unref) rec.authTimer.unref();

    this.#ensureLeaseSweepTimer();
    try {
      rec.conn.send({
        type: 'challenge',
        protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
        coreInstanceId: this.coreInstanceId,
        serverNonce,
        connectionEpoch: rec.connectionEpoch,
        expiresAt,
        maxFrameBytes: this.maxFrameBytesV2,
      });
    } catch {}
  }

  #checkRateLimit(rec, now) {
    const cutoff = now - this.rateLimitWindowMs;
    const arr = rec.rateWindow;
    while (arr.length && arr[0] < cutoff) arr.shift();
    if (arr.length >= this.rateLimitMaxFrames) {
      rec.rateLimitViolations = (rec.rateLimitViolations || 0) + 1;
      try {
        rec.conn.send({
          type: 'error',
          code: 'rate_limited',
          reason: 'rate_limit_exceeded',
          windowMs: this.rateLimitWindowMs,
          maxFrames: this.rateLimitMaxFrames,
        });
      } catch {}
      if (rec.rateLimitViolations >= 5) {
        this.#evictConnection(rec, 4029, 'rate_limited');
      }
      return false;
    }
    arr.push(now);
    return true;
  }

  /** 一条连接进来 */
  attach(conn, attachOpts = {}) {
    const id = 'host-' + (++seq) + '-' + Date.now().toString(36);
    const wantsV2 = Boolean(
      (attachOpts && attachOpts.protocolVersion === CONTROL_V2_PROTOCOL_VERSION)
      || (conn && conn.protocolVersion === CONTROL_V2_PROTOCOL_VERSION)
      || (conn && conn.subprotocol === CONTROL_V2_SUBPROTOCOL),
    );
    // ★ 2026-11-10（概览状态面板）：多记三样**排障时才需要**的东西 —— 这条桥怎么接的、
    //   派过几次活、最近一次为什么失败。它们不改路由行为，只是把「看不见的」记下来。
    const rec = {
      id, host: null, caps: new Set(), capabilities: null, meta: null, conn, at: Date.now(), state: null,
      transport: (conn && conn.transport) || 'ws',
      calls: 0, failures: 0, lastError: null, lastErrorAt: null,
      protocolVersion: wantsV2 ? CONTROL_V2_PROTOCOL_VERSION : 'legacy',
      authState: wantsV2 ? 'awaiting_auth' : 'legacy',
      verifiedControl: false,
      hostInstanceId: null,
      platformId: null,
      keyId: null,
      connectionEpoch: null,
      pendingChallenge: null,
      authenticatedAt: null,
      lastAppHeartbeatAt: null,
      lastWsPongAt: null,
      lastHeartbeatAt: null,
      leaseExpiresAt: null,
      gotFirstFrame: false,
      firstFrameTimer: null,
      authTimer: null,
      rateWindow: [],
      rateLimitViolations: 0,
      unauthViolations: 0,
      evictedReason: null,
    };
    this.hosts.set(id, rec);

    if (conn) {
      // P1-4：WS 协议层 pong 仅记录传输层活跃观测，绝不续期 control-v2 应用层控制租约 TTL
      conn.onpong = () => {
        rec.lastWsPongAt = Date.now();
      };
    }

    conn.onmessage = (raw) => {
      const now = Date.now();
      const rawStr = typeof raw === 'string' ? raw : String(raw || '');
      if (rec.protocolVersion === CONTROL_V2_PROTOCOL_VERSION) {
        if (Buffer.byteLength(rawStr, 'utf8') > this.maxFrameBytesV2) {
          this.#evictConnection(rec, 1009, 'frame_too_large');
          return;
        }
        if (!this.#checkRateLimit(rec, now)) return;
      }
      rec.gotFirstFrame = true;
      if (rec.firstFrameTimer) { clearTimeout(rec.firstFrameTimer); rec.firstFrameTimer = null; }
      let m;
      try { m = JSON.parse(rawStr); } catch {
        if (rec.protocolVersion === CONTROL_V2_PROTOCOL_VERSION) {
          try { rec.conn.send({ type: 'error', code: 'invalid_json', reason: 'malformed_json_frame' }); } catch {}
        }
        return;
      }
      if (!m || typeof m !== 'object' || Array.isArray(m)) return;
      this.#onMessage(rec, m, now);
    };
    conn.onclose = () => {
      // ★★ 断线时**不清** subSeq：它正是重连时 resumeFrom 的来源（契约 §2.2）。
      //   清掉等于「忘了我看到哪儿了」→ 补帧退化成全量重放 → 每条事件重复发一遍 QQ。
      this.#clearRecTimers(rec);
      const wasVerified = rec.verifiedControl;
      rec.verifiedControl = false;
      rec.leaseExpiresAt = 0;
      this.#rejectPendingForHost(rec, 'connection_closed');
      this.hosts.delete(id);
      this.#maybeStopLeaseSweepTimer();
      if (wasVerified) this.#emitEvidenceChange('disconnected', rec, 'connection_closed');
      this.log('断开 ' + (rec.host || id));
      for (const fn of [...this.hostCloseHooks]) {
        try { fn(rec); } catch (e) { this.log('hostClose 回调出错: ' + ((e && e.message) || e)); }
      }
    };

    if (wantsV2) {
      this.#issueV2Challenge(rec);
      this.log('连上 ' + id + '（control-v2，已发挑战）');
    } else {
      this.log('连上 ' + id + '（等 hello）');
    }
    return id;
  }

  /**
   * 关掉所有宿主连接。★ 退出流程专用。
   * ★★ 2026-11-11：`server.close()` 会一直等连接自己断开，而 `closeAllConnections()`
   *   **不关 WebSocket** —— 实证 stages 里没有 closeServer（卡死在那一段），ms 恒等于壳的 5 秒超时。
   *   所以退出时必须显式关：不是「等它们体面断开」，是「告诉它们现在就走」。
   * ★ 返回关掉几条 —— 日志里要能说出这个数，否则「关了」和「一条都没连」长得一样。
   */
  closeAll(reason = 'shutdown') {
    let n = 0;
    for (const [id, rec] of [...this.hosts.entries()]) {
      this.#clearRecTimers(rec);
      rec.verifiedControl = false;
      this.#rejectPendingForHost(rec, String(reason));
      try {
        if (rec && rec.conn && typeof rec.conn.close === 'function') rec.conn.close(1001, String(reason).slice(0, 60));
        n++;
      } catch { /* 已经断了 */ }
      this.hosts.delete(id);
    }
    if (this.ackTimer) { clearTimeout(this.ackTimer); this.ackTimer = null; }
    if (this.leaseSweepTimer) { clearInterval(this.leaseSweepTimer); this.leaseSweepTimer = null; }
    // ★ 待确认的 seq 不丢：留在 ackQueue 里等下次 ack() 触发（或者随进程退出一起消失，
    //   那时宿主那边也会断开 —— 它靠 resumeFrom 补，不靠这条 ack）。
    if (n && this.log) this.log('关闭宿主连接 ' + n + ' 条（' + reason + '）');
    return n;
  }

  #handleV2HelloAuth(rec, m, now) {
    const fail = (code, reason, closeConn = false) => {
      try {
        rec.conn.send({ type: 'auth_error', code, reason, protocolVersion: CONTROL_V2_PROTOCOL_VERSION });
      } catch {}
      if (closeConn) this.#evictConnection(rec, 4003, code);
    };

    if (rec.verifiedControl) {
      fail('already_authenticated', 'already_authenticated', false);
      return;
    }

    const protocolVersion = String(m.protocolVersion || '');
    if (protocolVersion !== CONTROL_V2_PROTOCOL_VERSION) {
      fail('protocol_mismatch', 'unsupported_protocol_version', true);
      return;
    }

    const challenge = rec.pendingChallenge;
    const serverNonce = String(m.serverNonce || '');
    const clientNonce = String(m.clientNonce || '');
    const hostInstanceId = String(m.hostInstanceId || '').trim();
    const keyId = String(m.keyId || '').trim();
    const platformId = String(m.platformId || m.host || '').trim().toLowerCase() || null;
    const connectionEpoch = Number(m.connectionEpoch);
    const signature = typeof m.signature === 'string' ? m.signature.trim() : '';

    if (!serverNonce || !clientNonce || !hostInstanceId || !keyId || !signature || !Number.isInteger(connectionEpoch)) {
      fail('invalid_auth_frame', 'missing_required_auth_fields', false);
      return;
    }

    if (this.#isNonceUsed('srv:' + serverNonce, now) || this.#isNonceUsed('cli:' + hostInstanceId + ':' + clientNonce, now)) {
      fail('nonce_replay', 'challenge_or_client_nonce_replayed', true);
      return;
    }

    if (!challenge) {
      fail('no_active_challenge', 'challenge_not_issued_or_consumed', true);
      return;
    }
    if (now > challenge.expiresAt) {
      rec.pendingChallenge = null;
      this.#recordNonce('srv:' + challenge.serverNonce, now);
      fail('challenge_expired', 'challenge_expired', true);
      return;
    }
    if (serverNonce !== challenge.serverNonce || connectionEpoch !== rec.connectionEpoch) {
      fail('challenge_mismatch', 'server_nonce_or_epoch_mismatch', false);
      return;
    }

    // 单次挑战消费并记录防重放（无论验签成败都不允许同一 serverNonce 被再次提交）
    rec.pendingChallenge = null;
    this.#recordNonce('srv:' + serverNonce, now);
    this.#recordNonce('cli:' + hostInstanceId + ':' + clientNonce, now);

    const keyRec = this.#lookupKeyRecord({ keyId, hostInstanceId, platformId });
    if (!keyRec) {
      fail('unknown_key', 'pairing_key_not_found', true);
      return;
    }
    if (keyRec.revoked === true || keyRec.status === 'revoked') {
      fail('key_revoked', 'pairing_key_revoked', true);
      return;
    }
    if (keyRec.expiresAt && Number(keyRec.expiresAt) > 0 && now > Number(keyRec.expiresAt)) {
      fail('key_expired', 'pairing_key_expired', true);
      return;
    }
    if (keyRec.hostInstanceId && String(keyRec.hostInstanceId) !== hostInstanceId) {
      fail('instance_mismatch', 'host_instance_id_mismatch', true);
      return;
    }
    if (keyRec.platformId && platformId && String(keyRec.platformId).toLowerCase() !== platformId) {
      fail('platform_mismatch', 'platform_id_mismatch', true);
      return;
    }

    const publicKeyMaterial = keyRec.publicKey || keyRec.publicKeyPem || keyRec.key;
    const validSig = verifyControlAuthSignature({
      coreInstanceId: this.coreInstanceId,
      serverNonce,
      clientNonce,
      connectionEpoch,
      protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
      hostInstanceId,
      keyId,
    }, signature, publicKeyMaterial);

    if (!validSig) {
      fail('invalid_signature', 'ed25519_signature_invalid', true);
      return;
    }

    this.#clearRecTimers(rec);
    rec.verifiedControl = true;
    rec.authState = 'authenticated';
    rec.hostInstanceId = hostInstanceId;
    rec.platformId = platformId || (keyRec.platformId ? String(keyRec.platformId).toLowerCase() : null);
    rec.keyId = keyId;
    rec.host = String(m.host || rec.platformId || hostInstanceId);
    rec.caps = new Set(Array.isArray(m.caps) ? m.caps.map(String) : []);
    rec.meta = (m.meta && typeof m.meta === 'object' && !Array.isArray(m.meta)) ? m.meta : {};
    rec.capabilities = normalizeCapabilitiesMap(m.capabilities || (rec.meta && rec.meta.capabilities));
    rec.authenticatedAt = now;
    rec.lastAppHeartbeatAt = now;
    rec.lastHeartbeatAt = now;
    rec.leaseExpiresAt = now + this.leaseTtlMs;

    this.#ensureLeaseSweepTimer();
    this.#emitEvidenceChange('authenticated', rec);
    this.log('hello_auth (control-v2): ' + rec.host + ' [' + hostInstanceId + '] epoch=' + rec.connectionEpoch);
    const welcomeFrame = {
      type: 'welcome',
      protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
      id: rec.id,
      you: rec.host,
      coreInstanceId: this.coreInstanceId,
      hostInstanceId: rec.hostInstanceId,
      platformId: rec.platformId,
      keyId: rec.keyId,
      connectionEpoch: rec.connectionEpoch,
      verifiedControl: true,
      heartbeatIntervalMs: this.heartbeatIntervalMs,
      leaseTtlMs: this.leaseTtlMs,
      caps: [...rec.caps],
    };
    if (this.corePrivateKey) {
      welcomeFrame.coreSignature = signCoreWelcome({
        coreInstanceId: this.coreInstanceId,
        serverNonce,
        clientNonce,
        connectionEpoch: rec.connectionEpoch,
        protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
        hostInstanceId: rec.hostInstanceId,
        keyId: rec.keyId,
      }, this.corePrivateKey);
    }
    rec.conn.send(welcomeFrame);
  }

  #onMessage(rec, m, now = Date.now()) {
    // 客户端可在未通过 HTTP subprotocol 协商时以首帧 hello_init 显式升入 control-v2
    if (m.type === 'hello_init' && m.protocolVersion === CONTROL_V2_PROTOCOL_VERSION && !rec.verifiedControl && !rec.host) {
      if (rec.protocolVersion !== CONTROL_V2_PROTOCOL_VERSION) {
        this.#issueV2Challenge(rec);
      }
      return;
    }

    if (m.type === 'hello_auth') {
      if (rec.protocolVersion !== CONTROL_V2_PROTOCOL_VERSION) {
        try {
          rec.conn.send({ type: 'auth_error', code: 'v2_not_negotiated', reason: 'control_v2_handshake_required' });
        } catch {}
        return;
      }
      this.#handleV2HelloAuth(rec, m, now);
      return;
    }

    // ── control-v2 严格认证前置门禁：未通过 Ed25519 挑战前拒绝一切业务帧 ──
    if (rec.protocolVersion === CONTROL_V2_PROTOCOL_VERSION && !rec.verifiedControl) {
      rec.unauthViolations = (rec.unauthViolations || 0) + 1;
      try {
        rec.conn.send({
          type: 'error',
          code: 'auth_required',
          reason: 'unauthenticated_frame_rejected',
          frameType: String(m.type || 'unknown'),
        });
      } catch {}
      if (rec.unauthViolations >= 3) {
        this.#evictConnection(rec, 1008, 'unauthenticated_frames');
      }
      return;
    }

    // ── control-v2 应用层心跳续租（唯一可续租控制证据的路径）──
    if (m.type === 'heartbeat') {
      if (rec.protocolVersion === CONTROL_V2_PROTOCOL_VERSION) {
        if (m.hostInstanceId !== undefined && String(m.hostInstanceId) !== rec.hostInstanceId) {
          try { rec.conn.send({ type: 'error', code: 'instance_mismatch', reason: 'heartbeat_instance_mismatch' }); } catch {}
          return;
        }
        if (m.connectionEpoch !== undefined && Number(m.connectionEpoch) !== rec.connectionEpoch) {
          try { rec.conn.send({ type: 'error', code: 'epoch_mismatch', reason: 'heartbeat_epoch_mismatch' }); } catch {}
          return;
        }
        rec.lastAppHeartbeatAt = now;
        rec.lastHeartbeatAt = now;
        rec.leaseExpiresAt = now + this.leaseTtlMs;
        this.#emitEvidenceChange('heartbeat', rec);
        try {
          rec.conn.send({
            type: 'heartbeat_ack',
            protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
            connectionEpoch: rec.connectionEpoch,
            serverTime: now,
            leaseExpiresAt: rec.leaseExpiresAt,
          });
        } catch {}
      }
      return;
    }

    if (m.type === 'hello') {
      // 已认证的 control-v2 不允许回落覆盖旧 hello
      if (rec.protocolVersion === CONTROL_V2_PROTOCOL_VERSION) {
        try { rec.conn.send({ type: 'error', code: 'protocol_violation', reason: 'legacy_hello_disallowed_on_v2' }); } catch {}
        return;
      }
      rec.host = String(m.host || 'unknown');
      rec.caps = new Set(Array.isArray(m.caps) ? m.caps.map(String) : []);
      rec.meta = m.meta || {};
      rec.capabilities = normalizeCapabilitiesMap(m.capabilities || (rec.meta && rec.meta.capabilities));
      this.log('hello: ' + rec.host + ' 能力=[' + [...rec.caps].join(',') + ']');
      rec.conn.send({ type: 'welcome', id: rec.id, you: rec.host, caps: [...rec.caps] });
      return;
    }
    if (m.type === 'state') {
      rec.state = { ...m, at: now };
      try { this.onState(rec, rec.state); } catch (e) { this.log('onState 出错: ' + e.message); }
      return;
    }
    // ★★★ 2026-11-14（第 14 代 · 协议 v2）：`push` —— 宿主 → v4，**单向，不等回执**。
    //   ★ 它**不是** result：没有 id、不进 pending 表。混进来会让某条 exec 等错东西。
    if (m.type === 'push') { this.#dispatchPush(rec, m); return; }

    // ★★★ 2026-11-14（第 14 代）：宿主反过来调 v4 —— 工具转发器走这条。
    //   ★ 必须**永远回执**，包括「没登记这个工具」：宿主那边在等，不回就是挂死。
    //   ★ 失败不回抛，回结构化 { ok:false, error }：宿主是外部进程，异常跨不过 ws。
    if (m.type === 'invoke') {
      const tool = String(m.tool || '');
      const id = m.id;
      const reply = (ok, payload) => {
        try { rec.conn.send(Object.assign({ type: 'invoke-result', id, ok }, payload)) }
        catch (e) { this.log('invoke 回执发不出去：' + ((e && e.message) || e)) }
      };
      const fn = this.invokers.get(tool);
      if (typeof fn !== 'function') { reply(false, { error: 'v4 没有登记这个工具：' + tool }); return; }
      rec.calls = (rec.calls || 0) + 1;
      Promise.resolve()
        .then(() => fn(m.args || {}))
        .then((data) => reply(true, { data: data === undefined ? null : data }))
        .catch((e) => {
          rec.failures = (rec.failures || 0) + 1;
          rec.lastError = String((e && e.message) || e).slice(0, 260);
          rec.lastErrorAt = new Date().toISOString();
          reply(false, { error: String((e && e.message) || e) });
        });
      return;
    }

    if (m.type === 'result') {
      const reqId = m.id || m.requestId;
      const p = this.pending.get(reqId);
      if (!p) return;
      // 严格校验发回执的连接必须与发 exec 的连接一致
      if (p.hostRecordId && p.hostRecordId !== rec.id) {
        try { rec.conn.send({ type: 'error', code: 'result_binding_mismatch', reason: 'result_from_wrong_connection', id: reqId }); } catch {}
        return;
      }
      // control-v2 严格校验 (hostInstanceId, connectionEpoch, requestId) 绑定
      if (rec.protocolVersion === CONTROL_V2_PROTOCOL_VERSION) {
        const resInstance = m.hostInstanceId !== undefined ? String(m.hostInstanceId) : '';
        const resEpoch = Number(m.connectionEpoch);
        const resReqId = m.requestId !== undefined ? String(m.requestId) : String(m.id || '');
        const actionMismatch = m.action !== undefined && String(m.action) !== p.action;
        if (
          resInstance !== p.hostInstanceId
          || resEpoch !== p.connectionEpoch
          || resReqId !== reqId
          || actionMismatch
        ) {
          try {
            rec.conn.send({
              type: 'error',
              code: 'result_binding_mismatch',
              reason: 'result_context_binding_mismatch',
              id: reqId,
            });
          } catch {}
          return;
        }
      }
      clearTimeout(p.timer);
      this.pending.delete(reqId);
      if (m.ok) p.resolve(m.data ?? null);
      else if (m.unsupported === true || m.reason === 'capability_unsupported') {
        // ★ 2026-12-02：宿主明确声明能力不支持，不计入故障计数，直接返回结构化 unsupported 结果。
        p.resolve({
          ok: false,
          unsupported: true,
          reason: String(m.reason || 'capability_unsupported'),
          host: rec.host,
          ...(m.error ? { error: String(m.error) } : {}),
        });
      } else {
        const e = new Error(String(m.error || '宿主报错'));
        if (m.hint) e.hint = String(m.hint);
        if (m.stage) e.stage = String(m.stage);
        if (m.code) e.code = String(m.code);
        else if (m.stage) e.code = String(m.stage);
        rec.failures = (rec.failures || 0) + 1;
        rec.lastError = String(m.error || '宿主报错').slice(0, 260);
        rec.lastErrorAt = new Date().toISOString();
        p.reject(e);
      }
      return;
    }
  }

  /**
   * 登记一个「宿主可以反向调用」的工具实现。
   * ★ 返回注销函数 —— 卸载插件/换会话时要能撤掉，否则表会一直长。
   * ★ 同名覆盖：后来的赢。理由是「重挂工具」比重名报错更常见（模块热重载）。
   */
  registerInvoker(name, fn) {
    const key = String(name || '');
    if (!key) throw new Error('registerInvoker 需要一个名字');
    if (typeof fn !== 'function') throw new Error('registerInvoker(' + key + ') 需要函数');
    this.invokers.set(key, fn);
    return () => { if (this.invokers.get(key) === fn) this.invokers.delete(key); };
  }

  /** 谁能做这件事 */
  whoHas(cap) {
    return [...this.hosts.values()].filter((h) => (
      h.caps.has(cap)
      && h.conn.open
      && (h.protocolVersion !== CONTROL_V2_PROTOCOL_VERSION || h.verifiedControl === true)
    ));
  }

  /** 查询某宿主是否声明支持某能力（true / false / 'unknown'）。 */
  supports(hostId, cap, action = '') {
    const h = this.hosts.get(hostId);
    if (!h) return false;
    if (isCapabilityExplicitlyUnsupported(h, cap, action)) return false;
    if (h.capabilities) {
      for (const k of capabilityKeysFor(cap, action)) {
        if (h.capabilities[k] === true) return true;
      }
    }
    return h.caps.has(cap) ? true : 'unknown';
  }

  /** 把一条指令发给某个宿主，等它的回执（超时就 reject —— 宿主可能卡住了） */
  exec(hostId, cap, action, args, timeoutMs = 15000) {
    const h = this.hosts.get(hostId);
    if (!h || !h.conn.open) return Promise.reject(new Error('宿主不在: ' + hostId));
    if (h.protocolVersion === CONTROL_V2_PROTOCOL_VERSION && !h.verifiedControl) {
      return Promise.reject(new Error('宿主未完成控制通道鉴权: ' + hostId));
    }
    // ★ 2026-12-02 能力矩阵拦截：若宿主显式声明该能力为 false/unsupported（如 Antigravity 的 events/subscribe / followup），
    //   直接返回结构化 unsupported，绝不发往宿主、绝不计入 failures 故障计数！
    if (isCapabilityExplicitlyUnsupported(h, cap, action)) {
      return Promise.resolve({
        ok: false,
        unsupported: true,
        reason: 'capability_unsupported',
        host: h.host,
        cap,
        action,
      });
    }
    if (!h.caps.has(cap)) return Promise.reject(new Error(h.host + ' 没有能力 ' + cap));
    // ★★ 2026-11-07 加：**声明是桩的能力，不要发过去等超时**。
    //
    //   理由（bridge-dev 指出、我认同的那条）：宿主的诚实声明如果只用来拒绝、不用来**提前**拒绝，
    //   那它就还是噪音 —— 区别只是「超时 15 秒后才知道」和「一秒钟就知道」。
    //   ★ 现在起：**桩 = 立刻 reject + 说清是哪一方的问题**，不是「等它超时」。
    const stubs = h.meta && Array.isArray(h.meta.stubs) ? h.meta.stubs : [];
    if (stubs.includes(cap)) {
      const e = new Error(h.host + ' 声明 ' + cap + ' 是桩（能力在、路没通）—— 派活前该问 canDo，不是 whoHas');
      e.hint = 'stub_declared';
      e.host = h.host;
      e.cap = cap;
      h.failures = (h.failures || 0) + 1;
      h.lastError = '桩声明：' + cap + '（没有发过去）';
      h.lastErrorAt = new Date().toISOString();
      return Promise.reject(e);
    }
    const id = 'cmd-' + (++seq);
    h.calls = (h.calls || 0) + 1;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        h.failures = (h.failures || 0) + 1;
        h.lastError = cap + '/' + action + ' 超时 ' + timeoutMs + 'ms';
        h.lastErrorAt = new Date().toISOString();
        reject(new Error(cap + '/' + action + ' 超时 ' + timeoutMs + 'ms'));
      }, timeoutMs);
      this.pending.set(id, {
        resolve,
        reject,
        timer,
        hostRecordId: h.id,
        hostInstanceId: h.hostInstanceId || null,
        connectionEpoch: h.connectionEpoch || null,
        cap,
        action,
      });
      const frame = { type: 'exec', id, cap, action, args: args || {} };
      if (h.protocolVersion === CONTROL_V2_PROTOCOL_VERSION) {
        frame.requestId = id;
        frame.hostInstanceId = h.hostInstanceId;
        frame.connectionEpoch = h.connectionEpoch;
      }
      h.conn.send(frame);
    });
  }

  /**
   * 广播给所有具备该能力的宿主。
   * ★ 返回 [{host, ok, data|error}] —— **不因为一个宿主失败就中断**：
   *   这条规矩是从器官那边学来的（一段失败不影响其他）。
   */
  async broadcast(cap, action, args, timeoutMs) {
    const targets = this.whoHas(cap);
    if (!targets.length) return [];
    return Promise.all(targets.map(async (h) => {
      try {
        const res = await this.exec(h.id, cap, action, args, timeoutMs);
        if (res && res.ok === false && res.unsupported === true) {
          return { host: h.host, ok: false, unsupported: true, reason: res.reason || 'capability_unsupported' };
        }
        return { host: h.host, ok: true, data: res };
      } catch (e) { return { host: h.host, ok: false, error: e.message }; }
    }));
  }

  /**
   * 宿主自报的 DSH 地址（hello.meta.dshBaseUrl）。
   *
   * ★ 2026-11-13（开发者定）：**心跳要直接读宿主地址**，不再靠日志文件或 dsh-origin.txt 猜。
   *   理由：DSH 的 webServer 端口每次重启都变（本机实测 65334 → 64445），
   *   而 bridge 就住在 DSH 进程里 —— 它报的是**自己**的地址，永远不会过期。
   * ★ 只认 `http://127.0.0.1:<port>` 这一种形状，别的（https / localhost / 别的 host）一律不认：
   *   本机回环之外不是「我们的 DSH」。
   */
  hostOrigin() {
    try {
      for (const h of this.hosts.values()) {
        const u = h && h.meta && typeof h.meta.dshBaseUrl === 'string' ? h.meta.dshBaseUrl.trim() : '';
        if (HOST_ORIGIN_RE.test(u)) return u;
      }
    } catch { /* 拿不到就是没有，调用方 fail-closed */ }
    return null;
  }

  /** 窄接口：返回已通过 control-v2 Ed25519 鉴权且租约未过期的宿主实例证据。 */
  getVerifiedInstances({ now = Date.now() } = {}) {
    const out = [];
    for (const h of this.hosts.values()) {
      if (h.protocolVersion !== CONTROL_V2_PROTOCOL_VERSION) continue;
      const alive = Boolean(
        h.verifiedControl
        && h.conn
        && h.conn.open
        && (!h.leaseExpiresAt || now <= h.leaseExpiresAt)
        && (h.lastAppHeartbeatAt == null || (now - h.lastAppHeartbeatAt) <= this.leaseTtlMs),
      );
      out.push({
        coreInstanceId: this.coreInstanceId,
        hostRecordId: h.id,
        platformId: h.platformId || h.host || null,
        hostInstanceId: h.hostInstanceId || null,
        keyId: h.keyId || null,
        protocolVersion: h.protocolVersion,
        connectionEpoch: h.connectionEpoch,
        verifiedControl: alive,
        authenticatedAt: h.authenticatedAt || null,
        lastAppHeartbeatAt: h.lastAppHeartbeatAt || null,
        lastWsPongAt: h.lastWsPongAt || null,
        lastHeartbeatAt: h.lastAppHeartbeatAt || null,
        leaseExpiresAt: h.leaseExpiresAt || null,
        caps: [...h.caps],
        capabilities: h.capabilities ? { ...h.capabilities } : null,
        meta: h.meta ? { ...h.meta } : null,
      });
    }
    return out;
  }

  /** 快照 —— 给面板和 MCP 工具看 */
  snapshot() {
    return [...this.hosts.values()].map((h) => ({
      id: h.id, host: h.host || '(未 hello)', caps: [...h.caps],
      capabilities: h.capabilities ? { ...h.capabilities } : null,
      meta: h.meta || null,
      stubs: Array.isArray(h.meta && h.meta.stubs) ? h.meta.stubs.slice() : [],
      // ★ 2026-11-10：这三样以前只活在注释里（「宿主可能卡住」）—— 现在如实报出来。
      transport: h.transport || 'ws',
      calls: Number.isFinite(h.calls) ? h.calls : 0,
      failures: Number.isFinite(h.failures) ? h.failures : 0,
      // ★ 2026-11-14（协议 v2）：推过来的帧数 + 最近一帧的 topic/时间。
      //   「她的话回不到 QQ」那整晚，面板上没有任何一个数字能说明「事件根本没到」。
      pushes: Number.isFinite(h.pushes) ? h.pushes : 0,
      lastTopic: h.lastTopic || null,
      lastPushAt: h.lastPushAt || null,
      capsAt: h.capsAt || null,
      lastError: h.lastError || null,
      lastErrorAt: h.lastErrorAt || null,
      connectedAt: new Date(h.at).toISOString(),
      // Wave 7 control-v2 扩展字段（向后兼容旧消费者）
      protocolVersion: h.protocolVersion || 'legacy',
      verifiedControl: Boolean(h.verifiedControl),
      coreInstanceId: this.coreInstanceId,
      hostInstanceId: h.hostInstanceId || null,
      platformId: h.platformId || null,
      keyId: h.keyId || null,
      connectionEpoch: h.connectionEpoch ?? null,
      authenticatedAt: h.authenticatedAt || null,
      lastAppHeartbeatAt: h.lastAppHeartbeatAt || null,
      lastWsPongAt: h.lastWsPongAt || null,
      lastHeartbeatAt: h.lastAppHeartbeatAt || null,
      leaseExpiresAt: h.leaseExpiresAt || null,
      state: h.state ? {
        contextTokens: h.state.contextTokens ?? null,
        contextWindow: h.state.contextWindow ?? null,
        turnId: h.state.turnId ?? null,
        outputTokens: h.state.outputTokens ?? null,
        // ★ 2026-11-10 D 切片：**这条 state 属于哪个会话**、**v4 是何时收到的**。
        //   前者让自主能按 targetSession 过滤（不再拿「所有会话里最新的一条」凑数）；
        //   后者是静默判定的时间基准 —— 用我们的钟，不用宿主自报的 at（两台机器未必同源）。
        sessionId: h.state.sessionId ?? null,
        // ★★ 2026-11-13（第二批）：state 是**白名单** —— rec.state 存了全部（`...m`），
        //   但 snapshot 只挑这几个往外交。新字段不加进来，等于发出去又被丢掉。
        //   ★ 这三个是状态台要的：标题 / 是不是子会话 / 水位来源（null = 不知道，不编造）。
        sessionTitle: h.state.sessionTitle ?? null,
        isSub: h.state.isSub === true ? true : (h.state.isSub === false ? false : null),
        watermarkSource: h.state.watermarkSource ?? null,
        atMs: h.state.at,
        turn: h.state.turn ?? null,
        step: h.state.step ?? null,
        // ★★★ 2026-11-21：桥 0.1.7 起会带这两个 —— **必须加进白名单**，否则发出去又被丢掉。
        //   rec.state 是 `...m` 全量存的，但 snapshot 只挑白名单里的往外给；
        //   这条注释上方 311-313 行早就写着「新字段不加进来，等于发出去又被丢掉」，
        //   我这次就是又踩了一遍：stateVia 一直是 null，看上去像"桥没报"。
        //   判据：stateVia=走哪条钩子（agent/pre-step | systemPrompt.context），
        //        fallback=是不是拿不到 agent 时的兜底上报（那种不该当成"这个会话活跃过"的证据）。
        stateVia: h.state.stateVia ?? null,
        fallback: typeof h.state.fallback === 'boolean' ? h.state.fallback : null,
        at: new Date(h.state.at).toISOString(),
      } : null,
    }));
  }

  /**
   * 这个能力**现在真的能干**吗（不只是「声称会」）。
   *
   * ★ 和 whoHas() 的区别，是关键：
   *   whoHas(cap)  = 谁在 hello.caps 里报了这个能力 → **声称**
   *   canDo(cap)   = 报了这个能力、且没在 hello.meta.stubs 里声明它是桩 → **实际能干**
   *
   * ★ 派活前应该问 canDo，不是 whoHas。
   *   问 whoHas 然后超时，等于把「对方的诚实声明」当成了噪音。
   */
  canDo(cap, action = '') {
    return [...this.hosts.values()].filter((h) => {
      if (!h.caps.has(cap) || !h.conn.open) return false;
      if (h.protocolVersion === CONTROL_V2_PROTOCOL_VERSION && !h.verifiedControl) return false;
      if (isCapabilityExplicitlyUnsupported(h, cap, action)) return false;
      const stubs = h.meta && Array.isArray(h.meta.stubs) ? h.meta.stubs : [];
      return !stubs.includes(cap);
    });
  }

  // ───────────────────── push（协议 v2 · 宿主 → v4）─────────────────────

  /**
   * 订阅一个 topic 的 push 帧。
   *
   * ★ 返回**注销函数**（不是对象）—— 调用处（ctx.effect 的 dispose）写得最短。
   * ★ 同名多次订阅 = 多个订阅者，按注册顺序调用（不是覆盖）。
   *
   * @param {string} topic 例：'session/event'
   * @param {(frame:object)=>void} fn 收到的是**整帧**（type/topic/sub/seq/at/data）
   * @returns {() => void} unsubscribe
   */
  subscribe(topic, fn) {
    const t = String(topic || '');
    if (!t) throw new Error('subscribe 需要一个 topic');
    if (typeof fn !== 'function') throw new Error('subscribe(' + t + ') 需要函数');
    if (!this.subs.has(t)) this.subs.set(t, new Set());
    this.subs.get(t).add(fn);
    return () => {
      const s = this.subs.get(t);
      if (!s) return;
      s.delete(fn);
      if (!s.size) this.subs.delete(t);
    };
  }

  /** 注册「宿主断了」的回调。★ 返回注销函数。 */
  onHostClose(fn) {
    if (typeof fn !== 'function') throw new Error('onHostClose 需要函数');
    this.hostCloseHooks.add(fn);
    return () => { this.hostCloseHooks.delete(fn); };
  }

  /**
   * 确认收到（契约 §2.3）。**500ms 合并，只发最大的 seq。**
   *
   * ★ 为什么要合并：一轮 turn 会推好几帧，逐帧回是拿网络写压力换一个宿主并不需要的精度 ——
   *   它只需要知道「到哪儿为止可以裁 ring」。
   * ★ 没收到 ack 宿主要重发吗？**不**（契约明说）。重发会雪崩，补帧靠 resumeFrom。
   */
  ack(sub, seq) {
    const s = String(sub || '');
    if (!s || !Number.isInteger(seq)) return;
    const prev = this.ackQueue.get(s);
    if (prev === undefined || seq > prev) this.ackQueue.set(s, seq);
    if (this.ackTimer) return;
    this.ackTimer = setTimeout(() => { this.ackTimer = null; this.#flushAcks(); }, this.ackDelayMs);
    if (this.ackTimer.unref) this.ackTimer.unref();
  }

  #flushAcks() {
    for (const [sub, seq] of [...this.ackQueue]) {
      this.ackQueue.delete(sub);
      const hostId = this.subOwner.get(sub);
      const h = hostId ? this.hosts.get(hostId) : null;
      if (!h || !h.conn || !h.conn.open) {
        // ★ 连接没了就不发，也**不算确认过**：seq 仍留在 subSeq 里，重连时 resumeFrom 会带上它。
        this.pushStats.ackFailed++;
        continue;
      }
      try { h.conn.send({ type: 'ack', sub, seq }); this.pushStats.acked++; }
      catch (e) { this.pushStats.ackFailed++; this.log('ack 发不出去（' + sub + ' #' + seq + '）：' + ((e && e.message) || e)); }
    }
  }

  /**
   * 一帧 push 到了。四步，顺序不能换：
   * ① 记 seq（按订阅）② host/state 合进本地能力视图 ③ 分发给订阅者 ④ 合并 ack。
   *
   * ★ 幂等**不在这里做**：判据是 per-subscription 的 seq，而「哪些 seq 已经被业务消费过」
   *   只有消费方（bridge-events）知道 —— hub 只负责把帧送到，不替它判重。
   */
  #dispatchPush(rec, m) {
    const topic = String(m.topic || '');
    const sub = String(m.sub || '');
    const seq = Number.isInteger(m.seq) ? m.seq : null;

    this.pushStats.frames++;
    rec.pushes = (rec.pushes || 0) + 1;
    rec.lastPushAt = Date.now();
    rec.lastTopic = topic;

    // ① seq 只许前进不许后退：重复/乱序帧不能把游标拉回去（拉回去 = 下次重连重复补一批）。
    if (sub && seq !== null) {
      const prev = this.subSeq.get(sub);
      if (prev === undefined || seq > prev) this.subSeq.set(sub, seq);
      this.subOwner.set(sub, rec.id);
    }

    // ② host/state = **能力声明变了**，不是业务事件。
    //   不合进本地视图的话，whoHas/canDo 会一直用 hello 那一刻的快照 ——
    //   宿主新开的能力永远看不见，而「看不见」和「没开」在调用方眼里长得一样。
    if (topic === 'host/state') this.#applyHostState(rec, m.data);

    // ③ 分发。★ 一个订阅者抛错不许打断别的（同 broadcast 的规矩）。
    const set = this.subs.get(topic);
    if (!set || !set.size) {
      this.pushStats.noListener++;
      if (!this.warnedTopics.has(topic)) {
        this.warnedTopics.add(topic);
        this.log('push 无人订阅：' + topic + '（第一帧 seq=' + seq + '）—— 事件到了 v4 门口被丢掉了');
      }
    } else {
      this.pushStats.dispatched++;
      for (const fn of [...set]) {
        try { fn(m); } catch (e) { this.log('push 订阅者抛错（' + topic + '）：' + ((e && e.message) || e)); }
      }
    }

    // ④ 确认。★ 无人订阅的帧也确认：不确认会让宿主的 ring 一直涨，
    //   而「没人听」不是宿主的错 —— 重发一遍还是没人听。
    if (sub && seq !== null) this.ack(sub, seq);
    return this.pushStats.dispatched;
  }

  /** host/state 合并进 rec。★ 拿不到的字段保留旧值，不用 null 覆盖掉已知的能力。 */
  #applyHostState(rec, data) {
    if (!data || typeof data !== 'object') return;
    try {
      if (Array.isArray(data.caps)) { rec.caps = new Set(data.caps.map(String)); rec.capsAt = Date.now(); }
      if (data.capabilities && typeof data.capabilities === 'object') {
        const nextCaps = normalizeCapabilitiesMap(data.capabilities);
        if (nextCaps) rec.capabilities = Object.assign({}, rec.capabilities || {}, nextCaps);
      }
      if (Array.isArray(data.stubs)) rec.meta = Object.assign({}, rec.meta || {}, { stubs: data.stubs.map(String) });
      if (Array.isArray(data.agents)) {
        rec.agents = data.agents
          .map((a) => ({
            sessionId: a && (a.sessionId || a.id) ? String(a.sessionId || a.id) : null,
            title: a && a.title ? String(a.title) : null,
          }))
          .filter((a) => a.sessionId);
      }
    } catch (e) {
      this.log('host/state 合并失败（保留旧值）：' + ((e && e.message) || e));
    }
  }

  /** 面板/体检用：订阅、游标、ack、推送计数一次看全。 */
  pushStatus() {
    return {
      subscriptions: [...this.subSeq.entries()].map(([sub, seq]) => ({
        subscriptionId: sub, lastSeq: seq, hostId: this.subOwner.get(sub) || null,
      })),
      listeners: [...this.subs.entries()].map(([t, s]) => ({ topic: t, count: s.size })),
      pendingAcks: [...this.ackQueue.entries()].map(([sub, seq]) => ({ sub, seq })),
      stats: { ...this.pushStats },
      hosts: [...this.hosts.values()].map((h) => ({
        id: h.id, host: h.host, open: Boolean(h.conn && h.conn.open),
        pushes: h.pushes || 0, lastTopic: h.lastTopic || null, lastPushAt: h.lastPushAt || null,
      })),
    };
  }
}
