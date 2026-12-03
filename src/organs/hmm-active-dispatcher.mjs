// src/organs/hmm-active-dispatcher.mjs —— HMM 活跃会话观察与真实投递调度器
// ============================================================================
// 核心职责：
//   1. 为每个活跃会话（Native / DSH / Antigravity）维护独立的 SessionObservationWindow；
//   2. 监听/同步 ControlHub 在线宿主的活跃会话，自动登记观察窗口；
//   3. 严格落实「首次破阈值装载 → 话题维持静默驻留（0 重复注入）→ 阶段成果动态更新 → 话题切换立即卸载」；
//   4. 对 Native 提供逐字节稳定的 getLoadedChainBlock(sessionId) 槽位（保护前缀缓存与模型专注度）；
//   5. 对 DSH / Antigravity 在显式 deliver:true 或 config.hmm.autoDeliverToHosts=true 时，
//      经由 sessionRouter.deliverToHostSession 真实投递动态推理链（支持防抖、指纹去重与会话自愈）并留存投递历史。

import { normalizeHostId } from '../federation/session-router.mjs';

const DEFAULT_DEBOUNCE_MS = 1200;
const DEFAULT_MAX_HISTORY = 20;
const MAX_WINDOWS = 128;

/**
 * 将 activeChain 渲染为逐字节稳定的动态推理链文本块。
 * 注意：故意不包含变动时间戳或 turnsHeld 等每轮跳变字段，
 * 以保证在 chainAction === 'held' 期间槽位文本 100% 逐字节稳定，保护前缀缓存。
 */
export function renderActiveChainBlock(activeChain) {
  if (!activeChain || typeof activeChain !== 'object') return '';
  const traceLines = Array.isArray(activeChain.reasoningTrace) && activeChain.reasoningTrace.length
    ? activeChain.reasoningTrace.slice(0, 6).map((s, idx) => (
        `  ${idx + 1}. [轮#${s.turn ?? '?'}] ${s.nodeId || ''}`
        + (s.viaEdge ? ` --(${s.viaEdge})-->` : '')
        + ` ${s.ptr || ''}`
        + (Array.isArray(s.terms) && s.terms.length ? ` {${s.terms.slice(0, 3).join(',')}}` : '')
      )).join('\n')
    : '  (直达种子高权激活)';

  return [
    `===== ECHO 动态推理链（${activeChain.chainId || 'chain'} · 阶段 v${activeChain.stageVersion || 1}） =====`,
    `主证据门牌：${activeChain.primaryPtr || activeChain.primaryNodeId}（装载权重 ${Number(activeChain.loadedWeight || 0).toFixed(2)}，累计 ${activeChain.turnsAccumulated || 1} 轮抬升）`,
    activeChain.snippet ? `关联原文摘要：${String(activeChain.snippet).slice(0, 280)}` : '',
    '可追溯推理链：\n' + traceLines,
    '（提示：当前话题维持期间该链条静默驻留不重复刷屏；出现阶段性进展时动态替换，切话题自动卸载；如需原文请按门牌调用 soul_echo_open。）',
  ].filter(Boolean).join('\n');
}

