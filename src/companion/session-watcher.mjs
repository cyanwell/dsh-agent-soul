// src/companion/session-watcher.mjs —— 独立桌宠多会话并发状态监听总线与 LLM 主动提醒决策器
//
// ★ 核心设计：
//   1. 按 sessionId 物理隔离建槽位（Map<sessionId, Slot>），多会话并发绝不串台；
//   2. 天然屏蔽桌宠自身陪伴会话（profile==='companion' 及显式登记的 petSessionId），彻底杜绝自我套娃无限循环；
//   3. 视觉焦点单源仲裁（P0 等你回答/熔断报错 > P1 预警/连错/长回合完工 > P2 深度思考/高频工具 > 运行中），
//      并带 4 秒同级滞回，避免多会话并发时桌宠动作来回抽搐抢占；
//   4. 可配置 LLM 调用频率（watch.llmMode = 'off' | 'low' | 'active'，默认 'low' 省流：
//      过程态默认只切桌宠动作，P0/P1 与超长卡住/工具连错才推给 LLM 自主决定「说不说、怎么说、配什么动作」）；
//   5. 1.5 秒合并防抖（P0 为 350ms 快速窗）：并发多会话同时出事件时打包为单次轻量无工具 LLM 调用，
//      不污染主会话历史；LLM 不可用时 P0 关键事件走中文规则兜底，绝不漏报。

import {
  loadCompanionPrefs,
  readCompanionPersona,
  resolveCompanionLlmParams,
} from './profile.mjs';
import { COMPANION_ACTIONS } from './reply-parser.mjs';

const TOOL_WINDOW_MS = 20_000;
const DONE_HOLD_MS = 18_000;
const ALERT_HOLD_MS = 25_000;
const SLOT_EXPIRE_MS = 30 * 60_000;
const FOCUS_HYSTERESIS_MS = 4_000;
const SNAPSHOT_THROTTLE_MS = 260;
const MAX_SSE_CLIENTS = 12;
const MAX_RECENT_REMINDERS = 16;
const MAX_DEDUP_TRIPLETS = 256;
const LLM_DECIDE_TIMEOUT_MS = 15_000;

const VALID_ACTIONS = new Set(COMPANION_ACTIONS);

export const WATCH_EVENT_PRIORITY = Object.freeze({
  ask_user: 'P0',
  max_steps: 'P0',
  loop_guard: 'P0',
  huanqi_break: 'P0',
  turn_timeout: 'P0',
  turn_error: 'P0',
  step_warning: 'P1',
  tool_error_streak: 'P1',
  turn_done: 'P1',
  deep_thinking_long: 'P1',
  deep_thinking: 'P2',
  high_freq_tools: 'P2',
  federation_turn: 'P2',
  subtask_done: 'P2',
});

const PHASE_WEIGHT = Object.freeze({
  waiting_user_block: 105,
  waiting_user: 100,
  stopped_alert: 95,
  step_warning: 78,
  tool_error_streak: 76,
  done_recent: 70,
  deep_thinking_long: 62,
  deep_thinking: 55,
  high_freq_tools: 50,
  running: 40,
  idle: 0,
});

const PHASE_LABEL_ZH = Object.freeze({
  waiting_user_block: '等你拍板',
  waiting_user: '等你回答',
  stopped_alert: '异常停下',
  step_warning: '步数将尽',
  tool_error_streak: '工具连错',
  done_recent: '刚完成',
  deep_thinking_long: '长时间思考',
  deep_thinking: '深度思考中',
  high_freq_tools: '高频调用工具',
  running: '运行中',
  idle: '空闲',
});

function clipText(raw, maxChars = 64) {
  const s = String(raw == null ? '' : raw).replace(/\s+/g, ' ').trim();
  if (!s) return '';
  if (s.length <= maxChars) return s;
  return s.slice(0, maxChars - 1) + '…';
}

function shortSidLabel(sid) {
  const s = String(sid || '').trim();
  if (!s) return '未知会话';
  if (s.length <= 10) return s;
  return '会话-' + s.slice(-6);
}

function normalizeAction(raw, fallback = 'idle') {
  const a = String(raw == null ? '' : raw).trim().toLowerCase();
  if (VALID_ACTIONS.has(a)) return a;
  return VALID_ACTIONS.has(fallback) ? fallback : 'idle';
}

function defaultActionForEvent(eventType) {
  switch (eventType) {
    case 'ask_user':
    case 'max_steps':
    case 'loop_guard':
    case 'huanqi_break':
    case 'turn_timeout':
    case 'turn_error':
    case 'step_warning':
    case 'tool_error_streak':
      return 'alert';
    case 'turn_done':
    case 'subtask_done':
      return 'happy';
    case 'deep_thinking':
    case 'deep_thinking_long':
      return 'think';
    case 'high_freq_tools':
      return 'focus';
    case 'federation_turn':
      return 'butterfly';
    default:
      return 'idle';
  }
}

/** 根据 watch.llmMode 判断某类事件是否需要推送给 LLM 决策（false = 仅切桌宠动作，不耗 token） */
export function shouldEscalateEventToLlm(eventType, llmMode) {
  const mode = String(llmMode || 'low').trim().toLowerCase();
  if (mode === 'off') return false;
  const pri = WATCH_EVENT_PRIORITY[eventType] || 'P2';
  if (mode === 'active') return true;
  // 默认 'low' 低频省流档：P0 关键停机/提问 + P1 完工/预警/连错/超长思考 才调 LLM；P2 过程态仅切动作
  return pri === 'P0' || pri === 'P1';
}

/** 构造规则兜底提醒文本（LLM 不可用/超时时，确保 P0 关键提醒绝不丢失） */
export function buildFallbackReminder(events) {
  if (!Array.isArray(events) || !events.length) return null;
  const sorted = [...events].sort((a, b) => {
    const rank = (p) => (p === 'P0' ? 3 : p === 'P1' ? 2 : 1);
    return rank(b.priority) - rank(a.priority);
  });
  const top = sorted[0];
  const multi = sorted.length > 1;
  const name = top.title || shortSidLabel(top.sessionId);
  const suffix = multi ? `（另有 ${sorted.length - 1} 条会话动态）` : '';
  const action = defaultActionForEvent(top.eventType);

  let text = '';
  switch (top.eventType) {
    case 'ask_user':
      text = top.detail
        ? `「${name}」在等你回答：${clipText(top.detail, 26)}`
        : `「${name}」有事情卡住等你拍板啦`;
      break;
    case 'max_steps':
      text = `「${name}」跑到步数上限停下来了，要去看看吗`;
      break;
    case 'loop_guard':
      text = `「${name}」触发循环保护自动停下了，需要你看看`;
      break;
    case 'huanqi_break':
      text = `「${name}」连续几步没产出自动停下了`;
      break;
    case 'turn_timeout':
      text = `「${name}」超时停下来了，去瞧一眼吧`;
      break;
    case 'turn_error':
      text = `「${name}」出错停下了：${clipText(top.detail || '去对话页看原因', 22)}`;
      break;
    case 'turn_done':
      text = `「${name}」刚忙完这一轮啦${top.durationSec ? `（用时 ${top.durationSec} 秒）` : ''}`;
      break;
    case 'step_warning':
      text = `「${name}」只剩最后几步额度了，留意一下`;
      break;
    case 'tool_error_streak':
      text = `「${name}」连续几次工具报错，好像卡住了`;
      break;
    case 'deep_thinking_long':
      text = `「${name}」已经想了挺久啦，还在琢磨`;
      break;
    default:
      text = `「${name}」有新进展啦`;
      break;
  }
  return {
    notify: true,
    action,
    text: clipText(text + suffix, 58),
  };
}

