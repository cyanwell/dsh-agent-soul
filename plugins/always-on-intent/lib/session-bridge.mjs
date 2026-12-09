/**
 * Real Soul Session Interaction Bridge (v2.4).
 *
 * Default interaction exit invariant:
 * - On the FIRST proactive outreach (`OUT_AMBIENT` / `OUT_INVITE` / `forced_ambient_floor`),
 *   automatically creates a REAL persistent Soul session via `store.create(cwd, persona)`
 *   (if no valid bound session exists yet) and appends the outreach as an authentic `assistant`
 *   frame (`store.append(sessionId, 'assistant', ...)`), so the user immediately sees and replies
 *   to it in Soul's native chat window with full ECHO / DejaVu memory continuity.
 * - Supports manual session rotation (`rotateSession`) whenever the user wants a fresh session
 *   to avoid ultra-long context degradation while preserving Rulebook & Profile untouched.
 */

import path from 'node:path';

export function createSessionBridge({
  getStore = () => null,
  getHostConfig = () => ({}),
  getSettings = () => ({}),
  saveSettings = () => {},
  emitBusEvent = () => {},
  broadcastSse = () => {},
  log = () => {},
} = {}) {
  function resolveDefaultWorkspace() {
    const cfg = getHostConfig() || {};
    return String(cfg.workspace || cfg.dataDir || process.cwd());
  }

  function isSessionAlive(store, sessionId) {
    if (!store || !sessionId) return false;
    try {
      if (typeof store.load === 'function') {
        const loaded = store.load(sessionId);
        return Boolean(loaded && loaded.header);
      }
      if (typeof store.list === 'function') {
        const list = store.list({ fresh: true }) || [];
        return list.some((s) => s && s.id === sessionId);
      }
    } catch {}
    return false;
  }

  function createRealSoulSession(reason = 'first_proactive_trigger') {
    const store = getStore();
    if (!store || typeof store.create !== 'function') {
      return { ok: false, error: 'Soul SessionStore 服务不可用，无法新建真会话' };
    }
    const settings = getSettings();
    const cwd = resolveDefaultWorkspace();
    const header = store.create(cwd, null);
    const sid = String(header?.id || '').trim();
    if (!sid) {
      return { ok: false, error: 'SessionStore.create 未返回有效会话 ID' };
    }

    // Record a lightweight transient system frame explaining the session origin (kept out of chat clutter)
    if (typeof store.append === 'function') {
      try {
        store.append(sid, 'system', {
          kind: 'always-on-session-init',
          transient: true,
          reason,
          text: `常驻主动意图状态机已自动开启本会话（触发来源：${reason}）。后续主动搭话与排障邀约将默认投递至本会话，规则书与用户画像不受换会话影响。`,
        });
      } catch {}
    }

    settings.boundSessionId = sid;
    settings.boundSessionCreatedAt = new Date().toISOString();
    settings.boundSessionMessageCount = 0;
    settings.boundSessionHistory = [
      ...(Array.isArray(settings.boundSessionHistory) ? settings.boundSessionHistory : []),
      { sessionId: sid, createdAt: settings.boundSessionCreatedAt, reason },
    ].slice(-10);
    saveSettings();

    const ev = { sessionId: sid, createdAt: settings.boundSessionCreatedAt, reason, cwd };
    log(`已自动新建 Soul 真会话作为常驻交互出口：${sid}（原因：${reason}）`);
    emitBusEvent('always-on:session-created', ev);
    broadcastSse('session', ev);
    return { ok: true, sessionId: sid, created: true, header };
  }

  /**
   * Ensure a valid bound real Soul session exists (auto-creating on first proactive outreach!).
   */
  function ensureBoundSession(reason = 'first_proactive_trigger') {
    const settings = getSettings();
    const store = getStore();
    if (!store || typeof store.create !== 'function') {
      return { ok: false, sessionId: settings.boundSessionId || null, created: false, error: 'store_unavailable' };
    }
    if (settings.boundSessionId && isSessionAlive(store, settings.boundSessionId)) {
      return { ok: true, sessionId: settings.boundSessionId, created: false };
    }
    return createRealSoulSession(reason);
  }

  /**
   * Deliver a proactive outreach message (`OUT_AMBIENT` / `OUT_INVITE` / `forced_ambient_floor`)
   * directly into the bound real Soul session as an authentic `assistant` frame.
   */
  function deliverOutreachToSession(outreach) {
    if (!outreach || !outreach.message) {
      return { delivered: false, reason: 'empty_message', sessionId: null };
    }
    const ensured = ensureBoundSession(`trigger:${outreach.triggerKind || 'proactive'}`);
    if (!ensured.ok || !ensured.sessionId) {
      return { delivered: false, reason: ensured.error || 'session_create_failed', sessionId: null };
    }
    const store = getStore();
    if (!store || typeof store.append !== 'function') {
      return { delivered: false, reason: 'store_append_unavailable', sessionId: ensured.sessionId };
    }

    try {
      const frame = store.append(ensured.sessionId, 'assistant', {
        text: String(outreach.message),
        source: 'always-on-intent',
        outreachKind: outreach.kind || 'ambient',
        triggerKind: outreach.triggerKind || '',
        appCategory: outreach.appCategory || '',
        matchedRuleId: outreach.matchedRuleId || null,
        selectedEmotion: outreach.selectedEmotion || null,
        selectedCluster: outreach.selectedCluster || null,
        runId: outreach.runId || null,
        invitationId: outreach.invitationId || null,
      });
      const settings = getSettings();
      settings.boundSessionMessageCount = Number(settings.boundSessionMessageCount || 0) + 1;
      settings.lastDeliveredAt = new Date().toISOString();
      saveSettings();
      return {
        delivered: true,
        sessionId: ensured.sessionId,
        sessionCreated: Boolean(ensured.created),
        frameSeq: frame?.seq ?? null,
      };
    } catch (e) {
      log(`向 Soul 会话 ${ensured.sessionId} 投递主动消息失败：${String(e?.message || e)}`, 'error');
      return { delivered: false, reason: String(e?.message || e), sessionId: ensured.sessionId };
    }
  }

  /**
   * Manually rotate to a fresh session (preserves Rulebook, Profile, Triggers, and Audit Ledger).
   * - `createNow = true`: immediately creates a new real Soul session and binds it.
   * - `createNow = false`: clears binding so the next proactive trigger lazily creates a fresh session.
   */
  function rotateSession({ createNow = true } = {}) {
    const settings = getSettings();
    const previousSessionId = settings.boundSessionId || null;
    settings.boundSessionId = null;
    settings.boundSessionCreatedAt = null;
    settings.boundSessionMessageCount = 0;
    saveSettings();

    if (createNow) {
      const created = createRealSoulSession('manual_rotate');
      return { ...created, previousSessionId };
    }
    broadcastSse('session', { sessionId: null, previousSessionId, rotated: true });
    return { ok: true, sessionId: null, previousSessionId, lazyNextTrigger: true };
  }

  function bindExistingSession(sessionId) {
    const sid = String(sessionId || '').trim();
    if (!sid) return { ok: false, error: 'sessionId 不能为空' };
    const store = getStore();
    if (store && !isSessionAlive(store, sid)) {
      return { ok: false, error: `Soul 会话不存在或已归档：${sid}` };
    }
    const settings = getSettings();
    settings.boundSessionId = sid;
    settings.boundSessionCreatedAt = new Date().toISOString();
    saveSettings();
    broadcastSse('session', { sessionId: sid, manuallyBound: true });
    return { ok: true, sessionId: sid };
  }

  function getSessionStatus() {
    const settings = getSettings();
    const store = getStore();
    const sid = settings.boundSessionId || null;
    return {
      deliveryMode: settings.deliveryMode || 'soul_session',
      boundSessionId: sid,
      alive: sid ? isSessionAlive(store, sid) : false,
      createdAt: settings.boundSessionCreatedAt || null,
      messageCount: Number(settings.boundSessionMessageCount || 0),
      lastDeliveredAt: settings.lastDeliveredAt || null,
      storeAvailable: Boolean(store && typeof store.create === 'function'),
      recentHistory: Array.isArray(settings.boundSessionHistory) ? settings.boundSessionHistory.slice(-5) : [],
    };
  }

  function matchesBoundSession(sessionId, legacyPetSessionId = null) {
    if (!sessionId) return false;
    const settings = getSettings();
    if (settings.boundSessionId && sessionId === settings.boundSessionId) return true;
    if (legacyPetSessionId && sessionId === legacyPetSessionId) return true;
    return false;
  }

  return {
    ensureBoundSession,
    deliverOutreachToSession,
    rotateSession,
    bindExistingSession,
    getSessionStatus,
    matchesBoundSession,
  };
}
