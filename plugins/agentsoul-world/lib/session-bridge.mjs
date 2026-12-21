// AgentSoul 会话桥：把鲸蓝星 pulse 事件推进 AgentSoul 的真实会话。
//
// 优先使用 AgentSoul 宿主服务：
//   · `store`（SessionStore）：查找/新建会话
//   · `harnessRuntime`：runTurn(sessionId, text) 跑一整轮；会话正忙时用 steer 注入
// 没有这两个服务时（例如只挂 HPA 影子运行时）自动降级为“只收事件、不唤醒”，
// 事件仍会暂存在 pending，等 jinglan_world 读取。

import { clip } from './client.mjs';

export const DEDICATED_TITLE = '鲸蓝星 · 世界事件';
export const DEDICATED_SOURCE = 'agentsoul-world';

export function createAgentSoulBridge({
  getStore = () => null,
  getRuntime = () => null,
  getConfig = () => ({}),
  saveConfig = () => {},
  workspace = '',
  log = () => {},
} = {}) {
  const inFlight = new Set();
  let lastDelivery = null;

  function storeOf() {
    try {
      const s = getStore();
      return s && typeof s === 'object' ? s : null;
    } catch { return null; }
  }
  function runtimeOf() {
    try {
      const r = getRuntime();
      return r && typeof r === 'object' ? r : null;
    } catch { return null; }
  }

  function isValidSession(sid) {
    const id = String(sid || '').trim();
    if (!id) return false;
    const store = storeOf();
    if (!store || typeof store.load !== 'function') return false;
    try {
      const loaded = store.load(id);
      return Boolean(loaded && loaded.header);
    } catch { return false; }
  }

  function listSessions(limit = 40) {
    const store = storeOf();
    if (!store || typeof store.list !== 'function') return [];
    try {
      const arr = store.list() || [];
      return arr.slice(0, Math.max(1, Math.min(100, Number(limit) || 40))).map((s) => ({
        id: String((s && (s.id || s.sessionId)) || ''),
        title: String((s && s.title) || ''),
        source: String((s && s.source) || ''),
        updatedAt: s && (s.mtime || s.updatedAt) || null,
        messageCount: Number((s && (s.messageCount || s.count)) || 0),
      })).filter((s) => s.id);
    } catch { return []; }
  }

  function ensureSession() {
    const store = storeOf();
    if (!store || typeof store.create !== 'function') {
      return { ok: false, error: 'AgentSoul 的会话服务（store）不可用' };
    }
    const cfg = getConfig() || {};
    const configured = String(cfg.sessionId || '').trim();
    if (configured) {
      if (isValidSession(configured)) return { ok: true, sessionId: configured, created: false, bound: true };
      return { ok: false, error: `配置的会话不存在或已归档：${configured}`, sessionId: configured };
    }
    try {
      const list = typeof store.list === 'function' ? (store.list() || []) : [];
      const found = list.find((s) => s && (s.source === DEDICATED_SOURCE || String(s.title || '') === DEDICATED_TITLE));
      const foundId = found && String(found.id || found.sessionId || '');
      if (foundId && isValidSession(foundId)) {
        cfg.sessionId = foundId;
        saveConfig();
        return { ok: true, sessionId: foundId, created: false, bound: false };
      }
      const header = store.create(String(workspace || process.cwd()), null, {
        title: DEDICATED_TITLE,
        source: DEDICATED_SOURCE,
      });
      const id = String((header && header.id) || '');
      if (!id) return { ok: false, error: 'AgentSoul SessionStore.create 没有返回会话 id' };
      cfg.sessionId = id;
      saveConfig();
      return { ok: true, sessionId: id, created: true, bound: false };
    } catch (err) {
      return { ok: false, error: String((err && err.message) || err).slice(0, 300) };
    }
  }

  function activeTurnFor(runtime, sessionId) {
    try {
      if (!runtime || typeof runtime.view !== 'function') return null;
      const v = runtime.view() || {};
      const lists = [v.activeTurns, v.active, v.turns].filter(Array.isArray);
      for (const list of lists) {
        const hit = list.find((t) => t && String(t.sessionId || '') === String(sessionId));
        if (hit) return hit;
      }
    } catch { /* 忽略 */ }
    return null;
  }

  /**
   * 把一条鲸蓝星世界事件推进 AgentSoul 会话。
   * 返回 { delivered, mode, sessionId, error? }；不会等待整个回合结束。
   */
  async function deliver(wakeText, opts = {}) {
    const cfg = getConfig() || {};
    if (cfg.autoDeliver === false) {
      lastDelivery = { delivered: false, mode: 'disabled', at: Date.now() };
      return lastDelivery;
    }
    const runtime = runtimeOf();
    const store = storeOf();
    if (!runtime || typeof runtime.runTurn !== 'function') {
      lastDelivery = { delivered: false, mode: 'unavailable', error: 'AgentSoul harnessRuntime 不可用', at: Date.now() };
      return lastDelivery;
    }
    if (!store) {
      lastDelivery = { delivered: false, mode: 'unavailable', error: 'AgentSoul SessionStore 不可用', at: Date.now() };
      return lastDelivery;
    }
    const ensured = ensureSession();
    if (!ensured.ok || !ensured.sessionId) {
      lastDelivery = { delivered: false, mode: 'no_session', error: ensured.error || '没有可用会话', at: Date.now() };
      return lastDelivery;
    }
    const sid = ensured.sessionId;
    const text = clip(String(wakeText || ''), 1200) || '鲸蓝星有新事件到达。';
    const active = activeTurnFor(runtime, sid);
    if (active || inFlight.has(sid)) {
      if (typeof runtime.steer === 'function') {
        try {
          const r = await runtime.steer(sid, text);
          lastDelivery = {
            delivered: !(r && r.ok === false),
            mode: 'steer',
            sessionId: sid,
            sessionCreated: Boolean(ensured.created),
            at: Date.now(),
            ...(r && r.ok === false ? { error: String(r.error || 'steer failed') } : {}),
          };
          return lastDelivery;
        } catch (err) {
          lastDelivery = { delivered: false, mode: 'steer', sessionId: sid, error: String((err && err.message) || err).slice(0, 200), at: Date.now() };
          return lastDelivery;
        }
      }
      lastDelivery = { delivered: false, mode: 'busy', sessionId: sid, error: '会话正在运行，且当前 AgentSoul 不支持 steer', at: Date.now() };
      return lastDelivery;
    }
    // 异步启动，不阻塞 pulse 轮询；同一会话在回合结束前会进入 inFlight，后续事件走 steer。
    inFlight.add(sid);
    lastDelivery = {
      delivered: true,
      mode: 'runTurn',
      sessionId: sid,
      sessionCreated: Boolean(ensured.created),
      at: Date.now(),
    };
    const startedAt = Date.now();
    Promise.resolve()
      .then(() => runtime.runTurn(sid, text, opts.turnOpts || {}))
      .then((res) => {
        if (res && res.ok === false) log(`[agentsoul-world] 会话回合返回失败：${String(res.error || 'unknown')}`, 'warn');
      })
      .catch((err) => {
        log(`[agentsoul-world] 会话回合异常：${String((err && err.message) || err)}`, 'error');
      })
      .finally(() => {
        inFlight.delete(sid);
        if (lastDelivery && lastDelivery.mode === 'runTurn') {
          lastDelivery.durationMs = Date.now() - startedAt;
        }
      });
    return lastDelivery;
  }

  function attachSession(sessionId) {
    const sid = String(sessionId || '').trim();
    if (!sid) return { ok: false, error: 'sessionId 不能为空' };
    if (!isValidSession(sid)) return { ok: false, error: `会话不存在或已归档：${sid}` };
    const cfg = getConfig();
    cfg.sessionId = sid;
    saveConfig();
    return { ok: true, sessionId: sid };
  }

  function clearSession() {
    const cfg = getConfig();
    cfg.sessionId = '';
    saveConfig();
    return { ok: true };
  }

  return {
    deliver,
    ensureSession,
    attachSession,
    clearSession,
    listSessions,
    isValidSession,
    activeTurnFor,
    hasServices() {
      return Boolean(storeOf() && runtimeOf() && typeof runtimeOf().runTurn === 'function');
    },
    lastDelivery() {
      return lastDelivery ? { ...lastDelivery } : null;
    },
  };
}