/** 宽容解析 LLM 返回的提醒决策 JSON */
export function parseLlmReminderDecision(rawText, fallbackAction = 'alert') {
  const s = String(rawText == null ? '' : rawText).trim();
  if (!s) return null;

  // 尝试剥离 ```json ... ``` 或提取首尾花括号
  let candidate = s;
  const fence = s.match(/```(?:json)?\s*([\s\S]*?)```/i);
  if (fence && fence[1]) {
    candidate = fence[1].trim();
  } else {
    const start = s.indexOf('{');
    const end = s.lastIndexOf('}');
    if (start >= 0 && end > start) {
      candidate = s.slice(start, end + 1);
    }
  }

  try {
    const obj = JSON.parse(candidate);
    if (!obj || typeof obj !== 'object' || Array.isArray(obj)) return null;
    const notify = obj.notify === true;
    const action = normalizeAction(obj.action, fallbackAction);
    const text = clipText(obj.text || '', 68);
    if (notify && !text) return null;
    return { notify, action, text };
  } catch {
    // 非 JSON 但模型直接吐了一句短中文：兜底接住不浪费本次调用
    const plain = clipText(s.replace(/^\[act:[^\]]+\]\s*/i, ''), 64);
    if (!plain || /^(false|null|none|静默|忽略|无需提醒)$/i.test(plain)) {
      return { notify: false, action: fallbackAction, text: '' };
    }
    return { notify: true, action: fallbackAction, text: plain };
  }
}

