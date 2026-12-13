// src/federation/mesh.mjs —— AgentSoul v4 跨平台联邦通信协作总线（Federation Mesh）
// ============================================================================
// 让 DSH、Antigravity、Claude Code、Codex、ZCode、手机端、Aurabot 及多台 AgentSoul 实例
// 安全、可靠、异步/实时互通协作。
//
// 硬纪律：
//   1. 防环路死循环保护：hops >= maxHops（默认 3）或 routeTrace 含 toPeer 或自发自收 → 硬拒（LOOP_PREVENTED）；
//   2. 强制宪章脱敏闸：正文、标题、payload 在落盘与投递前一律经脱敏（redactBody / guardRedact），绝不明文泄露凭据；
//   3. 双通道智能投递：在线 WS 宿主优先直推 federation/deliver 并留存审计副本；被动/离线平台原子追加写入持久化信箱；
//   4. 磁盘有界：messages.jsonl 支持重启恢复与超过上限自动原子裁剪，绝不无限膨胀。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { HARNESS_IDS, HARNESS_REGISTRY } from '../adapters/harnesses.mjs';
import { redactBody } from '../organs/guard.mjs';
import { redactHome } from '../util/redact-home.mjs';

export const FEDERATION_MESSAGE_KINDS = Object.freeze([
  'message',
  'task',
  'handoff',
  'reply',
  'event',
]);

export const FEDERATION_PRIORITIES = Object.freeze([
  'low',
  'normal',
  'high',
  'urgent',
]);

export const CAPABILITY_AXES = Object.freeze([
  'read',
  'write',
  'exec',
  'federation',
  'memory',
  'tools',
]);

const CAPABILITY_AXIS_SET = new Set(CAPABILITY_AXES);

export const FEDERATION_DELIVERY_STATES = Object.freeze({
  QUEUED_INBOX: 'queued-inbox',
  DELIVERED_WS: 'delivered-ws',
  DELIVERED_SESSION: 'delivered-session',
  ACKED: 'acked',
  EXPIRED: 'expired',
  UNCONFIRMED: 'unconfirmed',
});

/**
 * 判断消息请求是否携带 Wave 7 跨宿主协调/执行意图。
 * 一旦命中，必须在进入任何旧投递或 session-router 之前分流至协调引擎，且绝不降级走旧直投。
 */
export function hasWave7CoordinationIntent(input) {
  if (!input || typeof input !== 'object') return false;
  if (input.coordinationVersion != null && String(input.coordinationVersion).trim() !== '') return true;
  if (input.execution != null) return true;
  if (input.wave7 === true) return true;
  const payload = input.payload;
  if (payload && typeof payload === 'object') {
    if (payload.coordinationVersion != null && String(payload.coordinationVersion).trim() !== '') return true;
    if (payload.execution != null) return true;
  }
  return false;
}

/**
 * 规范化对端 6 轴能力契约（read / write / exec / federation / memory / tools）。
 * Fail-closed：未声明、缺失或非布尔 true 一律视为 false（不授权）。
 */
export function normalizeCapabilityContract(declared) {
  const granted = {
    read: false,
    write: false,
    exec: false,
    federation: false,
    memory: false,
    tools: false,
  };
  if (!declared) return granted;
  if (Array.isArray(declared) || declared instanceof Set) {
    for (const item of declared) {
      if (typeof item !== 'string') continue;
      const ax = item.trim().toLowerCase();
      if (CAPABILITY_AXIS_SET.has(ax)) granted[ax] = true;
    }
    return granted;
  }
  if (typeof declared === 'object') {
    for (const [k, v] of Object.entries(declared)) {
      const ax = String(k || '').trim().toLowerCase();
      if (CAPABILITY_AXIS_SET.has(ax) && v === true) {
        granted[ax] = true;
      }
    }
  }
  return granted;
}

/**
 * 6 轴联邦能力校验（read / write / exec / federation / memory / tools）：
 * Fail-closed —— 任何未知轴、畸形请求或契约中未授权的轴一律拒绝。
 */
export function validatePeerCapabilities(declared, requested) {
  const granted = normalizeCapabilityContract(declared);
  if (requested === null || requested === undefined || (typeof requested !== 'string' && typeof requested !== 'object')) {
    return {
      ok: false,
      allowed: false,
      code: 'INVALID_CAPABILITY_REQUEST',
      axes: CAPABILITY_AXES,
      granted,
      requested: [],
      denied: [],
      unknownAxes: [],
      reason: 'requested capabilities must be an axis name, array, Set, or boolean axis map',
    };
  }

  const reqAxes = [];
  const unknownAxes = [];
  const seen = new Set();

  if (typeof requested === 'string') {
    const ax = requested.trim().toLowerCase();
    if (!ax || !CAPABILITY_AXIS_SET.has(ax)) unknownAxes.push(requested);
    else { seen.add(ax); reqAxes.push(ax); }
  } else if (Array.isArray(requested) || requested instanceof Set) {
    for (const item of requested) {
      if (typeof item !== 'string' || !item.trim()) {
        unknownAxes.push(String(item));
        continue;
      }
      const ax = item.trim().toLowerCase();
      if (!CAPABILITY_AXIS_SET.has(ax)) {
        unknownAxes.push(item);
        continue;
      }
      if (!seen.has(ax)) {
        seen.add(ax);
        reqAxes.push(ax);
      }
    }
  } else {
    for (const [k, v] of Object.entries(requested)) {
      const ax = String(k || '').trim().toLowerCase();
      if (!CAPABILITY_AXIS_SET.has(ax)) {
        if (v) unknownAxes.push(k);
        continue;
      }
      if (typeof v !== 'boolean') {
        unknownAxes.push(k + ':' + typeof v);
        continue;
      }
      if (v === true && !seen.has(ax)) {
        seen.add(ax);
        reqAxes.push(ax);
      }
    }
  }

  if (unknownAxes.length > 0) {
    return {
      ok: false,
      allowed: false,
      code: 'UNKNOWN_CAPABILITY_AXIS',
      axes: CAPABILITY_AXES,
      granted,
      requested: reqAxes,
      denied: [],
      unknownAxes,
      reason: 'unknown or malformed capability axis: ' + unknownAxes.join(', '),
    };
  }

  const denied = reqAxes.filter((ax) => granted[ax] !== true);
  if (denied.length > 0) {
    return {
      ok: false,
      allowed: false,
      code: 'CAPABILITY_DENIED',
      axes: CAPABILITY_AXES,
      granted,
      requested: reqAxes,
      denied,
      unknownAxes: [],
      reason: 'peer capability contract does not grant requested axes: ' + denied.join(', '),
    };
  }

  return {
    ok: true,
    allowed: true,
    code: 'OK',
    axes: CAPABILITY_AXES,
    granted,
    requested: reqAxes,
    denied: [],
    unknownAxes: [],
    reason: 'all requested capability axes granted',
  };
}

function normalizeAdapterId(raw, fallback = 'federation-mesh') {
  const s = String(raw == null ? '' : raw).trim().toLowerCase().replace(/[^a-z0-9._:/-]+/g, '-').slice(0, 64);
  return s || fallback;
}

/**
 * 内核权威盖章信封来源（from.adapter）：
 * 永远由受信任内核/传输身份覆盖写入 envelope.from.adapter，绝不信任调用方自报的 from.adapter；
 * 若检测到自报与内核实测不符，自动打上 adapterSpoofAttempt 诊断标记。
 */
export function stampEnvelopeOrigin(envelope, {
  kernelAdapter = 'federation-mesh',
  fromPeer = null,
  claimedAdapter = null,
} = {}) {
  const target = (envelope && typeof envelope === 'object') ? envelope : {};
  const peer = normalizePeerId(fromPeer || target.fromPeer || (target.from && target.from.peer) || 'agent-soul') || 'agent-soul';
  const stampedAdapter = normalizeAdapterId(kernelAdapter, 'federation-mesh');
  const rawClaimed = claimedAdapter != null
    ? claimedAdapter
    : ((target.from && typeof target.from === 'object' && target.from.adapter != null)
      ? target.from.adapter
      : (target.fromAdapter != null ? target.fromAdapter : null));
  const claimedStr = rawClaimed == null ? '' : String(rawClaimed).trim();
  const spoofAttemptDetected = Boolean(claimedStr && normalizeAdapterId(claimedStr, '') !== stampedAdapter);

  target.from = {
    peer,
    adapter: stampedAdapter,
    stampedBy: 'kernel',
    spoofAttemptDetected,
    ...(spoofAttemptDetected ? { claimedAdapter: claimedStr.slice(0, 80) } : {}),
  };

  if (spoofAttemptDetected) {
    target.diagnostics = {
      ...(target.diagnostics && typeof target.diagnostics === 'object' ? target.diagnostics : {}),
      adapterSpoofAttempt: true,
      claimedFromAdapter: claimedStr.slice(0, 80),
      stampedFromAdapter: stampedAdapter,
    };
  }

  return {
    envelope: target,
    stampedAdapter,
    spoofAttemptDetected,
    claimedAdapter: spoofAttemptDetected ? claimedStr.slice(0, 80) : null,
  };
}

