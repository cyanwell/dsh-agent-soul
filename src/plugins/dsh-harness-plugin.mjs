// 把 DSH 倒反过来当「外置插件」用 —— AgentSoul 反转架构适配器
//
// ★ 核心反转理念：
//   在 AgentSoul v4 的插件体系里，DSH 只是众多可热插拔外部执行能力插件之一：
//     · DSH 在线时：通过 Bridge 控制通道按需调用 DSH 的会话、派发、上下文只读探查，并可选只读探测 DSH MCP Hub；
//     · DSH 离线时：插件平滑进入 standby 模式，绝不报错、绝不阻塞，AgentSoul 原生 Harness 照常独立运行；
//     · 卸载/禁用插件时：通过 disposer 将注册的 4 个工具、HTTP 路由、控制通道监听与只读 MCP 挂接 100% 干净回收。
//
// ★ 安全红线：
//   · dsh_context_inspect 严格只读（绝不自动执行 purge、绝不改写任何 DSH 源码或配置文件）；
//   · dsh_dispatch 遵循回执核对与超时保护，且消息正文绝不进入日志或观测回执。

import { redactHome } from '../util/redact-home.mjs';

export const DSH_PLUGIN_ID = 'dsh-external-harness';
export const STANDBY_HINT = 'DSH 未在线，AgentSoul 原生 Harness 已自动独立运行';

const LOOPBACK_ORIGIN_RE = /^http:\/\/(?:127\.0\.0\.1|localhost):\d{1,5}$/i;
const DEFAULT_DISPATCH_TIMEOUT_MS = 8000;
const MAX_DISPATCH_TIMEOUT_MS = 60000;
const DEFAULT_PROBE_TIMEOUT_MS = 2000;
const DSH_READONLY_MCP_ID = 'dsh-readonly';

function normalizeLoopbackOrigin(raw) {
  const s = String(raw || '').trim().replace(/\/+$/, '');
  if (!s) return null;
  if (!LOOPBACK_ORIGIN_RE.test(s)) return null;
  return s;
}

function isDshHostName(name) {
  return String(name || '').trim().toLowerCase() === 'dsh';
}

function findDshPeers(control) {
  if (!control) return [];
  if (typeof control.snapshot === 'function') {
    let snap = [];
    try { snap = control.snapshot() || []; } catch { snap = []; }
    return snap.filter((h) => h && isDshHostName(h.host));
  }
  if (control.hosts && typeof control.hosts.values === 'function') {
    const out = [];
    for (const h of control.hosts.values()) {
      if (!h || !isDshHostName(h.host)) continue;
      if (h.conn && h.conn.open === false) continue;
      out.push({
        id: h.id,
        host: h.host,
        caps: h.caps ? [...h.caps] : [],
        capabilities: h.capabilities ? { ...h.capabilities } : null,
        meta: h.meta || null,
        stubs: Array.isArray(h.meta && h.meta.stubs) ? h.meta.stubs.slice() : [],
        transport: h.transport || 'ws',
        calls: Number(h.calls) || 0,
        failures: Number(h.failures) || 0,
        pushes: Number(h.pushes) || 0,
        lastError: h.lastError || null,
        lastErrorAt: h.lastErrorAt || null,
        connectedAt: h.at ? new Date(h.at).toISOString() : null,
        state: h.state || null,
      });
    }
    return out;
  }
  return [];
}

function pickBestDshPeer(control) {
  const peers = findDshPeers(control);
  if (!peers.length) return null;
  // 优先选择最新连接且有最新 state 的 DSH 节点
  peers.sort((a, b) => {
    const ta = (a.state && Number(a.state.atMs)) || Date.parse(a.connectedAt || '') || 0;
    const tb = (b.state && Number(b.state.atMs)) || Date.parse(b.connectedAt || '') || 0;
    return tb - ta;
  });
  return peers[0];
}

function peerSupportsCap(control, peer, cap, action = '') {
  if (!peer) return false;
  if (control && typeof control.supports === 'function') {
    const verdict = control.supports(peer.id, cap, action);
    if (verdict === false) return false;
  }
  const caps = Array.isArray(peer.caps) ? peer.caps : [];
  if (!caps.includes(cap)) return false;
  const stubs = Array.isArray(peer.stubs)
    ? peer.stubs
    : (peer.meta && Array.isArray(peer.meta.stubs) ? peer.meta.stubs : []);
  if (stubs.includes(cap)) return false;
  return true;
}