export function createSessionWatcher({
  config = {},
  llm = null,
  store = null,
  nowFn = () => Date.now(),
  debounceMs = 1500,
  p0DebounceMs = 350,
  decideWithLlm = null,
} = {}) {
  let cfgRef = config;
  let llmRef = llm;
  let storeRef = store;

  const slots = new Map(); // sessionId -> Slot
  const ignoredCompanionSessions = new Set();
  const titleCache = new Map(); // sessionId -> { title, at }
  const pendingBatch = new Map(); // tripletKey -> CandidateEvent
  const dedupTriplets = new Map(); // `${sessionId}|${taskId || turnId || ''}|${phase || eventType}` -> { ts, state }
  const recentReminders = [];
  const sseClients = new Set();

  const focusArbitration = {
    brainMode: 'route_a',
    boundSessionId: null,
    workerSessionId: null,
    workerModalExpanded: false,
    workerRunning: false,
  };

  function cleanOptionalId(raw) {
    if (raw == null) return null;
    const s = String(raw).trim();
    return s || null;
  }

  function isSessionSelfSuppressed(sid) {
    const id = String(sid || '').trim();
    if (!id) return false;
    // 铁律 ① · 路线 B 附身直视的会话自抑制（保留其他后台会话提醒）
    if (
      focusArbitration.brainMode === 'route_b' &&
      focusArbitration.boundSessionId &&
      id === focusArbitration.boundSessionId
    ) {
      return true;
    }
    // 铁律 ② · 已展开接管弹窗的后台固定工作会话自抑制
    if (
      focusArbitration.workerModalExpanded === true &&
      focusArbitration.workerSessionId &&
      id === focusArbitration.workerSessionId
    ) {
      return true;
    }
    return false;
  }

  function makeDedupTripletKey(candidate) {
    const sid = String((candidate && candidate.sessionId) || '').trim();
    const tid = String((candidate && (candidate.taskId || candidate.turnId)) || '').trim();
    const ph = String((candidate && (candidate.phase || candidate.eventType)) || '').trim();
    return `${sid}|${tid}|${ph}`;
  }

  function rememberDedupTriplet(key, state = 'dispatched', ts = nowFn()) {
    if (!key) return;
    if (dedupTriplets.has(key)) dedupTriplets.delete(key);
    dedupTriplets.set(key, { ts, state });
    while (dedupTriplets.size > MAX_DEDUP_TRIPLETS) {
      const oldestKey = dedupTriplets.keys().next().value;
      if (oldestKey === undefined) break;
      dedupTriplets.delete(oldestKey);
    }
  }

  function pruneSuppressedPending() {
    for (const [k, item] of Array.from(pendingBatch.entries())) {
      if (item && isSessionSelfSuppressed(item.sessionId)) {
        pendingBatch.delete(k);
        if (item.tripletKey) {
          const rec = dedupTriplets.get(item.tripletKey);
          if (rec && rec.state === 'pending') dedupTriplets.delete(item.tripletKey);
        }
      }
    }
  }

  function getCompanionFocusArbitration() {
    return { ...focusArbitration };
  }

  function setCompanionFocusArbitration(patch = {}) {
    try {
      if (patch && typeof patch === 'object') {
        if (patch.brainMode !== undefined) {
          const mode = String(patch.brainMode || '').trim().toLowerCase();
          focusArbitration.brainMode = mode === 'route_b' ? 'route_b' : 'route_a';
        }
        if (patch.boundSessionId !== undefined) {
          focusArbitration.boundSessionId = cleanOptionalId(patch.boundSessionId);
        }
        if (patch.workerSessionId !== undefined) {
          focusArbitration.workerSessionId = cleanOptionalId(patch.workerSessionId);
        } else if (patch.workerSid !== undefined) {
          focusArbitration.workerSessionId = cleanOptionalId(patch.workerSid);
        }
        if (patch.workerModalExpanded !== undefined) {
          focusArbitration.workerModalExpanded = Boolean(patch.workerModalExpanded);
        } else if (patch.modalExpanded !== undefined) {
          focusArbitration.workerModalExpanded = Boolean(patch.modalExpanded);
        }
        if (patch.workerRunning !== undefined) {
          focusArbitration.workerRunning = Boolean(patch.workerRunning);
        }
      }
      pruneSuppressedPending();
      scheduleSnapshotBroadcast(true);
    } catch { /* 零抛错 */ }
    return { ...focusArbitration };
  }

  let debounceTimer = null;
  let snapshotTimer = null;
  let expiryTimer = null;
  let snapshotSeq = 0;
  let reminderSeq = 0;
  let lastFocusSid = null;
  let lastFocusSince = 0;
  let lastBroadcastKey = '';
  let lastHostActivityAt = 0;
  let desktopContextProvider = null;
  let llmInFlight = false;
  let stats = {
    eventsObserved: 0,
    llmCalls: 0,
    llmNotified: 0,
    llmSilent: 0,
    fallbackNotified: 0,
  };

  function getWatchPrefs() {
    try {
      const prefs = loadCompanionPrefs(cfgRef);
      return prefs.watch || {
        enabled: true,
        llmMode: 'low',
        minTurnSec: 10,
        deepThinkSec: 15,
        highFreqTools: 5,
        cooldownSec: 60,
        includeFederation: true,
        includeSubtask: false,
      };
    } catch {
      return {
        enabled: true,
        llmMode: 'low',
        minTurnSec: 10,
        deepThinkSec: 15,
        highFreqTools: 5,
        cooldownSec: 60,
        includeFederation: true,
        includeSubtask: false,
      };
    }
  }

  function resolveSessionTitle(sid) {
    const id = String(sid || '').trim();
    if (!id) return '未知会话';
    const now = nowFn();
    const cached = titleCache.get(id);
    if (cached && now - cached.at < 30_000) return cached.title;

    let title = '';
    try {
      if (storeRef && typeof storeRef.list === 'function') {
        const list = Array.isArray(storeRef.listCache) ? storeRef.listCache : storeRef.list();
        if (Array.isArray(list)) {
          const hit = list.find((m) => m && m.id === id);
          if (hit) {
            title = String(hit.title || hit.name || hit.summary || '').trim();
          }
        }
      }
    } catch { /* ignore */ }
    const clean = clipText(title, 16) || shortSidLabel(id);
    titleCache.set(id, { title: clean, at: now });
    return clean;
  }

  function isIgnoredSession(sid, opts) {
    const id = String(sid || '').trim();
    if (!id) return true;
    const profile = String(
      (opts && (opts.profile || (opts.turnOpts && opts.turnOpts.profile))) || ''
    ).trim().toLowerCase();
    if (profile === 'companion' || (opts && opts.companionOptions)) {
      ignoredCompanionSessions.add(id);
      return true;
    }
    return ignoredCompanionSessions.has(id);
  }

  function registerIgnoredSession(sid) {
    const id = String(sid || '').trim();
    if (id) {
      ignoredCompanionSessions.add(id);
      slots.delete(id);
    }
  }

  function getOrCreateSlot(sid, explicitTitle = '') {
    const cleanExplicit = clipText(explicitTitle, 18);
    let slot = slots.get(sid);
    if (!slot) {
      const now = nowFn();
      const title = cleanExplicit || resolveSessionTitle(sid);
      if (cleanExplicit) titleCache.set(sid, { title: cleanExplicit, at: now });
      slot = {
        sessionId: sid,
        title,
        active: false,
        turnId: null,
        taskId: null,
        origin: '',
        isSubtask: false,
        startedAt: now,
        updatedAt: now,
        step: 0,
        maxSteps: 0,
        phase: 'idle',
        action: 'idle',
        phaseDetail: '',
        thinkingStartedAt: 0,
        thinkingChars: 0,
        deepThinkTriggered: false,
        deepThinkLongTriggered: false,
        toolTimestamps: [],
        totalToolsInTurn: 0,
        consecutiveToolErrors: 0,
        lastToolName: '',
        highFreqTriggered: false,
        toolErrorStreakTriggered: false,
        stepWarningTriggered: false,
        askedInTurn: false,
        pendingQuestion: null,
        alertUntil: 0,
        doneUntil: 0,
        lastNotifiedByType: new Map(),
      };
      slots.set(sid, slot);
    } else if (cleanExplicit) {
      slot.title = cleanExplicit;
      titleCache.set(sid, { title: cleanExplicit, at: nowFn() });
    } else {
      const looked = resolveSessionTitle(sid);
      // 若槽位已有外部宿主传入的真实标题，绝不用兜底短 ID 把真实标题覆盖掉
      if (looked !== shortSidLabel(sid) || !slot.title) {
        slot.title = looked;
      }
    }
    return slot;
  }

  function pruneOldSlots(now) {
    for (const [sid, slot] of slots.entries()) {
      if (!slot.active && !slot.pendingQuestion && now - slot.updatedAt > SLOT_EXPIRE_MS) {
        slots.delete(sid);
      }
    }
  }

  function effectivePhaseOf(slot, now) {
    if (slot.pendingQuestion) {
      return slot.pendingQuestion.urgency === 'block' ? 'waiting_user_block' : 'waiting_user';
    }
    if (!slot.active) {
      if (slot.phase === 'stopped_alert' && now < slot.alertUntil) return 'stopped_alert';
      if (slot.phase === 'done_recent' && now < slot.doneUntil) return 'done_recent';
      return 'idle';
    }
    return slot.phase || 'running';
  }

  function actionForPhase(phase) {
    switch (phase) {
      case 'waiting_user_block':
      case 'waiting_user':
      case 'stopped_alert':
      case 'step_warning':
      case 'tool_error_streak':
        return 'alert';
      case 'done_recent':
        return 'happy';
      case 'deep_thinking':
      case 'deep_thinking_long':
        return 'think';
      case 'high_freq_tools':
        return 'focus';
      case 'running':
        return 'idle';
      default:
        return 'idle';
    }
  }

  function buildSlotSummary(slot, now) {
    const phase = effectivePhaseOf(slot, now);
    const weight = PHASE_WEIGHT[phase] || 0;
    const elapsedSec = slot.active ? Math.max(0, Math.round((now - slot.startedAt) / 1000)) : 0;
    const recentTools = slot.toolTimestamps.filter((ts) => now - ts <= TOOL_WINDOW_MS).length;
    let expiresAt = 0;
    if (phase === 'stopped_alert' && slot.alertUntil > now) {
      expiresAt = slot.alertUntil;
    } else if (phase === 'done_recent' && slot.doneUntil > now) {
      expiresAt = slot.doneUntil;
    }
    return {
      sessionId: slot.sessionId,
      title: slot.title,
      active: slot.active,
      phase,
      phaseLabel: PHASE_LABEL_ZH[phase] || '运行中',
      action: actionForPhase(phase),
      detail: slot.phaseDetail || '',
      weight,
      elapsedSec,
      step: slot.step,
      maxSteps: slot.maxSteps,
      recentTools,
      totalTools: slot.totalToolsInTurn,
      consecutiveToolErrors: slot.consecutiveToolErrors,
      isSubtask: slot.isSubtask,
      origin: slot.origin || '',
      updatedAt: slot.updatedAt,
      expiresAt,
    };
  }

  /** 为所有带有限保留期（stopped_alert / done_recent）的槽位排程最近一次到期广播，确保过期立刻推 focus:null */
  function scheduleNextExpiryBroadcast() {
    if (expiryTimer) {
      clearTimeout(expiryTimer);
      expiryTimer = null;
    }
    const now = nowFn();
    let earliest = 0;
    for (const slot of slots.values()) {
      if (slot.active || slot.pendingQuestion) continue;
      if (slot.phase === 'stopped_alert' && slot.alertUntil > now) {
        earliest = earliest ? Math.min(earliest, slot.alertUntil) : slot.alertUntil;
      } else if (slot.phase === 'done_recent' && slot.doneUntil > now) {
        earliest = earliest ? Math.min(earliest, slot.doneUntil) : slot.doneUntil;
      }
    }
    if (earliest > now) {
      const waitMs = Math.max(60, earliest - now + 60);
      expiryTimer = setTimeout(() => {
        expiryTimer = null;
        scheduleSnapshotBroadcast(true);
      }, waitMs);
      if (expiryTimer.unref) expiryTimer.unref();
    }
  }

  function computeSnapshot() {
    const now = nowFn();
    pruneOldSlots(now);
    const prefs = getWatchPrefs();
    const summaries = [];
    let activeCount = 0;

    for (const slot of slots.values()) {
      const sum = buildSlotSummary(slot, now);
      if (sum.active) activeCount++;
      if (sum.weight > 0) summaries.push(sum);
    }

    summaries.sort((a, b) => {
      if (b.weight !== a.weight) return b.weight - a.weight;
      // 同优先级给予当前焦点 4 秒滞回，防止多会话并发来回闪跳
      const aHold = a.sessionId === lastFocusSid && now - lastFocusSince < FOCUS_HYSTERESIS_MS ? 1 : 0;
      const bHold = b.sessionId === lastFocusSid && now - lastFocusSince < FOCUS_HYSTERESIS_MS ? 1 : 0;
      if (bHold !== aHold) return bHold - aHold;
      return b.updatedAt - a.updatedAt;
    });

    const focusCandidates = summaries.filter((s) => !isSessionSelfSuppressed(s.sessionId));
    const hostFocus = focusCandidates[0] || null;
    let focus = hostFocus;
    if (!focus && !focusArbitration.workerRunning && desktopContextProvider && typeof desktopContextProvider.getP3VisualFocus === 'function') {
      try {
        focus = desktopContextProvider.getP3VisualFocus() || null;
      } catch {
        focus = null;
      }
    }

    if (focus) {
      if (focus.sessionId !== lastFocusSid) {
        lastFocusSid = focus.sessionId;
        lastFocusSince = now;
      }
    } else {
      lastFocusSid = null;
    }

    const otherActiveCount = hostFocus
      ? focusCandidates.filter((s) => s.active && s.sessionId !== hostFocus.sessionId).length
      : focusCandidates.filter((s) => s.active).length;

    return {
      ok: true,
      seq: snapshotSeq,
      ts: now,
      enabled: prefs.enabled,
      llmMode: prefs.llmMode,
      activeCount,
      otherActiveCount,
      focus,
      arbitration: { ...focusArbitration },
      sessions: summaries.slice(0, 8),
      recentReminders: recentReminders.slice(-6),
      stats: { ...stats },
    };
  }

  function broadcastSse(eventName, payload) {
    if (!sseClients.size) return;
    const frame = `event: ${eventName}\ndata: ${JSON.stringify(payload)}\n\n`;
    for (const client of Array.from(sseClients)) {
      try {
        if (!client.res || client.res.writableEnded || client.res.destroyed) {
          sseClients.delete(client);
          continue;
        }
        client.res.write(frame);
      } catch {
        sseClients.delete(client);
      }
    }
  }

  function scheduleSnapshotBroadcast(immediate = false) {
    const emitNow = () => {
      snapshotTimer = null;
      const snap = computeSnapshot();
      const key = JSON.stringify({
        f: snap.focus ? [snap.focus.sessionId, snap.focus.phase, snap.focus.detail, snap.focus.step, snap.focus.recentTools] : null,
        a: snap.activeCount,
        o: snap.otherActiveCount,
        en: snap.enabled,
        m: snap.llmMode,
        arb: snap.arbitration,
      });
      scheduleNextExpiryBroadcast();
      if (key === lastBroadcastKey && !immediate) return;
      lastBroadcastKey = key;
      snapshotSeq++;
      snap.seq = snapshotSeq;
      broadcastSse('watch_snapshot', snap);
    };

    if (immediate) {
      if (snapshotTimer) { clearTimeout(snapshotTimer); snapshotTimer = null; }
      emitNow();
      return;
    }
    if (!snapshotTimer) {
      snapshotTimer = setTimeout(emitNow, SNAPSHOT_THROTTLE_MS);
      if (snapshotTimer.unref) snapshotTimer.unref();
    }
  }

  function enqueueCandidate(candidate) {
    const prefs = getWatchPrefs();
    if (!prefs.enabled) return;
    if (!candidate || isSessionSelfSuppressed(candidate.sessionId)) return;

    const pri = WATCH_EVENT_PRIORITY[candidate.eventType] || 'P2';
    if (!shouldEscalateEventToLlm(candidate.eventType, prefs.llmMode)) {
      return;
    }

    const now = nowFn();
    const slot = slots.get(candidate.sessionId);
    // P0（等你回答、熔断、报错停下）及带显式 taskId 的后台委派新任务完工不受会话冷却误吞（由三元组去重防重复）；
    // 其余 P1/P2 按「会话 + 事件类型」独立冷却防刷屏
    if (pri !== 'P0' && !candidate.bypassCooldown && slot) {
      const lastTs = slot.lastNotifiedByType.get(candidate.eventType) || 0;
      if (now - lastTs < prefs.cooldownSec * 1000) {
        return;
      }
    }

    // 铁律 ④ · (sessionId, taskId, phase) 有界三元组去重（上限 256 条）
    const tripletKey = makeDedupTripletKey(candidate);
    if (!candidate.skipDedup && dedupTriplets.has(tripletKey)) {
      return;
    }
    if (!candidate.skipDedup) {
      rememberDedupTriplet(tripletKey, 'pending', now);
    }

    pendingBatch.set(tripletKey, {
      ...candidate,
      priority: pri,
      tripletKey,
      ts: now,
    });

    const waitMs = pri === 'P0' ? p0DebounceMs : debounceMs;
    if (debounceTimer) {
      // 如果已有较长定时器，但来了 P0 紧急事件，立即缩短等待窗
      if (pri === 'P0') {
        clearTimeout(debounceTimer);
        debounceTimer = setTimeout(() => { void flushPendingBatch(); }, waitMs);
        if (debounceTimer.unref) debounceTimer.unref();
      }
      return;
    }
    debounceTimer = setTimeout(() => { void flushPendingBatch(); }, waitMs);
    if (debounceTimer.unref) debounceTimer.unref();
  }

  async function defaultDecideWithLlm(events, snap) {
    if (!llmRef || typeof llmRef.chat !== 'function') return null;

    const persona = readCompanionPersona(cfgRef);
    const prefs = loadCompanionPrefs(cfgRef);
    const activeProfile = (llmRef && typeof llmRef.resolveProfile === 'function')
      ? llmRef.resolveProfile(prefs.modelOverride || {})
      : { model: (cfgRef && cfgRef.llm && cfgRef.llm.model) || '' };
    const llmParams = resolveCompanionLlmParams(activeProfile, {
      lengthPreset: 'compact',
      explicitMaxOutputTokens: 160,
    });

    const systemPrompt = [
      '你是常驻在用户桌面角落的陪伴桌宠。',
      `你的身份与语气设定：${clipText(persona.effectiveText, 240)}`,
      '',
      '任务：你刚收到后台 Soul 会话状态监听汇总，请决定现在是否值得出声提醒用户。',
      '规则：',
      '1. 如果事件属于需要用户回答(ask_user)、步数/循环/换气熔断、超时或报错停下，必须 notify=true 立即简短提醒。',
      '2. 如果只是常规过程态（深度思考、高频调用工具）且没必要打扰，可以主动返回 notify=false 保持安静。',
      '3. 若 notify=true：用你的人格口吻说一句不超过 42 字的口语提醒；如果同时有多个会话或事件，请简短点出会话名避免混淆；禁止 Markdown、列表或长篇大论。',
      '4. action 必须从以下 6 个单词中选一个：idle, happy, think, focus, alert, butterfly。',
      '5. 只输出一行合法 JSON，不要任何解释：{"notify":true,"action":"alert","text":"..."}',
    ].join('\n');

    const payload = {
      concurrentActiveSessions: snap.activeCount,
      events: events.map((e) => ({
        sessionTitle: e.title,
        priority: e.priority,
        eventType: e.eventType,
        detail: e.detail || '',
        durationSec: e.durationSec || 0,
        step: e.step || 0,
        maxSteps: e.maxSteps || 0,
        toolCount: e.toolCount || 0,
      })),
    };

    const messages = [
      { role: 'system', content: systemPrompt },
      { role: 'user', content: JSON.stringify(payload) },
    ];

    const ac = new AbortController();
    const timer = setTimeout(() => { try { ac.abort('watch_llm_timeout'); } catch {} }, LLM_DECIDE_TIMEOUT_MS);
    if (timer.unref) timer.unref();

    try {
      const callOpts = {
        maxTokens: llmParams.maxTokens,
        temperature: 0.6,
        signal: ac.signal,
        ...(llmParams.reasoningEffort ? { reasoningEffort: llmParams.reasoningEffort } : {}),
        ...(prefs.modelOverride && prefs.modelOverride.provider ? { provider: prefs.modelOverride.provider } : {}),
        ...(prefs.modelOverride && prefs.modelOverride.model ? { model: prefs.modelOverride.model } : {}),
      };
      const res = await llmRef.chat(messages, [], null, callOpts);
      const raw = String((res && res.text) || '').trim();
      const topAction = defaultActionForEvent(events[0].eventType);
      return parseLlmReminderDecision(raw, topAction);
    } finally {
      clearTimeout(timer);
    }
  }

  async function flushPendingBatch() {
    debounceTimer = null;
    if (!pendingBatch.size) return;
    if (llmInFlight) {
      // 上一次决策还在飞，稍后再打包，绝不并发重入打爆模型
      debounceTimer = setTimeout(() => { void flushPendingBatch(); }, 600);
      if (debounceTimer.unref) debounceTimer.unref();
      return;
    }

    const rawBatch = Array.from(pendingBatch.values());
    pendingBatch.clear();

    const now = nowFn();
    const batch = [];
    for (const item of rawBatch) {
      if (!item) continue;
      const tKey = item.tripletKey || makeDedupTripletKey(item);
      if (isSessionSelfSuppressed(item.sessionId)) {
        const rec = dedupTriplets.get(tKey);
        if (rec && rec.state === 'pending') dedupTriplets.delete(tKey);
        continue;
      }
      if (!item.skipDedup) {
        const rec = dedupTriplets.get(tKey);
        if (rec && rec.state === 'dispatched') continue;
      }
      batch.push({ ...item, tripletKey: tKey });
    }
    if (!batch.length) return;

    batch.sort((a, b) => {
      const rank = (p) => (p === 'P0' ? 3 : p === 'P1' ? 2 : 1);
      if (rank(b.priority) !== rank(a.priority)) return rank(b.priority) - rank(a.priority);
      return b.ts - a.ts;
    });

    for (const item of batch) {
      const slot = slots.get(item.sessionId);
      if (slot) slot.lastNotifiedByType.set(item.eventType, now);
      if (!item.skipDedup) {
        rememberDedupTriplet(item.tripletKey, 'dispatched', now);
      }
    }

    const hasP0 = batch.some((e) => e.priority === 'P0');
    const hasP1 = batch.some((e) => e.priority === 'P1');
    const snap = computeSnapshot();
    const decider = typeof decideWithLlm === 'function' ? decideWithLlm : defaultDecideWithLlm;

    llmInFlight = true;
    let decision = null;
    let via = 'llm';
    try {
      stats.llmCalls++;
      decision = await decider(batch, snap);
    } catch {
      decision = null;
    } finally {
      llmInFlight = false;
    }

    if (!decision) {
      // LLM 未配置或调用失败/超时：P0 必须兜底提醒，P1 也可温和兜底，P2 静默不打扰
      if (hasP0 || hasP1) {
        decision = buildFallbackReminder(batch);
        via = 'fallback';
      } else {
        return;
      }
    }

    if (!decision || decision.notify !== true || !decision.text) {
      stats.llmSilent++;
      scheduleSnapshotBroadcast(true);
      return;
    }

    if (via === 'fallback') stats.fallbackNotified++;
    else stats.llmNotified++;

    reminderSeq++;
    const top = batch[0];
    const reminder = {
      id: `rem-${now.toString(36)}-${reminderSeq}`,
      seq: reminderSeq,
      ts: now,
      priority: top.priority,
      action: normalizeAction(decision.action, defaultActionForEvent(top.eventType)),
      text: decision.text,
      via,
      focusSessionId: top.sessionId,
      focusTitle: top.title,
      ...(top.taskId ? { taskId: top.taskId } : {}),
      sessions: batch.map((e) => ({
        sessionId: e.sessionId,
        title: e.title,
        eventType: e.eventType,
        priority: e.priority,
        ...(e.taskId ? { taskId: e.taskId } : {}),
      })),
      concurrentActive: snap.activeCount,
    };

    recentReminders.push(reminder);
    while (recentReminders.length > MAX_RECENT_REMINDERS) recentReminders.shift();
    broadcastSse('watch_reminder', reminder);
    scheduleSnapshotBroadcast(true);
  }

  // —— 旁路运行时上报接口（全部零抛错，绝不影响主流程）——

  function reportTurnStart({
    sessionId,
    title = '',
    turnId = null,
    taskId = null,
    profile = '',
    origin = '',
    parentSessionId = null,
    subtaskId = null,
    maxSteps = 0,
    startedAt = 0,
    companionOptions = null,
  } = {}) {
    try {
      const sid = String(sessionId || '').trim();
      if (isIgnoredSession(sid, { profile, companionOptions })) return;
      const prefs = getWatchPrefs();
      const isDelegationWorker =
        origin === 'companion_delegation' ||
        Boolean(focusArbitration.workerSessionId && sid === focusArbitration.workerSessionId);
      const isSubtask = !isDelegationWorker && Boolean(parentSessionId || subtaskId);
      if (isSubtask && !prefs.includeSubtask) return;
      if (origin === 'federation' && !prefs.includeFederation) return;

      const cleanTurnId = cleanOptionalId(turnId);
      const cleanTaskId = cleanOptionalId(taskId) || (isDelegationWorker ? cleanOptionalId(subtaskId) : null);
      if (!cleanTurnId && !cleanTaskId) {
        // 无显式 taskId/turnId 的新回合启动时，只清理该会话的匿名(空 ID)旧去重键，绝不清带 taskId/turnId 的键
        const anonPrefix = `${sid}||`;
        for (const k of Array.from(dedupTriplets.keys())) {
          if (k.startsWith(anonPrefix)) dedupTriplets.delete(k);
        }
      }

      stats.eventsObserved++;
      const now = nowFn();
      lastHostActivityAt = now;
      const slot = getOrCreateSlot(sid, title);
      slot.active = true;
      slot.turnId = cleanTurnId;
      slot.taskId = cleanTaskId;
      slot.origin = String(origin || '');
      slot.isSubtask = isSubtask;
      slot.startedAt = Number(startedAt) > 0 ? Math.min(now, Number(startedAt)) : now;
      slot.updatedAt = now;
      slot.step = 1;
      slot.maxSteps = Number(maxSteps) || 0;
      slot.phase = 'running';
      slot.phaseDetail = origin === 'federation' ? '收到跨宿主联邦消息' : '处理中';
      slot.thinkingStartedAt = 0;
      slot.thinkingChars = 0;
      slot.deepThinkTriggered = false;
      slot.deepThinkLongTriggered = false;
      slot.toolTimestamps = [];
      slot.totalToolsInTurn = 0;
      slot.consecutiveToolErrors = 0;
      slot.lastToolName = '';
      slot.highFreqTriggered = false;
      slot.toolErrorStreakTriggered = false;
      slot.stepWarningTriggered = false;
      slot.askedInTurn = false;
      // 同会话开启新回合意味着上一轮等待已推进，清除旧停机告警与已回答问题占位
      slot.pendingQuestion = null;
      slot.alertUntil = 0;
      slot.doneUntil = 0;

      if (origin === 'federation') {
        enqueueCandidate({
          sessionId: sid,
          title: slot.title,
          taskId: slot.taskId,
          turnId: slot.turnId,
          phase: slot.phase,
          eventType: 'federation_turn',
          detail: '收到跨宿主联邦节点发来的消息',
        });
      }
      scheduleSnapshotBroadcast(true);
    } catch { /* 观测绝不影响主回合 */ }
  }

  function reportTurnEvent({ sessionId, event, turnId = null, taskId = null } = {}) {
    try {
      const sid = String(sessionId || '').trim();
      if (!sid || !event || typeof event !== 'object') return;
      if (ignoredCompanionSessions.has(sid)) return;
      const slot = slots.get(sid);
      if (!slot || !slot.active) return;

      const explicitTaskId = cleanOptionalId(taskId) || cleanOptionalId(event.taskId);
      const explicitTurnId = cleanOptionalId(turnId) || cleanOptionalId(event.turnId);
      if (explicitTaskId) slot.taskId = explicitTaskId;
      if (explicitTurnId) slot.turnId = explicitTurnId;
      const effectiveTaskId = explicitTaskId || slot.taskId;
      const effectiveTurnId = explicitTurnId || slot.turnId;

      const prefs = getWatchPrefs();
      const now = nowFn();
      lastHostActivityAt = now;
      slot.updatedAt = now;
      const kind = String(event.kind || event.type || '').trim();

      if (kind === 'step') {
        if (Number.isFinite(event.step)) slot.step = Number(event.step);
        if (Number.isFinite(event.maxSteps)) slot.maxSteps = Number(event.maxSteps);
        return;
      }

      if (kind === 'delta') {
        const dt = String(event.type || '').trim().toLowerCase();
        if (dt === 'reasoning' || dt === 'thinking') {
          if (!slot.thinkingStartedAt) {
            const hintSec = Number(event.elapsedSec);
            slot.thinkingStartedAt = Number.isFinite(hintSec) && hintSec > 0
              ? Math.max(slot.startedAt, now - hintSec * 1000)
              : now;
          }
          slot.thinkingChars += String(event.delta || '').length;
          const thinkSec = Math.max(
            Math.floor((now - slot.thinkingStartedAt) / 1000),
            Number.isFinite(Number(event.elapsedSec)) ? Math.floor(Number(event.elapsedSec)) : 0
          );
          const longThreshold = Math.max(prefs.deepThinkSec * 3, 45);

          if (thinkSec >= longThreshold && !slot.deepThinkLongTriggered) {
            slot.deepThinkLongTriggered = true;
            slot.phase = 'deep_thinking_long';
            slot.phaseDetail = `已深度思考 ${thinkSec}s`;
            stats.eventsObserved++;
            enqueueCandidate({
              sessionId: sid,
              title: slot.title,
              taskId: effectiveTaskId,
              turnId: effectiveTurnId,
              phase: slot.phase,
              eventType: 'deep_thinking_long',
              detail: `已连续深度思考 ${thinkSec} 秒`,
              durationSec: thinkSec,
              step: slot.step,
              maxSteps: slot.maxSteps,
            });
            scheduleSnapshotBroadcast(true);
          } else if (thinkSec >= prefs.deepThinkSec) {
            const firstHit = !slot.deepThinkTriggered;
            slot.deepThinkTriggered = true;
            if (slot.phase !== 'deep_thinking_long') {
              slot.phase = 'deep_thinking';
              slot.phaseDetail = `深度思考 ${thinkSec}s`;
            }
            if (firstHit) {
              stats.eventsObserved++;
              enqueueCandidate({
                sessionId: sid,
                title: slot.title,
                taskId: effectiveTaskId,
                turnId: effectiveTurnId,
                phase: slot.phase,
                eventType: 'deep_thinking',
                detail: `正在深度思考（已持续 ${thinkSec} 秒）`,
                durationSec: thinkSec,
                step: slot.step,
                maxSteps: slot.maxSteps,
              });
              scheduleSnapshotBroadcast(true);
            } else {
              scheduleSnapshotBroadcast(false);
            }
          }
        } else if (dt === 'text') {
          slot.thinkingStartedAt = 0;
          if (slot.phase === 'deep_thinking' || slot.phase === 'deep_thinking_long') {
            slot.phase = 'running';
            slot.phaseDetail = '正在输出回复';
            scheduleSnapshotBroadcast(false);
          }
        }
        return;
      }

      if (kind === 'tool') {
        slot.thinkingStartedAt = 0;
        slot.totalToolsInTurn++;
        slot.lastToolName = String(event.name || '').trim();
        slot.toolTimestamps.push(now);
        slot.toolTimestamps = slot.toolTimestamps.filter((ts) => now - ts <= TOOL_WINDOW_MS);
        const recentCount = slot.toolTimestamps.length;

        if (recentCount >= prefs.highFreqTools) {
          const firstHit = !slot.highFreqTriggered;
          slot.highFreqTriggered = true;
          slot.phase = 'high_freq_tools';
          slot.phaseDetail = `20s 内调用 ${recentCount} 次工具 (${clipText(slot.lastToolName, 18)})`;
          if (firstHit) {
            stats.eventsObserved++;
            enqueueCandidate({
              sessionId: sid,
              title: slot.title,
              taskId: effectiveTaskId,
              turnId: effectiveTurnId,
              phase: slot.phase,
              eventType: 'high_freq_tools',
              detail: `20 秒内高频调用了 ${recentCount} 次工具（最近：${slot.lastToolName || '工具'}）`,
              toolCount: recentCount,
              step: slot.step,
              maxSteps: slot.maxSteps,
            });
            scheduleSnapshotBroadcast(true);
          } else {
            scheduleSnapshotBroadcast(false);
          }
        } else if (slot.phase === 'running') {
          slot.phaseDetail = slot.lastToolName ? `调用 ${clipText(slot.lastToolName, 18)}` : '调用工具中';
          scheduleSnapshotBroadcast(false);
        }
        return;
      }

      if (kind === 'tool_result') {
        if (event.ok === false) {
          slot.consecutiveToolErrors++;
          if (slot.consecutiveToolErrors >= 2 && !slot.toolErrorStreakTriggered) {
            slot.toolErrorStreakTriggered = true;
            slot.phase = 'tool_error_streak';
            slot.phaseDetail = `工具连错 ${slot.consecutiveToolErrors} 次 (${clipText(event.name || '', 16)})`;
            stats.eventsObserved++;
            enqueueCandidate({
              sessionId: sid,
              title: slot.title,
              taskId: effectiveTaskId,
              turnId: effectiveTurnId,
              phase: slot.phase,
              eventType: 'tool_error_streak',
              detail: `工具 ${event.name || ''} 连续失败 ${slot.consecutiveToolErrors} 次`,
              toolCount: slot.consecutiveToolErrors,
              step: slot.step,
              maxSteps: slot.maxSteps,
            });
            scheduleSnapshotBroadcast(true);
          }
        } else {
          slot.consecutiveToolErrors = 0;
          slot.toolErrorStreakTriggered = false;
        }
        return;
      }

      if (kind === 'step_warning' && !slot.stepWarningTriggered) {
        slot.stepWarningTriggered = true;
        slot.phase = 'step_warning';
        const rem = Number.isFinite(event.remaining) ? Number(event.remaining) : 3;
        slot.phaseDetail = `剩余最后 ${rem} 步`;
        stats.eventsObserved++;
        enqueueCandidate({
          sessionId: sid,
          title: slot.title,
          taskId: effectiveTaskId,
          turnId: effectiveTurnId,
          phase: slot.phase,
          eventType: 'step_warning',
          detail: `当前会话只剩最后 ${rem} 步额度`,
          step: slot.step,
          maxSteps: slot.maxSteps,
        });
        scheduleSnapshotBroadcast(true);
      }
    } catch { /* ignore */ }
  }

  function reportAskUser({ sessionId, title = '', questionId = '', question = '', detail = '', urgency = 'normal', taskId = null, turnId = null } = {}) {
    try {
      const sid = String(sessionId || '').trim();
      if (isIgnoredSession(sid)) return;
      stats.eventsObserved++;
      const now = nowFn();
      lastHostActivityAt = now;
      const slot = getOrCreateSlot(sid, title);
      const explicitTaskId = cleanOptionalId(taskId);
      const explicitTurnId = cleanOptionalId(turnId);
      if (explicitTaskId) slot.taskId = explicitTaskId;
      if (explicitTurnId) slot.turnId = explicitTurnId;
      slot.askedInTurn = true;
      slot.updatedAt = now;
      slot.pendingQuestion = {
        id: String(questionId || ''),
        question: clipText(question, 90),
        urgency: urgency === 'block' ? 'block' : 'normal',
        askedAt: now,
      };
      slot.phase = urgency === 'block' ? 'waiting_user_block' : 'waiting_user';
      slot.phaseDetail = clipText(question || '等待你回答', 28);

      enqueueCandidate({
        sessionId: sid,
        title: slot.title,
        taskId: explicitTaskId || slot.taskId,
        turnId: explicitTurnId || slot.turnId,
        phase: slot.phase,
        eventType: 'ask_user',
        detail: clipText(question || detail, 80),
        step: slot.step,
        maxSteps: slot.maxSteps,
      });
      scheduleSnapshotBroadcast(true);
    } catch { /* ignore */ }
  }

  function reportAskAnswered({ sessionId, questionId = '' } = {}) {
    try {
      const sid = String(sessionId || '').trim();
      const slot = sid ? slots.get(sid) : null;
      if (slot && slot.pendingQuestion && (!questionId || slot.pendingQuestion.id === questionId)) {
        slot.pendingQuestion = null;
        if (!slot.active) slot.phase = 'idle';
        scheduleSnapshotBroadcast(true);
      }
    } catch { /* ignore */ }
  }

  function reportTurnEnd({ sessionId, title = '', turnId = null, taskId = null, startedAt = 0, endedAt = 0, result = null, opts = null } = {}) {
    try {
      const sid = String(sessionId || '').trim();
      if (isIgnoredSession(sid, opts)) return;
      const prefs = getWatchPrefs();
      const isDelegationWorker =
        Boolean(opts && opts.origin === 'companion_delegation') ||
        Boolean(focusArbitration.workerSessionId && sid === focusArbitration.workerSessionId);
      const isSubtask = !isDelegationWorker && Boolean(opts && (opts.parentSessionId || opts.subtaskId));
      if (isSubtask && !prefs.includeSubtask) return;
      if (opts && opts.origin === 'federation' && !prefs.includeFederation) return;

      const now = endedAt || nowFn();
      lastHostActivityAt = now;
      const slot = getOrCreateSlot(sid, title);
      const effectiveTaskId =
        cleanOptionalId(taskId) ||
        cleanOptionalId(opts && opts.taskId) ||
        cleanOptionalId(result && result.taskId) ||
        (isDelegationWorker ? cleanOptionalId(opts && opts.subtaskId) : null) ||
        slot.taskId;
      const effectiveTurnId =
        cleanOptionalId(turnId) ||
        cleanOptionalId(opts && opts.turnId) ||
        cleanOptionalId(result && result.turnId) ||
        slot.turnId;
      if (effectiveTaskId) slot.taskId = effectiveTaskId;
      if (effectiveTurnId) slot.turnId = effectiveTurnId;
      const durMs = Math.max(0, now - (startedAt || slot.startedAt || now));
      const durationSec = Math.round(durMs / 1000);
      slot.active = false;
      slot.updatedAt = now;
      slot.thinkingStartedAt = 0;

      if (!result || typeof result !== 'object' || result.busy) {
        scheduleSnapshotBroadcast(true);
        return;
      }

      // 分类停机/完成原因（与 Soul 官方 notify/service.mjs classifyTurn 对齐）
      let eventType = null;
      let detail = '';

      if (result.aborted) {
        if (/^(?:turn_timeout|delegated_timeout)/.test(String(result.reason || ''))) {
          eventType = 'turn_timeout';
          detail = `运行超时中止（已跑 ${durationSec} 秒）`;
        } else {
          // 用户主动中止 / 断开连接：不打扰
          if (!slot.pendingQuestion) {
            slot.phase = 'idle';
            slot.phaseDetail = '';
          }
          scheduleSnapshotBroadcast(true);
          return;
        }
      } else if (result.ok === false && result.error) {
        eventType = 'turn_error';
        detail = clipText(result.error, 72);
      } else if (result.maxStepsReached) {
        eventType = 'max_steps';
        detail = `达到步数上限 (${result.steps || slot.step}/${result.maxSteps || slot.maxSteps || '?'})`;
      } else if (result.loopGuardTriggered) {
        eventType = 'loop_guard';
        detail = clipText(result.reason || '同工具重复无进展触发循环保护', 60);
      } else if (result.huanqiBreak) {
        eventType = 'huanqi_break';
        detail = '换气机制检测到连续无产出并自动停下';
      } else if (result.ok === true) {
        if (slot.askedInTurn || slot.pendingQuestion) {
          // 同回合已经发过 ask_user 等你回答，不再补一条完工通知以免同秒刷屏
          scheduleSnapshotBroadcast(true);
          return;
        }
        if (isSubtask) {
          eventType = 'subtask_done';
          detail = `后台子任务已完成（耗时 ${durationSec} 秒）`;
        } else if (isDelegationWorker || durationSec >= prefs.minTurnSec) {
          eventType = 'turn_done';
          detail = `本轮任务完成（耗时 ${durationSec} 秒，共 ${result.steps || slot.step || 1} 步）`;
        } else {
          slot.phase = 'idle';
          slot.phaseDetail = '';
          scheduleSnapshotBroadcast(true);
          return;
        }
      }

      if (!eventType) {
        scheduleSnapshotBroadcast(true);
        return;
      }

      stats.eventsObserved++;
      const pri = WATCH_EVENT_PRIORITY[eventType] || 'P1';
      if (pri === 'P0') {
        slot.phase = 'stopped_alert';
        slot.phaseDetail = clipText(detail, 28);
        slot.alertUntil = now + ALERT_HOLD_MS;
      } else {
        slot.phase = 'done_recent';
        slot.phaseDetail = `用时 ${durationSec}s`;
        slot.doneUntil = now + DONE_HOLD_MS;
      }

      enqueueCandidate({
        sessionId: sid,
        title: slot.title,
        taskId: effectiveTaskId,
        turnId: effectiveTurnId,
        phase: slot.phase,
        eventType,
        detail,
        durationSec,
        step: result.steps || slot.step,
        maxSteps: result.maxSteps || slot.maxSteps,
        toolCount: slot.totalToolsInTurn,
        bypassCooldown: Boolean(isDelegationWorker && effectiveTaskId),
      });
      scheduleSnapshotBroadcast(true);
    } catch { /* ignore */ }
  }

  /** 手动触发一条模拟测试事件（供设置窗「试测提醒」按钮端到端验收 LLM 决策与桌宠气泡） */
  async function triggerTestEvent({ eventType = 'ask_user', title = '模拟测试会话', detail = '是否允许继续执行重构方案？' } = {}) {
    const et = Object.prototype.hasOwnProperty.call(WATCH_EVENT_PRIORITY, eventType)
      ? eventType
      : 'ask_user';
    const sid = 'watch-test-demo';
    const now = nowFn();
    const slot = getOrCreateSlot(sid);
    slot.title = clipText(title, 16) || '模拟测试会话';
    slot.active = false;
    slot.updatedAt = now;
    slot.phase = et === 'turn_done' ? 'done_recent' : 'stopped_alert';
    slot.phaseDetail = clipText(detail, 28);
    slot.alertUntil = now + 12_000;
    slot.doneUntil = now + 12_000;

    const testKey = `${sid}|test-${now}-${reminderSeq}|${slot.phase}`;
    pendingBatch.set(testKey, {
      sessionId: sid,
      title: slot.title,
      phase: slot.phase,
      eventType: et,
      priority: WATCH_EVENT_PRIORITY[et] || 'P0',
      detail: clipText(detail, 80),
      durationSec: 28,
      step: 6,
      maxSteps: 20,
      toolCount: 4,
      tripletKey: testKey,
      skipDedup: true,
      ts: now,
    });
    if (debounceTimer) { clearTimeout(debounceTimer); debounceTimer = null; }
    await flushPendingBatch();
    return {
      ok: true,
      latestReminder: recentReminders[recentReminders.length - 1] || null,
    };
  }

  function attachSse(req, res, { ignoreSession = '' } = {}) {
    if (sseClients.size >= MAX_SSE_CLIENTS) return false;
    if (ignoreSession) registerIgnoredSession(ignoreSession);

    res.writeHead(200, {
      'Content-Type': 'text/event-stream; charset=utf-8',
      'Cache-Control': 'no-cache, no-transform',
      'Connection': 'keep-alive',
      'X-Accel-Buffering': 'no',
    });
    if (typeof res.flushHeaders === 'function') res.flushHeaders();

    const snap = computeSnapshot();
    res.write(`event: watch_snapshot\ndata: ${JSON.stringify(snap)}\n\n`);

    const ping = setInterval(() => {
      try {
        if (!res.writableEnded && !res.destroyed) res.write(': ping\n\n');
      } catch { /* ignore */ }
    }, 15_000);
    if (ping.unref) ping.unref();

    const client = { res, ping };
    sseClients.add(client);

    const cleanup = () => {
      clearInterval(ping);
      sseClients.delete(client);
    };
    req.on('close', cleanup);
    res.on('close', cleanup);
    res.on('error', cleanup);
    return true;
  }

  function bindRuntimeDeps({ config: nextCfg, llm: nextLlm, store: nextStore } = {}) {
    if (nextCfg) cfgRef = nextCfg;
    if (nextLlm) llmRef = nextLlm;
    if (nextStore) storeRef = nextStore;
  }

  function dispose() {
    if (debounceTimer) { clearTimeout(debounceTimer); debounceTimer = null; }
    if (snapshotTimer) { clearTimeout(snapshotTimer); snapshotTimer = null; }
    if (expiryTimer) { clearTimeout(expiryTimer); expiryTimer = null; }
    for (const c of Array.from(sseClients)) {
      clearInterval(c.ping);
      try { c.res.end(); } catch { /* ignore */ }
    }
    sseClients.clear();
  }

  function isHostIdleForDesktop(graceSec = 30) {
    // 铁律 ③ · 后台固定工作会话运行期间强压制 P3 桌面感知
    if (focusArbitration.workerRunning) return false;
    const now = nowFn();
    pruneOldSlots(now);
    for (const slot of slots.values()) {
      const sum = buildSlotSummary(slot, now);
      if (sum.active || sum.weight > 0) return false;
    }
    if (lastHostActivityAt > 0 && now - lastHostActivityAt < Math.max(0, Number(graceSec) || 0) * 1000) {
      return false;
    }
    return true;
  }

  function setDesktopContextProvider(provider) {
    desktopContextProvider = provider || null;
  }

  function notifyDesktopContextChanged() {
    scheduleSnapshotBroadcast(false);
  }

  function emitDesktopChatter({ action = 'happy', text = '', sceneKey = 'desktop', sceneLabel = '电脑陪伴', via = 'desktop_llm' } = {}) {
    const clean = clipText(text, 68);
    if (!clean) return null;
    // 正式休闲搭话如果恰好撞上宿主刚开工，直接礼让放弃，绝不抢戏
    if (via !== 'desktop_test' && !isHostIdleForDesktop(5)) {
      return null;
    }
    const now = nowFn();
    reminderSeq++;
    const reminder = {
      id: `rem-desk-${now.toString(36)}-${reminderSeq}`,
      seq: reminderSeq,
      ts: now,
      priority: 'P3',
      action: normalizeAction(action, 'happy'),
      text: clean,
      via,
      focusSessionId: `desktop-p3-${sceneKey}`,
      focusTitle: clipText(sceneLabel, 20) || '电脑陪伴',
      sessions: [{
        sessionId: `desktop-p3-${sceneKey}`,
        title: clipText(sceneLabel, 20) || '电脑陪伴',
        eventType: 'desktop_chatter',
        priority: 'P3',
      }],
      concurrentActive: 0,
    };
    recentReminders.push(reminder);
    while (recentReminders.length > MAX_RECENT_REMINDERS) recentReminders.shift();
    broadcastSse('watch_reminder', reminder);
    scheduleSnapshotBroadcast(true);
    return reminder;
  }

  function emitBusReminder({
    source = 'external',
    badge = '',
    action = 'idle',
    shy = false,
    text = '',
    priority = 'P2',
    via = 'bus_direct',
    speak = undefined,
    showOpenMain = false,
    sessionId = '',
  } = {}) {
    const cleanText = String(text == null ? '' : text)
      .replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/g, '')
      .replace(/\s+/g, ' ')
      .trim()
      .slice(0, 240);
    if (!cleanText) return null;
    const cleanSource = clipText(source || 'external', 48) || 'external';
    const cleanBadge = clipText(badge || cleanSource, 28) || cleanSource;
    const normPri = ['P0', 'P1', 'P2', 'P3'].includes(String(priority || '').toUpperCase())
      ? String(priority).toUpperCase()
      : 'P2';
    const normVia = via === 'bus_llm' ? 'bus_llm' : 'bus_direct';
    const now = nowFn();
    reminderSeq++;
    const focusSid = cleanOptionalId(sessionId) || `bus-${cleanSource}`;
    const reminder = {
      id: `rem-bus-${now.toString(36)}-${reminderSeq}`,
      seq: reminderSeq,
      ts: now,
      priority: normPri,
      action: normalizeAction(action, 'idle'),
      shy: Boolean(shy),
      text: cleanText,
      via: normVia,
      source: cleanSource,
      badge: cleanBadge,
      ...(typeof speak === 'boolean' ? { speak } : {}),
      showOpenMain: Boolean(showOpenMain),
      focusSessionId: focusSid,
      focusTitle: cleanBadge,
      sessions: [{
        sessionId: focusSid,
        title: cleanBadge,
        eventType: normVia,
        priority: normPri,
      }],
      concurrentActive: 0,
    };
    recentReminders.push(reminder);
    while (recentReminders.length > MAX_RECENT_REMINDERS) recentReminders.shift();
    broadcastSse('watch_reminder', reminder);
    scheduleSnapshotBroadcast(true);
    return reminder;
  }

  function broadcastDelegationStatus(status) {
    try {
      if (!status || typeof status !== 'object') return false;
      broadcastSse('delegation_status', status);
      return true;
    } catch {
      return false;
    }
  }

  return {
    bindRuntimeDeps,
    registerIgnoredSession,
    isIgnoredSession,
    setCompanionFocusArbitration,
    getCompanionFocusArbitration,
    broadcastDelegationStatus,
    emitBusReminder,
    reportTurnStart,
    reportTurnEvent,
    reportTurnEnd,
    reportAskUser,
    reportAskAnswered,
    isHostIdleForDesktop,
    setDesktopContextProvider,
    notifyDesktopContextChanged,
    emitDesktopChatter,
    computeSnapshot,
    flushPendingBatch,
    triggerTestEvent,
    attachSse,
    dispose,
  };
}