function isAmbiguousWsFailure(reasonOrErr) {
  const msg = String((reasonOrErr && (reasonOrErr.code || reasonOrErr.message)) || reasonOrErr || '');
  return /timeout|timed\s*out|超时|aborted|econnreset|epipe|socket\s*hang\s*up|closed|unconfirmed|transport\s*drop/i.test(msg);
}

export const DEFAULT_MAX_HOPS = 3;
const MAX_ALLOWED_HOPS = 10;
const DEFAULT_MAX_RING_MESSAGES = 500;
const DEFAULT_MAX_DISK_MESSAGES = 2000;
const DEFAULT_ONLINE_WINDOW_MS = 10 * 60 * 1000;
const DEFAULT_STANDBY_WINDOW_MS = 60 * 60 * 1000;
const DEFAULT_WS_TIMEOUT_MS = 5000;

const EXTRA_PLATFORM_LABELS = Object.freeze({
  mobile: 'Mobile Companion',
  aurabot: 'Aurabot (QQ)',
  native: 'AgentSoul Native',
  'agent-soul': 'AgentSoul Core',
  soul: 'AgentSoul Instance',
});

const SENSITIVE_KEYS = new Set([
  'key', 'apikey', 'token', 'secret', 'password', 'passwd', 'pwd', 'authorization',
  'auth', 'cookie', 'credential', 'credentials', 'passphrase', 'privatekey', 'accesskey',
  'pass', 'passcode', 'sessionid', 'jwt', 'bearer',
]);

function isSensitiveKey(name) {
  const n = String(name == null ? '' : name).toLowerCase().replace(/[^a-z0-9]/g, '');
  if (!n) return false;
  if (/^(monkey|turkey|donkey|keyboard|keyword|keywords|tokenizer|secretary)$/.test(n)) return false;
  if (SENSITIVE_KEYS.has(n)) return true;
  return /(apikey|key|token|secret|password|passwd|authorization|cookie|credential|passphrase)$/.test(n);
}

/**
 * 规范化联邦节点 ID（与 src/adapters/harnesses.mjs 五平台 ID 100% 对齐）。
 */
export function normalizePeerId(raw) {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (!s) return '';
  if (s === 'agy') return 'antigravity';
  if (s === 'qq' || s === 'qq-bot') return 'aurabot';
  if (s === 'claude' || s === 'claudecode') return 'claude-code';
  if (s === '*' || s === 'all') return 'broadcast';
  return s.replace(/[^a-z0-9._:@/-]+/g, '-').slice(0, 80);
}

/**
 * 从节点 ID 或显式 platform 字段推导所属平台。
 */
export function inferPlatform(peerId, explicitPlatform) {
  const p = normalizePeerId(explicitPlatform);
  if (p) return p;
  const id = normalizePeerId(peerId);
  if (!id) return 'unknown';
  for (const h of HARNESS_IDS) {
    if (id === h || id.startsWith(h + '-') || id.startsWith(h + ':')) return h;
  }
  if (id === 'mobile' || id.startsWith('mobile-') || id.startsWith('mobile:')) return 'mobile';
  if (id === 'aurabot' || id.startsWith('aurabot-') || id.startsWith('aurabot:')) return 'aurabot';
  if (id === 'agent-soul' || id.startsWith('soul-') || id.startsWith('soul:')) return 'agent-soul';
  return id;
}

function defaultLabelFor(id, platform) {
  const h = HARNESS_REGISTRY[platform] || HARNESS_REGISTRY[id];
  if (h && h.name) return id === platform ? h.name : `${h.name} (${id})`;
  if (EXTRA_PLATFORM_LABELS[platform]) {
    return id === platform ? EXTRA_PLATFORM_LABELS[platform] : `${EXTRA_PLATFORM_LABELS[platform]} (${id})`;
  }
  return id;
}

function normalizeCapabilities(raw) {
  if (!raw) return [];
  if (Array.isArray(raw)) {
    return [...new Set(raw.map((x) => String(x || '').trim()).filter(Boolean))];
  }
  if (typeof raw === 'object') {
    return Object.entries(raw)
      .filter(([, v]) => v === true || v === 'supported' || v === 1)
      .map(([k]) => String(k).trim())
      .filter(Boolean);
  }
  return [];
}

function defaultCapabilitiesFor(platform) {
  const h = HARNESS_REGISTRY[platform];
  if (h && h.capabilities) return normalizeCapabilities(h.capabilities);
  if (platform === 'mobile') return ['chat', 'notifications', 'federation'];
  if (platform === 'aurabot') return ['qq', 'qqSend', 'events', 'federation'];
  if (platform === 'native') return ['native', 'harness', 'sessionDeliver', 'federation', 'memory', 'echo', 'tools'];
  if (platform === 'agent-soul') return ['memory', 'echo', 'federation', 'mcp'];
  return ['federation'];
}

function atomicWriteJson(filePath, data) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  const tmp = filePath + '.tmp-' + process.pid + '-' + crypto.randomBytes(3).toString('hex');
  fs.writeFileSync(tmp, JSON.stringify(data, null, 2) + '\n', 'utf8');
  fs.renameSync(tmp, filePath);
}

function atomicWriteLines(filePath, lines) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  const tmp = filePath + '.tmp-' + process.pid + '-' + crypto.randomBytes(3).toString('hex');
  const content = lines.length ? lines.join('\n') + '\n' : '';
  fs.writeFileSync(tmp, content, 'utf8');
  fs.renameSync(tmp, filePath);
}

function safeAppendLine(filePath, obj) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.appendFileSync(filePath, JSON.stringify(obj) + '\n', 'utf8');
}

function makeSanitizer(guardRedact) {
  const fn = typeof guardRedact === 'function' ? guardRedact : redactBody;

  function sanitizeText(raw, maxLen = 16000) {
    if (raw == null) return { value: '', changed: false };
    const src = String(raw);
    let out;
    try {
      out = String(fn(src));
    } catch {
      out = '[文本脱敏失败，已省略]';
    }
    // 防御性补充：若外部注入了自定义脱敏器，仍再过一遍内建 guard redactBody 双保险
    if (fn !== redactBody) {
      try { out = String(redactBody(out)); } catch { out = '[文本脱敏失败，已省略]'; }
    }
    out = redactHome(out);
    const trimmed = maxLen > 0 && out.length > maxLen ? out.slice(0, maxLen) + '…' : out;
    return { value: trimmed, changed: out !== src };
  }

  function sanitizeValue(val, depth = 0, tracker = { changed: false }) {
    if (val === null || val === undefined) return val;
    if (depth > 8) {
      tracker.changed = true;
      return '[depth-truncated]';
    }
    if (typeof val === 'string') {
      const r = sanitizeText(val, 8000);
      if (r.changed) tracker.changed = true;
      return r.value;
    }
    if (typeof val === 'number' || typeof val === 'boolean') return val;
    if (Array.isArray(val)) {
      return val.slice(0, 200).map((item) => sanitizeValue(item, depth + 1, tracker));
    }
    if (typeof val === 'object') {
      const out = {};
      const entries = Object.entries(val).slice(0, 200);
      for (const [k, v] of entries) {
        if (isSensitiveKey(k)) {
          out[k] = '***';
          if (v !== '***') tracker.changed = true;
        } else {
          out[k] = sanitizeValue(v, depth + 1, tracker);
        }
      }
      return out;
    }
    return String(val);
  }

  return { sanitizeText, sanitizeValue };
}

/**
 * 创建跨平台联邦通信协作总线（Federation Mesh）。
 */