function buildContextSummary(state) {
  if (!state || typeof state !== 'object') {
    return {
      available: false,
      contextTokens: null,
      contextWindow: null,
      usageRatio: null,
      pressure: 'unknown',
      sessionId: null,
      sessionTitle: null,
      isSub: null,
      watermarkSource: null,
      turn: null,
      step: null,
      at: null,
    };
  }
  const tokens = Number.isFinite(Number(state.contextTokens)) ? Number(state.contextTokens) : null;
  const win = Number.isFinite(Number(state.contextWindow)) && Number(state.contextWindow) > 0
    ? Number(state.contextWindow)
    : null;
  const ratio = (tokens !== null && win !== null) ? Math.round((tokens / win) * 10000) / 10000 : null;
  let pressure = 'unknown';
  if (ratio !== null) {
    if (ratio >= 0.85) pressure = 'critical';
    else if (ratio >= 0.7) pressure = 'high';
    else if (ratio >= 0.45) pressure = 'medium';
    else pressure = 'low';
  }
  return {
    available: true,
    contextTokens: tokens,
    contextWindow: win,
    usageRatio: ratio,
    pressure,
    sessionId: state.sessionId ?? null,
    sessionTitle: state.sessionTitle ?? null,
    isSub: typeof state.isSub === 'boolean' ? state.isSub : null,
    watermarkSource: state.watermarkSource ?? null,
    turn: state.turn ?? null,
    step: state.step ?? null,
    stateVia: state.stateVia ?? null,
    at: state.at || (state.atMs ? new Date(state.atMs).toISOString() : null),
  };
}

function adviceForContext(ctxSummary, candidateCount) {
  const tips = [];
  if (ctxSummary.pressure === 'critical') {
    tips.push('上下文占用已达临界水位（>=85%），建议人工审批后执行定向换气或摘要折叠。');
  } else if (ctxSummary.pressure === 'high') {
    tips.push('上下文占用偏高（>=70%），建议关注重复注入块与超长工具结果，必要时人工触发清理。');
  } else if (ctxSummary.pressure === 'medium') {
    tips.push('上下文水位处于中等区间，目前健康，暂无需干预。');
  } else if (ctxSummary.pressure === 'low') {
    tips.push('上下文水位健康宽松。');
  } else {
    tips.push('当前未收到 DSH 水位 telemetry，无法精确评估上下文压力。');
  }
  if (candidateCount > 0) {
    tips.push('发现 ' + candidateCount + ' 条可清理工具结果候选（仅只读展示，需人工确认后方可操作）。');
  }
  tips.push('只读红线：本工具仅提供只读探查与建议，不会无人值守修改 DSH 会话或源码。');
  return tips;
}

/**
 * 创建符合 PluginHost 规范的「DSH 外置执行插件」。
 *
 * @param {object} [opts]
 * @param {object} [opts.control]   ControlHub 实例
 * @param {object} [opts.config]    配置对象（可选读 config.integrations.dshBaseUrl / autoAttachDshMcp）
 * @param {object} [opts.mcpHub]    McpClientHub 实例（可选，仅在可达且允许时做只读对接）
 * @param {Function} [opts.log]     日志函数
 * @param {Function} [opts.fetchImpl] 自定义 fetch（测试用）
 */
