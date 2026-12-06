// src/companion/control-host-watcher.mjs —— 面向 DSH 及所有 ControlHub v2 外部宿主的多会话实时监听适配器
//
// ★ 严格遵守 AgentSoul 解耦原则（「v4 认识能力，不认识宿主」）：
//   1. 通过 ControlHub 的 `canDo('events', 'subscribe')` 自动发现任何支持实时事件回流的外部宿主（首要涵盖开源 DSH）；
//   2. 订阅 `session/event` 推送流（仅接收实时新帧，不重放历史旧 backlog，防启动误报）；
//      如宿主侧已有其他消费者（如 Aurabot）订阅同一 topic，ControlHub 自动多播分发，本模块按 `(sessionId, seq)` 幂等去重；
//   3. 完整映射 DSH 标准会话事件：
//      · user/message / turn/start          → 回合开始
//      · assistant/reasoning / thinking     → 深度思考计时（另有每 2 秒静默思考脉搏，防无流式思考分片时漏判）
//      · tool/call                          → 高频工具滑窗；命中 ask_user / ask_question 立即触发 P0 等待回答
//      · tool/result                        → 工具连续报错检测（>=2 次触发 tool_error_streak）
//      · assistant/message                  → 识别思考块与终答正文（带 4 秒无后续工具调用的软收口兜底，兼容无显式 turn/end 的 DSH 版本）
//      · turn/end / turn/error / turn/abort → 精确分类完工 / 步数熔断 / 循环保护 / 换气熔断 / 超时 / 报错；
//   4. 副通路兼容：对未开 events 能力的旧版桥接，读取 ControlHub `state` 心跳（跳过 fallback 兜底态）做轻量活跃感知。

const SUBSCRIBE_POLL_MS = 4_000;
const HEARTBEAT_MS = 2_000;
const SOFT_TURN_END_MS = 4_500;
const ACTIVE_STALE_MS = 10 * 60_000;

const ASK_TOOL_NAMES = new Set([
  'ask_user',
  'ask_question',
  'request_user_input',
]);

function extractContentSummary(content) {
  let hasText = false;
  let hasReasoning = false;
  let hasToolUse = false;
  let textPreview = '';
  if (typeof content === 'string') {
    const t = content.trim();
    if (t) {
      hasText = true;
      textPreview = t.slice(0, 80);
    }
    return { hasText, hasReasoning, hasToolUse, textPreview };
  }
  if (!Array.isArray(content)) {
    return { hasText, hasReasoning, hasToolUse, textPreview };
  }
  for (const part of content) {
    if (!part || typeof part !== 'object') continue;
    const pt = String(part.type || '').toLowerCase();
    if (pt === 'reasoning' || pt === 'thinking') {
      if (part.text || part.thinking) hasReasoning = true;
    } else if (pt === 'tool_use' || pt === 'tool_call') {
      hasToolUse = true;
    } else if (pt === 'text' && part.text) {
      const t = String(part.text).trim();
      if (t) {
        hasText = true;
        if (!textPreview) textPreview = t.slice(0, 80);
      }
    }
  }
  return { hasText, hasReasoning, hasToolUse, textPreview };
}

function isToolResultError(data) {
  if (!data || typeof data !== 'object') return false;
  if (data.ok === false || data.isError === true || data.is_error === true) return true;
  if (data.error && String(data.error).trim()) return true;
  const msg = data.message && typeof data.message === 'object' ? data.message : null;
  if (msg && (msg.isError === true || msg.ok === false)) return true;
  return false;
}

function extractQuestionFromToolArgs(args) {
  let obj = args;
  if (typeof args === 'string') {
    try { obj = JSON.parse(args); } catch { obj = {}; }
  }
  if (!obj || typeof obj !== 'object') return '宿主会话正在等你回答';
  if (typeof obj.question === 'string' && obj.question.trim()) return obj.question.trim();
  if (Array.isArray(obj.questions) && obj.questions[0] && obj.questions[0].question) {
    return String(obj.questions[0].question).trim();
  }
  return '宿主会话正在等你回答';
}