export function createHmmActiveDispatcher({
  tracker,
  sessionRouter = null,
  control = null,
  config = {},
  bus = null,
  log = () => {},
  nowFn = Date.now,
} = {}) {
  if (!tracker || typeof tracker.observeTurn !== 'function') {
    throw new Error('createHmmActiveDispatcher 需要有效的 tracker（EchoGraphHmmTracker）');
  }

  const hmmCfg = (config && config.hmm && typeof config.hmm === 'object') ? config.hmm : {};
  const autoDeliverDefault = Boolean(hmmCfg.autoDeliverToHosts === true);
  const autoDeliverHosts = new Set(
    (Array.isArray(hmmCfg.autoDeliverHosts) && hmmCfg.autoDeliverHosts.length
      ? hmmCfg.autoDeliverHosts
      : ['dsh', 'antigravity']
    ).map((h) => normalizeHostId(h)).filter(Boolean)
  );
  const deliveryDebounceMs = Number.isFinite(Number(hmmCfg.deliveryDebounceMs)) && Number(hmmCfg.deliveryDebounceMs) >= 0
    ? Number(hmmCfg.deliveryDebounceMs)
    : DEFAULT_DEBOUNCE_MS;
  const maxHistory = Number.isFinite(Number(hmmCfg.maxDeliveryHistory)) && Number(hmmCfg.maxDeliveryHistory) > 0
    ? Math.floor(Number(hmmCfg.maxDeliveryHistory))
    : DEFAULT_MAX_HISTORY;

  const nowMs = () => {
    const t = Number(nowFn());
    return Number.isFinite(t) ? t : Date.now();
  };

  /** @type {Map<string, object>} sessionId -> SessionObservationWindow */
  const windows = new Map();

  function ensureWindow(sessionId, meta = {}, ts = nowMs()) {
    const sid = String(sessionId == null ? '' : sessionId).trim() || 'default';
    let win = windows.get(sid);
    if (win) {
      windows.delete(sid);
      windows.set(sid, win);
      win.lastSeenAt = ts;
    } else {
      while (windows.size >= MAX_WINDOWS) {
        const oldest = windows.keys().next().value;
        if (oldest === undefined) break;
        windows.delete(oldest);
      }
      win = {
        sessionId: sid,
        targetSessionId: sid,
        host: 'native',
        workspace: '',
        projectId: '',
        title: null,
        createdAt: ts,
        lastSeenAt: ts,
        lastObservedAt: null,
        lastDeliveredAtMs: null,
        lastDeliveredSig: null,
        loadedChainBlock: '',
        loadedChainSig: null,
        deliveryCount: 0,
        suppressedCount: 0,
        deliveryHistory: [],
      };
      windows.set(sid, win);
    }

    if (meta && typeof meta === 'object') {
      if (meta.host) {
        const nh = normalizeHostId(meta.host);
        if (nh) win.host = nh;
      }
      if (meta.workspace !== undefined && meta.workspace !== null && String(meta.workspace).trim() !== '') {
        win.workspace = String(meta.workspace).trim();
      }
      if (meta.projectId !== undefined && meta.projectId !== null && String(meta.projectId).trim() !== '') {
        win.projectId = String(meta.projectId).trim();
      }
      if (meta.title !== undefined && meta.title !== null && String(meta.title).trim() !== '') {
        win.title = String(meta.title).trim();
      }
      if (meta.targetSessionId !== undefined && meta.targetSessionId !== null && String(meta.targetSessionId).trim() !== '') {
        win.targetSessionId = String(meta.targetSessionId).trim();
      }
    }
    return win;
  }

  function appendWindowHistory(win, entry, ts) {
    const rec = { ...entry, at: entry.at || new Date(ts).toISOString() };
    win.deliveryHistory.push(rec);
    if (win.deliveryHistory.length > maxHistory) {
      win.deliveryHistory.splice(0, win.deliveryHistory.length - maxHistory);
    }
    if (typeof tracker.recordDelivery === 'function') {
      try { tracker.recordDelivery(win.sessionId, rec, ts); } catch {}
    }
    return rec;
  }

  /**
   * 登记或刷新来自 ControlHub 宿主的活跃会话窗口。
   */
  function touchHostSession(rawHost, sessionId, meta = {}, ts = nowMs()) {
    const host = normalizeHostId(rawHost);
    const sid = String(sessionId == null ? '' : sessionId).trim();
    if (!host || !sid) return null;
    const win = ensureWindow(sid, { ...meta, host, targetSessionId: sid }, ts);
    if (typeof tracker.setSessionMeta === 'function') {
      try { tracker.setSessionMeta(sid, { host, workspace: win.workspace || undefined }, ts); } catch {}
    }
    return win;
  }

  /**
   * 扫描 ControlHub 当前在线宿主快照，将活跃会话自动登记进观察窗口。
   */
  function syncFromControlHub(ts = nowMs()) {
    if (!control || typeof control.snapshot !== 'function') return [];
    let snap = [];
    try { snap = control.snapshot() || []; } catch { return []; }
    const synced = [];
    for (const h of snap) {
      if (!h || !h.host || h.host === '(未 hello)') continue;
      const host = normalizeHostId(h.host);
      const sid = h.state && h.state.sessionId ? String(h.state.sessionId).trim() : '';
      if (!host || !sid) continue;
      const win = touchHostSession(host, sid, {
        workspace: (h.state && h.state.workspace) || (h.meta && h.meta.workspace) || '',
        title: (h.state && h.state.sessionTitle) || null,
      }, ts);
      if (win) synced.push({ sessionId: win.sessionId, host: win.host, workspace: win.workspace || null });
    }
    return synced;
  }

  /**
   * 推进一轮会话级 HMM 观察，并在满足「首次装载 / 阶段性成果更新」条件时执行防抖去重后的真实投递。
   */
  async function observeAndDeliver({
    sessionId,
    text,
    host = null,
    workspace = null,
    projectId = null,
    workspaceId = null,
    milestone = false,
    deliver = undefined,
    autoHeal = true,
    metaDb = null,
    graphDb = null,
    echoSourceId = null,
    nowMs: explicitNowMs = undefined,
    forceDeliver = false,
    runTurn = false,
  } = {}) {
    const ts = Number.isFinite(Number(explicitNowMs)) ? Number(explicitNowMs) : nowMs();
    const sid = String(sessionId == null ? '' : sessionId).trim() || 'default';
    const win = ensureWindow(sid, {
      ...(host ? { host } : {}),
      ...(workspace ? { workspace } : {}),
      ...(projectId ? { projectId } : {}),
    }, ts);
    win.lastObservedAt = ts;

    const effHost = normalizeHostId(host || win.host || 'native') || 'native';
    const effWorkspace = String(workspace ?? win.workspace ?? '').trim();
    const effProjectId = String(projectId ?? win.projectId ?? '').trim();

    const pulse = tracker.observeTurn({
      sessionId: sid,
      text,
      metaDb,
      graphDb,
      nowMs: ts,
      echoSourceId,
      milestone: Boolean(milestone),
      host: effHost,
      workspace: effWorkspace || null,
    });

    // 同步维护 Native / 通用稳定推理链文本槽位
    if (pulse.chainAction === 'loaded' || pulse.chainAction === 'updated') {
      const nextSig = pulse.activeChain
        ? `${pulse.activeChain.chainId}:v${pulse.stageVersion}:${pulse.activeChain.primaryPtr}`
        : null;
      if (nextSig !== win.loadedChainSig) {
        win.loadedChainBlock = renderActiveChainBlock(pulse.activeChain);
        win.loadedChainSig = nextSig;
      }
    } else if (pulse.chainAction === 'held') {
      // 话题维持期间绝不改动 loadedChainBlock，亦不重复投递！
      win.suppressedCount += 1;
    } else if (pulse.chainAction === 'unloaded') {
      win.loadedChainBlock = '';
      win.loadedChainSig = null;
      win.lastDeliveredSig = null;
    }

    let delivery = {
      attempted: false,
      delivered: false,
      skipped: true,
      reason: pulse.chainAction === 'held' ? 'chain-held-no-reinject' : pulse.chainAction,
      host: effHost,
      workspace: effWorkspace || null,
      stageVersion: pulse.stageVersion,
      chainAction: pulse.chainAction,
    };

    if (pulse.shouldDeliver === true && pulse.activeChain) {
      const sig = `${pulse.activeChain.chainId}:v${pulse.stageVersion}:${pulse.activeChain.primaryPtr}`;

      if (!forceDeliver && win.lastDeliveredSig === sig) {
        win.suppressedCount += 1;
        delivery = {
          attempted: false,
          delivered: false,
          skipped: true,
          reason: 'duplicate-stage-version',
          host: effHost,
          workspace: effWorkspace || null,
          stageVersion: pulse.stageVersion,
          chainAction: pulse.chainAction,
        };
      } else if (
        !forceDeliver
        && !milestone
        && pulse.chainAction === 'updated'
        && win.lastDeliveredAtMs != null
        && (ts - win.lastDeliveredAtMs) < deliveryDebounceMs
      ) {
        win.suppressedCount += 1;
        delivery = {
          attempted: false,
          delivered: false,
          skipped: true,
          reason: 'debounced',
          host: effHost,
          workspace: effWorkspace || null,
          stageVersion: pulse.stageVersion,
          chainAction: pulse.chainAction,
        };
      } else if (effHost === 'native') {
        // Native 会话：若显式 deliver=true 且绑定了 sessionRouter 则写入/注入真实会话；否则通过逐字节稳定槽位交付给 AgentLoop
        if (deliver === true && sessionRouter && typeof sessionRouter.deliverToHostSession === 'function') {
          const r = await sessionRouter.deliverToHostSession({
            host: 'native',
            workspace: effWorkspace || undefined,
            sessionId: win.targetSessionId || sid,
            title: `ECHO 动态推理链 v${pulse.stageVersion}`,
            message: win.loadedChainBlock,
            from: 'agent-soul-hmm',
            kind: 'event',
            autoHeal,
            runTurn,
            metadata: {
              source: 'hmm-active-chain',
              chainId: pulse.activeChain.chainId,
              stageVersion: pulse.stageVersion,
              chainAction: pulse.chainAction,
              primaryPtr: pulse.activeChain.primaryPtr,
            },
          });
          if (r && r.ok && r.delivered) {
            win.lastDeliveredSig = sig;
            win.lastDeliveredAtMs = ts;
            win.deliveryCount += 1;
            if (r.resolvedSessionId) win.targetSessionId = r.resolvedSessionId;
          }
          delivery = {
            attempted: true,
            delivered: Boolean(r && r.ok && r.delivered),
            skipped: false,
            host: 'native',
            channel: (r && r.channel) || 'native-session',
            workspace: (r && r.workspace) || effWorkspace || null,
            originalSessionId: (r && r.originalSessionId) || sid,
            resolvedSessionId: (r && r.resolvedSessionId) || sid,
            healed: Boolean(r && r.healed),
            healAction: (r && r.healAction) || null,
            stageVersion: pulse.stageVersion,
            chainAction: pulse.chainAction,
            chainId: pulse.activeChain.chainId,
            primaryPtr: pulse.activeChain.primaryPtr,
            ...(r && !r.ok ? { code: r.code || 'DELIVER_FAILED', error: r.error } : {}),
          };
          appendWindowHistory(win, delivery, ts);
        } else {
          win.lastDeliveredSig = sig;
          win.lastDeliveredAtMs = ts;
          win.deliveryCount += 1;
          delivery = {
            attempted: true,
            delivered: true,
            skipped: false,
            host: 'native',
            channel: 'native-stable-slot',
            workspace: effWorkspace || null,
            resolvedSessionId: sid,
            healed: false,
            stageVersion: pulse.stageVersion,
            chainAction: pulse.chainAction,
            chainId: pulse.activeChain.chainId,
            primaryPtr: pulse.activeChain.primaryPtr,
          };
          appendWindowHistory(win, delivery, ts);
        }
      } else {
        // 外部宿主（dsh / antigravity 等）：显式 deliver=true 或开启 config.hmm.autoDeliverToHosts 时走 sessionRouter 真实投递
        const wantExternalDeliver = deliver === true || (deliver !== false && autoDeliverDefault && autoDeliverHosts.has(effHost));
        if (!wantExternalDeliver) {
          delivery = {
            attempted: false,
            delivered: false,
            skipped: true,
            reason: 'auto-deliver-disabled',
            host: effHost,
            workspace: effWorkspace || null,
            stageVersion: pulse.stageVersion,
            chainAction: pulse.chainAction,
          };
        } else if (!sessionRouter || typeof sessionRouter.deliverToHostSession !== 'function') {
          delivery = {
            attempted: false,
            delivered: false,
            skipped: true,
            reason: 'session-router-unavailable',
            host: effHost,
            workspace: effWorkspace || null,
            stageVersion: pulse.stageVersion,
            chainAction: pulse.chainAction,
          };
        } else {
          const r = await sessionRouter.deliverToHostSession({
            host: effHost,
            workspace: effWorkspace || undefined,
            projectId: effProjectId || undefined,
            workspaceId: workspaceId || undefined,
            sessionId: win.targetSessionId || sid,
            title: `ECHO 动态推理链 v${pulse.stageVersion}`,
            message: win.loadedChainBlock,
            from: 'agent-soul-hmm',
            kind: 'event',
            autoHeal,
            metadata: {
              source: 'hmm-active-chain',
              chainId: pulse.activeChain.chainId,
              stageVersion: pulse.stageVersion,
              chainAction: pulse.chainAction,
              primaryPtr: pulse.activeChain.primaryPtr,
            },
          });
          if (r && r.ok && r.delivered) {
            win.lastDeliveredSig = sig;
            win.lastDeliveredAtMs = ts;
            win.deliveryCount += 1;
            if (r.resolvedSessionId) win.targetSessionId = r.resolvedSessionId;
          }
          delivery = {
            attempted: true,
            delivered: Boolean(r && r.ok && r.delivered),
            skipped: false,
            host: effHost,
            channel: (r && r.channel) || null,
            workspace: (r && r.workspace) || effWorkspace || null,
            originalSessionId: (r && r.originalSessionId) || win.targetSessionId || sid,
            resolvedSessionId: (r && r.resolvedSessionId) || null,
            healed: Boolean(r && r.healed),
            healAction: (r && r.healAction) || null,
            queuedToInbox: Boolean(r && r.queuedToInbox),
            stageVersion: pulse.stageVersion,
            chainAction: pulse.chainAction,
            chainId: pulse.activeChain.chainId,
            primaryPtr: pulse.activeChain.primaryPtr,
            ...(r && !r.ok ? { code: r.code || 'DELIVER_FAILED', stage: r.stage || null, error: r.error } : {}),
          };
          appendWindowHistory(win, delivery, ts);
        }
      }

      if (bus && typeof bus.emit === 'function') {
        try {
          bus.emit('echo:proactive-push', {
            sessionId: sid,
            host: effHost,
            chainAction: pulse.chainAction,
            stageVersion: pulse.stageVersion,
            pushed: pulse.pushed,
            activeChain: pulse.activeChain,
            topicShifted: pulse.topicShifted,
            delivery,
          }).catch(() => {});
        } catch (e) {
          log('[hmm-dispatcher] bus.emit 失败: ' + String((e && e.message) || e));
        }
      }
    }

    return {
      ...pulse,
      delivery,
      loadedChainBlock: win.loadedChainBlock || null,
    };
  }

  /**
   * 供 Native AgentLoop 读取的逐字节稳定推理链块（话题维持期间 0 变化，卸载后返回空串）。
   */
  function getLoadedChainBlock(sessionId) {
    const sid = String(sessionId == null ? '' : sessionId).trim() || 'default';
    const win = windows.get(sid);
    if (win) return win.loadedChainBlock || '';
    const active = typeof tracker.getActiveChain === 'function' ? tracker.getActiveChain(sid) : null;
    return active ? renderActiveChainBlock(active) : '';
  }

  function getWindowState(sessionId, ts = nowMs()) {
    const sid = String(sessionId == null ? '' : sessionId).trim() || 'default';
    const base = tracker.getSessionState(sid, ts);
    const win = windows.get(sid) || null;
    const history = (win && win.deliveryHistory.length)
      ? win.deliveryHistory.slice(-maxHistory)
      : (Array.isArray(base.deliveryHistory) ? base.deliveryHistory : []);
    return {
      ...base,
      host: (win && win.host) || base.host || null,
      workspace: (win && win.workspace) || base.workspace || null,
      targetSessionId: win ? win.targetSessionId : sid,
      hasLoadedBlock: Boolean(win && win.loadedChainBlock),
      deliveryCount: win ? win.deliveryCount : history.length,
      suppressedCount: win ? win.suppressedCount : 0,
      deliveryHistory: history,
    };
  }

  function listWindows(ts = nowMs()) {
    syncFromControlHub(ts);
    const listed = tracker.listSessions();
    const seen = new Set();
    const merged = [];

    for (const item of listed.sessions || []) {
      seen.add(item.sessionId);
      const win = windows.get(item.sessionId) || null;
      merged.push({
        ...item,
        host: (win && win.host) || item.host || null,
        workspace: (win && win.workspace) || item.workspace || null,
        targetSessionId: win ? win.targetSessionId : item.sessionId,
        hasLoadedBlock: Boolean(win && win.loadedChainBlock),
        deliveryCount: win ? win.deliveryCount : (Array.isArray(item.deliveryHistory) ? item.deliveryHistory.length : 0),
        suppressedCount: win ? win.suppressedCount : 0,
        deliveryHistory: win ? win.deliveryHistory.slice(-5) : (item.deliveryHistory || []),
      });
    }

    for (const win of windows.values()) {
      if (seen.has(win.sessionId)) continue;
      merged.push({
        sessionId: win.sessionId,
        host: win.host,
        workspace: win.workspace || null,
        targetSessionId: win.targetSessionId,
        turn: 0,
        topicEpoch: 0,
        topicShifts: 0,
        totalPushes: 0,
        totalAcks: 0,
        totalReclaimedNodes: 0,
        windowState: 'observing',
        stageVersion: 0,
        activeChain: null,
        activeNodeCount: 0,
        activeTopicTerms: [],
        lastPushedPtr: null,
        hasLoadedBlock: Boolean(win.loadedChainBlock),
        deliveryCount: win.deliveryCount,
        suppressedCount: win.suppressedCount,
        deliveryHistory: win.deliveryHistory.slice(-5),
        lastActiveAt: new Date(win.lastSeenAt).toISOString(),
      });
    }

    return {
      ok: true,
      count: merged.length,
      maxSessions: listed.maxSessions,
      autoDeliverToHosts: autoDeliverDefault,
      sessions: merged,
    };
  }

  function resetWindow(sessionId) {
    if (sessionId === '*') {
      windows.clear();
      return tracker.resetSession('*');
    }
    const sid = String(sessionId == null ? '' : sessionId).trim() || 'default';
    windows.delete(sid);
    return tracker.resetSession(sid);
  }

  return {
    observeAndDeliver,
    touchHostSession,
    syncFromControlHub,
    getLoadedChainBlock,
    getWindowState,
    listWindows,
    resetWindow,
    renderActiveChainBlock,
    tracker,
  };
}
