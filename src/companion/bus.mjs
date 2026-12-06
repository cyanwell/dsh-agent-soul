// src/companion/bus.mjs —— Live2D 桌宠统一开放总线（0-Token 直接推送 + 模型调用请求）
//
// ★ 核心定位：
//   让 AgentSoul 其他模块、热加载插件、本机脚本以及 Soul 统一对外 MCP 入口，
//   都能以同一套安全、限流、防污染、尊重免打扰仲裁的接口驱动 Live2D 桌宠，
//   使非核心功能可全部外置为插件或复用 Soul 能力，避免桌宠本体臃肿。
//
// ★ 两种调用模式：
//   1. emit（0-Token 直接推送）：零模型消耗，直接推送气泡文本与动作/表情至 Live2D，
//      并默认以 0-LLM FRAME.EVENT(companion_bus_note, <=120字) 简记入活跃陪伴会话，
//      保证用户后续随口追问时上下文不断链。
//   2. ask（模型调用请求）：向活跃陪伴会话串行发起受控伴聊回合，受限于伴聊安全工具边界
//      （默认禁止越权触发后台委派或执行本机写工具），支持 allowSilent 静默裁决，
//      并将回复与动作自动推送到 Live2D（可配置 deliverToPet=false 仅取结果）。
//
// ★ 四重护栏：
//   ① 按来源限流 + dedupeKey 窗口去重；
//   ② 上下文防污染（简记 <=120 字、仅写陪伴会话、严禁写 RouteB 主工作会话或后台委派会话）；
//   ③ 免打扰仲裁（尊重 RouteB 专注模式 / 接管弹窗展开状态，仅 P0 紧急消息穿透）；
//   ④ 用户完全可控（companion-prefs.json.bus 总开关、allowLlm、allowDelegate、mutedSources）。

import fs from 'node:fs';
import path from 'node:path';
import { FRAME } from '../session/frame.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { redactBody } from '../organs/guard.mjs';
import {
  COMPANION_BUS_NOTE_EVENT,
  MAX_BUS_NOTE_CHARS,
} from '../agent/context-manager.mjs';
import {
  loadCompanionPrefs,
  normalizeBusPrefs,
  resolveCompanionDataDir,
  sanitizeBusSourceId,
} from './profile.mjs';
import {
  normalizeCompanionAction,
  parseCompanionReply,
} from './reply-parser.mjs';

export const BUS_PRIORITIES = Object.freeze(['P0', 'P1', 'P2', 'P3']);
export const BUS_MAX_EMIT_TEXT_CHARS = 240;
export const BUS_MAX_ASK_PROMPT_CHARS = 1200;
export const BUS_MAX_ASK_CONTEXT_CHARS = 600;
export const BUS_MAX_INVOKE_ARGS_CHARS = 400;
export const BUS_INVOKE_TIMEOUT_MS = 15_000;
export const BUS_EMIT_DEDUPE_WINDOW_MS = 15_000;
export const BUS_ASK_DEDUPE_WINDOW_MS = 30_000;
export const BUS_P0_EMIT_MIN_COOLDOWN_MS = 3_000;
export const BUS_P0_ASK_MIN_COOLDOWN_MS = 5_000;
export const BUS_MAX_AUDIT_ENTRIES = 30;
export const BUS_BUSY_WAIT_TIMEOUT_MS = 2_500;
export const BUS_BUSY_POLL_MS = 60;

const SILENT_REPLY_RE = /^\s*(?:\[?\s*SILENT\s*\]?|【\s*SILENT\s*】|<\s*SILENT\s*>|静默|保持安静)\s*$/i;

function clipClean(raw, maxChars = 120) {
  const s = String(raw == null ? '' : raw)
    .replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/g, '')
    .replace(/\s+/g, ' ')
    .trim();
  if (!s) return '';
  if (s.length <= maxChars) return s;
  return s.slice(0, maxChars - 1) + '…';
}

function normalizePriority(raw, fallback = 'P2') {
  const s = String(raw == null ? '' : raw).trim().toUpperCase();
  if (BUS_PRIORITIES.includes(s)) return s;
  return fallback;
}

function normalizeContextNoteMode(raw) {
  if (raw === false) return 'none';
  const s = String(raw == null ? 'brief' : raw).trim().toLowerCase();
  if (s === 'none' || s === 'off' || s === 'false') return 'none';
  return 'brief';
}

function delayUnref(ms) {
  return new Promise((resolve) => {
    const t = setTimeout(resolve, Math.max(1, Math.floor(Number(ms) || 1)));
    if (t.unref) t.unref();
  });
}

function isSourceMuted(sourceLower, mutedList) {
  if (!sourceLower || !Array.isArray(mutedList) || !mutedList.length) return false;
  const stripped = sourceLower.startsWith('plugin:') ? sourceLower.slice('plugin:'.length) : sourceLower;
  const basePlugin = stripped.split('/')[0];
  for (const raw of mutedList) {
    const m = String(raw || '').trim().toLowerCase();
    if (!m) continue;
    if (m === sourceLower || m === stripped || m === basePlugin) return true;
    if (m === `plugin:${basePlugin}`) return true;
    if (sourceLower.startsWith(`${m}/`) || stripped.startsWith(`${m}/`)) return true;
  }
  return false;
}

function sessionMetaLooksCompanion(item) {
  if (!item || typeof item !== 'object') return false;
  if (item.role === 'companion_foreground') return true;
  if (item.purpose === 'companion' || item.purpose === 'companion_foreground') return true;
  if (item.mode === 'companion') return true;
  const meta = item.meta && typeof item.meta === 'object' ? item.meta : null;
  if (meta) {
    if (meta.role === 'companion_foreground' || meta.purpose === 'companion') return true;
  }
  return false;
}