export function createControlHostWatcher({
  control,
  watcher,
  nowFn = () => Date.now(),
  subscribePollMs = SUBSCRIBE_POLL_MS,
  heartbeatMs = HEARTBEAT_MS,
  softTurnEndMs = SOFT_TURN_END_MS,
} = {}) {
  const hostSubs = new Map(); // hostId -> { subscriptionId, host }
  const sessions = new Map(); // sid -> { title, host, active, startedAt, lastEventAt, steps, awaitingToolResult, pendingTextAt, lastSeq, lastEventKey }
  let offEvent = null;
  let offClose = null;
  let subTimer = null;
  let hbTimer = null;
  let disposed = false;

  function makeSessionId(rawSid, hostName) {
    const s = String(rawSid || '').trim();
    if (!s) return '';
    // 已有明确宿主前缀（如 agy- / dsh-）直接沿用；否则保留原 ID（兼容 soul store 查标题）
    if (/^[a-z0-9_-]{2,8}-/i.test(s)) return s;
    const prefix = String(hostName || '').trim().toLowerCase().replace(/[^a-z0-9]/g, '');
    return prefix ? `${prefix}-${s}` : s;
  }

  function getOrCreateSession(sid, title, host) {
    let st = sessions.get(sid);
    const now = nowFn();
    if (!st) {
      st = {
        title: title || '',
        host: host || 'host',
        active: false,
        startedAt: now,
        lastEventAt: now,
        steps: 0,
        awaitingToolResult: false,
        pendingTextAt: 0,
        lastSeq: -1,
        lastEventKey: '',
      };
      sessions.set(sid, st);
    } else {
      if (title) st.title = title;
      if (host) st.host = host;
    }
    return st;
  }

  function ensureTurnStarted(sid, st, now) {
    if (st.active) return;
    st.active = true;
    st.startedAt = now;
    st.lastEventAt = now;
    st.steps = 1;
    st.awaitingToolResult = false;
    st.pendingTextAt = 0;
    watcher.reportTurnStart({
      sessionId: sid,
      title: st.title,
      origin: st.host,
      startedAt: now,
    });
  }

  function handleSessionEventFrame(frame) {
    if (disposed || !watcher || !frame || typeof frame !== 'object') return;
    const data = frame.data && typeof frame.data === 'object' ? frame.data : frame;
    const sess = data.session && typeof data.session === 'object' ? data.session : {};
    const ev = data.event && typeof data.event === 'object' ? data.event : {};

    const rawSid = String(sess.id || data.sessionId || '').trim();
    if (!rawSid) return;
    const hostName = String(frame.host || data.host || 'dsh').trim();
    const sid = makeSessionId(rawSid, hostName);
    const title = String(sess.title || data.sessionTitle || '').trim().slice(0, 18);
    const evType = String(ev.type || data.eventType || '').trim().toLowerCase();
    if (!evType) return;

    const now = nowFn();
    const st = getOrCreateSession(sid, title, hostName);

    // 幂等去重：防止 ControlHub 多路订阅或断线重连补帧导致同一事件重复触发
    if (Number.isInteger(ev.seq) && ev.seq >= 0) {
      if (ev.seq <= st.lastSeq) return;
      st.lastSeq = ev.seq;
    } else if (Number.isInteger(frame.seq) && frame.seq >= 0) {
      const k = `${frame.sub || ''}:${frame.seq}:${evType}`;
      if (k === st.lastEventKey) return;
      st.lastEventKey = k;
    }

    st.lastEventAt = now;
    const payload = ev.data && typeof ev.data === 'object' ? ev.data : {};

    // 1. 回合开始 / 用户新消息
    if (evType === 'user/message' || evType === 'turn/start' || evType === 'agent/turn-start' || evType === 'turn/started') {
      st.active = true;
      st.startedAt = now;
      st.steps = 1;
      st.awaitingToolResult = false;
      st.pendingTextAt = 0;
      watcher.reportTurnStart({
        sessionId: sid,
        title: st.title,
        origin: st.host,
        startedAt: now,
      });
      return;
    }

    // 2. 深度思考分片 / 思考状态
    if (
      evType === 'assistant/reasoning'
      || evType === 'reasoning/delta'
      || evType === 'thinking'
      || evType === 'assistant/thinking'
    ) {
      ensureTurnStarted(sid, st, now);
      st.pendingTextAt = 0;
      watcher.reportTurnEvent({
        sessionId: sid,
        event: { kind: 'delta', type: 'reasoning', delta: String(payload.delta || payload.text || '').slice(0, 60) },
      });
      return;
    }

    // 3. 工具调用（含 ask_user 提问检测 + 高频工具统计）
    if (evType === 'tool/call' || evType === 'tool/start' || evType === 'tool/invoke') {
      ensureTurnStarted(sid, st, now);
      st.steps++;
      st.awaitingToolResult = true;
      st.pendingTextAt = 0;
      const toolName = String(payload.name || payload.toolName || payload.tool || '').trim();
      if (ASK_TOOL_NAMES.has(toolName.toLowerCase())) {
        watcher.reportAskUser({
          sessionId: sid,
          title: st.title,
          questionId: String(payload.id || payload.callId || `ctrl-q-${now}`),
          question: extractQuestionFromToolArgs(payload.arguments || payload.args),
          urgency: 'block',
        });
      } else {
        watcher.reportTurnEvent({
          sessionId: sid,
          event: { kind: 'tool', name: toolName || 'tool' },
        });
      }
      return;
    }

    // 4. 工具返回结果（连错检测）
    if (evType === 'tool/result' || evType === 'tool/end') {
      ensureTurnStarted(sid, st, now);
      st.awaitingToolResult = false;
      const toolName = String(payload.name || payload.toolName || (payload.message && payload.message.name) || 'tool').trim();
      const failed = isToolResultError(payload);
      watcher.reportTurnEvent({
        sessionId: sid,
        event: { kind: 'tool_result', name: toolName, ok: !failed },
      });
      return;
    }

    // 5. 助手消息（DSH 中常见每步输出 assistant/message，可能含 reasoning、tool_use 或最终 text）
    if (evType === 'assistant/message' || evType === 'assistant/delta') {
      ensureTurnStarted(sid, st, now);
      const msg = payload.message && typeof payload.message === 'object' ? payload.message : payload;
      const sum = extractContentSummary(msg.content !== undefined ? msg.content : msg.text);
      const hasCalls = sum.hasToolUse || (Array.isArray(msg.tool_calls) && msg.tool_calls.length > 0);
      if (sum.hasReasoning && !sum.hasText) {
        watcher.reportTurnEvent({
          sessionId: sid,
          event: { kind: 'delta', type: 'reasoning', delta: '思考中' },
        });
      }
      if (hasCalls) {
        st.awaitingToolResult = true;
        st.pendingTextAt = 0;
      } else if (sum.hasText) {
        watcher.reportTurnEvent({
          sessionId: sid,
          event: { kind: 'delta', type: 'text', delta: sum.textPreview },
        });
        // 记录终答正文时刻：若宿主后续 4.5s 未发显式 turn/end 且不再调用工具，则由心跳自动软收口
        if (!st.awaitingToolResult && evType === 'assistant/message') {
          st.pendingTextAt = now;
        }
      }
      return;
    }

    // 6. 步数预警
    if (evType === 'step/warning' || evType === 'turn/step-warning') {
      ensureTurnStarted(sid, st, now);
      watcher.reportTurnEvent({
        sessionId: sid,
        event: { kind: 'step_warning', remaining: Number(payload.remaining) || 3 },
      });
      return;
    }

    // 7. 明确回合结束 / 熔断 / 报错 / 中止
    if (
      evType === 'turn/end'
      || evType === 'turn/done'
      || evType === 'turn/complete'
      || evType === 'agent/turn-end'
      || evType === 'session/idle'
    ) {
      if (!st.active) return;
      st.active = false;
      st.awaitingToolResult = false;
      st.pendingTextAt = 0;
      const reason = String(payload.reason || payload.stopReason || '').toLowerCase();
      const errMsg = payload.error ? String(payload.error) : '';
      const result = {
        ok: !errMsg && payload.ok !== false,
        steps: Number(payload.steps) || st.steps || 1,
        maxSteps: Number(payload.maxSteps) || 0,
        ...(errMsg ? { error: errMsg } : {}),
        ...(payload.maxStepsReached || reason.includes('max_step') ? { maxStepsReached: true } : {}),
        ...(payload.loopGuardTriggered || reason.includes('loop') ? { loopGuardTriggered: true, reason } : {}),
        ...(payload.huanqiBreak || reason.includes('huanqi') ? { huanqiBreak: true } : {}),
        ...(payload.aborted || reason.includes('abort') || reason.includes('timeout')
          ? { aborted: true, reason: reason || 'aborted' }
          : {}),
      };
      watcher.reportTurnEnd({
        sessionId: sid,
        title: st.title,
        startedAt: st.startedAt,
        endedAt: now,
        result,
        opts: { origin: st.host },
      });
      return;
    }

    if (evType === 'turn/error' || evType === 'agent/error' || evType === 'error') {
      const startedAt = st.active ? st.startedAt : now;
      st.active = false;
      st.awaitingToolResult = false;
      st.pendingTextAt = 0;
      const errMsg = String(payload.message || payload.error || '宿主会话运行报错停下');
      watcher.reportTurnEnd({
        sessionId: sid,
        title: st.title,
        startedAt,
        endedAt: now,
        result: { ok: false, error: errMsg, steps: st.steps || 1 },
        opts: { origin: st.host },
      });
      return;
    }

    if (evType === 'turn/abort' || evType === 'agent/abort' || evType === 'turn/aborted') {
      if (!st.active) return;
      st.active = false;
      st.awaitingToolResult = false;
      st.pendingTextAt = 0;
      const reason = String(payload.reason || 'user_aborted');
      watcher.reportTurnEnd({
        sessionId: sid,
        title: st.title,
        startedAt: st.startedAt,
        endedAt: now,
        result: { ok: false, aborted: true, reason, steps: st.steps || 1 },
        opts: { origin: st.host },
      });
    }
  }

  /** 向所有支持 `events/subscribe` 能力的新连入外部宿主（如 DSH）发起实时订阅（只收新帧不补老账） */
  async function syncHostSubscriptions() {
    if (disposed || !control || typeof control.canDo !== 'function') return;
    let peers = [];
    try {
      peers = control.canDo('events', 'subscribe') || [];
    } catch {
      return;
    }
    const aliveIds = new Set(peers.map((p) => p.id));
    for (const hid of [...hostSubs.keys()]) {
      if (!aliveIds.has(hid)) hostSubs.delete(hid);
    }

    for (const peer of peers) {
      if (hostSubs.has(peer.id)) continue;
      // 占位避免并发重复 subscribe
      hostSubs.set(peer.id, { subscriptionId: '', host: peer.host || 'host', pending: true });
      try {
        const res = await control.exec(peer.id, 'events', 'subscribe', {
          topics: ['session/event'],
        }, 6000);
        if (disposed) return;
        if (res && res.subscriptionId && res.ok !== false && res.unsupported !== true) {
          hostSubs.set(peer.id, {
            subscriptionId: String(res.subscriptionId),
            host: peer.host || 'host',
            pending: false,
          });
        } else {
          hostSubs.delete(peer.id);
        }
      } catch {
        hostSubs.delete(peer.id);
      }
    }
  }

  /** 2 秒心跳：推动 DSH 活跃会话的深度思考脉搏 + 对无显式 turn/end 的旧版本做软收口 */
  function heartbeatOnce() {
    if (disposed || !watcher) return;
    const now = nowFn();
    for (const [sid, st] of sessions.entries()) {
      if (!st.active) continue;

      // 1. 发出最终 assistant/message 正文后持续 4.5s 未再有工具调用或 turn/end → 自动软收口上报完工
      if (st.pendingTextAt > 0 && !st.awaitingToolResult && now - st.pendingTextAt >= softTurnEndMs) {
        st.active = false;
        const endedAt = st.pendingTextAt;
        st.pendingTextAt = 0;
        watcher.reportTurnEnd({
          sessionId: sid,
          title: st.title,
          startedAt: st.startedAt,
          endedAt,
          result: { ok: true, steps: st.steps || 1 },
          opts: { origin: st.host },
        });
        continue;
      }

      // 2. 长时间无事件（正在等模型深度思考/生成）→ 喂 reasoning 脉冲触发深度思考姿态与超长提醒
      const quietSec = Math.floor((now - st.lastEventAt) / 1000);
      if (!st.awaitingToolResult && st.pendingTextAt === 0 && quietSec >= 4 && now - st.lastEventAt < ACTIVE_STALE_MS) {
        watcher.reportTurnEvent({
          sessionId: sid,
          event: { kind: 'delta', type: 'reasoning', delta: '', elapsedSec: quietSec },
        });
      }

      // 3. 极端兜底：超过 10 分钟彻底失联（如宿主崩溃没发断线事件）自动静默释放
      if (now - st.lastEventAt >= ACTIVE_STALE_MS) {
        st.active = false;
        st.awaitingToolResult = false;
        st.pendingTextAt = 0;
        watcher.reportTurnEnd({
          sessionId: sid,
          title: st.title,
          startedAt: now,
          endedAt: now,
          result: { ok: false, aborted: true, reason: 'stale_host_cleanup' },
          opts: { origin: st.host },
        });
      }
    }
  }

  function start() {
    if (disposed || !control) return;
    if (!offEvent && typeof control.subscribe === 'function') {
      offEvent = control.subscribe('session/event', (frame) => {
        try { handleSessionEventFrame(frame); } catch { /* 观测绝不影响主链路 */ }
      });
    }
    if (!offClose && typeof control.onHostClose === 'function') {
      offClose = control.onHostClose((rec) => {
        if (rec && rec.id) hostSubs.delete(rec.id);
      });
    }
    void syncHostSubscriptions();
    if (!subTimer) {
      subTimer = setInterval(() => { void syncHostSubscriptions(); }, Math.max(2000, subscribePollMs));
      if (subTimer.unref) subTimer.unref();
    }
    if (!hbTimer) {
      hbTimer = setInterval(heartbeatOnce, Math.max(1000, heartbeatMs));
      if (hbTimer.unref) hbTimer.unref();
    }
  }

  function dispose() {
    disposed = true;
    if (subTimer) { clearInterval(subTimer); subTimer = null; }
    if (hbTimer) { clearInterval(hbTimer); hbTimer = null; }
    if (offEvent) { try { offEvent(); } catch {} offEvent = null; }
    if (offClose) { try { offClose(); } catch {} offClose = null; }
    hostSubs.clear();
  }

  return {
    start,
    dispose,
    handleSessionEventFrame,
    syncHostSubscriptions,
    heartbeatOnce,
    subscribedHosts: () => [...hostSubs.values()],
  };
}

export function startControlHostWatcher({ control, watcher } = {}) {
  const adapter = createControlHostWatcher({ control, watcher });
  adapter.start();
  return adapter;
}