export function createFederationMesh({
  dataDir = null,
  control = null,
  sessionRouter = null,
  coordination = null,
  harnessesProvider = null,
  localPeersProvider = null,
  guardRedact = null,
  onMessage = null,
  log = () => {},
  kernelAdapter = 'federation-mesh',
  maxRingMessages = DEFAULT_MAX_RING_MESSAGES,
  maxDiskMessages = DEFAULT_MAX_DISK_MESSAGES,
  onlineWindowMs = DEFAULT_ONLINE_WINDOW_MS,
  standbyWindowMs = DEFAULT_STANDBY_WINDOW_MS,
  wsTimeoutMs = DEFAULT_WS_TIMEOUT_MS,
  nowFn = Date.now,
} = {}) {
  let routerRef = sessionRouter || null;
  let coordinationRef = coordination || null;
  let localPeersRef = typeof localPeersProvider === 'function' ? localPeersProvider : null;
  const defaultKernelAdapter = normalizeAdapterId(kernelAdapter, 'federation-mesh');
  let adapterSpoofAttempts = 0;
  const fedDir = dataDir ? path.join(path.resolve(dataDir), 'federation') : null;
  const messagesFile = fedDir ? path.join(fedDir, 'messages.jsonl') : null;
  const peersFile = fedDir ? path.join(fedDir, 'peers.json') : null;

  const ringCap = Math.max(20, Number(maxRingMessages) || DEFAULT_MAX_RING_MESSAGES);
  const diskCap = Math.max(ringCap, Number(maxDiskMessages) || DEFAULT_MAX_DISK_MESSAGES);
  const sanitizer = makeSanitizer(guardRedact);

  // 内存注册节点表：peerId -> record
  const registeredPeers = new Map();
  // 内存消息环形缓存 + 索引
  const messages = [];
  const messageById = new Map();
  let diskLineCount = 0;

  function nowMs() {
    const t = Number(nowFn());
    return Number.isFinite(t) ? t : Date.now();
  }

  function nowIso(ms = nowMs()) {
    return new Date(ms).toISOString();
  }

  function savePeersToDisk() {
    if (!peersFile) return;
    try {
      const list = [...registeredPeers.values()];
      atomicWriteJson(peersFile, { updatedAt: nowIso(), peers: list });
    } catch (e) {
      log('[federation] 保存节点表失败: ' + String((e && e.message) || e));
    }
  }

  function pushToRing(envelope) {
    if (!envelope || !envelope.id) return;
    if (messageById.has(envelope.id)) {
      const idx = messages.findIndex((m) => m.id === envelope.id);
      if (idx >= 0) messages[idx] = envelope;
      messageById.set(envelope.id, envelope);
      return;
    }
    messages.push(envelope);
    messageById.set(envelope.id, envelope);
    while (messages.length > ringCap) {
      const removed = messages.shift();
      if (removed && removed.id) messageById.delete(removed.id);
    }
  }

  function compactDiskIfNeeded() {
    if (!messagesFile || diskLineCount <= diskCap) return;
    try {
      const lines = messages.map((m) => JSON.stringify(m));
      atomicWriteLines(messagesFile, lines);
      diskLineCount = lines.length;
    } catch (e) {
      log('[federation] 裁剪信箱文件失败: ' + String((e && e.message) || e));
    }
  }

  function persistMessage(envelope) {
    if (!messagesFile) return false;
    try {
      safeAppendLine(messagesFile, envelope);
      diskLineCount += 1;
      compactDiskIfNeeded();
      return true;
    } catch (e) {
      log('[federation] 写入信箱失败: ' + String((e && e.message) || e));
      return false;
    }
  }

  function persistStatePatch(patch) {
    if (!messagesFile) return false;
    try {
      safeAppendLine(messagesFile, patch);
      diskLineCount += 1;
      compactDiskIfNeeded();
      return true;
    } catch (e) {
      log('[federation] 写入消息状态变更失败: ' + String((e && e.message) || e));
      return false;
    }
  }

  function loadFromDisk() {
    if (peersFile && fs.existsSync(peersFile)) {
      try {
        const raw = JSON.parse(fs.readFileSync(peersFile, 'utf8').replace(/^\uFEFF/, ''));
        const rows = Array.isArray(raw && raw.peers) ? raw.peers : (Array.isArray(raw) ? raw : []);
        for (const r of rows) {
          const id = normalizePeerId(r && r.id);
          if (!id) continue;
          registeredPeers.set(id, {
            id,
            platform: inferPlatform(id, r.platform),
            label: String(r.label || defaultLabelFor(id, inferPlatform(id, r.platform))).slice(0, 80),
            workspace: r.workspace ? redactHome(String(r.workspace)) : null,
            capabilities: normalizeCapabilities(r.capabilities),
            capabilityContract: r.capabilityContract && typeof r.capabilityContract === 'object'
              ? normalizeCapabilityContract(r.capabilityContract)
              : normalizeCapabilityContract(r.capabilities),
            sessionId: r.sessionId ? String(r.sessionId).slice(0, 120) : null,
            transport: r.transport === 'ws-push' || r.transport === 'http' ? r.transport : 'mcp-inbox',
            registeredAt: r.registeredAt || null,
            lastSeenAt: r.lastSeenAt || null,
            meta: r.meta && typeof r.meta === 'object' ? r.meta : null,
          });
        }
      } catch (e) {
        log('[federation] 加载节点表失败: ' + String((e && e.message) || e));
      }
    }

    if (messagesFile && fs.existsSync(messagesFile)) {
      try {
        const lines = fs.readFileSync(messagesFile, 'utf8').split(/\r?\n/);
        diskLineCount = 0;
        for (const line of lines) {
          const s = line.trim();
          if (!s) continue;
          diskLineCount += 1;
          let rec;
          try { rec = JSON.parse(s); } catch { continue; }
          if (!rec || typeof rec !== 'object') continue;
          if (rec._op === 'state-patch' && rec.messageId) {
            const target = messageById.get(rec.messageId);
            if (target) {
              if (rec.status) target.status = rec.status;
              if (rec.readAt && !target.readAt) target.readAt = rec.readAt;
              if (rec.ackedAt) target.ackedAt = rec.ackedAt;
              if (rec.replyMessageId) target.replyMessageId = rec.replyMessageId;
            }
            continue;
          }
          if (rec.id && rec.fromPeer && rec.toPeer) {
            pushToRing(rec);
          }
        }
      } catch (e) {
        log('[federation] 加载信箱历史失败: ' + String((e && e.message) || e));
      }
    }
  }

  loadFromDisk();

  function refreshExpirations() {
    const t = nowMs();
    for (const m of messages) {
      if (m.status === 'queued-inbox' && m.expiresAt) {
        const exp = Date.parse(m.expiresAt);
        if (Number.isFinite(exp) && t >= exp) {
          m.status = 'expired';
        }
      }
    }
  }

  function countUnreadByPeer() {
    refreshExpirations();
    const counts = new Map();
    for (const m of messages) {
      if (m.status === 'queued-inbox' && !m.readAt) {
        counts.set(m.toPeer, (counts.get(m.toPeer) || 0) + 1);
      }
    }
    return counts;
  }

  function snapshotControlHosts() {
    if (!control || typeof control.snapshot !== 'function') return [];
    try {
      const snap = control.snapshot();
      return Array.isArray(snap) ? snap.filter((h) => h && h.host && h.host !== '(未 hello)') : [];
    } catch {
      return [];
    }
  }

  function findLiveWsHost(peerId) {
    const target = normalizePeerId(peerId);
    if (!target) return null;
    const hosts = snapshotControlHosts();
    for (const h of hosts) {
      const hid = normalizePeerId(h.id);
      const hname = normalizePeerId(h.host);
      if (hname === target || hid === target || inferPlatform(hname) === target) {
        return h;
      }
    }
    return null;
  }

  function readHarnessesSnapshot() {
    if (!harnessesProvider) return null;
    try {
      const res = typeof harnessesProvider === 'function' ? harnessesProvider() : harnessesProvider;
      if (Array.isArray(res)) return res;
      if (res && Array.isArray(res.harnesses)) return res.harnesses;
    } catch (e) {
      log('[federation] harnessesProvider 调用失败: ' + String((e && e.message) || e));
    }
    return null;
  }

  function computePeerStatus(lastSeenIso, installed) {
    if (lastSeenIso) {
      const seenMs = Date.parse(lastSeenIso);
      if (Number.isFinite(seenMs)) {
        const age = Math.max(0, nowMs() - seenMs);
        if (age <= onlineWindowMs) return 'online';
        if (age <= standbyWindowMs) return 'standby';
      }
    }
    if (installed === true) return 'standby';
    return 'offline';
  }

  function registerPeer(input = {}) {
    const o = input && typeof input === 'object' ? input : {};
    const id = normalizePeerId(o.id || o.peerId || o.platform);
    if (!id || id === 'broadcast') {
      throw new Error('registerPeer 需要合法的非空节点 id（不能是 broadcast）');
    }
    const platform = inferPlatform(id, o.platform);
    const prev = registeredPeers.get(id) || null;
    const ts = nowIso();
    const labelClean = o.label != null
      ? sanitizer.sanitizeText(String(o.label), 80).value
      : (prev && prev.label) || defaultLabelFor(id, platform);
    const workspaceClean = o.workspace != null
      ? redactHome(sanitizer.sanitizeText(String(o.workspace), 240).value)
      : (prev ? prev.workspace : null);
    const caps = o.capabilities != null
      ? normalizeCapabilities(o.capabilities)
      : (prev && prev.capabilities && prev.capabilities.length ? prev.capabilities : defaultCapabilitiesFor(platform));
    const capContractSource = o.capabilityContract !== undefined
      ? o.capabilityContract
      : (o.capabilityAxes !== undefined
        ? o.capabilityAxes
        : (o.capabilities !== undefined ? o.capabilities : (prev && prev.capabilityContract ? prev.capabilityContract : caps)));
    const capabilityContract = normalizeCapabilityContract(capContractSource);
    const transport = (o.transport === 'ws-push' || o.transport === 'mcp-inbox' || o.transport === 'http')
      ? o.transport
      : ((prev && prev.transport) || 'mcp-inbox');
    const metaClean = o.meta && typeof o.meta === 'object'
      ? sanitizer.sanitizeValue(o.meta)
      : (prev ? prev.meta : null);

    const rec = {
      id,
      platform,
      label: labelClean,
      workspace: workspaceClean,
      capabilities: caps,
      capabilityContract,
      sessionId: o.sessionId != null ? String(o.sessionId).slice(0, 120) : (prev ? prev.sessionId : null),
      transport,
      registeredAt: (prev && prev.registeredAt) || ts,
      lastSeenAt: ts,
      meta: metaClean,
    };
    registeredPeers.set(id, rec);
    savePeersToDisk();
    return listPeers().find((p) => p.id === id) || {
      ...rec,
      status: 'online',
      unreadCount: countUnreadByPeer().get(id) || 0,
      sources: ['registered'],
      wsHostId: null,
    };
  }

  function touchPeerActivity(peerId, transportHint = 'mcp-inbox', persist = true) {
    const id = normalizePeerId(peerId);
    if (!id || id === 'broadcast') return;
    const ts = nowIso();
    const prev = registeredPeers.get(id);
    if (prev) {
      prev.lastSeenAt = ts;
      if (persist) savePeersToDisk();
      return;
    }
    const platform = inferPlatform(id);
    registeredPeers.set(id, {
      id,
      platform,
      label: defaultLabelFor(id, platform),
      workspace: null,
      capabilities: defaultCapabilitiesFor(platform),
      sessionId: null,
      transport: transportHint,
      registeredAt: ts,
      lastSeenAt: ts,
      meta: null,
    });
    if (persist) savePeersToDisk();
  }

  /**
   * 统一联邦节点注册表：
   *   汇聚 ① control.snapshot() 在线 WS 宿主；② harnessesProvider 五平台宿主；③ 已签到活跃节点。
   */
  function listPeers() {
    const unreadMap = countUnreadByPeer();
    const map = new Map();

    function upsert(id, patch, sourceTag) {
      const key = normalizePeerId(id);
      if (!key || key === 'broadcast') return;
      const prev = map.get(key);
      if (!prev) {
        const platform = inferPlatform(key, patch.platform);
        map.set(key, {
          id: key,
          platform,
          label: patch.label || defaultLabelFor(key, platform),
          status: patch.status || 'offline',
          transport: patch.transport || 'mcp-inbox',
          workspace: patch.workspace || null,
          sessionId: patch.sessionId || null,
          capabilities: normalizeCapabilities(patch.capabilities).length
            ? normalizeCapabilities(patch.capabilities)
            : defaultCapabilitiesFor(platform),
          installed: patch.installed === undefined ? null : Boolean(patch.installed),
          lastSeenAt: patch.lastSeenAt || null,
          unreadCount: unreadMap.get(key) || 0,
          sources: sourceTag ? [sourceTag] : [],
          wsHostId: patch.wsHostId || null,
        });
        return;
      }
      if (patch.label && !prev.sources.includes('registered')) prev.label = patch.label;
      if (patch.workspace) prev.workspace = patch.workspace;
      if (patch.sessionId) prev.sessionId = patch.sessionId;
      if (patch.installed !== undefined && patch.installed !== null) prev.installed = Boolean(patch.installed);
      if (patch.capabilities) {
        prev.capabilities = [...new Set([...prev.capabilities, ...normalizeCapabilities(patch.capabilities)])];
      }
      if (patch.lastSeenAt) {
        const prevMs = prev.lastSeenAt ? Date.parse(prev.lastSeenAt) : 0;
        const nextMs = Date.parse(patch.lastSeenAt);
        if (!prevMs || (Number.isFinite(nextMs) && nextMs >= prevMs)) {
          prev.lastSeenAt = patch.lastSeenAt;
        }
      }
      // 状态优先级：online > standby > offline
      const rank = { offline: 0, standby: 1, online: 2 };
      if (patch.status && (rank[patch.status] ?? 0) > (rank[prev.status] ?? 0)) {
        prev.status = patch.status;
      }
      // 传输优先级：ws-push 最高
      if (patch.transport === 'ws-push' || (patch.transport && prev.transport === 'mcp-inbox')) {
        prev.transport = patch.transport;
      }
      if (patch.wsHostId) prev.wsHostId = patch.wsHostId;
      if (sourceTag && !prev.sources.includes(sourceTag)) prev.sources.push(sourceTag);
      prev.unreadCount = unreadMap.get(key) || 0;
    }

    // 源 ②：五平台宿主基线（若提供 harnessesProvider 则融合探测结果，否则用静态标准清单）
    const probedHarnesses = readHarnessesSnapshot();
    if (probedHarnesses) {
      for (const h of probedHarnesses) {
        if (!h || !h.id) continue;
        const installed = Boolean(h.installed);
        const connected = Boolean(h.connected);
        upsert(h.id, {
          platform: h.id,
          label: h.name || defaultLabelFor(h.id, h.id),
          status: connected ? 'online' : (installed ? 'standby' : 'offline'),
          transport: connected ? 'ws-push' : 'mcp-inbox',
          capabilities: normalizeCapabilities(h.capabilities),
          installed,
        }, 'harness');
      }
    } else {
      for (const hid of HARNESS_IDS) {
        const h = HARNESS_REGISTRY[hid];
        upsert(hid, {
          platform: hid,
          label: h ? h.name : hid,
          status: 'offline',
          transport: 'mcp-inbox',
          capabilities: h ? normalizeCapabilities(h.capabilities) : [],
          installed: null,
        }, 'harness');
      }
    }

    // 源 ③：历史/活跃签到节点
    for (const r of registeredPeers.values()) {
      upsert(r.id, {
        platform: r.platform,
        label: r.label,
        status: computePeerStatus(r.lastSeenAt, false),
        transport: r.transport,
        workspace: r.workspace,
        sessionId: r.sessionId,
        capabilities: r.capabilities,
        lastSeenAt: r.lastSeenAt,
      }, 'registered');
    }

    // 源 ④：本机常驻原生节点（如 native / aurabot 真实运行态）
    if (localPeersRef) {
      let locals = [];
      try { locals = localPeersRef() || []; } catch { locals = []; }
      if (Array.isArray(locals)) {
        for (const lp of locals) {
          if (!lp || !lp.id) continue;
          upsert(lp.id, {
            platform: lp.platform || inferPlatform(lp.id),
            label: lp.label,
            status: lp.status || 'online',
            transport: lp.transport || 'local',
            workspace: lp.workspace || null,
            sessionId: lp.sessionId || null,
            capabilities: lp.capabilities,
            installed: lp.installed === undefined ? true : Boolean(lp.installed),
            lastSeenAt: lp.lastSeenAt || nowIso(),
          }, 'local-runtime');
        }
      }
    }

    // 源 ①：在线 WS 宿主（最高实时优先级）
    for (const h of snapshotControlHosts()) {
      const pid = normalizePeerId(h.host);
      if (!pid) continue;
      const lastAt = (h.state && h.state.at) || h.connectedAt || nowIso();
      const caps = [
        ...(Array.isArray(h.caps) ? h.caps : []),
        ...normalizeCapabilities(h.capabilities),
      ];
      upsert(pid, {
        platform: inferPlatform(pid),
        status: 'online',
        transport: 'ws-push',
        sessionId: (h.state && h.state.sessionId) || null,
        capabilities: caps,
        lastSeenAt: lastAt,
        wsHostId: h.id,
      }, 'ws-control');
    }

    const order = { online: 0, standby: 1, offline: 2 };
    return [...map.values()].sort((a, b) => {
      const oa = order[a.status] ?? 3;
      const ob = order[b.status] ?? 3;
      if (oa !== ob) return oa - ob;
      return a.id.localeCompare(b.id);
    });
  }

  async function tryWsDeliver(wsHost, envelope) {
    if (!wsHost || !control) return { delivered: false, ambiguous: false, reason: 'no-ws-host' };
    try {
      if (typeof control.deliverFederation === 'function') {
        const res = await control.deliverFederation(wsHost.id, envelope);
        if (res && res.ok === false) {
          const reason = res.reason || res.error || res.code || 'ws-deliver-failed';
          return { delivered: false, ambiguous: isAmbiguousWsFailure(res.code || reason), reason };
        }
        return { delivered: true, ambiguous: false, data: res ?? null };
      }
      if (typeof control.exec === 'function') {
        const caps = Array.isArray(wsHost.caps) ? wsHost.caps : [];
        const stubs = Array.isArray(wsHost.stubs) ? wsHost.stubs : [];
        const canFed = caps.includes('federation') && !stubs.includes('federation');
        if (!canFed) {
          // 宿主未声明 federation 能力时不强行 exec，避免污染其 failures 计数，降级为信箱投递
          return { delivered: false, ambiguous: false, reason: 'federation-cap-not-declared' };
        }
        const res = await control.exec(wsHost.id, 'federation', 'deliver', { message: envelope }, wsTimeoutMs);
        if (res && res.ok === false && res.unsupported === true) {
          return { delivered: false, ambiguous: false, reason: res.reason || 'capability_unsupported' };
        }
        if (res && res.ok === false) {
          const reason = res.error || res.reason || res.code || 'ws-rejected';
          return { delivered: false, ambiguous: isAmbiguousWsFailure(res.code || reason), reason };
        }
        return { delivered: true, ambiguous: false, data: res ?? null };
      }
      return { delivered: false, ambiguous: false, reason: 'control-exec-unavailable' };
    } catch (e) {
      const reason = redactHome(String((e && e.message) || e)).slice(0, 200);
      return { delivered: false, ambiguous: isAmbiguousWsFailure(e), reason };
    }
  }

  function resolveTrustedAdapter(fromPeer, kernelCtx) {
    if (kernelCtx && typeof kernelCtx === 'object') {
      const explicit = kernelCtx.adapter || kernelCtx.kernelAdapter;
      if (typeof explicit === 'string' && explicit.trim()) {
        return normalizeAdapterId(explicit, defaultKernelAdapter);
      }
    }
    if (findLiveWsHost(fromPeer)) return 'ws-control';
    const reg = registeredPeers.get(fromPeer);
    if (reg && reg.transport) return normalizeAdapterId(reg.transport, defaultKernelAdapter);
    return defaultKernelAdapter;
  }

  async function deliverSingle(input, kernelCtx = null) {
    // 防御性守卫：Wave 7 协调意图绝不允许滑入旧版单播直投或 session-router
    if (hasWave7CoordinationIntent(input)) {
      return {
        ok: false,
        statusCode: 400,
        code: 'WAVE7_LEGACY_DELIVERY_FORBIDDEN',
        error: 'Wave 7 跨宿主协调作业严禁降级走旧版直投分支',
      };
    }
    const fromPeer = normalizePeerId(input.fromPeer || 'agent-soul');
    const toPeer = normalizePeerId(input.toPeer);
    if (!fromPeer) {
      return { ok: false, code: 'INVALID_SENDER', error: '缺少合法的发送方 fromPeer' };
    }
    if (!toPeer || toPeer === 'broadcast') {
      return { ok: false, code: 'INVALID_TARGET', error: '缺少合法的接收方 toPeer' };
    }

    // 6 轴能力校验（若请求声明了目标能力轴，必须严格依据服务端注册契约校验，绝不采信 input.declaredCapabilities，fail-closed）
    const reqCaps = input.requestedCapabilities !== undefined
      ? input.requestedCapabilities
      : (input.requiredCapabilities !== undefined ? input.requiredCapabilities : input.capabilityAxes);
    if (reqCaps !== undefined) {
      const regPeer = registeredPeers.get(fromPeer) || null;
      const hasTrustedDeclared = Boolean(
        kernelCtx
        && typeof kernelCtx === 'object'
        && Object.prototype.hasOwnProperty.call(kernelCtx, 'declaredCapabilities')
        && kernelCtx.declaredCapabilities !== undefined
      );
      const declaredContract = hasTrustedDeclared
        ? kernelCtx.declaredCapabilities
        : (regPeer ? (regPeer.capabilityContract || regPeer.capabilities) : null);
      const capCheck = validatePeerCapabilities(declaredContract, reqCaps);
      if (!capCheck.allowed) {
        return {
          ok: false,
          code: capCheck.code,
          allowed: false,
          denied: capCheck.denied,
          unknownAxes: capCheck.unknownAxes,
          granted: capCheck.granted,
          requested: capCheck.requested,
          fromPeer,
          toPeer,
          error: '联邦 6 轴能力校验拒绝：' + capCheck.reason,
        };
      }
    }

    const maxHops = Number.isInteger(input.maxHops) && input.maxHops > 0
      ? Math.min(input.maxHops, MAX_ALLOWED_HOPS)
      : DEFAULT_MAX_HOPS;
    const hops = Number.isInteger(input.hops) && input.hops >= 0 ? input.hops : 0;
    const rawTrace = Array.isArray(input.routeTrace)
      ? input.routeTrace.map(normalizePeerId).filter(Boolean)
      : [];

    // 硬防环路保护：跳数超限 / 路由表含目标节点 / 自发自收
    if (hops >= maxHops) {
      return {
        ok: false,
        code: 'LOOP_PREVENTED',
        reason: 'MAX_HOPS_EXCEEDED',
        hops,
        maxHops,
        fromPeer,
        toPeer,
        error: `防环路硬拒：当前跳数 hops=${hops} 已达上限 maxHops=${maxHops}`,
      };
    }
    if (fromPeer === toPeer) {
      return {
        ok: false,
        code: 'LOOP_PREVENTED',
        reason: 'SELF_LOOP',
        fromPeer,
        toPeer,
        error: `防环路硬拒：禁止节点 ${fromPeer} 向自身发送消息`,
      };
    }
    if (rawTrace.includes(toPeer)) {
      return {
        ok: false,
        code: 'LOOP_PREVENTED',
        reason: 'ROUTE_CYCLE',
        fromPeer,
        toPeer,
        routeTrace: rawTrace,
        error: `防环路硬拒：路由链 [${rawTrace.join(' -> ')}] 已包含目标节点 ${toPeer}`,
      };
    }

    const kind = FEDERATION_MESSAGE_KINDS.includes(String(input.kind || 'message'))
      ? String(input.kind || 'message')
      : 'message';
    const priority = FEDERATION_PRIORITIES.includes(String(input.priority || 'normal'))
      ? String(input.priority || 'normal')
      : 'normal';

    const titleRaw = input.title == null ? '' : String(input.title).trim();
    const bodyRaw = input.body == null ? '' : String(input.body);
    if (!titleRaw && !bodyRaw.trim()) {
      return { ok: false, code: 'EMPTY_MESSAGE', error: '消息正文 body 与标题 title 不能同时为空' };
    }

    // 强制宪章脱敏闸（落盘与投递前全字段脱敏）
    const titleSan = sanitizer.sanitizeText(titleRaw, 200);
    const bodySan = sanitizer.sanitizeText(bodyRaw, 16000);
    const payloadTracker = { changed: false };
    const payloadSan = input.payload !== undefined && input.payload !== null
      ? sanitizer.sanitizeValue(input.payload, 0, payloadTracker)
      : null;
    const redacted = Boolean(titleSan.changed || bodySan.changed || payloadTracker.changed);

    const createdMs = nowMs();
    const ttlMs = Number(input.ttlMs);
    const expiresAt = Number.isFinite(ttlMs) && ttlMs > 0 ? nowIso(createdMs + ttlMs) : null;
    const id = 'fed-' + createdMs.toString(36) + '-' + crypto.randomBytes(4).toString('hex');
    const correlationId = input.correlationId
      ? String(input.correlationId).slice(0, 80)
      : ('corr-' + crypto.randomBytes(6).toString('hex'));
    const routeTrace = [...new Set([...rawTrace, fromPeer])];

    const trustedAdapter = resolveTrustedAdapter(fromPeer, kernelCtx);
    const rawClaimedAdapter = (input.from && typeof input.from === 'object' && input.from.adapter != null)
      ? input.from.adapter
      : (input.fromAdapter != null ? input.fromAdapter : null);
    const sanitizedClaimed = rawClaimedAdapter != null
      ? sanitizer.sanitizeText(String(rawClaimedAdapter), 80).value
      : null;

    const envelope = {
      id,
      correlationId,
      replyTo: input.replyTo ? String(input.replyTo).slice(0, 80) : null,
      fromPeer,
      toPeer,
      kind,
      title: titleSan.value,
      body: bodySan.value,
      payload: payloadSan,
      priority,
      hops,
      maxHops,
      routeTrace,
      createdAt: nowIso(createdMs),
      expiresAt,
      status: 'queued-inbox',
      delivery: {
        channel: 'inbox',
        wsHostId: null,
        wsDelivered: false,
        auditSaved: false,
        fallbackReason: null,
      },
      redacted,
      readAt: null,
      ackedAt: null,
      replyMessageId: null,
    };

    // 内核强制盖章 from.adapter，覆写任何调用方伪造的自报适配器并记录诊断标记
    const originStamp = stampEnvelopeOrigin(envelope, {
      kernelAdapter: trustedAdapter,
      fromPeer,
      claimedAdapter: sanitizedClaimed,
    });
    if (originStamp.spoofAttemptDetected) {
      adapterSpoofAttempts += 1;
      log(
        `[federation] 检测到伪造 from.adapter（claimed=${originStamp.claimedAdapter} -> stamped=${originStamp.stampedAdapter}，fromPeer=${fromPeer}）`,
      );
    }

    // 发送方活跃记账
    touchPeerActivity(fromPeer);

    // 真实会话路由优先通道：
    //   1. 显式 deliverToSession=true 或指定 sessionId / workspace / projectId；
    //   2. 多端双向自动路由（非广播、且未显式禁用 deliverToSession=false）：
    //      · aurabot（QQ）→ 自动经白名单直达 QQ；
    //      · native → task / reply / urgent 自动唤醒原生会话；
    //      · antigravity → 双轨制：仅 task / urgent 自动拉起「信箱工作组」承接会话，
    //        普通 message / reply 留在信箱由零打扰 _federationInbox 提示，不刷屏侧栏。
    let sessionDelivery = null;
    const isBroadcast = Boolean(input.payload && input.payload._broadcast === true);
    const autoRouteHost = !isBroadcast && input.deliverToSession !== false && (
      toPeer === 'aurabot'
      || (toPeer === 'native' && (kind === 'task' || kind === 'reply' || priority === 'urgent'))
      || (toPeer === 'antigravity' && (kind === 'task' || priority === 'urgent'))
    );
    const wantSessionDeliver = Boolean(
      routerRef
      && typeof routerRef.deliverToHostSession === 'function'
      && input.skipSessionRouter !== true
      && (input.deliverToSession === true || input.sessionId || input.workspace || input.projectId || autoRouteHost)
    );
    if (wantSessionDeliver) {
      try {
        const sRes = await routerRef.deliverToHostSession({
          host: toPeer,
          workspace: input.workspace,
          projectId: input.projectId,
          workspaceId: input.workspaceId,
          sessionId: input.sessionId,
          message: envelope.body,
          title: envelope.title,
          from: fromPeer,
          kind,
          autoHeal: input.autoHeal,
          metadata: input.metadata || envelope.payload,
          correlationId: envelope.correlationId,
          skipInboxFallback: true,
        });
        sessionDelivery = sRes;
        if (sRes && sRes.ok === true && sRes.delivered === true) {
          envelope.status = 'delivered-session';
          envelope.delivery.channel = 'host-session';
          envelope.delivery.sessionDelivered = true;
          envelope.delivery.sessionDelivery = {
            host: sRes.host,
            channel: sRes.channel || null,
            workspace: sRes.workspace || null,
            originalSessionId: sRes.originalSessionId || null,
            resolvedSessionId: sRes.resolvedSessionId || null,
            healed: Boolean(sRes.healed),
            healAction: sRes.healAction || null,
          };
        } else {
          envelope.delivery.fallbackReason = (sRes && (sRes.code || sRes.stage || sRes.error)) || 'session-deliver-fallback';
          envelope.delivery.sessionDelivery = sRes ? {
            ok: false,
            code: sRes.code || null,
            stage: sRes.stage || null,
            workspace: sRes.workspace || null,
            originalSessionId: sRes.originalSessionId || null,
            resolvedSessionId: sRes.resolvedSessionId || null,
          } : null;
        }
      } catch (e) {
        envelope.delivery.fallbackReason = redactHome(String((e && e.message) || e)).slice(0, 200);
      }
    }

    // 双通道投递：若未通过真实会话直投成功，在线 WS 宿主优先直推 federation/deliver + 同步留存审计副本
    if (envelope.status !== 'delivered-session') {
      const wsHost = findLiveWsHost(toPeer);
      if (wsHost) {
        envelope.delivery.wsHostId = wsHost.id;
        const wsRes = await tryWsDeliver(wsHost, envelope);
        if (wsRes.delivered) {
          envelope.status = 'delivered-ws';
          envelope.delivery.channel = 'ws-push';
          envelope.delivery.wsDelivered = true;
        } else if (wsRes.ambiguous) {
          // 请求发出后超时/断连：对端可能已收到，标为不可自动重试终态 unconfirmed（不降级重投信箱防重发风暴）
          envelope.status = 'unconfirmed';
          envelope.delivery.channel = 'ws-push';
          envelope.delivery.wsDelivered = false;
          envelope.delivery.terminal = true;
          envelope.delivery.retryable = false;
          envelope.delivery.reconciliationRequired = true;
          envelope.delivery.fallbackReason = wsRes.reason || 'ws-post-dispatch-unconfirmed';
        } else {
          envelope.delivery.fallbackReason = wsRes.reason || envelope.delivery.fallbackReason || 'ws-fallback';
        }
      }
    }

    // 无论直推还是信箱，一律落盘审计副本 + 写入内存环形缓存
    pushToRing(envelope);
    envelope.delivery.auditSaved = persistMessage(envelope) || !messagesFile;

    if (typeof onMessage === 'function') {
      try {
        onMessage(envelope);
      } catch (e) {
        log('[federation] onMessage 回调异常: ' + String((e && e.message) || e));
      }
    }

    return {
      ok: envelope.status !== 'unconfirmed',
      id: envelope.id,
      correlationId: envelope.correlationId,
      status: envelope.status,
      ...(envelope.status === 'unconfirmed' ? {
        terminal: true,
        retryable: false,
        unconfirmed: true,
        reconciliationRequired: true,
      } : {}),
      deliveredVia: envelope.delivery.channel,
      redacted: envelope.redacted,
      ...(envelope.diagnostics ? { diagnostics: envelope.diagnostics } : {}),
      ...(sessionDelivery ? {
        sessionDelivery,
        healed: Boolean(sessionDelivery.healed),
        resolvedSessionId: sessionDelivery.resolvedSessionId || null,
        workspace: sessionDelivery.workspace || null,
      } : {}),
      message: envelope,
    };
  }

  /**
   * 跨平台发消息 / 派任务 / 广播。
   * 可选第二参数 kernelCtx 仅由受信任内核层传入（如 { adapter: 'ws-control' }），用于权威盖章 from.adapter。
   */
  async function sendMessage(msg = {}, kernelCtx = null) {
    const input = msg && typeof msg === 'object' ? msg : {};

    // Wave 7 硬分流：只要包含 coordinationVersion 或执行意图，必须在进入旧版广播/直投/session-router 之前截留！
    // 任何无效请求一律 fail-closed 拒绝，严禁降级走旧直投。
    if (hasWave7CoordinationIntent(input)) {
      if (!coordinationRef || typeof coordinationRef.submitJob !== 'function') {
        return {
          ok: false,
          statusCode: 503,
          code: 'COORDINATION_UNAVAILABLE',
          error: 'Wave 7 跨宿主协调引擎未初始化，拒绝降级走旧版投递',
        };
      }
      const fromPeer = normalizePeerId(input.fromPeer || 'agent-soul');
      const trustedAdapter = resolveTrustedAdapter(fromPeer, kernelCtx);
      const rawClaimedAdapter = (input.from && typeof input.from === 'object' && input.from.adapter != null)
        ? input.from.adapter
        : (input.fromAdapter != null ? input.fromAdapter : null);
      const spoofDetected = Boolean(rawClaimedAdapter && normalizeAdapterId(rawClaimedAdapter, '') !== trustedAdapter);
      if (spoofDetected) adapterSpoofAttempts += 1;
      const kernelEnvelope = (kernelCtx && kernelCtx.kernelEnvelope)
        ? kernelCtx.kernelEnvelope
        : {
            stampedBy: 'kernel',
            adapter: trustedAdapter,
            spoofAttemptDetected: spoofDetected,
          };
      return coordinationRef.submitJob(input, {
        authenticatedHostInstanceId: (kernelCtx && kernelCtx.authenticatedHostInstanceId) || undefined,
        kernelEnvelope,
        readonly: kernelCtx && kernelCtx.readonly === true,
      });
    }

    const fromPeer = normalizePeerId(input.fromPeer || 'agent-soul');
    const toPeer = normalizePeerId(input.toPeer);
    if (!toPeer) {
      return { ok: false, code: 'INVALID_TARGET', error: '缺少接收方 toPeer' };
    }

    if (toPeer === 'broadcast') {
      const maxHops = Number.isInteger(input.maxHops) && input.maxHops > 0
        ? Math.min(input.maxHops, MAX_ALLOWED_HOPS)
        : DEFAULT_MAX_HOPS;
      const hops = Number.isInteger(input.hops) && input.hops >= 0 ? input.hops : 0;
      if (hops >= maxHops) {
        return {
          ok: false,
          code: 'LOOP_PREVENTED',
          reason: 'MAX_HOPS_EXCEEDED',
          hops,
          maxHops,
          fromPeer,
          toPeer: 'broadcast',
          error: `防环路硬拒：广播跳数 hops=${hops} 已达上限 maxHops=${maxHops}`,
        };
      }
      const correlationId = input.correlationId
        ? String(input.correlationId).slice(0, 80)
        : ('bcast-' + crypto.randomBytes(6).toString('hex'));

      // 广播目标：所有其他已知活跃/已注册/在线平台（排除发送方自身）
      const allPeers = listPeers();
      const targets = allPeers.filter((p) => (
        p.id !== fromPeer
        && p.id !== 'broadcast'
        && (p.status === 'online' || p.status === 'standby' || p.sources.includes('registered') || p.sources.includes('ws-control'))
      ));

      touchPeerActivity(fromPeer);
      const envelopes = [];
      const failed = [];
      for (const peer of targets) {
        const res = await deliverSingle({
          ...input,
          fromPeer,
          toPeer: peer.id,
          correlationId,
          payload: {
            ...(input.payload && typeof input.payload === 'object' && !Array.isArray(input.payload) ? input.payload : {}),
            _broadcast: true,
          },
        }, kernelCtx);
        if (res.ok) envelopes.push(res.message);
        else failed.push({ toPeer: peer.id, code: res.code || res.status, error: res.error || res.status });
      }

      return {
        ok: true,
        broadcast: true,
        fromPeer,
        correlationId,
        excludedSelf: fromPeer,
        deliveredCount: envelopes.length,
        targets: envelopes.map((e) => ({ toPeer: e.toPeer, id: e.id, status: e.status })),
        failed,
        messages: envelopes,
      };
    }

    return deliverSingle(input, kernelCtx);
  }

  /**
   * 读取发往某平台的协作信箱。
   */
  function readInbox(peerId, opts = {}) {
    const pid = normalizePeerId(peerId);
    if (!pid) return { ok: false, code: 'INVALID_PEER', error: '缺少合法的 peerId', messages: [] };
    refreshExpirations();
    const o = opts && typeof opts === 'object' ? opts : {};
    const unreadOnly = o.unreadOnly !== false;
    const limit = Math.max(1, Math.min(200, Number(o.limit) || 20));
    const markRead = o.markRead === true;
    const kindFilter = o.kind ? String(o.kind) : null;
    const includeWsDelivered = o.includeWsDelivered === true;

    // 纯读模式不写磁盘，仅在 markRead 写入时同步落盘活跃态
    if (markRead) {
      touchPeerActivity(pid, 'mcp-inbox', true);
    } else if (registeredPeers.has(pid)) {
      touchPeerActivity(pid, 'mcp-inbox', false);
    }

    let list = messages.filter((m) => m.toPeer === pid);
    if (kindFilter) list = list.filter((m) => m.kind === kindFilter);
    const total = list.length;
    const unreadAll = list.filter((m) => m.status === 'queued-inbox' && !m.readAt);

    let selected = unreadOnly
      ? list.filter((m) => (m.status === 'queued-inbox' || (includeWsDelivered && m.status === 'delivered-ws')) && !m.readAt)
      : list;

    // 返回最近的 limit 条，按时间正序便于消费
    selected = selected.slice(-limit);

    if (markRead && selected.length) {
      const ts = nowIso();
      for (const m of selected) {
        if (!m.readAt) {
          m.readAt = ts;
          persistStatePatch({ _op: 'state-patch', messageId: m.id, peerId: pid, readAt: ts });
        }
      }
    }

    const remainingUnread = list.filter((m) => m.status === 'queued-inbox' && !m.readAt).length;
    return {
      ok: true,
      peerId: pid,
      total,
      unreadCount: remainingUnread,
      unreadBeforeRead: unreadAll.length,
      markedRead: markRead,
      messages: selected.map((m) => ({ ...m })),
    };
  }

  /**
   * 签收消息已读已处理。
   */
  function ackMessage(peerId, messageId) {
    const mid = String(messageId || '').trim();
    if (!mid) return { ok: false, code: 'INVALID_MESSAGE_ID', error: '缺少 messageId' };
    const m = messageById.get(mid);
    if (!m) return { ok: false, code: 'MESSAGE_NOT_FOUND', error: '找不到消息: ' + mid };

    const pid = peerId ? normalizePeerId(peerId) : m.toPeer;
    if (pid && m.toPeer !== pid) {
      return {
        ok: false,
        code: 'FORBIDDEN_ACK',
        error: `节点 ${pid} 无权签收发给 ${m.toPeer} 的消息 ${mid}`,
      };
    }

    const ts = nowIso();
    m.status = 'acked';
    if (!m.readAt) m.readAt = ts;
    m.ackedAt = ts;
    persistStatePatch({
      _op: 'state-patch',
      messageId: mid,
      peerId: pid,
      status: 'acked',
      readAt: m.readAt,
      ackedAt: ts,
    });
    touchPeerActivity(pid, 'mcp-inbox', true);

    return {
      ok: true,
      messageId: mid,
      peerId: pid,
      status: m.status,
      ackedAt: ts,
    };
  }

  /**
   * 回复原消息并自动路由回原发送方 fromPeer（携带 correlationId 与 replyTo）。
   */
  async function replyMessage(opts = {}, kernelCtx = null) {
    const o = opts && typeof opts === 'object' ? opts : {};
    const mid = String(o.messageId || '').trim();
    if (!mid) return { ok: false, code: 'INVALID_MESSAGE_ID', error: '缺少 messageId' };
    const orig = messageById.get(mid);
    if (!orig) return { ok: false, code: 'MESSAGE_NOT_FOUND', error: '找不到要回复的消息: ' + mid };

    const responder = normalizePeerId(o.fromPeer || orig.toPeer);
    const nextHops = (Number.isInteger(orig.hops) ? orig.hops : 0) + 1;
    const maxHops = Number.isInteger(orig.maxHops) && orig.maxHops > 0 ? orig.maxHops : DEFAULT_MAX_HOPS;

    const origPayload = (orig.payload && typeof orig.payload === 'object' && !Array.isArray(orig.payload)) ? orig.payload : {};
    const inheritedTarget = String(
      (o.payload && (o.payload.target || o.payload.chatId || o.payload.replyTarget))
      || origPayload.replyTarget
      || origPayload.target
      || origPayload.chatId
      || ''
    ).trim();
    const inheritedReturnSession = String(
      o.sessionId
      || (o.payload && o.payload.returnSession)
      || origPayload.returnSession
      || ''
    ).trim();

    const replyPayload = {
      ...(o.payload && typeof o.payload === 'object' && !Array.isArray(o.payload) ? o.payload : {}),
      ...(inheritedTarget ? { target: inheritedTarget } : {}),
      replyStatus: String(o.status || 'completed'),
      ...(o.result !== undefined && o.result !== null ? { result: o.result } : {}),
    };

    const replyPriority = o.priority || orig.priority || 'normal';
    const shouldAutoDeliverReply = o.deliverToSession !== undefined
      ? o.deliverToSession
      : (orig.fromPeer === 'aurabot' || orig.fromPeer === 'native' || (orig.fromPeer === 'dsh' && Boolean(inheritedReturnSession)));

    const res = await sendMessage({
      fromPeer: responder,
      toPeer: orig.fromPeer,
      kind: 'reply',
      title: o.title || ('Re: ' + (orig.title || orig.id)),
      body: o.body != null ? String(o.body) : (`已处理任务（status=${replyPayload.replyStatus}）`),
      payload: replyPayload,
      priority: replyPriority,
      correlationId: orig.correlationId,
      replyTo: orig.id,
      hops: nextHops,
      maxHops,
      ...(inheritedReturnSession ? { sessionId: inheritedReturnSession } : {}),
      ...(shouldAutoDeliverReply !== undefined ? { deliverToSession: shouldAutoDeliverReply } : {}),
      ...(o.from ? { from: o.from } : {}),
      ...(o.fromAdapter != null ? { fromAdapter: o.fromAdapter } : {}),
      // 回复属于回程，不携带去程节点以允许 A -> B -> A，但受 hops < maxHops 防无限对话死循环
      routeTrace: [],
    }, kernelCtx);

    if (!res.ok) return res;

    // 自动签收原消息并关联 replyMessageId
    const ts = nowIso();
    orig.status = 'acked';
    if (!orig.readAt) orig.readAt = ts;
    orig.ackedAt = ts;
    orig.replyMessageId = res.id;
    persistStatePatch({
      _op: 'state-patch',
      messageId: orig.id,
      peerId: responder,
      status: 'acked',
      readAt: orig.readAt,
      ackedAt: ts,
      replyMessageId: res.id,
    });

    return {
      ...res,
      replyTo: orig.id,
      routedTo: orig.fromPeer,
      originalStatus: orig.status,
    };
  }

  function listMessages(opts = {}) {
    refreshExpirations();
    const o = opts && typeof opts === 'object' ? opts : {};
    const limit = Math.max(1, Math.min(200, Number(o.limit) || 50));
    const peer = o.peer ? normalizePeerId(o.peer) : null;
    const kind = o.kind ? String(o.kind) : null;
    const correlationId = o.correlationId ? String(o.correlationId) : null;

    let list = messages;
    if (peer) list = list.filter((m) => m.fromPeer === peer || m.toPeer === peer);
    if (kind) list = list.filter((m) => m.kind === kind);
    if (correlationId) list = list.filter((m) => m.correlationId === correlationId);
    return list.slice(-limit).reverse().map((m) => ({ ...m }));
  }

  /**
   * 联邦拓扑视图：供 UI 渲染跨平台协作星图。
   */
  function topology() {
    refreshExpirations();
    const peers = listPeers();
    const sentCount = new Map();
    const recvCount = new Map();
    const edgeMap = new Map();

    let deliveredWs = 0;
    let queuedInbox = 0;
    let ackedTotal = 0;
    let expiredTotal = 0;
    let unconfirmedTotal = 0;
    let unreadTotal = 0;

    for (const m of messages) {
      sentCount.set(m.fromPeer, (sentCount.get(m.fromPeer) || 0) + 1);
      recvCount.set(m.toPeer, (recvCount.get(m.toPeer) || 0) + 1);
      if (m.delivery && m.delivery.wsDelivered) deliveredWs += 1;
      if (m.status === 'queued-inbox') {
        queuedInbox += 1;
        if (!m.readAt) unreadTotal += 1;
      } else if (m.status === 'acked') {
        ackedTotal += 1;
      } else if (m.status === 'expired') {
        expiredTotal += 1;
      } else if (m.status === 'unconfirmed') {
        unconfirmedTotal += 1;
      }

      const ek = m.fromPeer + '->' + m.toPeer;
      let edge = edgeMap.get(ek);
      if (!edge) {
        edge = {
          id: ek,
          from: m.fromPeer,
          to: m.toPeer,
          count: 0,
          wsCount: 0,
          inboxCount: 0,
          lastKind: m.kind,
          lastAt: m.createdAt,
        };
        edgeMap.set(ek, edge);
      }
      edge.count += 1;
      if (m.delivery && m.delivery.wsDelivered) edge.wsCount += 1;
      else edge.inboxCount += 1;
      edge.lastKind = m.kind;
      edge.lastAt = m.createdAt;
    }

    const nodes = peers.map((p) => ({
      ...p,
      sentCount: sentCount.get(p.id) || 0,
      receivedCount: recvCount.get(p.id) || 0,
    }));

    const onlinePeers = nodes.filter((n) => n.status === 'online').length;
    const standbyPeers = nodes.filter((n) => n.status === 'standby').length;
    const offlinePeers = nodes.filter((n) => n.status === 'offline').length;

    const recentMessages = messages.slice(-20).reverse().map((m) => ({
      id: m.id,
      correlationId: m.correlationId,
      replyTo: m.replyTo,
      fromPeer: m.fromPeer,
      toPeer: m.toPeer,
      kind: m.kind,
      title: m.title,
      priority: m.priority,
      status: m.status,
      deliveredVia: m.delivery ? m.delivery.channel : 'inbox',
      redacted: Boolean(m.redacted),
      createdAt: m.createdAt,
    }));

    return {
      ok: true,
      generatedAt: nowIso(),
      nodes,
      edges: [...edgeMap.values()],
      stats: {
        totalPeers: nodes.length,
        onlinePeers,
        standbyPeers,
        offlinePeers,
        totalMessages: messages.length,
        unreadTotal,
        deliveredWs,
        queuedInbox,
        ackedTotal,
        expiredTotal,
        unconfirmedTotal,
        adapterSpoofAttempts,
      },
      recentMessages,
    };
  }

  function validatePeerCapFor(peerIdOrDeclared, requested) {
    if (typeof peerIdOrDeclared === 'string') {
      const pid = normalizePeerId(peerIdOrDeclared);
      const reg = pid ? registeredPeers.get(pid) : null;
      return validatePeerCapabilities(reg ? (reg.capabilityContract || reg.capabilities) : null, requested);
    }
    return validatePeerCapabilities(peerIdOrDeclared, requested);
  }

  function listUnconfirmed() {
    return messages.filter((m) => m.status === 'unconfirmed').map((m) => ({ ...m }));
  }

  function reconcileUnconfirmed(messageId, { resolution = 'confirmed', note = '', by = 'manual' } = {}) {
    const mid = String(messageId || '').trim();
    const m = messageById.get(mid);
    if (!m) return { ok: false, code: 'MESSAGE_NOT_FOUND', error: '找不到消息: ' + mid };
    if (m.status !== 'unconfirmed') {
      return { ok: false, code: 'NOT_UNCONFIRMED', error: '消息当前状态不是 unconfirmed: ' + m.status };
    }
    const res = String(resolution || '').trim().toLowerCase();
    if (res !== 'confirmed' && res !== 'discarded' && res !== 'requeue-inbox') {
      return { ok: false, code: 'INVALID_RESOLUTION', error: 'resolution 仅支持 confirmed | discarded | requeue-inbox' };
    }
    const ts = nowIso();
    const nextStatus = res === 'confirmed' ? 'acked' : (res === 'requeue-inbox' ? 'queued-inbox' : 'expired');
    m.status = nextStatus;
    if (m.delivery) {
      m.delivery.reconciliationRequired = false;
      m.delivery.reconciliation = {
        resolution: res,
        note: sanitizer.sanitizeText(String(note || ''), 200).value,
        by: String(by || 'manual').slice(0, 60),
        at: ts,
      };
    }
    if (nextStatus === 'acked') {
      if (!m.readAt) m.readAt = ts;
      m.ackedAt = ts;
    }
    persistStatePatch({ _op: 'state-patch', messageId: mid, status: nextStatus, readAt: m.readAt, ackedAt: m.ackedAt });
    return { ok: true, messageId: mid, status: m.status, message: { ...m } };
  }

  return {
    registerPeer,
    listPeers,
    sendMessage,
    readInbox,
    ackMessage,
    replyMessage,
    listMessages,
    topology,
    validatePeerCapabilities: validatePeerCapFor,
    listUnconfirmed,
    reconcileUnconfirmed,
    getMessage(id) {
      const m = messageById.get(String(id || ''));
      return m ? { ...m } : null;
    },
    setSessionRouter(router) {
      routerRef = router || null;
    },
    getSessionRouter() {
      return routerRef;
    },
    setCoordination(coord) {
      coordinationRef = coord || null;
    },
    getCoordination() {
      return coordinationRef;
    },
    setLocalPeersProvider(fn) {
      localPeersRef = typeof fn === 'function' ? fn : null;
    },
    files: Object.freeze({
      dir: fedDir,
      messagesFile,
      peersFile,
    }),
  };
}