export function createDshHarnessPlugin({
  control = null,
  config = null,
  mcpHub = null,
  log = () => {},
  fetchImpl = null,
} = {}) {
  let logger = typeof log === 'function' ? log : () => {};
  const doFetch = typeof fetchImpl === 'function' ? fetchImpl : globalThis.fetch;

  let active = false;
  let mode = 'standby'; // 'connected' | 'standby'
  let lastOnlineAt = null;
  let lastOfflineAt = null;
  let lastReceipt = null;
  let mcpProbe = null;
  let attachedMcpServer = false;
  const disposers = [];

  function resolveDshOrigin(peer) {
    if (peer && peer.meta && typeof peer.meta.dshBaseUrl === 'string') {
      const fromPeer = normalizeLoopbackOrigin(peer.meta.dshBaseUrl);
      if (fromPeer) return fromPeer;
    }
    if (control && typeof control.hostOrigin === 'function') {
      try {
        const fromHub = normalizeLoopbackOrigin(control.hostOrigin());
        if (fromHub) return fromHub;
      } catch { /* ignore */ }
    }
    const fromCfg = config && config.integrations && config.integrations.dshBaseUrl;
    return normalizeLoopbackOrigin(fromCfg);
  }

  function refreshConnectionState() {
    const peer = pickBestDshPeer(control);
    const nowIso = new Date().toISOString();
    if (peer) {
      if (mode !== 'connected') {
        lastOnlineAt = nowIso;
        logger('[plugin:dsh] 检测到 DSH 外置节点上线: ' + peer.id);
      }
      mode = 'connected';
    } else {
      if (mode === 'connected') {
        lastOfflineAt = nowIso;
        logger('[plugin:dsh] DSH 外置节点已离线，平滑切换为 standby（AgentSoul 原生 Harness 独立运行）');
      }
      mode = 'standby';
    }
    return peer;
  }

  async function detachReadonlyMcpIfAttached() {
    if (!attachedMcpServer || !mcpHub || typeof mcpHub.removeServer !== 'function') return;
    attachedMcpServer = false;
    try { await mcpHub.removeServer(DSH_READONLY_MCP_ID); } catch { /* ignore */ }
  }

  /**
   * 纯只读探测 DSH MCP Hub 服务清单（仅限本机回环 GET，绝不写盘、绝不报错崩主流程）。
   */
  async function probeDshMcpReadonly(peer) {
    const origin = resolveDshOrigin(peer);
    if (!origin) {
      mcpProbe = {
        probedAt: new Date().toISOString(),
        origin: null,
        reachable: false,
        readonly: true,
        reason: '未配置本机回环 dshBaseUrl 且 DSH 未上报 hostOrigin',
        servers: [],
      };
      return mcpProbe;
    }
    if (typeof doFetch !== 'function') {
      mcpProbe = {
        probedAt: new Date().toISOString(),
        origin,
        reachable: false,
        readonly: true,
        reason: '运行环境缺少 fetch',
        servers: [],
      };
      return mcpProbe;
    }

    const candidates = [origin + '/api/mcp/servers', origin + '/mcp'];
    for (const endpoint of candidates) {
      const ac = new AbortController();
      const timer = setTimeout(() => ac.abort(), DEFAULT_PROBE_TIMEOUT_MS);
      if (timer.unref) timer.unref();
      try {
        const resp = await doFetch(endpoint, {
          method: 'GET',
          headers: { Accept: 'application/json' },
          signal: ac.signal,
        });
        clearTimeout(timer);
        if (!resp || !resp.ok) continue;
        const json = await resp.json().catch(() => null);
        if (!json || typeof json !== 'object') continue;

        const discoveredServers = Array.isArray(json.servers)
          ? json.servers.map((s) => (typeof s === 'string' ? s : String((s && (s.id || s.name)) || ''))).filter(Boolean)
          : (Array.isArray(json.tools) ? json.tools.map(String) : []);

        mcpProbe = {
          probedAt: new Date().toISOString(),
          origin,
          endpoint,
          reachable: true,
          readonly: true,
          serverName: json.server || json.name || 'dsh-mcp-hub',
          version: json.version || null,
          servers: discoveredServers,
        };

        // 仅当显式启用 autoAttachDshMcp 且探测到标准 /mcp 端点时，可选只读挂接到 McpClientHub
        const autoAttach = Boolean(config && config.integrations && config.integrations.autoAttachDshMcp === true);
        if (autoAttach && endpoint.endsWith('/mcp') && mcpHub && typeof mcpHub.addServer === 'function' && !attachedMcpServer) {
          try {
            mcpHub.addServer({
              id: DSH_READONLY_MCP_ID,
              name: 'DSH MCP Hub (Readonly)',
              transport: 'http',
              url: endpoint,
              timeoutMs: 8000,
            });
            const connRes = await mcpHub.connect(DSH_READONLY_MCP_ID);
            if (connRes && connRes.ok) {
              attachedMcpServer = true;
              mcpProbe.attachedToHub = true;
              mcpProbe.attachedToolCount = connRes.toolCount || 0;
            }
          } catch {
            // 探测挂接失败绝不影响主流程
          }
        }
        return mcpProbe;
      } catch {
        clearTimeout(timer);
      }
    }

    mcpProbe = {
      probedAt: new Date().toISOString(),
      origin,
      reachable: false,
      readonly: true,
      reason: 'DSH MCP 端点不可达或未开启',
      servers: [],
    };
    return mcpProbe;
  }

  function recordReceipt(action, summary) {
    lastReceipt = {
      action,
      at: new Date().toISOString(),
      ...summary,
    };
    return lastReceipt;
  }

  function buildStatusView() {
    const peer = refreshConnectionState();
    const origin = resolveDshOrigin(peer);
    if (!peer) {
      return {
        ok: true,
        pluginId: DSH_PLUGIN_ID,
        active,
        online: false,
        standby: true,
        mode: 'standby',
        hint: STANDBY_HINT,
        host: 'dsh',
        origin,
        lastOnlineAt,
        lastOfflineAt,
        mcpProbe,
        lastReceipt,
      };
    }

    const meta = (peer.meta && typeof peer.meta === 'object') ? peer.meta : {};
    const ctxSummary = buildContextSummary(peer.state);
    return {
      ok: true,
      pluginId: DSH_PLUGIN_ID,
      active,
      online: true,
      standby: false,
      mode: 'connected',
      hostId: peer.id,
      host: peer.host,
      version: meta.version ?? null,
      pid: meta.pid ?? null,
      plugin: meta.plugin ?? null,
      transport: peer.transport || 'ws',
      connectedAt: peer.connectedAt || null,
      caps: Array.isArray(peer.caps) ? peer.caps.slice() : [],
      capabilities: peer.capabilities ? { ...peer.capabilities } : null,
      stubs: Array.isArray(peer.stubs) ? peer.stubs.slice() : [],
      context: ctxSummary,
      stats: {
        calls: Number(peer.calls) || 0,
        failures: Number(peer.failures) || 0,
        pushes: Number(peer.pushes) || 0,
        lastError: peer.lastError || null,
        lastErrorAt: peer.lastErrorAt || null,
      },
      origin,
      mcpProbe,
      lastOnlineAt,
      lastOfflineAt,
      lastReceipt,
    };
  }

  async function execWithDeadline(hostId, cap, action, args, timeoutMs) {
    const tms = Math.max(500, Math.min(Number(timeoutMs) || DEFAULT_DISPATCH_TIMEOUT_MS, MAX_DISPATCH_TIMEOUT_MS));
    let timer = null;
    const hardTimeout = new Promise((_, reject) => {
      timer = setTimeout(() => {
        const e = new Error(cap + '/' + action + ' 超时（' + tms + 'ms）');
        e.code = 'TIMEOUT';
        reject(e);
      }, tms + 200);
      if (timer.unref) timer.unref();
    });
    try {
      return await Promise.race([control.exec(hostId, cap, action, args, tms), hardTimeout]);
    } finally {
      if (timer) clearTimeout(timer);
    }
  }

  // ── 4 个「把 DSH 当插件调用」的工具实现 ─────────────────────────────────────

  async function handleDshStatus(args = {}) {
    const peer = refreshConnectionState();
    if (args && args.probeMcp === true) {
      await probeDshMcpReadonly(peer);
    }
    return buildStatusView();
  }

  async function handleDshSessions(args = {}) {
    const peer = refreshConnectionState();
    if (!peer) {
      recordReceipt('dsh_sessions', { ok: false, standby: true });
      return {
        ok: false,
        standby: true,
        online: false,
        hint: STANDBY_HINT,
        sessions: [],
      };
    }

    if (!peerSupportsCap(control, peer, 'sessions', 'list')) {
      recordReceipt('dsh_sessions', { ok: false, unsupported: true, hostId: peer.id });
      return {
        ok: false,
        standby: false,
        online: true,
        unsupported: true,
        hostId: peer.id,
        hint: 'DSH 已在线，但未声明可用的 sessions 只读能力',
        sessions: [],
      };
    }

    const limit = Math.max(1, Math.min(Number(args && args.limit) || 30, 200));
    const activeMinutes = Number.isFinite(Number(args && args.activeMinutes)) && Number(args.activeMinutes) > 0
      ? Number(args.activeMinutes)
      : undefined;
    const query = String((args && args.query) || '').trim().toLowerCase();

    const t0 = Date.now();
    try {
      const reqArgs = { limit, ...(activeMinutes ? { activeMinutes } : {}) };
      const data = await execWithDeadline(peer.id, 'sessions', 'list', reqArgs, 10000);
      const elapsedMs = Date.now() - t0;

      if (!data || data.ok === false) {
        if (data && data.unsupported === true) {
          recordReceipt('dsh_sessions', { ok: false, unsupported: true, elapsedMs, hostId: peer.id });
          return {
            ok: false,
            standby: false,
            online: true,
            unsupported: true,
            hostId: peer.id,
            hint: 'DSH 明确声明不支持 sessions/list 能力',
            sessions: [],
          };
        }
        recordReceipt('dsh_sessions', { ok: false, code: 'BAD_RECEIPT', elapsedMs, hostId: peer.id });
        return {
          ok: false,
          standby: false,
          online: true,
          hostId: peer.id,
          error: 'DSH sessions/list 返回非 ok 回执',
          sessions: [],
        };
      }

      const rawItems = Array.isArray(data.items)
        ? data.items
        : (Array.isArray(data.sessions) ? data.sessions : null);
      if (!rawItems) {
        recordReceipt('dsh_sessions', { ok: false, code: 'BAD_RECEIPT', elapsedMs, hostId: peer.id });
        return {
          ok: false,
          standby: false,
          online: true,
          hostId: peer.id,
          error: 'DSH sessions/list 回执缺少 items 数组',
          sessions: [],
        };
      }

      let sessions = rawItems.map((it) => ({
        id: String((it && (it.id || it.sessionId)) || ''),
        title: (it && it.title) ? String(it.title).slice(0, 120) : null,
        workspace: (it && it.workspace) ? redactHome(String(it.workspace)) : null,
        sizeBytes: Number.isFinite(Number(it && it.sizeBytes)) ? Number(it.sizeBytes) : null,
        mtimeMs: Number.isFinite(Number(it && it.mtimeMs)) ? Number(it.mtimeMs) : null,
        updatedAt: (it && it.mtimeMs) ? new Date(Number(it.mtimeMs)).toISOString() : ((it && it.updatedAt) || null),
      })).filter((s) => s.id);

      if (query) {
        sessions = sessions.filter((s) =>
          s.id.toLowerCase().includes(query) ||
          (s.title && s.title.toLowerCase().includes(query)) ||
          (s.workspace && s.workspace.toLowerCase().includes(query))
        );
      }

      const sliced = sessions.slice(0, limit);
      recordReceipt('dsh_sessions', { ok: true, count: sliced.length, total: rawItems.length, elapsedMs, hostId: peer.id });
      return {
        ok: true,
        online: true,
        standby: false,
        hostId: peer.id,
        host: peer.host,
        elapsedMs,
        total: rawItems.length,
        count: sliced.length,
        sessions: sliced,
      };
    } catch (err) {
      const elapsedMs = Date.now() - t0;
      const code = (err && err.code === 'TIMEOUT') ? 'TIMEOUT' : 'HOST_ERROR';
      recordReceipt('dsh_sessions', { ok: false, code, elapsedMs, hostId: peer.id });
      return {
        ok: false,
        standby: false,
        online: true,
        hostId: peer.id,
        code,
        elapsedMs,
        error: '调用 DSH sessions/list 失败（' + code + '）',
        sessions: [],
      };
    }
  }

  async function handleDshDispatch(args = {}) {
    const sessionId = typeof args.sessionId === 'string' ? args.sessionId : '';
    const text = typeof args.text === 'string' ? args.text : '';
    const dispatchMode = String(args.mode || 'followup').trim().toLowerCase();

    if (!sessionId.trim()) {
      return { ok: false, delivered: false, code: 'BAD_REQUEST', error: 'sessionId 必须是非空字符串' };
    }
    if (!text.trim()) {
      return { ok: false, delivered: false, code: 'BAD_REQUEST', error: 'text 必须是非空字符串' };
    }
    if (dispatchMode !== 'followup' && dispatchMode !== 'steer') {
      return { ok: false, delivered: false, code: 'BAD_REQUEST', error: 'mode 仅支持 followup 或 steer' };
    }

    const peer = refreshConnectionState();
    if (!peer) {
      recordReceipt('dsh_dispatch', { ok: false, delivered: false, standby: true, mode: dispatchMode, sessionId });
      return {
        ok: false,
        standby: true,
        online: false,
        delivered: false,
        mode: dispatchMode,
        sessionId,
        hint: STANDBY_HINT,
      };
    }

    if (!peerSupportsCap(control, peer, 'session', dispatchMode)) {
      recordReceipt('dsh_dispatch', { ok: false, delivered: false, unsupported: true, mode: dispatchMode, hostId: peer.id });
      return {
        ok: false,
        standby: false,
        online: true,
        delivered: false,
        unsupported: true,
        mode: dispatchMode,
        sessionId,
        hostId: peer.id,
        hint: 'DSH 已在线，但未声明可用的 session/' + dispatchMode + ' 能力',
      };
    }

    const timeoutMs = Number.isFinite(Number(args.timeoutMs)) && Number(args.timeoutMs) > 0
      ? Math.min(Number(args.timeoutMs), MAX_DISPATCH_TIMEOUT_MS)
      : DEFAULT_DISPATCH_TIMEOUT_MS;
    const payload = { sessionId, text };
    if (dispatchMode === 'followup' && args.meta && typeof args.meta === 'object') {
      payload.meta = args.meta;
    }

    const t0 = Date.now();
    try {
      const data = await execWithDeadline(peer.id, 'session', dispatchMode, payload, timeoutMs);
      const elapsedMs = Date.now() - t0;

      if (!data || typeof data !== 'object') {
        recordReceipt('dsh_dispatch', { ok: false, delivered: false, code: 'BAD_RECEIPT', mode: dispatchMode, elapsedMs, hostId: peer.id });
        return {
          ok: false, delivered: false, online: true, standby: false,
          mode: dispatchMode, sessionId, hostId: peer.id, code: 'BAD_RECEIPT', elapsedMs,
          error: 'DSH 回执不是有效对象',
        };
      }
      if (data.unsupported === true || data.reason === 'capability_unsupported') {
        recordReceipt('dsh_dispatch', { ok: false, delivered: false, unsupported: true, mode: dispatchMode, elapsedMs, hostId: peer.id });
        return {
          ok: false, delivered: false, online: true, standby: false, unsupported: true,
          mode: dispatchMode, sessionId, hostId: peer.id, code: 'UNSUPPORTED', elapsedMs,
          hint: 'DSH 明确声明不支持 session/' + dispatchMode,
        };
      }
      if (data.ok === false || data.delivered !== true) {
        const code = String(data.code || 'NOT_DELIVERED').toUpperCase();
        recordReceipt('dsh_dispatch', { ok: false, delivered: false, code, mode: dispatchMode, elapsedMs, hostId: peer.id });
        return {
          ok: false, delivered: false, online: true, standby: false,
          mode: dispatchMode, sessionId, hostId: peer.id, code, elapsedMs,
          error: 'DSH 未确认投递成功（' + code + '）',
        };
      }

      // 逐字核对回执 sessionId（followup 必须自报，steer 若自报则必须一致）
      const ackSid = typeof data.sessionId === 'string' ? data.sessionId : '';
      if (dispatchMode === 'followup' && !ackSid) {
        recordReceipt('dsh_dispatch', { ok: false, delivered: false, code: 'BAD_RECEIPT', mode: dispatchMode, elapsedMs, hostId: peer.id });
        return {
          ok: false, delivered: false, online: true, standby: false,
          mode: dispatchMode, sessionId, hostId: peer.id, code: 'BAD_RECEIPT', elapsedMs,
          error: 'followup 回执未自报 sessionId，无法核对投递目标',
        };
      }
      if (ackSid && ackSid !== sessionId) {
        recordReceipt('dsh_dispatch', { ok: false, delivered: false, code: 'MISMATCH', mode: dispatchMode, elapsedMs, hostId: peer.id });
        return {
          ok: false, delivered: false, online: true, standby: false,
          mode: dispatchMode, sessionId, hostId: peer.id, code: 'MISMATCH', elapsedMs,
          error: '回执 sessionId 与目标逐字不一致',
        };
      }

      // 硬纪律：绝不把 text 正文记录到日志或 lastReceipt
      recordReceipt('dsh_dispatch', {
        ok: true,
        delivered: true,
        mode: dispatchMode,
        sessionId: ackSid || sessionId,
        elapsedMs,
        hostId: peer.id,
      });
      logger('[plugin:dsh] session/' + dispatchMode + ' → ' + peer.id + ' ok ' + elapsedMs + 'ms');
      return {
        ok: true,
        online: true,
        standby: false,
        delivered: true,
        mode: dispatchMode,
        sessionId: ackSid || sessionId,
        hostId: peer.id,
        host: peer.host,
        elapsedMs,
      };
    } catch (err) {
      const elapsedMs = Date.now() - t0;
      const code = (err && err.code === 'TIMEOUT') ? 'TIMEOUT' : 'HOST_ERROR';
      recordReceipt('dsh_dispatch', { ok: false, delivered: false, code, mode: dispatchMode, elapsedMs, hostId: peer.id });
      logger('[plugin:dsh] session/' + dispatchMode + ' → ' + peer.id + ' 失败[' + code + '] ' + elapsedMs + 'ms');
      return {
        ok: false,
        online: true,
        standby: false,
        delivered: false,
        mode: dispatchMode,
        sessionId,
        hostId: peer.id,
        code,
        elapsedMs,
        error: '向 DSH 派发失败（' + code + '）',
      };
    }
  }

  async function handleDshContextInspect(args = {}) {
    const peer = refreshConnectionState();
    if (!peer) {
      recordReceipt('dsh_context_inspect', { ok: false, standby: true, readonly: true });
      return {
        ok: false,
        standby: true,
        online: false,
        readonly: true,
        requiresHumanApproval: true,
        hint: STANDBY_HINT,
      };
    }

    const ctxSummary = buildContextSummary(peer.state);
    const targetSessionId = String((args && args.sessionId) || ctxSummary.sessionId || '').trim() || null;
    const limit = Math.max(1, Math.min(Number(args && args.limit) || 20, 100));

    let candidates = [];
    let candidatesAvailable = false;
    let candidatesNote = null;

    if (targetSessionId && peerSupportsCap(control, peer, 'context', 'candidates')) {
      const t0 = Date.now();
      try {
        const res = await execWithDeadline(peer.id, 'context', 'candidates', { sessionId: targetSessionId, limit }, 10000);
        if (res && Array.isArray(res.items)) {
          candidatesAvailable = true;
          candidates = res.items.slice(0, limit).map((item) => ({
            seq: item && item.seq != null ? item.seq : null,
            tool: item && (item.tool || item.name) ? String(item.tool || item.name) : null,
            chars: Number.isFinite(Number(item && (item.chars ?? item.size))) ? Number(item.chars ?? item.size) : null,
            preview: item && item.preview ? String(item.preview).slice(0, 160) : null,
          }));
          recordReceipt('dsh_context_inspect', {
            ok: true,
            readonly: true,
            sessionId: targetSessionId,
            candidateCount: candidates.length,
            elapsedMs: Date.now() - t0,
            hostId: peer.id,
          });
        } else if (res && res.unsupported === true) {
          candidatesNote = 'DSH 明确声明不支持只读 context/candidates 探查';
        } else {
          candidatesNote = 'DSH context/candidates 回执未包含 items 数组';
        }
      } catch (err) {
        const code = (err && err.code === 'TIMEOUT') ? 'TIMEOUT' : 'HOST_ERROR';
        candidatesNote = '只读拉取 context/candidates 失败（' + code + '）';
      }
    } else if (!targetSessionId) {
      candidatesNote = '未指定 sessionId 且 DSH 未上报当前 sessionId，仅展示总体状态水位';
    } else {
      candidatesNote = 'DSH 未声明可用的 context 只读能力，仅基于 state 上报评估水位';
    }

    return {
      ok: true,
      online: true,
      standby: false,
      readonly: true,
      requiresHumanApproval: true,
      hostId: peer.id,
      host: peer.host,
      sessionId: targetSessionId,
      context: ctxSummary,
      candidatesAvailable,
      candidateCount: candidates.length,
      candidates,
      ...(candidatesNote ? { candidatesNote } : {}),
      advice: adviceForContext(ctxSummary, candidates.length),
    };
  }

  // ── PluginHost 生命周期 ──────────────────────────────────────────────────────

  function registerToolViaCtx(ctx, def) {
    if (!ctx || typeof ctx.registerTool !== 'function') {
      throw new Error('PluginContext 缺少 registerTool');
    }
    const dispose = ctx.registerTool(def);
    if (typeof dispose === 'function') disposers.push(dispose);
  }

  function registerRouteViaCtx(ctx, method, routePath, handler) {
    if (!ctx || typeof ctx.registerRoute !== 'function') return;
    const dispose = ctx.registerRoute(method, routePath, handler);
    if (typeof dispose === 'function') disposers.push(dispose);
  }

  async function activate(ctx) {
    if (active) return;
    if (ctx && typeof ctx.log === 'function') logger = ctx.log;
    active = true;

    const peer = refreshConnectionState();

    // 监听控制通道离线与能力更新事件
    if (control && typeof control.onHostClose === 'function') {
      const offClose = control.onHostClose((rec) => {
        if (rec && isDshHostName(rec.host)) {
          refreshConnectionState();
          detachReadonlyMcpIfAttached().catch(() => {});
        }
      });
      if (typeof offClose === 'function') disposers.push(offClose);
    }

    if (control && typeof control.subscribe === 'function') {
      try {
        const offPush = control.subscribe('host/state', () => {
          refreshConnectionState();
        });
        if (typeof offPush === 'function') disposers.push(offPush);
      } catch { /* ignore */ }
    }

    // 注册 4 个把 DSH 当插件调用的高级工具
    registerToolViaCtx(ctx, {
      name: 'dsh_status',
      description: '查看 DSH 外置执行插件节点在线态、版本、上下文水位、可用能力与最近回执（DSH 离线时返回 standby 状态）。',
      parameters: {
        type: 'object',
        properties: {
          probeMcp: { type: 'boolean', description: '是否同时执行一次只读 DSH MCP Hub 端点探测，默认 false' },
        },
      },
      digest: {
        kind: 'json',
        targetArgs: ['probeMcp'],
        foldPolicy: 'turn-end',
        supersedeKey: 'dsh_status',
      },
      handler: handleDshStatus,
    });

    registerToolViaCtx(ctx, {
      name: 'dsh_sessions',
      description: '只读列出/查询 DSH 侧活跃会话（走 Bridge sessions/list 能力；DSH 离线时诚实回 standby）。',
      parameters: {
        type: 'object',
        properties: {
          limit: { type: 'integer', description: '返回上限，默认 30，最大 200' },
          activeMinutes: { type: 'integer', description: '可选活跃时间窗口（分钟）' },
          query: { type: 'string', description: '按会话 id / 标题 / 工作区关键字过滤' },
        },
      },
      digest: {
        kind: 'search',
        targetArgs: ['query', 'limit'],
        foldPolicy: 'turn-end',
      },
      handler: handleDshSessions,
    });

    registerToolViaCtx(ctx, {
      name: 'dsh_dispatch',
      description: '像调用外置插件一样将任务或纠偏消息派发给指定 DSH 会话（支持 followup / steer，带完整回执核对与超时保护）。',
      parameters: {
        type: 'object',
        properties: {
          sessionId: { type: 'string', description: '目标 DSH 会话 ID' },
          text: { type: 'string', description: '要派发的任务说明或纠偏指令' },
          mode: { type: 'string', enum: ['followup', 'steer'], description: '派发模式：followup（追加跟进）或 steer（中途纠偏），默认 followup' },
          timeoutMs: { type: 'integer', description: '回执超时毫秒数，默认 8000，上限 60000' },
          meta: { type: 'object', description: '可选附带元数据（仅 followup 透传）' },
        },
        required: ['sessionId', 'text'],
      },
      digest: {
        kind: 'json',
        targetArgs: ['sessionId', 'mode'],
        foldPolicy: 'turn-end',
      },
      handler: handleDshDispatch,
    });

    registerToolViaCtx(ctx, {
      name: 'dsh_context_inspect',
      description: '只读探查 DSH 目标会话上下文压力、可清理候选与换气建议（严格只读，绝不自动 purge 或改写任何 DSH 文件）。',
      parameters: {
        type: 'object',
        properties: {
          sessionId: { type: 'string', description: '目标 DSH 会话 ID（留空时尝试使用 DSH 当前上报的会话）' },
          limit: { type: 'integer', description: '最多返回多少条只读候选，默认 20，最大 100' },
        },
      },
      digest: {
        kind: 'json',
        targetArgs: ['sessionId'],
        foldPolicy: 'turn-end',
        supersedeKey: (args) => `dsh_context_inspect:${(args && args.sessionId) || 'current'}`,
      },
      handler: handleDshContextInspect,
    });

    // 注册插件只读 HTTP 状态口（同时兼容 Node (req, res) 与纯返回数据对象两种 PluginHost 分发器）
    registerRouteViaCtx(ctx, 'GET', '/api/p/dsh/status', async (_req, res) => {
      const payload = buildStatusView();
      if (res && typeof res.writeHead === 'function' && typeof res.end === 'function') {
        const body = JSON.stringify(payload);
        res.writeHead(200, {
          'Content-Type': 'application/json; charset=utf-8',
          'Content-Length': Buffer.byteLength(body),
        });
        res.end(body);
        return true;
      }
      return payload;
    });

    // 若配置了 dshBaseUrl 或当前在线节点上报了 hostOrigin，执行一次非阻塞只读探测（绝不报错阻断 activate）
    if (resolveDshOrigin(peer)) {
      probeDshMcpReadonly(peer).catch(() => {});
    }

    logger('[plugin:dsh] DSH 外置执行插件已激活（当前状态: ' + mode + '）');
    return { ok: true, id: DSH_PLUGIN_ID, mode };
  }

  async function deactivate() {
    if (!active && !disposers.length && !attachedMcpServer) return { ok: true, id: DSH_PLUGIN_ID };
    active = false;
    mode = 'standby';

    for (const fn of disposers.splice(0).reverse()) {
      try { fn(); } catch { /* ignore */ }
    }
    await detachReadonlyMcpIfAttached();
    logger('[plugin:dsh] DSH 外置执行插件已卸载（工具/路由/监听已全部清理）');
    return { ok: true, id: DSH_PLUGIN_ID, deactivated: true };
  }

  return {
    id: DSH_PLUGIN_ID,
    name: 'DSH 外置执行插件',
    version: '1.0.0',
    description: '将 DSH 倒反为可热插拔外置执行插件：在线经 Bridge 调会话/派发/只读上下文，离线平滑进入 standby',
    category: 'harness',
    ns: 'standard',
    spc: '1.0',
    isolation: 'worker',
    enabled: true,
    capabilities: ['tool', 'route'],
    requires: [],
    optional: [],
    meta: {
      /** 供测试与主机快速读取当前插件状态快照 */
      statusView: buildStatusView,
      ui: {
        nativePanel: 'dualcore',
        webUrl: null,
        navLabel: '双核联动',
      },
    },
    activate,
    deactivate,
  };
}

export default {
  createDshHarnessPlugin,
  DSH_PLUGIN_ID,
  STANDBY_HINT,
};