// —— 进程级单例桥接（供 session-runtime.mjs / tools/ask.mjs / companion/http.mjs 零循环依赖共享）——
let globalWatcher = null;
let globalAgyAdapter = null;
let globalControlAdapter = null;
let globalDesktopWatcher = null;
let globalDesktopInitPromise = null;

export function getGlobalSessionWatcher() {
  if (!globalWatcher) {
    globalWatcher = createSessionWatcher();
  }
  return globalWatcher;
}

export async function ensureGlobalDesktopContextWatcher({ config, llm } = {}) {
  const w = getGlobalSessionWatcher();
  if (globalDesktopWatcher) {
    globalDesktopWatcher.configure({ config, llm, watcher: w });
    return globalDesktopWatcher;
  }
  if (!globalDesktopInitPromise) {
    globalDesktopInitPromise = import('./desktop-context-watcher.mjs')
      .then((mod) => {
        if (!globalDesktopWatcher && mod && typeof mod.createDesktopContextWatcher === 'function') {
          globalDesktopWatcher = mod.createDesktopContextWatcher({
            config,
            llm,
            watcher: w,
            enableSystemMediaProbe:
              process.platform === 'win32' && process.env.AGENT_SOUL_DISABLE_DESKTOP_MEDIA_PROBE !== '1',
          });
          w.setDesktopContextProvider(globalDesktopWatcher);
          globalDesktopWatcher.start();
        }
        return globalDesktopWatcher;
      })
      .catch(() => null);
  }
  const inst = await globalDesktopInitPromise;
  if (inst) inst.configure({ config, llm, watcher: w });
  return inst;
}