export function createCompanionBus({
  config = {},
  store = null,
  loop = null,
  harnessRuntime = null,
  watcher = null,
  delegationWorker = null,
  nowFn = () => Date.now(),
  busyWaitTimeoutMs = BUS_BUSY_WAIT_TIMEOUT_MS,
  busyPollMs = BUS_BUSY_POLL_MS,
  log = () => {},
} = {}) {
  let cfgRef = config || {};
  let storeRef = store || null;
  let loopRef = loop || null;
  let harnessRef = harnessRuntime || null;
  let watcherRef = watcher || null;
  let delegationWorkerRef = delegationWorker || null;
  let logFn = typeof log === 'function' ? log : () => {};

  const lastEmitAtBySource = new Map(); // sourceLower -> ts
  const lastAskAtBySource = new Map();  // sourceLower -> ts
  let lastGlobalAskAt = 0;

  const dedupeCache = new Map();        // `${mode}|${sourceLower}|${dedupeKey}` -> expiresAt
  const sessionQueueTails = new Map();  // sid -> Promise
  const commands = new Map();           // commandId -> CommandEntry
  let commandOrderSeq = 0;
  const auditRing = [];                 // recent safe invocation logs
  let lastKnownCompanionSid = null;

  const stats = {
    emitTotal: 0,
    emitDelivered: 0,
    emitSuppressed: 0,
    emitNotesRecorded: 0,
    askTotal: 0,
    askDelivered: 0,
    askSilent: 0,
    askSuppressed: 0,
    askErrors: 0,
    invokeTotal: 0,
    invokeSuccess: 0,
    invokeErrors: 0,
  };

  function getPrefsSafe() {
    try {
      const prefs = loadCompanionPrefs(cfgRef);
      return {
        ...prefs,
        bus: normalizeBusPrefs(prefs && prefs.bus),
      };
    } catch {
      return {
        toolPolicy: 'none',
        brainMode: 'route_a',
        boundSessionId: null,
        bus: normalizeBusPrefs({}),
      };
    }
  }

  function recordAudit(entry) {
    const safe = {
      at: new Date(nowFn()).toISOString(),
      mode: entry.mode || 'emit',
      source: entry.source || 'unknown',
      priority: entry.priority || 'P2',
      delivered: Boolean(entry.delivered),
      ...(entry.silent ? { silent: true } : {}),
      ...(entry.reason ? { reason: String(entry.reason) } : {}),
      ...(entry.action ? { action: String(entry.action) } : {}),
      ...(entry.sessionId ? { sessionId: String(entry.sessionId) } : {}),
      ...(entry.contextRecorded !== undefined ? { contextRecorded: Boolean(entry.contextRecorded) } : {}),
      ...(entry.preview ? { preview: clipClean(redactBody(String(entry.preview)), 80) } : {}),
    };
    auditRing.push(safe);
    while (auditRing.length > BUS_MAX_AUDIT_ENTRIES) {
      auditRing.shift();
    }
    return safe;
  }

  function pruneDedupe(now) {
    for (const [k, exp] of dedupeCache.entries()) {
      if (exp <= now) dedupeCache.delete(k);
    }
    while (dedupeCache.size > 512) {
      const oldest = dedupeCache.keys().next().value;
      if (oldest === undefined) break;
      dedupeCache.delete(oldest);
    }
  }

  function checkAndMarkDedupe(mode, sourceLower, dedupeKey, windowMs, now) {
    const cleanKey = clipClean(dedupeKey, 96);
    if (!cleanKey) return false;
    pruneDedupe(now);
    const fullKey = `${mode}|${sourceLower}|${cleanKey}`;
    const exp = dedupeCache.get(fullKey);
    if (exp && exp > now) return true;
    dedupeCache.set(fullKey, now + windowMs);
    return false;
  }

  function sessionExistsOnDisk(sid) {
    if (!sid || !storeRef) return false;
    try {
      if (typeof storeRef.tailFrames === 'function') {
        return Boolean(storeRef.tailFrames(sid, 1));
      }
      if (typeof storeRef.load === 'function') {
        return Boolean(storeRef.load(sid));
      }
    } catch { /* ignore */ }
    return false;
  }

  function readPetPrefsSessionId() {
    try {
      const dataDir = resolveCompanionDataDir(cfgRef);
      const file = path.join(dataDir, 'pet-prefs.json');
      if (!fs.existsSync(file)) return null;
      const obj = JSON.parse(fs.readFileSync(file, 'utf8'));
      const sid = obj && typeof obj.sessionId === 'string' ? obj.sessionId.trim() : '';
      return sid || null;
    } catch {
      return null;
    }
  }

  function collectProtectedNonCompanionSids(prefs) {
    const blocked = new Set();
    if (prefs && prefs.boundSessionId) {
      blocked.add(String(prefs.boundSessionId).trim());
    }
    try {
      const arb = watcherRef && typeof watcherRef.getCompanionFocusArbitration === 'function'
        ? watcherRef.getCompanionFocusArbitration()
        : null;
      if (arb) {
        if (arb.boundSessionId) blocked.add(String(arb.boundSessionId).trim());
        if (arb.workerSessionId) blocked.add(String(arb.workerSessionId).trim());
      }
    } catch { /* ignore */ }
    try {
      const st = delegationWorkerRef && typeof delegationWorkerRef.getStatus === 'function'
        ? delegationWorkerRef.getStatus()
        : null;
      if (st && st.workerSid) blocked.add(String(st.workerSid).trim());
    } catch { /* ignore */ }
    return blocked;
  }

  function collectKnownCompanionSids() {
    const known = new Set();
    if (lastKnownCompanionSid) known.add(lastKnownCompanionSid);
    const fromPetPrefs = readPetPrefsSessionId();
    if (fromPetPrefs) known.add(fromPetPrefs);

    try {
      const st = delegationWorkerRef && typeof delegationWorkerRef.getStatus === 'function'
        ? delegationWorkerRef.getStatus()
        : null;
      if (st) {
        for (const t of [st.runningTask, st.queuedTask, ...(Array.isArray(st.recentTasks) ? st.recentTasks : [])]) {
          if (t && typeof t.foregroundSid === 'string' && t.foregroundSid.trim()) {
            known.add(t.foregroundSid.trim());
          }
        }
      }
    } catch { /* ignore */ }

    try {
      if (storeRef && typeof storeRef.list === 'function') {
        const list = storeRef.list();
        if (Array.isArray(list)) {
          for (const item of list) {
            if (item && item.id && sessionMetaLooksCompanion(item)) {
              known.add(String(item.id).trim());
            }
          }
        }
      }
    } catch { /* ignore */ }

    return known;
  }

  function isSessionKnownCompanion(sid, prefs) {
    const clean = String(sid || '').trim();
    if (!clean) return false;
    const blocked = collectProtectedNonCompanionSids(prefs);
    if (blocked.has(clean)) return false;
    const known = collectKnownCompanionSids();
    if (known.has(clean)) return true;
    try {
      if (watcherRef && typeof watcherRef.isIgnoredSession === 'function' && watcherRef.isIgnoredSession(clean)) {
        return true;
      }
    } catch { /* ignore */ }
    // 检查磁盘首帧头信息（store.load / tailFrames）
    try {
      if (storeRef && typeof storeRef.load === 'function') {
        const s = storeRef.load(clean);
        if (s && sessionMetaLooksCompanion(s.meta || s.header || s)) return true;
        if (s && Array.isArray(s.frames) && s.frames.length && sessionMetaLooksCompanion(s.frames[0])) {
          return true;
        }
      }
    } catch { /* ignore */ }
    return false;
  }

  /**
   * 安全解析目标陪伴会话：
   * - 严禁落到主工作会话（RouteB boundSessionId）或后台委派满血会话（workerSid）；
   * - 显式传入 sessionId 时必须通过陪伴会话归属核验；
   * - 未传时自动定位当前活跃陪伴会话，必要且允许时新建标准陪伴会话并登记为 watcher 忽略会话防自我套娃。
   */
  function resolveCompanionSessionId({ explicitSessionId = '', allowCreate = false, prefs = null } = {}) {
    const activePrefs = prefs || getPrefsSafe();
    const blocked = collectProtectedNonCompanionSids(activePrefs);
    const reqSid = String(explicitSessionId || '').trim();

    if (reqSid) {
      if (blocked.has(reqSid) || !isSessionKnownCompanion(reqSid, activePrefs)) {
        return {
          ok: false,
          code: 'NON_COMPANION_SESSION',
          error: `拒绝写入非陪伴会话（${reqSid}）：桌宠开放接口仅允许作用于陪伴会话`,
        };
      }
      if (storeRef && !sessionExistsOnDisk(reqSid)) {
        return {
          ok: false,
          code: 'SESSION_NOT_FOUND',
          error: `指定的陪伴会话不存在：${reqSid}`,
        };
      }
      lastKnownCompanionSid = reqSid;
      try { watcherRef?.registerIgnoredSession?.(reqSid); } catch { /* ignore */ }
      return { ok: true, sessionId: reqSid, created: false };
    }

    // 1. 优先读独立桌宠当前持久化的 sessionId
    const candidates = [];
    const fromPetPrefs = readPetPrefsSessionId();
    if (fromPetPrefs) candidates.push(fromPetPrefs);
    if (lastKnownCompanionSid) candidates.push(lastKnownCompanionSid);

    // 2. 后台委派记录中的最近前台陪伴会话
    try {
      const st = delegationWorkerRef && typeof delegationWorkerRef.getStatus === 'function'
        ? delegationWorkerRef.getStatus()
        : null;
      if (st) {
        const tasks = [st.runningTask, st.queuedTask, ...(Array.isArray(st.recentTasks) ? [...st.recentTasks].reverse() : [])];
        for (const t of tasks) {
          if (t && typeof t.foregroundSid === 'string' && t.foregroundSid.trim()) {
            candidates.push(t.foregroundSid.trim());
          }
        }
      }
    } catch { /* ignore */ }

    // 3. store 中显式标记为 companion 的会话（最新优先）
    try {
      if (storeRef && typeof storeRef.list === 'function') {
        const list = storeRef.list();
        if (Array.isArray(list)) {
          const matched = list
            .filter((item) => item && item.id && sessionMetaLooksCompanion(item))
            .sort((a, b) => Number(b.mtime || b.createdAt || 0) - Number(a.mtime || a.createdAt || 0));
          for (const item of matched) {
            candidates.push(String(item.id).trim());
          }
        }
      }
    } catch { /* ignore */ }

    for (const sid of candidates) {
      if (!sid || blocked.has(sid)) continue;
      if (!storeRef || sessionExistsOnDisk(sid)) {
        lastKnownCompanionSid = sid;
        try { watcherRef?.registerIgnoredSession?.(sid); } catch { /* ignore */ }
        return { ok: true, sessionId: sid, created: false };
      }
    }

    if (allowCreate && storeRef && typeof storeRef.create === 'function' && !readonlyEnabled()) {
      const cwd = (cfgRef && typeof cfgRef.workspace === 'string' && cfgRef.workspace.trim())
        ? cfgRef.workspace.trim()
        : process.cwd();
      const header = storeRef.create(cwd, 'companion', {
        purpose: 'companion',
        role: 'companion_foreground',
        title: '桌宠陪伴会话',
      });
      const newSid = header && header.id ? String(header.id).trim() : '';
      if (newSid) {
        globalThis.__sessCache = null;
        lastKnownCompanionSid = newSid;
        try { watcherRef?.registerIgnoredSession?.(newSid); } catch { /* ignore */ }
        return { ok: true, sessionId: newSid, created: true };
      }
    }

    return { ok: true, sessionId: null, created: false };
  }

  function checkDisturbanceSuppression(priority, prefs) {
    if (priority === 'P0') return null;
    let brainMode = (prefs && prefs.brainMode) || 'route_a';
    let modalExpanded = false;
    try {
      const arb = watcherRef && typeof watcherRef.getCompanionFocusArbitration === 'function'
        ? watcherRef.getCompanionFocusArbitration()
        : null;
      if (arb) {
        if (arb.brainMode) brainMode = arb.brainMode;
        modalExpanded = Boolean(arb.workerModalExpanded);
      }
    } catch { /* ignore */ }
    if (brainMode === 'route_b') {
      return { reason: 'disturbance_suppressed', detail: '当前处于专注模式（Route B），非 P0 外部推送已自动礼让' };
    }
    if (modalExpanded) {
      return { reason: 'disturbance_suppressed', detail: '当前正在查看后台任务回复弹窗，非 P0 外部推送已自动礼让' };
    }
    return null;
  }

  function isSessionRunning(sid) {
    if (!sid) return false;
    try {
      if (harnessRef) {
        if (harnessRef.activeTurns && typeof harnessRef.activeTurns.has === 'function' && harnessRef.activeTurns.has(sid)) {
          return true;
        }
        if (typeof harnessRef.isRunning === 'function' && harnessRef.isRunning(sid)) {
          return true;
        }
      }
    } catch { /* ignore */ }
    return false;
  }

  function enqueueSessionSerial(sid, fn) {
    const key = String(sid || '__default__');
    const prev = sessionQueueTails.get(key) || Promise.resolve();
    const next = prev.catch(() => {}).then(fn);
    const cleanup = next.finally(() => {
      if (sessionQueueTails.get(key) === cleanup) {
        sessionQueueTails.delete(key);
      }
    });
    sessionQueueTails.set(key, cleanup);
    return next;
  }

  /**
   * 模式 1：0-Token 直接推送（emit）
   * - 零 LLM 消耗；
   * - 推送气泡文本 + 动作/害羞/徽章到 Live2D SSE 流；
   * - 默认写入 <=120 字 0-LLM 事件帧（companion_bus_note）至活跃陪伴会话上下文。
   */
  async function emit(params = {}) {
    stats.emitTotal += 1;
    const raw = params && typeof params === 'object' ? params : {};
    const source = sanitizeBusSourceId(raw.source || '');
    if (!source) {
      return { ok: false, mode: 'emit', code: 'INVALID_SOURCE', error: '缺少有效的 source 调用方标识' };
    }
    const sourceLower = source.toLowerCase();

    const text = clipClean(raw.text, BUS_MAX_EMIT_TEXT_CHARS);
    if (!text) {
      return { ok: false, mode: 'emit', code: 'INVALID_TEXT', error: 'emit 需要非空的 text 推送正文' };
    }

    const priority = normalizePriority(raw.priority, 'P2');
    const badge = clipClean(raw.badge || source, 24) || source;
    const rawAction = raw.action !== undefined ? raw.action : raw.emotion;
    const normAct = rawAction ? normalizeCompanionAction(rawAction) : null;
    const action = normAct ? normAct.action : 'idle';
    const shy = Boolean(raw.shy === true || (normAct && normAct.shy));
    const speak = typeof raw.speak === 'boolean' ? raw.speak : undefined;
    const showOpenMain = raw.showOpenMain === true;
    const contextNoteMode = normalizeContextNoteMode(raw.contextNote);
    const bypassCooldown = raw.bypassCooldown === true;
    const bypassDisturbance = raw.bypassDisturbance === true;
    const prefs = getPrefsSafe();
    const busPrefs = prefs.bus;
    const now = nowFn();

    // 护栏 ④：用户总开关与来源静音列表
    if (!busPrefs.enabled) {
      stats.emitSuppressed += 1;
      recordAudit({ mode: 'emit', source, priority, delivered: false, reason: 'bus_disabled' });
      return { ok: true, mode: 'emit', delivered: false, reason: 'bus_disabled', source, badge };
    }
    if (!bypassCooldown && isSourceMuted(sourceLower, busPrefs.mutedSources)) {
      stats.emitSuppressed += 1;
      recordAudit({ mode: 'emit', source, priority, delivered: false, reason: 'source_muted' });
      return { ok: true, mode: 'emit', delivered: false, reason: 'source_muted', source, badge };
    }

    // 护栏 ①：去重与按来源限流
    if (!bypassCooldown && raw.dedupeKey && checkAndMarkDedupe('emit', sourceLower, raw.dedupeKey, BUS_EMIT_DEDUPE_WINDOW_MS, now)) {
      stats.emitSuppressed += 1;
      recordAudit({ mode: 'emit', source, priority, delivered: false, reason: 'deduped' });
      return { ok: true, mode: 'emit', delivered: false, reason: 'deduped', source, badge };
    }
    const cooldownMs = priority === 'P0'
      ? Math.min(BUS_P0_EMIT_MIN_COOLDOWN_MS, busPrefs.emitCooldownSec * 1000)
      : busPrefs.emitCooldownSec * 1000;
    const lastAt = lastEmitAtBySource.get(sourceLower) || 0;
    if (!bypassCooldown && lastAt > 0 && now - lastAt < cooldownMs) {
      const retryAfterMs = Math.max(1, cooldownMs - (now - lastAt));
      stats.emitSuppressed += 1;
      recordAudit({ mode: 'emit', source, priority, delivered: false, reason: 'rate_limited' });
      return {
        ok: true,
        mode: 'emit',
        delivered: false,
        reason: 'rate_limited',
        retryAfterMs,
        source,
        badge,
      };
    }

    // 护栏 ③：免打扰仲裁（Route B 专注模式 / 后台任务弹窗展开时非 P0 礼让；用户亲手 @ 主动触发可绕过）
    const suppressed = bypassDisturbance ? null : checkDisturbanceSuppression(priority, prefs);
    if (suppressed) {
      stats.emitSuppressed += 1;
      recordAudit({ mode: 'emit', source, priority, delivered: false, reason: suppressed.reason });
      return {
        ok: true,
        mode: 'emit',
        delivered: false,
        reason: suppressed.reason,
        detail: suppressed.detail,
        source,
        badge,
      };
    }

    // 护栏 ②：提前核验显式 sessionId（防止推送了却越权）
    let resolvedSid = null;
    if (raw.sessionId) {
      const sidCheck = resolveCompanionSessionId({
        explicitSessionId: raw.sessionId,
        allowCreate: false,
        prefs,
      });
      if (!sidCheck.ok) {
        return { ok: false, mode: 'emit', code: sidCheck.code, error: sidCheck.error };
      }
      resolvedSid = sidCheck.sessionId;
    } else if (contextNoteMode !== 'none') {
      const sidCheck = resolveCompanionSessionId({
        allowCreate: !readonlyEnabled(),
        prefs,
      });
      if (sidCheck.ok) resolvedSid = sidCheck.sessionId;
    }

    lastEmitAtBySource.set(sourceLower, now);

    // 1. 0-Token 推送至 Live2D 监听流
    let reminder = null;
    if (watcherRef && typeof watcherRef.emitBusReminder === 'function') {
      reminder = watcherRef.emitBusReminder({
        source,
        badge,
        action,
        shy,
        text,
        priority,
        via: 'bus_direct',
        ...(speak !== undefined ? { speak } : {}),
        showOpenMain,
        sessionId: resolvedSid || '',
      });
    }

    // 2. 0-LLM 上下文简记落入活跃陪伴会话（严格 <= 120 字、绝不写主会话、只读模式下跳过落盘）
    let contextRecorded = false;
    let eventSeq = null;
    let projectedNote = null;
    if (contextNoteMode !== 'none' && !readonlyEnabled() && storeRef && typeof storeRef.append === 'function' && resolvedSid) {
      const noteRaw = raw.noteText ? clipClean(raw.noteText, MAX_BUS_NOTE_CHARS) : text;
      const safeNoteBody = redactBody(noteRaw);
      projectedNote = clipClean(`[外部动态·${badge}] ${safeNoteBody}`, MAX_BUS_NOTE_CHARS);
      try {
        const evFrame = storeRef.append(resolvedSid, FRAME.EVENT, {
          eventType: COMPANION_BUS_NOTE_EVENT,
          busMode: 'emit',
          source,
          badge,
          action,
          shy,
          priority,
          projectedIntoNextUser: true,
          projectedNote,
        });
        if (evFrame && Number.isFinite(Number(evFrame.seq))) {
          eventSeq = Number(evFrame.seq);
        }
        contextRecorded = true;
        stats.emitNotesRecorded += 1;
      } catch (e) {
        logFn('[companion-bus] 写入 0-LLM 陪伴简记失败（不影响推送）：' + String((e && e.message) || e).slice(0, 120));
      }
    }

    stats.emitDelivered += 1;
    recordAudit({
      mode: 'emit',
      source,
      priority,
      delivered: true,
      action,
      sessionId: resolvedSid,
      contextRecorded,
      preview: text,
    });

    return {
      ok: true,
      mode: 'emit',
      delivered: true,
      tokensUsed: 0,
      source,
      badge,
      priority,
      action,
      shy,
      text,
      reminderId: reminder ? reminder.id : null,
      sessionId: resolvedSid,
      contextRecorded,
      eventSeq,
      projectedNote,
    };
  }

  /**
   * 模式 2：模型调用请求（ask）
   * - 向陪伴会话串行发起受控伴聊回合；
   * - 严禁越权调用主工作工具或劫持非陪伴会话；
   * - 支持 allowSilent（模型可主动决定 [SILENT] 保持安静不打扰）。
   */
  async function ask(params = {}) {
    stats.askTotal += 1;
    if (readonlyEnabled()) {
      return {
        ok: false,
        mode: 'ask',
        status: 'rejected',
        reason: 'UNAVAILABLE',
        code: 'SOUL_READONLY',
        error: '只读模式禁止向陪伴会话发起模型调用请求',
      };
    }

    const raw = params && typeof params === 'object' ? params : {};
    const source = sanitizeBusSourceId(raw.source || '');
    if (!source) {
      return { ok: false, mode: 'ask', code: 'INVALID_SOURCE', error: '缺少有效的 source 调用方标识' };
    }
    const sourceLower = source.toLowerCase();

    const prompt = clipClean(raw.prompt, BUS_MAX_ASK_PROMPT_CHARS);
    if (!prompt) {
      return { ok: false, mode: 'ask', code: 'INVALID_PROMPT', error: 'ask 需要非空的 prompt 请求正文' };
    }
    const contextText = clipClean(raw.context || '', BUS_MAX_ASK_CONTEXT_CHARS);
    const priority = normalizePriority(raw.priority, 'P2');
    const badge = clipClean(raw.badge || source, 24) || source;
    const allowSilent = raw.allowSilent !== false;
    const deliverToPet = raw.deliverToPet !== false;
    const speak = typeof raw.speak === 'boolean' ? raw.speak : undefined;
    const showOpenMain = raw.showOpenMain === true;
    const bypassCooldown = raw.bypassCooldown === true;
    const bypassDisturbance = raw.bypassDisturbance === true;
    const prefs = getPrefsSafe();
    const busPrefs = prefs.bus;
    const now = nowFn();

    // 护栏 ④：用户开关检查
    if (!busPrefs.enabled) {
      stats.askSuppressed += 1;
      recordAudit({ mode: 'ask', source, priority, delivered: false, reason: 'bus_disabled' });
      return { ok: true, mode: 'ask', delivered: false, silent: false, reason: 'bus_disabled', source, badge };
    }
    if (!busPrefs.allowLlm) {
      stats.askSuppressed += 1;
      recordAudit({ mode: 'ask', source, priority, delivered: false, reason: 'bus_llm_disabled' });
      return { ok: true, mode: 'ask', delivered: false, silent: false, reason: 'bus_llm_disabled', source, badge };
    }
    if (!bypassCooldown && isSourceMuted(sourceLower, busPrefs.mutedSources)) {
      stats.askSuppressed += 1;
      recordAudit({ mode: 'ask', source, priority, delivered: false, reason: 'source_muted' });
      return { ok: true, mode: 'ask', delivered: false, silent: false, reason: 'source_muted', source, badge };
    }

    // 护栏 ①：去重与双重限流（单源冷却 + 全局冷却）
    if (!bypassCooldown && raw.dedupeKey && checkAndMarkDedupe('ask', sourceLower, raw.dedupeKey, BUS_ASK_DEDUPE_WINDOW_MS, now)) {
      stats.askSuppressed += 1;
      recordAudit({ mode: 'ask', source, priority, delivered: false, reason: 'deduped' });
      return { ok: true, mode: 'ask', delivered: false, silent: false, reason: 'deduped', source, badge };
    }
    const srcCooldownMs = priority === 'P0'
      ? Math.min(BUS_P0_ASK_MIN_COOLDOWN_MS, busPrefs.askCooldownSec * 1000)
      : busPrefs.askCooldownSec * 1000;
    const lastSrcAt = lastAskAtBySource.get(sourceLower) || 0;
    if (!bypassCooldown && lastSrcAt > 0 && now - lastSrcAt < srcCooldownMs) {
      const retryAfterMs = Math.max(1, srcCooldownMs - (now - lastSrcAt));
      stats.askSuppressed += 1;
      recordAudit({ mode: 'ask', source, priority, delivered: false, reason: 'rate_limited' });
      return { ok: true, mode: 'ask', delivered: false, silent: false, reason: 'rate_limited', retryAfterMs, source, badge };
    }
    const globalCooldownMs = priority === 'P0'
      ? Math.min(BUS_P0_ASK_MIN_COOLDOWN_MS, busPrefs.globalAskCooldownSec * 1000)
      : busPrefs.globalAskCooldownSec * 1000;
    if (!bypassCooldown && lastGlobalAskAt > 0 && now - lastGlobalAskAt < globalCooldownMs) {
      const retryAfterMs = Math.max(1, globalCooldownMs - (now - lastGlobalAskAt));
      stats.askSuppressed += 1;
      recordAudit({ mode: 'ask', source, priority, delivered: false, reason: 'global_rate_limited' });
      return { ok: true, mode: 'ask', delivered: false, silent: false, reason: 'global_rate_limited', retryAfterMs, source, badge };
    }

    // 护栏 ③：免打扰仲裁
    const suppressed = bypassDisturbance ? null : checkDisturbanceSuppression(priority, prefs);
    if (suppressed) {
      stats.askSuppressed += 1;
      recordAudit({ mode: 'ask', source, priority, delivered: false, reason: suppressed.reason });
      return {
        ok: true,
        mode: 'ask',
        delivered: false,
        silent: false,
        reason: suppressed.reason,
        detail: suppressed.detail,
        source,
        badge,
      };
    }

    // 护栏 ②：安全解析陪伴会话（绝不劫持主工作会话或后台委派会话）
    const sidRes = resolveCompanionSessionId({
      explicitSessionId: raw.sessionId || '',
      allowCreate: true,
      prefs,
    });
    if (!sidRes.ok) {
      return { ok: false, mode: 'ask', code: sidRes.code, error: sidRes.error };
    }
    const companionSid = sidRes.sessionId;
    if (!companionSid) {
      return {
        ok: false,
        mode: 'ask',
        code: 'COMPANION_SESSION_UNAVAILABLE',
        error: '无法定位或创建陪伴会话',
      };
    }

    const canRunHarness = harnessRef && typeof harnessRef.runTurn === 'function';
    const canRunLoop = loopRef && typeof loopRef.turn === 'function';
    if (!canRunHarness && !canRunLoop) {
      return {
        ok: false,
        mode: 'ask',
        code: 'COMPANION_RUNTIME_UNAVAILABLE',
        error: '伴聊执行运行时尚未就绪',
      };
    }

    // 护栏 ④：伴聊安全工具策略收口 —— 外部调用默认禁止委派，绝不越权放大到工程写工具
    const canDelegate = raw.allowDelegate === true
      && busPrefs.allowDelegate === true
      && prefs.toolPolicy === 'delegate-only';
    const safeToolPolicy = canDelegate
      ? 'delegate-only'
      : (prefs.toolPolicy === 'memory-readonly' ? 'memory-readonly' : 'none');

    const promptLines = [
      `[外部模块请求 · 来源: ${badge} · 优先级: ${priority}]`,
      prompt,
    ];
    if (contextText) {
      promptLines.push(`附带背景：${contextText}`);
    }
    if (allowSilent) {
      promptLines.push('（如果觉得此刻不值得打扰用户，只输出 [SILENT] 即可保持安静；若需要提醒，请按日常伴聊口吻简短回应。）');
    }
    const framedInput = promptLines.join('\n');

    // 先占位冷却时间，避免并发重复打入 LLM
    lastAskAtBySource.set(sourceLower, now);
    lastGlobalAskAt = now;

    return await enqueueSessionSerial(companionSid, async () => {
      // 等待用户正在伴聊的活跃回合结束（有界退避，绝不打断用户发言）
      const waitDeadline = Date.now() + Math.max(0, Number(busyWaitTimeoutMs) || 0);
      while (isSessionRunning(companionSid)) {
        const rem = waitDeadline - Date.now();
        if (rem <= 0) {
          stats.askSuppressed += 1;
          recordAudit({ mode: 'ask', source, priority, delivered: false, reason: 'companion_busy', sessionId: companionSid });
          return {
            ok: true,
            mode: 'ask',
            delivered: false,
            silent: false,
            reason: 'companion_busy',
            sessionId: companionSid,
            source,
            badge,
          };
        }
        await delayUnref(Math.min(Math.max(10, Number(busyPollMs) || BUS_BUSY_POLL_MS), rem));
      }

      const turnOpts = {
        profile: 'companion',
        origin: 'companion_bus',
        toolPolicy: safeToolPolicy,
        companionOptions: {
          toolPolicy: safeToolPolicy,
          enableActionTag: true,
          ...(raw.lengthPreset ? { lengthPreset: raw.lengthPreset } : {}),
        },
        ...(canDelegate && delegationWorkerRef ? { delegationWorker: delegationWorkerRef } : {}),
      };

      let runRes;
      try {
        if (canRunHarness) {
          runRes = await harnessRef.runTurn(companionSid, { text: framedInput }, turnOpts);
        } else {
          runRes = await loopRef.turn(companionSid, framedInput, null, turnOpts);
        }
      } catch (err) {
        stats.askErrors += 1;
        const msg = clipClean(String((err && err.message) || err || '伴聊请求执行异常'), 240);
        recordAudit({ mode: 'ask', source, priority, delivered: false, reason: 'turn_exception', sessionId: companionSid });
        return {
          ok: false,
          mode: 'ask',
          code: 'COMPANION_TURN_FAILED',
          error: msg,
          sessionId: companionSid,
          source,
          badge,
        };
      }

      if (runRes && runRes.busy === true) {
        stats.askSuppressed += 1;
        recordAudit({ mode: 'ask', source, priority, delivered: false, reason: 'companion_busy', sessionId: companionSid });
        return {
          ok: true,
          mode: 'ask',
          delivered: false,
          silent: false,
          reason: 'companion_busy',
          sessionId: companionSid,
          source,
          badge,
        };
      }

      if (!runRes || runRes.ok === false || runRes.error) {
        stats.askErrors += 1;
        const msg = clipClean(String((runRes && runRes.error) || '伴聊模型调用失败'), 240);
        recordAudit({ mode: 'ask', source, priority, delivered: false, reason: 'turn_failed', sessionId: companionSid });
        return {
          ok: false,
          mode: 'ask',
          code: 'COMPANION_TURN_FAILED',
          error: msg,
          sessionId: companionSid,
          source,
          badge,
        };
      }

      const rawReply = String(runRes.text || '').trim();
      const parsed = parseCompanionReply(rawReply, { maxBubbles: 3, maxBubbleChars: 120 });

      if (allowSilent && (!parsed.cleanText || SILENT_REPLY_RE.test(parsed.cleanText))) {
        stats.askSilent += 1;
        recordAudit({ mode: 'ask', source, priority, delivered: false, silent: true, sessionId: companionSid });
        return {
          ok: true,
          mode: 'ask',
          delivered: false,
          silent: true,
          sessionId: companionSid,
          source,
          badge,
          reply: '',
          bubbles: [],
          action: parsed.action || 'idle',
          shy: Boolean(parsed.shy),
          toolPolicy: safeToolPolicy,
        };
      }

      const deliveryText = parsed.bubbles.length ? parsed.bubbles.join('|||') : parsed.cleanText;
      let reminder = null;
      let delivered = false;
      if (deliverToPet && deliveryText && watcherRef && typeof watcherRef.emitBusReminder === 'function') {
        reminder = watcherRef.emitBusReminder({
          source,
          badge,
          action: parsed.action || 'idle',
          shy: Boolean(parsed.shy),
          text: deliveryText,
          priority,
          via: 'bus_llm',
          ...(speak !== undefined ? { speak } : {}),
          showOpenMain,
          sessionId: companionSid,
        });
        delivered = Boolean(reminder);
      }

      if (delivered) stats.askDelivered += 1;
      recordAudit({
        mode: 'ask',
        source,
        priority,
        delivered,
        action: parsed.action || 'idle',
        sessionId: companionSid,
        preview: parsed.cleanText,
      });

      return {
        ok: true,
        mode: 'ask',
        delivered,
        silent: false,
        sessionId: companionSid,
        source,
        badge,
        priority,
        reply: parsed.cleanText,
        bubbles: parsed.bubbles,
        action: parsed.action || 'idle',
        shy: Boolean(parsed.shy),
        reminderId: reminder ? reminder.id : null,
        toolPolicy: safeToolPolicy,
      };
    });
  }

  function cleanCommandToken(raw, maxChars = 32) {
    return String(raw == null ? '' : raw)
      .replace(/^@+/, '')
      .replace(/[\x00-\x1f\x7f\s]+/g, '')
      .trim()
      .slice(0, maxChars);
  }

  function publicCommandView(entry) {
    if (!entry) return null;
    return {
      id: entry.id,
      pluginId: entry.pluginId,
      name: entry.name,
      displayName: entry.displayName,
      aliases: [...entry.aliases],
      description: entry.description,
      placeholder: entry.placeholder,
      badge: entry.badge,
      mode: entry.mode,
    };
  }

  /**
   * 注册一个可在桌宠输入窗通过 `@名称` 主动唤起的插件小指令。
   * 返回幂等注销函数，供 PluginHost 在插件停用/热重载时 100% 回收。
   */
  function registerCommand(spec = {}) {
    if (!spec || typeof spec !== 'object' || typeof spec.handler !== 'function') {
      throw new Error('registerCommand 需要包含 handler 函数的对象');
    }
    const pluginId = sanitizeBusSourceId(spec.pluginId || spec.source || 'external') || 'external';
    const cleanName = cleanCommandToken(spec.name || spec.displayName || '', 32);
    const cleanDisplay = clipClean(String(spec.displayName || cleanName).replace(/^@+/, ''), 24);
    if (!cleanName || !cleanDisplay) {
      throw new Error('registerCommand 需要有效的 name 或 displayName');
    }
    const rawId = spec.id ? sanitizeBusSourceId(spec.id) : `${pluginId}:${cleanName.toLowerCase()}`;
    const id = rawId || `${pluginId}:${++commandOrderSeq}`;

    const aliases = [];
    const seenAlias = new Set([cleanName.toLowerCase(), cleanDisplay.toLowerCase()]);
    if (Array.isArray(spec.aliases)) {
      for (const item of spec.aliases) {
        const a = cleanCommandToken(item, 24);
        if (!a) continue;
        const low = a.toLowerCase();
        if (seenAlias.has(low)) continue;
        seenAlias.add(low);
        aliases.push(a);
        if (aliases.length >= 8) break;
      }
    }

    const entry = {
      id,
      pluginId,
      name: cleanName,
      displayName: cleanDisplay,
      aliases,
      description: clipClean(spec.description || '', 80),
      placeholder: clipClean(spec.placeholder || '', 60),
      badge: clipClean(spec.badge || cleanDisplay, 24) || cleanDisplay,
      mode: String(spec.mode || 'direct').trim().toLowerCase() === 'ask' ? 'ask' : 'direct',
      handler: spec.handler,
      order: ++commandOrderSeq,
    };
    commands.set(id, entry);

    let removed = false;
    return () => {
      if (removed) return;
      removed = true;
      if (commands.get(id) === entry) {
        commands.delete(id);
      }
    };
  }

  function listCommands() {
    return Array.from(commands.values())
      .sort((a, b) => a.order - b.order)
      .map(publicCommandView);
  }

  function matchCommand(rawQuery) {
    const token = cleanCommandToken(rawQuery, 48).toLowerCase();
    if (!token) return null;
    // 1. 精确命中 id / name / displayName / aliases
    for (const entry of commands.values()) {
      if (
        entry.id.toLowerCase() === token
        || entry.name.toLowerCase() === token
        || entry.displayName.toLowerCase() === token
        || entry.aliases.some((a) => a.toLowerCase() === token)
      ) {
        return entry;
      }
    }
    return null;
  }

  /**
   * 主动调用一个通过 `@名称` 触发的已注册插件命令：
   * - 用户在输入窗主动点名触发：默认绕过外部推送 10s 冷却与专注模式免打扰抑制；
   * - 严守只读模式、总开关、15s 执行超时与故障隔离边界；
   * - 支持返回字符串或 `{ text, action, shy, badge, speak, contextNote, noteText }` 由总线自动 0-Token 推送并简记。
   */
  async function invokeCommand(params = {}) {
    stats.invokeTotal += 1;
    if (readonlyEnabled()) {
      return {
        ok: false,
        mode: 'invoke',
        status: 'rejected',
        reason: 'UNAVAILABLE',
        code: 'SOUL_READONLY',
        error: '只读模式禁止执行插件主动调用指令',
      };
    }

    const raw = params && typeof params === 'object' ? params : {};
    const prefs = getPrefsSafe();
    if (!prefs.bus.enabled) {
      return {
        ok: false,
        mode: 'invoke',
        code: 'BUS_DISABLED',
        error: '桌宠开放接口总开关已关闭，可在设置页重新启用',
      };
    }

    const rawCmd = String(raw.command || raw.name || '').trim();
    const entry = matchCommand(rawCmd);
    if (!entry) {
      return {
        ok: false,
        mode: 'invoke',
        code: 'COMMAND_NOT_FOUND',
        error: `未找到名为「@${cleanCommandToken(rawCmd, 32) || '?'}」的已注册桌宠插件指令`,
      };
    }

    const argsText = clipClean(raw.args || '', BUS_MAX_INVOKE_ARGS_CHARS);
    const rawText = clipClean(raw.rawText || (argsText ? `@${entry.displayName} ${argsText}` : `@${entry.displayName}`), BUS_MAX_INVOKE_ARGS_CHARS + 48);
    const sidRes = resolveCompanionSessionId({
      explicitSessionId: raw.sessionId || '',
      allowCreate: true,
      prefs,
    });
    if (!sidRes.ok) {
      return { ok: false, mode: 'invoke', code: sidRes.code, error: sidRes.error };
    }
    const companionSid = sidRes.sessionId;
    const invokerSource = `plugin:${entry.pluginId}`;
    const cmdView = publicCommandView(entry);

    // 面向本次用户主动点名触发的隔离 companion 客户端（允许免冷却、免专注打扰抑制）
    const activeCompanion = Object.freeze({
      pluginId: entry.pluginId,
      emit(p = {}) {
        const o = p && typeof p === 'object' ? p : {};
        return emit({
          ...o,
          source: invokerSource,
          badge: o.badge || entry.badge,
          sessionId: o.sessionId || companionSid || undefined,
          bypassCooldown: true,
          bypassDisturbance: true,
        });
      },
      ask(p = {}) {
        const o = p && typeof p === 'object' ? p : {};
        return ask({
          ...o,
          source: invokerSource,
          badge: o.badge || entry.badge,
          sessionId: o.sessionId || companionSid || undefined,
          bypassCooldown: true,
          bypassDisturbance: true,
        });
      },
      status() {
        return status();
      },
    });

    let handlerRes;
    let timer = null;
    try {
      const execPromise = Promise.resolve().then(() => entry.handler({
        args: argsText,
        rawText,
        command: cmdView,
        sessionId: companionSid,
        companion: activeCompanion,
      }));
      const timeoutPromise = new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error(`插件指令 @${entry.displayName} 执行超时（>${BUS_INVOKE_TIMEOUT_MS}ms）`)), BUS_INVOKE_TIMEOUT_MS);
        if (timer.unref) timer.unref();
      });
      handlerRes = await Promise.race([execPromise, timeoutPromise]);
    } catch (err) {
      stats.invokeErrors += 1;
      const msg = clipClean(String((err && err.message) || err || '插件指令执行异常'), 240);
      recordAudit({
        mode: 'invoke',
        source: invokerSource,
        priority: 'P1',
        delivered: false,
        reason: 'handler_error',
        sessionId: companionSid,
        preview: `@${entry.displayName} ${msg}`,
      });
      return {
        ok: false,
        mode: 'invoke',
        code: 'COMMAND_HANDLER_ERROR',
        command: cmdView,
        error: msg,
      };
    } finally {
      if (timer) clearTimeout(timer);
    }

    // 支持 handler 已在内部自行调用 companion.emit / ask 并返回 { handled: true }
    if (handlerRes && typeof handlerRes === 'object' && handlerRes.handled === true) {
      stats.invokeSuccess += 1;
      recordAudit({
        mode: 'invoke',
        source: invokerSource,
        priority: normalizePriority(handlerRes.priority, 'P1'),
        delivered: handlerRes.delivered !== false,
        action: handlerRes.action || 'idle',
        sessionId: companionSid,
        preview: handlerRes.text || `@${entry.displayName}`,
      });
      return {
        ok: true,
        mode: 'invoke',
        handledByPlugin: true,
        command: cmdView,
        delivered: handlerRes.delivered !== false,
        tokensUsed: Number.isFinite(Number(handlerRes.tokensUsed)) ? Number(handlerRes.tokensUsed) : 0,
        text: clipClean(handlerRes.text || '', BUS_MAX_EMIT_TEXT_CHARS),
        action: handlerRes.action || 'idle',
        shy: Boolean(handlerRes.shy),
        badge: handlerRes.badge || entry.badge,
        sessionId: companionSid,
        ...(handlerRes.data !== undefined ? { data: handlerRes.data } : {}),
      };
    }

    // 极简返回模式：返回字符串或 { text, action?, shy?, badge?, speak?, contextNote?, noteText?, showOpenMain?, priority? }
    const normalized = typeof handlerRes === 'string'
      ? { text: handlerRes }
      : (handlerRes && typeof handlerRes === 'object' ? handlerRes : {});
    if (normalized.ok === false && normalized.error) {
      stats.invokeErrors += 1;
      return {
        ok: false,
        mode: 'invoke',
        code: String(normalized.code || 'COMMAND_FAILED'),
        command: cmdView,
        error: clipClean(normalized.error, 240),
      };
    }

    const outText = clipClean(normalized.text || '', BUS_MAX_EMIT_TEXT_CHARS);
    if (!outText) {
      stats.invokeSuccess += 1;
      return {
        ok: true,
        mode: 'invoke',
        command: cmdView,
        delivered: false,
        tokensUsed: 0,
        text: '',
        action: 'idle',
        shy: false,
        badge: entry.badge,
        sessionId: companionSid,
      };
    }

    const emitOut = await emit({
      source: invokerSource,
      badge: normalized.badge || entry.badge,
      text: outText,
      action: normalized.action !== undefined ? normalized.action : (normalized.emotion || 'happy'),
      shy: normalized.shy === true,
      priority: normalizePriority(normalized.priority, 'P1'),
      ...(typeof normalized.speak === 'boolean' ? { speak: normalized.speak } : {}),
      contextNote: normalized.contextNote !== undefined ? normalized.contextNote : 'brief',
      ...(normalized.noteText ? { noteText: normalized.noteText } : {}),
      showOpenMain: normalized.showOpenMain === true,
      sessionId: companionSid || undefined,
      bypassCooldown: true,
      bypassDisturbance: true,
    });

    stats.invokeSuccess += 1;
    recordAudit({
      mode: 'invoke',
      source: invokerSource,
      priority: emitOut.priority || 'P1',
      delivered: Boolean(emitOut.delivered),
      action: emitOut.action || 'happy',
      sessionId: emitOut.sessionId || companionSid,
      contextRecorded: emitOut.contextRecorded,
      preview: outText,
    });

    return {
      ok: Boolean(emitOut.ok),
      mode: 'invoke',
      command: cmdView,
      delivered: Boolean(emitOut.delivered),
      tokensUsed: 0,
      text: emitOut.text || outText,
      action: emitOut.action || 'happy',
      shy: Boolean(emitOut.shy),
      badge: emitOut.badge || entry.badge,
      reminderId: emitOut.reminderId || null,
      sessionId: emitOut.sessionId || companionSid,
      contextRecorded: Boolean(emitOut.contextRecorded),
      eventSeq: emitOut.eventSeq ?? null,
      projectedNote: emitOut.projectedNote || null,
      ...(normalized.data !== undefined ? { data: normalized.data } : {}),
    };
  }

  /** 只读状态快照（零副作用、零落盘、脱敏）。 */
  function status() {
    const prefs = getPrefsSafe();
    const resolved = resolveCompanionSessionId({ allowCreate: false, prefs });
    let arbitration = null;
    try {
      arbitration = watcherRef && typeof watcherRef.getCompanionFocusArbitration === 'function'
        ? watcherRef.getCompanionFocusArbitration()
        : null;
    } catch { arbitration = null; }
    const cmdList = listCommands();
    return {
      ok: true,
      available: true,
      readonly: readonlyEnabled(),
      prefs: prefs.bus,
      activeCompanionSessionId: resolved.ok ? resolved.sessionId : null,
      arbitration,
      commandCount: cmdList.length,
      commands: cmdList,
      stats: { ...stats },
      recent: auditRing.slice(-20),
    };
  }

  /**
   * 为 PluginHost 插件上下文创建带来源自动盖章的隔离服务视图：
   * - 插件调用 ctx.services.companion.emit({ text, action }) 无需手写 source；
   * - 自动盖章为 `plugin:<pluginId>`（若传子名则拼为 `plugin:<pluginId>/<subName>`），防来源伪造；
   * - 支持 registerCommand(spec) 注册 `@名称` 主动唤起指令，并与 PluginHost 的 onDispose 生命周期联动回收。
   */
  function createScopedClient(pluginId, { onRegisterDisposer = null } = {}) {
    const cleanPluginId = sanitizeBusSourceId(pluginId || 'plugin') || 'plugin';
    const stampSource = (sub) => {
      const cleanSub = sanitizeBusSourceId(sub || '');
      if (!cleanSub || cleanSub === cleanPluginId || cleanSub === `plugin:${cleanPluginId}`) {
        return `plugin:${cleanPluginId}`;
      }
      if (cleanSub.startsWith(`plugin:${cleanPluginId}/`)) {
        return cleanSub.slice(0, 48);
      }
      return `plugin:${cleanPluginId}/${cleanSub}`.slice(0, 48);
    };
    return Object.freeze({
      pluginId: cleanPluginId,
      emit(params = {}) {
        const p = params && typeof params === 'object' ? params : {};
        return emit({
          ...p,
          source: stampSource(p.source),
          badge: p.badge || cleanPluginId,
        });
      },
      ask(params = {}) {
        const p = params && typeof params === 'object' ? params : {};
        return ask({
          ...p,
          source: stampSource(p.source),
          badge: p.badge || cleanPluginId,
        });
      },
      registerCommand(spec = {}) {
        const unregister = registerCommand({
          ...(spec && typeof spec === 'object' ? spec : {}),
          pluginId: cleanPluginId,
        });
        if (typeof onRegisterDisposer === 'function') {
          return onRegisterDisposer(unregister);
        }
        return unregister;
      },
      listCommands() {
        return listCommands();
      },
      status() {
        return status();
      },
    });
  }

  function bindRuntimeDeps({
    config: nextCfg,
    store: nextStore,
    loop: nextLoop,
    harnessRuntime: nextHarness,
    watcher: nextWatcher,
    delegationWorker: nextWorker,
    log: nextLog,
  } = {}) {
    if (nextCfg !== undefined) cfgRef = nextCfg || {};
    if (nextStore !== undefined) storeRef = nextStore || null;
    if (nextLoop !== undefined) loopRef = nextLoop || null;
    if (nextHarness !== undefined) harnessRef = nextHarness || null;
    if (nextWatcher !== undefined) watcherRef = nextWatcher || null;
    if (nextWorker !== undefined) delegationWorkerRef = nextWorker || null;
    if (typeof nextLog === 'function') logFn = nextLog;
  }

  function resetLimiters() {
    lastEmitAtBySource.clear();
    lastAskAtBySource.clear();
    lastGlobalAskAt = 0;
    dedupeCache.clear();
  }

  return {
    emit,
    ask,
    registerCommand,
    listCommands,
    matchCommand,
    invokeCommand,
    status,
    createScopedClient,
    bindRuntimeDeps,
    resolveCompanionSessionId,
    resetLimiters,
  };
}

// —— 进程级单例桥接（供 core-entry / companion/http / mcp-tools / plugin-host 零循环依赖共享）——
let globalCompanionBus = null;

export function getGlobalCompanionBus() {
  if (!globalCompanionBus) {
    globalCompanionBus = createCompanionBus();
  }
  return globalCompanionBus;
}

export function configureGlobalCompanionBus(deps = {}) {
  const bus = getGlobalCompanionBus();
  bus.bindRuntimeDeps(deps);
  return bus;
}