export function getGlobalDesktopContextWatcher() {
  return globalDesktopWatcher;
}

export function configureGlobalSessionWatcher({ config, llm, store, control } = {}) {
  const w = getGlobalSessionWatcher();
  w.bindRuntimeDeps({ config, llm, store });
  if (config && config.__managedTemp === true) {
    return w;
  }
  // 1. 挂载通用 ControlHub v2 外部宿主实时监听器（首要适配开源 DSH 等通过 /control 接入的宿主）
  if (control && !globalControlAdapter && process.env.AGENT_SOUL_DISABLE_CONTROL_WATCH !== '1') {
    import('./control-host-watcher.mjs')
      .then((mod) => {
        if (globalControlAdapter || !mod || typeof mod.startControlHostWatcher !== 'function') return;
        globalControlAdapter = mod.startControlHostWatcher({ control, watcher: w });
      })
      .catch(() => { /* ignore */ });
  }
  // 2. 自动挂载外部反重力（Antigravity）宿主只读轮询适配器（仅在非测试且未显式关闭时启动一次）
  if (!globalAgyAdapter && process.env.AGENT_SOUL_DISABLE_AGY_WATCH !== '1') {
    import('./antigravity-watcher.mjs')
      .then((mod) => {
        if (globalAgyAdapter || !mod || typeof mod.startAntigravityWatcher !== 'function') return;
        globalAgyAdapter = mod.startAntigravityWatcher({ watcher: w, config });
      })
      .catch(() => { /* 无反重力宿主环境时静默跳过 */ });
  }
  // 3. 挂载宿主静默 P3 电脑状态感知与伪随机休闲陪伴引擎（宿主永远优先）
  if (process.env.AGENT_SOUL_DISABLE_DESKTOP_WATCH !== '1') {
    void ensureGlobalDesktopContextWatcher({ config, llm });
  }
  return w;
}

export function watchTurnStart(info) {
  try { getGlobalSessionWatcher().reportTurnStart(info); } catch { /* ignore */ }
}

export function watchTurnEvent(info) {
  try { getGlobalSessionWatcher().reportTurnEvent(info); } catch { /* ignore */ }
}

export function watchTurnEnd(info) {
  try { getGlobalSessionWatcher().reportTurnEnd(info); } catch { /* ignore */ }
}

export function watchAskUser(info) {
  try { getGlobalSessionWatcher().reportAskUser(info); } catch { /* ignore */ }
}

export function watchAskAnswered(info) {
  try { getGlobalSessionWatcher().reportAskAnswered(info); } catch { /* ignore */ }
}

export function setGlobalCompanionFocusArbitration(patch = {}) {
  try { return getGlobalSessionWatcher().setCompanionFocusArbitration(patch); } catch { return null; }
}

export function broadcastGlobalDelegationStatus(status) {
  try { return getGlobalSessionWatcher().broadcastDelegationStatus(status); } catch { return false; }
}
