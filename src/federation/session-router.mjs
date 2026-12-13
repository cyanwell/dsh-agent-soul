// src/federation/session-router.mjs —— 跨平台真实会话路由、专属工作区映射与自愈拉起引擎
// ============================================================================
// 解决「联邦消息仅停留在内存收件箱」的断层：
//   1. 为每个宿主（antigravity / dsh / native 等）维护专属通信工作区与默认承接会话映射；
//   2. 按 targetHost + workspace + sessionId 真实投递到目标宿主的指定会话；
//   3. 自愈链路：目标 sessionId 不存在/已归档/失效时，自动在指定工作区拉起全新会话承接处理，
//      把新 resolvedSessionId 回写路由映射并返回结构化自愈回执；
//   4. 离线兜底与只读红线：宿主离线时诚实入队 federationMesh 收件箱；只读模式硬拒 SOUL_READONLY。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { redactBody } from '../organs/guard.mjs';
import { redactHome } from '../util/redact-home.mjs';

const DEFAULT_TIMEOUT_MS = 12000;
const MAX_RECENT_DELIVERIES = 50;

export function isWave7CoordinationInput(input) {
  if (!input || typeof input !== 'object') return false;
  if (input.coordinationVersion != null && String(input.coordinationVersion).trim() !== '') return true;
  if (input.wave7 === true || input.wave7Job === true) return true;
  if (input.execution != null && typeof input.execution === 'object') return true;
  const payload = input.payload;
  if (payload && typeof payload === 'object') {
    if (payload.coordinationVersion != null && String(payload.coordinationVersion).trim() !== '') return true;
    if (payload.execution != null && typeof payload.execution === 'object') return true;
    if (payload.wave7Job === true) return true;
  }
  const meta = input.metadata;
  if (meta && typeof meta === 'object') {
    if (meta.coordinationVersion != null && String(meta.coordinationVersion).trim() !== '') return true;
    if (meta.execution != null && typeof meta.execution === 'object') return true;
    if (meta.wave7Job === true) return true;
  }
  return false;
}

export function normalizeHostId(raw) {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  if (!s) return '';
  if (s === 'agy' || s === 'antigravity') return 'antigravity';
  if (s === 'dsh') return 'dsh';
  if (s === 'native' || s === 'local' || s === 'builtin' || s === 'agent-soul' || s === 'soul') return 'native';
  if (s === 'aurabot' || s === 'qq' || s === 'qq-bot') return 'aurabot';
  if (s === 'claude' || s === 'claudecode') return 'claude-code';
  return s.replace(/[^a-z0-9._:-]+/g, '-').slice(0, 64);
}

function normWorkspaceKey(workspace) {
  const s = String(workspace == null ? '' : workspace).trim();
  if (!s) return '__default__';
  return s.replace(/[\\/]+$/, '').replace(/\\/g, '/').toLowerCase() || '__default__';
}

function routeKeyOf(host, workspace) {
  return `${normalizeHostId(host)}::${normWorkspaceKey(workspace)}`;
}

function atomicWriteJson(filePath, data) {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  const tmp = filePath + '.tmp-' + process.pid + '-' + crypto.randomBytes(3).toString('hex');
  fs.writeFileSync(tmp, JSON.stringify(data, null, 2) + '\n', 'utf8');
  fs.renameSync(tmp, filePath);
}

function sanitizeText(raw, maxLen = 16000) {
  if (raw == null) return { value: '', changed: false };
  const src = String(raw);
  let out;
  try {
    out = String(redactBody(src));
  } catch {
    out = '[文本脱敏失败，已省略]';
  }
  out = redactHome(out);
  const trimmed = maxLen > 0 && out.length > maxLen ? out.slice(0, maxLen) + '…' : out;
  return { value: trimmed, changed: out !== src };
}

function isMissingSessionSignal(resOrErr) {
  if (!resOrErr) return false;
  const status = Number(resOrErr.status || resOrErr.statusCode || 0);
  if (status === 404) return true;
  const code = String(resOrErr.code || resOrErr.stage || resOrErr.reason || '').trim().toUpperCase();
  if (
    code === 'SESSION_NOT_FOUND'
    || code === 'NO_SUCH_SESSION'
    || code === 'NOT_FOUND'
    || code === 'NO_TARGET'
    || code === 'NO-TARGET'
    || code === 'NOT-FOUND'
    || code === 'SESSION_ARCHIVED'
    || code === 'HANDLE/REVOKED'
    || code === 'HANDLE_REVOKED'
  ) {
    return true;
  }
  const msg = String(resOrErr.error || resOrErr.message || resOrErr.detail || '');
  return /\b404\b|session[_ -]?not[_ -]?found|no[_ -]?such[_ -]?session|not[_ -]?found|no[_ -]?target|archived|revoked|不存在|找不到会话|找不到可以叫醒/i.test(msg);
}

function isUnsupportedResult(resOrErr) {
  if (!resOrErr) return false;
  if (resOrErr.unsupported === true) return true;
  const code = String(resOrErr.reason || resOrErr.code || resOrErr.stage || '').toLowerCase();
  if (code === 'capability_unsupported' || code === 'unsupported' || code === 'bad-request') return true;
  const msg = String(resOrErr.error || resOrErr.message || '');
  return /unsupported|没有能力|只认 action/i.test(msg);
}

function hasCap(hostSnap, cap) {
  if (!hostSnap) return false;
  const caps = Array.isArray(hostSnap.caps) ? hostSnap.caps : [];
  const stubs = Array.isArray(hostSnap.stubs) ? hostSnap.stubs : [];
  return caps.includes(cap) && !stubs.includes(cap);
}

/**
 * 创建跨平台真实会话路由器（支持专属工作区映射 + 找不到会话时自愈拉起）。
 */
export function createSessionRouter({
  config = {},
  dataDir = null,
  control = null,
  federationMesh = null,
  store = null,
  harnessRuntime = null,
  loop = null,
  kernel = null,
  outboxProvider = null,
  aurabotProvider = null,
  readonly = false,
  log = () => {},
  nowFn = Date.now,
  timeoutMs = DEFAULT_TIMEOUT_MS,
} = {}) {
  let meshRef = federationMesh || null;
  let aurabotProviderRef = typeof aurabotProvider === 'function' ? aurabotProvider : null;
  let outboxProviderRef = typeof outboxProvider === 'function' ? outboxProvider : null;
  const routesFile = dataDir ? path.join(path.resolve(dataDir), 'federation', 'session-routes.json') : null;
  const execTimeoutMs = Number.isFinite(Number(timeoutMs)) && Number(timeoutMs) > 0
    ? Math.floor(Number(timeoutMs))
    : DEFAULT_TIMEOUT_MS;

  const isReadonly = () => (typeof readonly === 'function' ? Boolean(readonly()) : Boolean(readonly));
  const nowMs = () => {
    const t = Number(nowFn());
    return Number.isFinite(t) ? t : Date.now();
  };
  const nowIso = (ms = nowMs()) => new Date(ms).toISOString();

  // host -> { host, workspace, projectId, workspaceId, defaultSessionId, autoHeal, updatedAt }
  const hostConfigs = new Map();
  // `${host}::${normWorkspace}` -> RouteMapping
  const workspaceSessionMap = new Map();
  const recentDeliveries = [];

  const stats = {
    totalDeliveries: 0,
    succeeded: 0,
    healed: 0,
    queuedOffline: 0,
    failed: 0,
    rejectedReadonly: 0,
    rejectedWave7: 0,
  };

  function seedDefaultHostConfigs() {
    const baseHosts = ['antigravity', 'dsh', 'native', 'aurabot'];
    for (const h of baseHosts) {
      hostConfigs.set(h, {
        host: h,
        workspace: h === 'native' && config && config.workspace
          ? String(config.workspace)
          : (h === 'antigravity' ? '信箱工作组' : ''),
        projectId: '',
        workspaceId: '',
        defaultSessionId: '',
        autoHeal: true,
        updatedAt: null,
      });
    }
    const configured = config && config.federation && config.federation.hostWorkspaces;
    if (configured && typeof configured === 'object') {
      for (const [rawHost, spec] of Object.entries(configured)) {
        const h = normalizeHostId(rawHost);
        if (!h || !spec || typeof spec !== 'object') continue;
        const prev = hostConfigs.get(h) || {
          host: h,
          workspace: '',
          projectId: '',
          workspaceId: '',
          defaultSessionId: '',
          autoHeal: true,
          updatedAt: null,
        };
        hostConfigs.set(h, {
          host: h,
          workspace: spec.workspace != null ? String(spec.workspace).trim() : prev.workspace,
          projectId: spec.projectId != null ? String(spec.projectId).trim() : prev.projectId,
          workspaceId: spec.workspaceId != null ? String(spec.workspaceId).trim() : prev.workspaceId,
          defaultSessionId: spec.defaultSessionId != null ? String(spec.defaultSessionId).trim() : prev.defaultSessionId,
          autoHeal: spec.autoHeal !== undefined ? Boolean(spec.autoHeal) : prev.autoHeal,
          updatedAt: prev.updatedAt,
        });
      }
    }
  }

  function loadSnapshotFromDisk() {
    if (!routesFile || !fs.existsSync(routesFile)) return;
    try {
      const raw = JSON.parse(fs.readFileSync(routesFile, 'utf8').replace(/^\uFEFF/, ''));
      if (raw && raw.hostWorkspaces && typeof raw.hostWorkspaces === 'object') {
        for (const [rawHost, spec] of Object.entries(raw.hostWorkspaces)) {
          const h = normalizeHostId(rawHost);
          if (!h || !spec || typeof spec !== 'object') continue;
          const prev = hostConfigs.get(h) || {
            host: h,
            workspace: '',
            projectId: '',
            workspaceId: '',
            defaultSessionId: '',
            autoHeal: true,
            updatedAt: null,
          };
          hostConfigs.set(h, {
            ...prev,
            ...(spec.workspace !== undefined ? { workspace: String(spec.workspace || '').trim() } : {}),
            ...(spec.projectId !== undefined ? { projectId: String(spec.projectId || '').trim() } : {}),
            ...(spec.workspaceId !== undefined ? { workspaceId: String(spec.workspaceId || '').trim() } : {}),
            ...(spec.defaultSessionId !== undefined ? { defaultSessionId: String(spec.defaultSessionId || '').trim() } : {}),
            ...(spec.autoHeal !== undefined ? { autoHeal: Boolean(spec.autoHeal) } : {}),
            updatedAt: spec.updatedAt || prev.updatedAt,
          });
        }
      }
      if (raw && Array.isArray(raw.routes)) {
        for (const r of raw.routes) {
          if (!r || !r.host || !r.lastResolvedSessionId) continue;
          const h = normalizeHostId(r.host);
          const ws = String(r.workspace || '').trim();
          const rk = routeKeyOf(h, ws);
          workspaceSessionMap.set(rk, {
            routeKey: rk,
            host: h,
            workspace: ws,
            projectId: String(r.projectId || '').trim(),
            workspaceId: String(r.workspaceId || '').trim(),
            lastResolvedSessionId: String(r.lastResolvedSessionId).trim(),
            lastOriginalSessionId: r.lastOriginalSessionId ? String(r.lastOriginalSessionId).trim() : null,
            healedCount: Number(r.healedCount) || 0,
            lastHealedAt: r.lastHealedAt || null,
            lastDeliveredAt: r.lastDeliveredAt || null,
          });
        }
      }
    } catch (e) {
      log('[session-router] 加载路由映射快照失败: ' + String((e && e.message) || e));
    }
  }

  function saveSnapshotToDisk() {
    if (!routesFile || isReadonly()) return false;
    try {
      const hwObj = {};
      for (const [k, v] of hostConfigs.entries()) {
        hwObj[k] = { ...v };
      }
      atomicWriteJson(routesFile, {
        updatedAt: nowIso(),
        hostWorkspaces: hwObj,
        routes: [...workspaceSessionMap.values()],
      });
      return true;
    } catch (e) {
      log('[session-router] 保存路由映射快照失败: ' + String((e && e.message) || e));
      return false;
    }
  }

  seedDefaultHostConfigs();
  loadSnapshotFromDisk();

  function snapshotControlHosts() {
    if (!control || typeof control.snapshot !== 'function') return [];
    try {
      const snap = control.snapshot();
      return Array.isArray(snap) ? snap.filter((h) => h && h.host && h.host !== '(未 hello)') : [];
    } catch {
      return [];
    }
  }

  function findOnlineHost(targetHost) {
    const want = normalizeHostId(targetHost);
    if (!want) return null;
    const hosts = snapshotControlHosts();
    const matched = hosts.filter((h) => normalizeHostId(h.host) === want || normalizeHostId(h.id) === want);
    if (!matched.length) return null;
    if (matched.length === 1) return matched[0];
    // 多条连接时优先最近有 state 心跳的
    matched.sort((a, b) => {
      const ta = (a.state && Number(a.state.atMs)) || Date.parse((a.state && a.state.at) || a.connectedAt || 0) || 0;
      const tb = (b.state && Number(b.state.atMs)) || Date.parse((b.state && b.state.at) || b.connectedAt || 0) || 0;
      return tb - ta;
    });
    return matched[0];
  }

  function resolveRoute({ host, workspace, projectId, workspaceId, sessionId, autoHeal } = {}) {
    const h = normalizeHostId(host);
    const cfg = hostConfigs.get(h) || {
      host: h,
      workspace: '',
      projectId: '',
      workspaceId: '',
      defaultSessionId: '',
      autoHeal: true,
    };
    const resolvedWorkspace = String(
      (workspace !== undefined && workspace !== null && String(workspace).trim() !== '')
        ? workspace
        : (cfg.workspace || (h === 'native' && config && config.workspace ? config.workspace : ''))
    ).trim();
    const rk = routeKeyOf(h, resolvedWorkspace);
    const cachedRoute = workspaceSessionMap.get(rk) || null;
    const online = (h === 'antigravity' || h === 'dsh') ? findOnlineHost(h) : null;
    const liveStateSid = online && online.state && online.state.sessionId ? String(online.state.sessionId).trim() : '';

    const explicitSid = sessionId != null ? String(sessionId).trim() : '';
    const resolvedSid = explicitSid
      || (cachedRoute && cachedRoute.lastResolvedSessionId)
      || cfg.defaultSessionId
      || liveStateSid
      || '';

    const resolvedProjectId = String(
      (projectId != null && String(projectId).trim() !== '')
        ? projectId
        : ((cachedRoute && cachedRoute.projectId) || cfg.projectId || '')
    ).trim();

    const resolvedWorkspaceId = String(
      (workspaceId != null && String(workspaceId).trim() !== '')
        ? workspaceId
        : ((cachedRoute && cachedRoute.workspaceId) || cfg.workspaceId || '')
    ).trim();

    const effectiveAutoHeal = autoHeal !== undefined ? Boolean(autoHeal) : (cfg.autoHeal !== false);

    return {
      host: h,
      workspace: resolvedWorkspace,
      projectId: resolvedProjectId,
      workspaceId: resolvedWorkspaceId,
      sessionId: resolvedSid,
      explicitSessionId: explicitSid,
      autoHeal: effectiveAutoHeal,
      routeKey: rk,
      cachedRoute,
      onlineHost: online,
    };
  }

  function updateRouteMapping({
    host,
    workspace = '',
    projectId = '',
    workspaceId = '',
    resolvedSessionId,
    originalSessionId = null,
    healed = false,
  }) {
    const h = normalizeHostId(host);
    const sid = String(resolvedSessionId || '').trim();
    if (!h || !sid) return null;
    const ws = String(workspace || '').trim();
    const rk = routeKeyOf(h, ws);
    const prev = workspaceSessionMap.get(rk) || null;
    const ts = nowIso();
    const next = {
      routeKey: rk,
      host: h,
      workspace: ws,
      projectId: String(projectId || (prev && prev.projectId) || '').trim(),
      workspaceId: String(workspaceId || (prev && prev.workspaceId) || '').trim(),
      lastResolvedSessionId: sid,
      lastOriginalSessionId: originalSessionId ? String(originalSessionId).trim() : (prev ? prev.lastOriginalSessionId : null),
      healedCount: (prev ? prev.healedCount : 0) + (healed ? 1 : 0),
      lastHealedAt: healed ? ts : (prev ? prev.lastHealedAt : null),
      lastDeliveredAt: ts,
    };
    workspaceSessionMap.set(rk, next);

    // 若宿主的 defaultSessionId 为空或指向刚失效的旧会话，同步刷新为健康新会话
    const cfg = hostConfigs.get(h);
    if (cfg) {
      const sameWs = normWorkspaceKey(cfg.workspace) === normWorkspaceKey(ws) || !cfg.workspace;
      if (sameWs && (!cfg.defaultSessionId || (healed && originalSessionId && cfg.defaultSessionId === String(originalSessionId).trim()))) {
        cfg.defaultSessionId = sid;
        if (next.projectId && !cfg.projectId) cfg.projectId = next.projectId;
        if (next.workspaceId && !cfg.workspaceId) cfg.workspaceId = next.workspaceId;
        cfg.updatedAt = ts;
      }
    }

    saveSnapshotToDisk();
    return next;
  }

  function configureHostWorkspace(rawHost, patch = {}) {
    if (isReadonly()) {
      stats.rejectedReadonly += 1;
      return {
        ok: false,
        status: 'rejected',
        reason: 'UNAVAILABLE',
        code: 'SOUL_READONLY',
        service: 'online',
        error: '只读模式下禁止修改宿主通信工作区配置',
      };
    }
    const h = normalizeHostId(rawHost);
    if (!h) {
      return { ok: false, code: 'INVALID_HOST', error: '缺少合法的宿主标识 host' };
    }
    const p = patch && typeof patch === 'object' ? patch : {};
    const prev = hostConfigs.get(h) || {
      host: h,
      workspace: '',
      projectId: '',
      workspaceId: '',
      defaultSessionId: '',
      autoHeal: true,
      updatedAt: null,
    };
    const ts = nowIso();
    const next = {
      host: h,
      workspace: p.workspace !== undefined ? String(p.workspace || '').trim() : prev.workspace,
      projectId: p.projectId !== undefined ? String(p.projectId || '').trim() : prev.projectId,
      workspaceId: p.workspaceId !== undefined ? String(p.workspaceId || '').trim() : prev.workspaceId,
      defaultSessionId: p.defaultSessionId !== undefined ? String(p.defaultSessionId || '').trim() : prev.defaultSessionId,
      autoHeal: p.autoHeal !== undefined ? Boolean(p.autoHeal) : prev.autoHeal,
      updatedAt: ts,
    };
    hostConfigs.set(h, next);
    if (next.defaultSessionId) {
      const rk = routeKeyOf(h, next.workspace);
      const oldRoute = workspaceSessionMap.get(rk);
      workspaceSessionMap.set(rk, {
        routeKey: rk,
        host: h,
        workspace: next.workspace,
        projectId: next.projectId,
        workspaceId: next.workspaceId,
        lastResolvedSessionId: next.defaultSessionId,
        lastOriginalSessionId: oldRoute ? oldRoute.lastOriginalSessionId : null,
        healedCount: oldRoute ? oldRoute.healedCount : 0,
        lastHealedAt: oldRoute ? oldRoute.lastHealedAt : null,
        lastDeliveredAt: oldRoute ? oldRoute.lastDeliveredAt : null,
      });
    }
    saveSnapshotToDisk();
    return { ok: true, host: h, config: { ...next } };
  }

  function recordDeliverySummary(entry) {
    recentDeliveries.push({
      ...entry,
      at: nowIso(),
    });
    if (recentDeliveries.length > MAX_RECENT_DELIVERIES) {
      recentDeliveries.splice(0, recentDeliveries.length - MAX_RECENT_DELIVERIES);
    }
  }

  async function queueOfflineToInbox({ fromPeer, targetHost, kind, title, message, workspace, sessionId, correlationId, metadata }) {
    if (!meshRef || typeof meshRef.sendMessage !== 'function') {
      return { queued: false, messageId: null };
    }
    try {
      const sender = normalizeHostId(fromPeer) === targetHost ? 'agent-soul' : (fromPeer || 'agent-soul');
      const res = await meshRef.sendMessage({
        fromPeer: sender,
        toPeer: targetHost,
        kind: kind || 'message',
        title: title || `[待投递:${targetHost}]`,
        body: message,
        correlationId,
        skipSessionRouter: true,
        payload: {
          ...(metadata && typeof metadata === 'object' ? metadata : {}),
          targetWorkspace: workspace || null,
          targetSessionId: sessionId || null,
          queuedReason: 'HOST_OFFLINE',
        },
      });
      return { queued: Boolean(res && res.ok), messageId: (res && res.id) || null };
    } catch {
      return { queued: false, messageId: null };
    }
  }

  async function execHost(hostId, cap, action, args) {
    if (!control || typeof control.exec !== 'function') {
      const err = new Error('controlHub.exec unavailable');
      err.code = 'NO_CONTROL';
      throw err;
    }
    return control.exec(hostId, cap, action, args, execTimeoutMs);
  }

  async function deliverAntigravity({ route, cleanMessage, cleanTitle, fromPeer, kind, metadata, correlationId, redacted, skipInboxFallback }) {
    const agyHost = route.onlineHost;
    if (!agyHost) {
      stats.queuedOffline += 1;
      const queued = skipInboxFallback
        ? { queued: false, messageId: null }
        : await queueOfflineToInbox({
            fromPeer,
            targetHost: 'antigravity',
            kind,
            title: cleanTitle,
            message: cleanMessage,
            workspace: route.workspace,
            sessionId: route.sessionId,
            correlationId,
            metadata,
          });
      const out = {
        ok: false,
        delivered: false,
        healed: false,
        queuedToInbox: queued.queued,
        inboxMessageId: queued.messageId,
        code: 'HOST_OFFLINE',
        host: 'antigravity',
        workspace: route.workspace || null,
        projectId: route.projectId || null,
        originalSessionId: route.sessionId || null,
        requestedSessionId: route.sessionId || null,
        resolvedSessionId: null,
        redacted,
        error: '目标宿主 antigravity 当前离线，消息已落盘入队联邦信箱',
      };
      recordDeliverySummary({ host: 'antigravity', ok: false, code: 'HOST_OFFLINE', workspace: out.workspace, queuedToInbox: out.queuedToInbox });
      return out;
    }

    const deliverArgs = {
      workspace: route.workspace || undefined,
      projectId: route.projectId || undefined,
      conversationGroup: (metadata && metadata.conversationGroup) || (route.workspace && /信箱工作组/.test(route.workspace) ? '信箱工作组' : (!route.projectId && !route.workspace ? '信箱工作组' : undefined)),
      sessionId: route.sessionId || undefined,
      message: cleanMessage,
      text: cleanMessage,
      title: cleanTitle || undefined,
      from: fromPeer,
      kind,
      autoHeal: route.autoHeal,
      metadata: metadata && typeof metadata === 'object' ? metadata : undefined,
    };

    let res = null;
    try {
      res = await execHost(agyHost.id, 'agy-session', 'deliver', deliverArgs);
    } catch (err) {
      if (isUnsupportedResult(err)) {
        res = { ok: false, unsupported: true };
      } else {
        stats.failed += 1;
        const out = {
          ok: false,
          delivered: false,
          healed: false,
          queuedToInbox: false,
          code: err.code || (err.stage ? String(err.stage).toUpperCase() : 'AGY_EXEC_ERROR'),
          stage: err.stage || 'exec',
          host: 'antigravity',
          hostId: agyHost.id,
          workspace: route.workspace || null,
          projectId: route.projectId || null,
          originalSessionId: route.sessionId || null,
          requestedSessionId: route.sessionId || null,
          resolvedSessionId: null,
          redacted,
          error: redactHome(String(err.message || err)).slice(0, 260),
        };
        recordDeliverySummary({ host: 'antigravity', ok: false, code: out.code, stage: out.stage });
        return out;
      }
    }

    // 兼容旧版未实现 agy-session/deliver 的桥接：按 get -> create 走标准自愈路径
    if (res && res.unsupported === true && hasCap(agyHost, 'agy-session')) {
      try {
        let needCreate = !route.sessionId;
        if (route.sessionId) {
          try {
            await execHost(agyHost.id, 'agy-session', 'get', { conversationId: route.sessionId });
            needCreate = true; // 旧桥无直接 append，需要自愈新建承接
          } catch (getErr) {
            if (getErr && getErr.stage === 'ls_unavailable') {
              res = { ok: false, delivered: false, stage: 'ls_unavailable', code: 'LS_UNAVAILABLE', error: getErr.message };
              needCreate = false;
            } else {
              needCreate = true;
            }
          }
        }
        if (needCreate && route.autoHeal) {
          const created = await execHost(agyHost.id, 'agy-session', 'create', {
            ...(route.projectId || route.workspace ? { projectId: route.projectId || route.workspace } : {}),
            title: cleanTitle || `[${fromPeer}] 跨平台协作`,
            prompt: [{ text: cleanMessage }],
          });
          const cid = String(created?.id || created?.conversationId || '').trim();
          if (cid) {
            res = {
              ok: true,
              delivered: true,
              healed: true,
              healAction: 'created-in-workspace',
              requestedSessionId: route.sessionId || null,
              originalSessionId: route.sessionId || null,
              resolvedSessionId: cid,
              projectId: route.projectId || route.workspace || null,
              workspace: route.workspace || null,
              data: created,
            };
          }
        }
      } catch (fallbackErr) {
        res = {
          ok: false,
          delivered: false,
          stage: fallbackErr.stage || 'ls_unavailable',
          code: fallbackErr.code || 'AGY_FALLBACK_FAILED',
          error: redactHome(String(fallbackErr.message || fallbackErr)),
        };
      }
    }

    if (res && res.ok === true && res.delivered === true) {
      const resolvedSid = String(res.resolvedSessionId || route.sessionId || '').trim();
      const healed = Boolean(res.healed);
      const resolvedWs = res.workspace || route.workspace || null;
      const resolvedProj = res.projectId || route.projectId || null;
      updateRouteMapping({
        host: 'antigravity',
        workspace: resolvedWs || '',
        projectId: resolvedProj || '',
        resolvedSessionId: resolvedSid,
        originalSessionId: route.sessionId || null,
        healed,
      });
      stats.succeeded += 1;
      if (healed) stats.healed += 1;
      const out = {
        ok: true,
        delivered: true,
        host: 'antigravity',
        hostId: agyHost.id,
        channel: 'agy-session/deliver',
        healed,
        healAction: res.healAction || (healed ? 'created-in-workspace' : null),
        healReason: res.healReason || null,
        workspace: resolvedWs,
        projectId: resolvedProj,
        originalSessionId: route.sessionId || null,
        requestedSessionId: route.sessionId || null,
        resolvedSessionId: resolvedSid,
        redacted,
        receipt: res,
      };
      recordDeliverySummary({
        host: 'antigravity',
        ok: true,
        healed,
        workspace: resolvedWs,
        originalSessionId: out.originalSessionId,
        resolvedSessionId: resolvedSid,
      });
      return out;
    }

    stats.failed += 1;
    const out = {
      ok: false,
      delivered: false,
      healed: false,
      queuedToInbox: false,
      stage: (res && res.stage) || 'deliver_failed',
      code: (res && res.code) || ((res && res.stage === 'ls_unavailable') ? 'LS_UNAVAILABLE' : 'AGY_DELIVER_FAILED'),
      host: 'antigravity',
      hostId: agyHost.id,
      workspace: route.workspace || null,
      projectId: route.projectId || null,
      originalSessionId: route.sessionId || null,
      requestedSessionId: route.sessionId || null,
      resolvedSessionId: null,
      redacted,
      error: redactHome(String((res && res.error) || 'Antigravity 会话投递失败')).slice(0, 260),
      receipt: res || null,
    };
    recordDeliverySummary({ host: 'antigravity', ok: false, code: out.code, stage: out.stage });
    return out;
  }

  async function tryDshDeliverOnce(dshHost, { sessionId, workspace, workspaceId, message, title, fromPeer, kind, metadata }) {
    const attempts = [];
    if (hasCap(dshHost, 'chat')) {
      attempts.push({ cap: 'chat', action: 'deliver', args: { workspace, workspaceId, sessionId, message, text: message, title, from: fromPeer, kind, metadata } });
      attempts.push({ cap: 'chat', action: 'send', args: { workspace, workspaceId, sessionId, message, text: message, title, from: fromPeer, kind, metadata } });
    }
    if (hasCap(dshHost, 'session')) {
      attempts.push({ cap: 'session', action: 'followup', args: { workspace, workspaceId, sessionId, text: message, message, meta: { from: fromPeer, kind, title, workspace, ...(metadata || {}) } } });
    }
    if (hasCap(dshHost, 'agent')) {
      attempts.push({ cap: 'agent', action: 'followup', args: { sessionId, text: message, content: [{ type: 'text', text: message }] } });
    }
    if (hasCap(dshHost, 'context')) {
      attempts.push({ cap: 'context', action: 'deliver', args: { workspace, workspaceId, sessionId, message, text: message, title, from: fromPeer, kind, metadata } });
    }
    if (hasCap(dshHost, 'followup')) {
      attempts.push({ cap: 'followup', action: 'say', args: { sessionId, text: message } });
    }

    if (!attempts.length) {
      return { ok: false, delivered: false, code: 'NO_DELIVER_CAP', error: 'DSH 宿主未声明可用的投递能力（chat/session/agent/context/followup）' };
    }

    let lastFailure = null;
    for (const att of attempts) {
      try {
        const res = await execHost(dshHost.id, att.cap, att.action, att.args);
        if (isUnsupportedResult(res)) {
          lastFailure = res;
          continue;
        }
        if (res && res.ok === false) {
          return {
            ok: false,
            delivered: false,
            channel: `${att.cap}/${att.action}`,
            code: res.code || res.stage || 'DSH_DELIVER_FAILED',
            stage: res.stage || null,
            error: res.error || res.reason || 'DSH 投递被拒绝',
            missingSession: isMissingSessionSignal(res),
            raw: res,
          };
        }
        if (res && (res.delivered === true || res.ok === true || res.accepted === true || res.sessionId)) {
          return {
            ok: true,
            delivered: true,
            channel: `${att.cap}/${att.action}`,
            sessionId: String(res.sessionId || res.resolvedSessionId || sessionId || '').trim(),
            raw: res,
          };
        }
        return {
          ok: true,
          delivered: true,
          channel: `${att.cap}/${att.action}`,
          sessionId: String(sessionId || '').trim(),
          raw: res,
        };
      } catch (err) {
        if (isUnsupportedResult(err)) {
          lastFailure = err;
          continue;
        }
        return {
          ok: false,
          delivered: false,
          channel: `${att.cap}/${att.action}`,
          code: err.code || err.stage || 'DSH_EXEC_ERROR',
          stage: err.stage || null,
          status: err.status || null,
          error: redactHome(String(err.message || err)).slice(0, 260),
          missingSession: isMissingSessionSignal(err),
        };
      }
    }

    return {
      ok: false,
      delivered: false,
      code: 'UNSUPPORTED',
      error: redactHome(String((lastFailure && (lastFailure.error || lastFailure.message)) || 'DSH 宿主不支持会话投递动作')).slice(0, 200),
      missingSession: false,
    };
  }

  async function spawnDshSession(dshHost, { workspace, workspaceId, title }) {
    let ensuredWorkspaceId = workspaceId || '';
    if (workspace && hasCap(dshHost, 'workspaces')) {
      try {
        const wsRes = await execHost(dshHost.id, 'workspaces', 'ensure', { path: workspace, title: title || 'Federation Workspace' });
        const wsId = wsRes && wsRes.workspace && wsRes.workspace.id ? String(wsRes.workspace.id).trim() : '';
        if (wsId) ensuredWorkspaceId = wsId;
      } catch { /* workspaces/ensure 失败时继续用原 workspace/cwd 尝试建会话 */ }
    }

    const createAttempts = [];
    if (hasCap(dshHost, 'chat')) {
      createAttempts.push({ cap: 'chat', action: 'createSession', args: { workspace, workspaceId: ensuredWorkspaceId || undefined, cwd: workspace || undefined, title } });
      createAttempts.push({ cap: 'chat', action: 'create', args: { workspace, workspaceId: ensuredWorkspaceId || undefined, cwd: workspace || undefined, title } });
    }
    if (hasCap(dshHost, 'session')) {
      createAttempts.push({ cap: 'session', action: 'create', args: { workspace: workspace || undefined, workspaceId: ensuredWorkspaceId || undefined, cwd: workspace || undefined, title: title || undefined } });
      createAttempts.push({ cap: 'session', action: 'createSession', args: { workspace: workspace || undefined, workspaceId: ensuredWorkspaceId || undefined, cwd: workspace || undefined, title: title || undefined } });
    }
    if (hasCap(dshHost, 'context')) {
      createAttempts.push({ cap: 'context', action: 'createSession', args: { workspace: workspace || undefined, workspaceId: ensuredWorkspaceId || undefined, title: title || undefined } });
    }

    let lastErr = 'DSH 宿主未提供 createSession / session.create 能力';
    for (const att of createAttempts) {
      try {
        const created = await execHost(dshHost.id, att.cap, att.action, att.args);
        if (isUnsupportedResult(created)) continue;
        if (created && created.ok === false) {
          lastErr = created.error || created.reason || lastErr;
          continue;
        }
        const sid = String(
          created?.sessionId || created?.resolvedSessionId || created?.id || created?.session?.id || ''
        ).trim();
        if (sid) {
          if (title && hasCap(dshHost, 'session')) {
            try { await execHost(dshHost.id, 'session', 'rename', { sessionId: sid, title: String(title).slice(0, 120) }); } catch {}
          }
          return { ok: true, sessionId: sid, workspaceId: ensuredWorkspaceId || null, method: `${att.cap}/${att.action}`, raw: created };
        }
      } catch (e) {
        if (isUnsupportedResult(e)) continue;
        lastErr = redactHome(String(e.message || e)).slice(0, 220);
      }
    }
    return { ok: false, error: lastErr, workspaceId: ensuredWorkspaceId || null };
  }

  async function deliverDsh({ route, cleanMessage, cleanTitle, fromPeer, kind, metadata, correlationId, redacted, skipInboxFallback }) {
    const dshHost = route.onlineHost;
    if (!dshHost) {
      stats.queuedOffline += 1;
      const queued = skipInboxFallback
        ? { queued: false, messageId: null }
        : await queueOfflineToInbox({
            fromPeer,
            targetHost: 'dsh',
            kind,
            title: cleanTitle,
            message: cleanMessage,
            workspace: route.workspace,
            sessionId: route.sessionId,
            correlationId,
            metadata,
          });
      const out = {
        ok: false,
        delivered: false,
        healed: false,
        queuedToInbox: queued.queued,
        inboxMessageId: queued.messageId,
        code: 'HOST_OFFLINE',
        host: 'dsh',
        workspace: route.workspace || null,
        workspaceId: route.workspaceId || null,
        originalSessionId: route.sessionId || null,
        requestedSessionId: route.sessionId || null,
        resolvedSessionId: null,
        redacted,
        error: '目标宿主 dsh 当前离线，消息已落盘入队联邦信箱',
      };
      recordDeliverySummary({ host: 'dsh', ok: false, code: 'HOST_OFFLINE', workspace: out.workspace, queuedToInbox: out.queuedToInbox });
      return out;
    }

    let firstAttempt = null;
    if (route.sessionId) {
      firstAttempt = await tryDshDeliverOnce(dshHost, {
        sessionId: route.sessionId,
        workspace: route.workspace,
        workspaceId: route.workspaceId,
        message: cleanMessage,
        title: cleanTitle,
        fromPeer,
        kind,
        metadata,
      });
      if (firstAttempt.ok && firstAttempt.delivered) {
        const resolvedSid = firstAttempt.sessionId || route.sessionId;
        updateRouteMapping({
          host: 'dsh',
          workspace: route.workspace,
          workspaceId: route.workspaceId,
          resolvedSessionId: resolvedSid,
          originalSessionId: route.sessionId,
          healed: false,
        });
        stats.succeeded += 1;
        const out = {
          ok: true,
          delivered: true,
          host: 'dsh',
          hostId: dshHost.id,
          channel: firstAttempt.channel,
          healed: false,
          healAction: null,
          healReason: null,
          workspace: route.workspace || null,
          workspaceId: route.workspaceId || null,
          originalSessionId: route.sessionId,
          requestedSessionId: route.sessionId,
          resolvedSessionId: resolvedSid,
          redacted,
          receipt: firstAttempt.raw || null,
        };
        recordDeliverySummary({ host: 'dsh', ok: true, healed: false, workspace: out.workspace, resolvedSessionId: resolvedSid });
        return out;
      }
    }

    const shouldHeal = route.autoHeal && (!route.sessionId || (firstAttempt && firstAttempt.missingSession));
    if (!shouldHeal) {
      stats.failed += 1;
      const out = {
        ok: false,
        delivered: false,
        healed: false,
        queuedToInbox: false,
        code: (firstAttempt && firstAttempt.missingSession) ? 'SESSION_NOT_FOUND' : ((firstAttempt && firstAttempt.code) || 'DSH_DELIVER_FAILED'),
        host: 'dsh',
        hostId: dshHost.id,
        workspace: route.workspace || null,
        workspaceId: route.workspaceId || null,
        originalSessionId: route.sessionId || null,
        requestedSessionId: route.sessionId || null,
        resolvedSessionId: null,
        redacted,
        error: (firstAttempt && firstAttempt.error) || '未指定有效 DSH 会话且已关闭 autoHeal',
      };
      recordDeliverySummary({ host: 'dsh', ok: false, code: out.code });
      return out;
    }

    // DSH 自愈链路：在指定工作区创建全新 DSH 会话并向新会话投递原消息
    const spawned = await spawnDshSession(dshHost, {
      workspace: route.workspace,
      workspaceId: route.workspaceId,
      title: cleanTitle || (fromPeer ? `[${fromPeer}] 跨平台协作` : 'AgentSoul 跨平台协作'),
    });
    if (!spawned.ok || !spawned.sessionId) {
      stats.failed += 1;
      const out = {
        ok: false,
        delivered: false,
        healed: false,
        queuedToInbox: false,
        code: 'DSH_HEAL_CREATE_FAILED',
        host: 'dsh',
        hostId: dshHost.id,
        workspace: route.workspace || null,
        workspaceId: spawned.workspaceId || route.workspaceId || null,
        originalSessionId: route.sessionId || null,
        requestedSessionId: route.sessionId || null,
        resolvedSessionId: null,
        redacted,
        error: spawned.error || 'DSH 自愈拉起新会话失败',
      };
      recordDeliverySummary({ host: 'dsh', ok: false, code: out.code });
      return out;
    }

    const healedMessage = route.sessionId
      ? `[AgentSoul 跨平台自愈承接] 原目标会话 ${route.sessionId} 不存在或已失效，已在工作区 ${route.workspace || 'default'} 拉起新会话承接：\n\n${cleanMessage}`
      : cleanMessage;

    const secondAttempt = await tryDshDeliverOnce(dshHost, {
      sessionId: spawned.sessionId,
      workspace: route.workspace,
      workspaceId: spawned.workspaceId || route.workspaceId,
      message: healedMessage,
      title: cleanTitle,
      fromPeer,
      kind,
      metadata: { ...(metadata || {}), healedFrom: route.sessionId || null },
    });

    if (!secondAttempt.ok || !secondAttempt.delivered) {
      stats.failed += 1;
      const out = {
        ok: false,
        delivered: false,
        healed: false,
        queuedToInbox: false,
        code: secondAttempt.code || 'DSH_HEAL_DELIVER_FAILED',
        host: 'dsh',
        hostId: dshHost.id,
        workspace: route.workspace || null,
        workspaceId: spawned.workspaceId || route.workspaceId || null,
        originalSessionId: route.sessionId || null,
        requestedSessionId: route.sessionId || null,
        resolvedSessionId: spawned.sessionId,
        redacted,
        error: secondAttempt.error || '已创建新 DSH 会话但消息投递失败',
      };
      recordDeliverySummary({ host: 'dsh', ok: false, code: out.code, resolvedSessionId: spawned.sessionId });
      return out;
    }

    updateRouteMapping({
      host: 'dsh',
      workspace: route.workspace,
      workspaceId: spawned.workspaceId || route.workspaceId || '',
      resolvedSessionId: spawned.sessionId,
      originalSessionId: route.sessionId || null,
      healed: true,
    });
    stats.succeeded += 1;
    stats.healed += 1;
    const out = {
      ok: true,
      delivered: true,
      host: 'dsh',
      hostId: dshHost.id,
      channel: secondAttempt.channel,
      healed: true,
      healAction: 'spawned-dsh-session',
      healReason: route.sessionId ? 'session-not-found' : 'no-session-specified',
      createMethod: spawned.method,
      workspace: route.workspace || null,
      workspaceId: spawned.workspaceId || route.workspaceId || null,
      originalSessionId: route.sessionId || null,
      requestedSessionId: route.sessionId || null,
      resolvedSessionId: spawned.sessionId,
      redacted,
      receipt: secondAttempt.raw || null,
    };
    recordDeliverySummary({
      host: 'dsh',
      ok: true,
      healed: true,
      workspace: out.workspace,
      originalSessionId: out.originalSessionId,
      resolvedSessionId: out.resolvedSessionId,
    });
    return out;
  }

  function isNativeTurnActive(sid) {
    if (!harnessRuntime || typeof harnessRuntime.view !== 'function') return false;
    try {
      const v = harnessRuntime.view();
      return Boolean(v && Array.isArray(v.activeTurns) && v.activeTurns.some((t) => t && t.sessionId === sid && t.status === 'running'));
    } catch {
      return false;
    }
  }

  async function deliverNative({ route, cleanMessage, cleanTitle, fromPeer, kind, metadata, redacted, runTurn, awaitTurn }) {
    if (!store || typeof store.load !== 'function' || typeof store.create !== 'function') {
      stats.failed += 1;
      return {
        ok: false,
        delivered: false,
        healed: false,
        code: 'NATIVE_STORE_UNAVAILABLE',
        host: 'native',
        workspace: route.workspace || null,
        originalSessionId: route.sessionId || null,
        requestedSessionId: route.sessionId || null,
        resolvedSessionId: null,
        redacted,
        error: 'Native SessionStore 未挂载，无法执行内置会话投递',
      };
    }

    const originalSid = route.sessionId || null;
    const loaded = originalSid ? store.load(originalSid) : null;
    let resolvedSid = originalSid;
    let healed = false;
    let healAction = null;
    let healReason = null;

    if (!loaded) {
      if (!route.autoHeal) {
        stats.failed += 1;
        return {
          ok: false,
          delivered: false,
          healed: false,
          code: 'SESSION_NOT_FOUND',
          host: 'native',
          workspace: route.workspace || null,
          originalSessionId: originalSid,
          requestedSessionId: originalSid,
          resolvedSessionId: null,
          redacted,
          error: `Native 会话不存在（${originalSid || 'empty'}）且已关闭 autoHeal`,
        };
      }
      const cwd = route.workspace || (config && config.workspace) || process.cwd();
      const header = store.create(cwd, null, {});
      resolvedSid = String(header && header.id ? header.id : '');
      healed = true;
      healAction = 'created-native-session';
      healReason = originalSid ? 'session-not-found' : 'no-session-specified';
      try {
        store.append(resolvedSid, 'event', {
          kind: 'federation-session-healed',
          title: cleanTitle || null,
          from: fromPeer,
          originalSessionId: originalSid,
          workspace: route.workspace || cwd,
          at: nowIso(),
        });
      } catch {}
    }

    const headerPrefix = cleanTitle ? `【${cleanTitle} · 来自 ${fromPeer}】\n` : (fromPeer && fromPeer !== 'native' ? `【来自 ${fromPeer}】\n` : '');
    const formattedText = headerPrefix + cleanMessage;

    let channel = 'native-frame';
    let steered = false;
    let turnTriggered = false;
    let turnResult = null;
    let steerReceipt = null;

    if (isNativeTurnActive(resolvedSid) && harnessRuntime && typeof harnessRuntime.steer === 'function') {
      steerReceipt = harnessRuntime.steer(resolvedSid, formattedText, { source: 'federation:' + fromPeer });
      steered = Boolean(steerReceipt && steerReceipt.ok);
      channel = 'native-steer';
    } else {
      store.append(resolvedSid, 'user', {
        text: formattedText,
        meta: {
          federation: true,
          from: fromPeer,
          kind,
          title: cleanTitle || null,
          workspace: route.workspace || null,
          healed,
          ...(metadata && typeof metadata === 'object' ? metadata : {}),
        },
      });
      if (runTurn !== false && harnessRuntime && typeof harnessRuntime.runTurn === 'function') {
        const canRun = !loop || !loop.llm || typeof loop.llm.ready !== 'function' || loop.llm.ready();
        if (canRun) {
          turnTriggered = true;
          channel = 'native-turn';
          // origin：标明这一回合是联邦投递触发的（提示音据此默认不响「任务完成」，见 docs/notify-api.md §7）
          const p = Promise.resolve().then(() => harnessRuntime.runTurn(resolvedSid, null, { origin: 'federation' }));
          if (awaitTurn === true) {
            try { turnResult = await p; } catch (e) { turnResult = { ok: false, error: redactHome(String(e.message || e)) }; }
          } else {
            p.catch(() => {});
          }
        }
      }
    }

    updateRouteMapping({
      host: 'native',
      workspace: route.workspace || (config && config.workspace) || '',
      resolvedSessionId: resolvedSid,
      originalSessionId: originalSid,
      healed,
    });
    stats.succeeded += 1;
    if (healed) stats.healed += 1;

    const out = {
      ok: true,
      delivered: true,
      host: 'native',
      channel,
      healed,
      healAction,
      healReason,
      workspace: route.workspace || (config && config.workspace) || null,
      originalSessionId: originalSid,
      requestedSessionId: originalSid,
      resolvedSessionId: resolvedSid,
      steered,
      turnTriggered,
      ...(steerReceipt ? { steerReceipt } : {}),
      ...(turnResult ? { turnResult } : {}),
      redacted,
    };
    recordDeliverySummary({
      host: 'native',
      ok: true,
      healed,
      channel,
      workspace: out.workspace,
      originalSessionId: originalSid,
      resolvedSessionId: resolvedSid,
    });
    return out;
  }

  function resolveAurabotService() {
    if (aurabotProviderRef) {
      try {
        const s = aurabotProviderRef();
        if (s) return s;
      } catch { /* ignore */ }
    }
    return null;
  }

  function isKernelAurabotReady() {
    return Boolean(kernel && typeof kernel.isReady === 'function' && kernel.isReady() && typeof kernel.aurabotApiWithStatus === 'function');
  }

  function resolveOutboxService() {
    if (!outboxProviderRef) return null;
    try { return outboxProviderRef() || null; } catch { return null; }
  }

  function resolveAurabotTarget(route, metadata) {
    const m = metadata && typeof metadata === 'object' ? metadata : {};
    const direct = String(m.target || m.chatId || m.replyTarget || route.sessionId || '').trim();
    if (direct && /^(?:group|private):\d+$/.test(direct)) return direct;
    if (m.groupId && /^\d+$/.test(String(m.groupId).trim())) return 'group:' + String(m.groupId).trim();
    if (m.userId && /^\d+$/.test(String(m.userId).trim())) return 'private:' + String(m.userId).trim();
    return '';
  }

  async function deliverAurabot({ route, cleanMessage, cleanTitle, fromPeer, kind, metadata, correlationId, redacted, skipInboxFallback }) {
    const svc = resolveAurabotService();
    const target = resolveAurabotTarget(route, metadata);
    const hasRustKernel = isKernelAurabotReady();
    const outboxSvc = resolveOutboxService();
    const canSend = Boolean((svc && typeof svc.send === 'function') || hasRustKernel || (outboxSvc && typeof outboxSvc.send === 'function' && target));

    if (!canSend) {
      stats.queuedOffline += 1;
      const queued = skipInboxFallback
        ? { queued: false, messageId: null }
        : await queueOfflineToInbox({
            fromPeer,
            targetHost: 'aurabot',
            kind,
            title: cleanTitle,
            message: cleanMessage,
            workspace: route.workspace,
            sessionId: target || route.sessionId,
            correlationId,
            metadata,
          });
      const out = {
        ok: false,
        delivered: false,
        healed: false,
        queuedToInbox: queued.queued,
        inboxMessageId: queued.messageId,
        code: 'AURABOT_UNAVAILABLE',
        host: 'aurabot',
        workspace: route.workspace || null,
        originalSessionId: target || route.sessionId || null,
        requestedSessionId: target || route.sessionId || null,
        resolvedSessionId: null,
        redacted,
        error: 'Pure-Rust AuraBot 引擎或出站通道未就绪，消息已入队联邦信箱',
      };
      recordDeliverySummary({ host: 'aurabot', ok: false, code: 'AURABOT_UNAVAILABLE', queuedToInbox: out.queuedToInbox });
      return out;
    }

    try {
      let res = null;
      let channel = 'aurabot-rust-send';
      const sendArgs = target ? { target, text: cleanMessage } : { text: cleanMessage };

      if (svc && typeof svc.send === 'function') {
        channel = 'aurabot-send';
        res = await svc.send(sendArgs);
      } else if (hasRustKernel) {
        channel = 'aurabot-rust-send';
        const kr = await kernel.aurabotApiWithStatus('POST', 'test-send', sendArgs, execTimeoutMs);
        if (kr && kr.ok && kr.body && kr.body.ok !== false) {
          res = { ok: true, ...(kr.body || {}) };
        } else {
          res = {
            ok: false,
            error: (kr && kr.body && (kr.body.error || kr.body.message)) || (kr && kr.error) || 'Rust AuraBot 发送失败',
          };
        }
      } else if (outboxSvc && typeof outboxSvc.send === 'function' && target) {
        channel = 'aurabot-outbox';
        res = await outboxSvc.send(target, cleanMessage);
      }

      if (res && res.ok === true) {
        const resolved = target || 'private:owner';
        stats.succeeded += 1;
        const out = {
          ok: true,
          delivered: true,
          healed: false,
          host: 'aurabot',
          channel,
          workspace: route.workspace || null,
          originalSessionId: target || route.sessionId || null,
          requestedSessionId: target || route.sessionId || null,
          resolvedSessionId: resolved,
          redacted,
          receipt: res,
        };
        recordDeliverySummary({ host: 'aurabot', ok: true, channel, resolvedSessionId: resolved });
        return out;
      }
      stats.failed += 1;
      const out = {
        ok: false,
        delivered: false,
        healed: false,
        queuedToInbox: false,
        code: 'AURABOT_SEND_REJECTED',
        host: 'aurabot',
        workspace: route.workspace || null,
        originalSessionId: target || route.sessionId || null,
        requestedSessionId: target || route.sessionId || null,
        resolvedSessionId: null,
        redacted,
        error: String((res && (res.message || res.error)) || 'Aurabot 拒绝发送（白名单或开关限制）'),
        receipt: res || null,
      };
      recordDeliverySummary({ host: 'aurabot', ok: false, code: 'AURABOT_SEND_REJECTED' });
      return out;
    } catch (e) {
      stats.failed += 1;
      const out = {
        ok: false,
        delivered: false,
        healed: false,
        queuedToInbox: false,
        code: 'AURABOT_SEND_ERROR',
        host: 'aurabot',
        workspace: route.workspace || null,
        originalSessionId: target || route.sessionId || null,
        requestedSessionId: target || route.sessionId || null,
        resolvedSessionId: null,
        redacted,
        error: redactHome(String((e && e.message) || e)).slice(0, 260),
      };
      recordDeliverySummary({ host: 'aurabot', ok: false, code: 'AURABOT_SEND_ERROR' });
      return out;
    }
  }

  /**
   * 统一跨宿主真实会话投递入口（含找不到会话 ID 时的自动工作区自愈拉起）。
   */
  async function deliverToHostSession(input = {}) {
    const o = input && typeof input === 'object' ? input : {};
    stats.totalDeliveries += 1;

    if (isReadonly()) {
      stats.rejectedReadonly += 1;
      return {
        ok: false,
        delivered: false,
        healed: false,
        status: 'rejected',
        reason: 'UNAVAILABLE',
        code: 'SOUL_READONLY',
        service: 'online',
        error: '只读模式下禁止向宿主会话真实投递或自愈拉起会话',
      };
    }

    // Wave 7 硬隔离断言：协调作业/执行意图严禁泄漏到旧版会话直投路由
    if (isWave7CoordinationInput(o)) {
      stats.rejectedWave7 += 1;
      return {
        ok: false,
        delivered: false,
        healed: false,
        statusCode: 403,
        code: 'WAVE7_SESSION_ROUTE_FORBIDDEN',
        error: 'Wave 7 跨宿主协调作业严禁进入旧版会话直投路由，请经协调引擎处理',
      };
    }

    const targetHost = normalizeHostId(o.host || o.targetHost || o.toPeer);
    if (!targetHost) {
      stats.failed += 1;
      return { ok: false, delivered: false, healed: false, code: 'INVALID_HOST', error: '缺少合法的目标宿主 host / targetHost' };
    }

    const rawMessage = o.message ?? o.body ?? o.text ?? '';
    const msgSan = sanitizeText(rawMessage, 16000);
    if (!msgSan.value.trim()) {
      stats.failed += 1;
      return { ok: false, delivered: false, healed: false, code: 'EMPTY_MESSAGE', error: '投递消息正文 message/body 不能为空' };
    }
    const titleSan = sanitizeText(o.title ?? '', 200);
    const redacted = Boolean(msgSan.changed || titleSan.changed);
    const fromPeer = String(o.from || o.fromPeer || 'agent-soul').trim() || 'agent-soul';
    const kind = String(o.kind || 'message').trim() || 'message';

    const route = resolveRoute({
      host: targetHost,
      workspace: o.workspace,
      projectId: o.projectId,
      workspaceId: o.workspaceId,
      sessionId: o.sessionId,
      autoHeal: o.autoHeal,
    });

    if (targetHost === 'antigravity') {
      return deliverAntigravity({
        route,
        cleanMessage: msgSan.value,
        cleanTitle: titleSan.value,
        fromPeer,
        kind,
        metadata: o.metadata,
        correlationId: o.correlationId,
        redacted,
        skipInboxFallback: o.skipInboxFallback === true,
      });
    }

    if (targetHost === 'dsh') {
      return deliverDsh({
        route,
        cleanMessage: msgSan.value,
        cleanTitle: titleSan.value,
        fromPeer,
        kind,
        metadata: o.metadata,
        correlationId: o.correlationId,
        redacted,
        skipInboxFallback: o.skipInboxFallback === true,
      });
    }

    if (targetHost === 'native') {
      return deliverNative({
        route,
        cleanMessage: msgSan.value,
        cleanTitle: titleSan.value,
        fromPeer,
        kind,
        metadata: o.metadata,
        redacted,
        runTurn: o.runTurn !== false,
        awaitTurn: o.awaitTurn === true,
      });
    }

    if (targetHost === 'aurabot') {
      return deliverAurabot({
        route,
        cleanMessage: msgSan.value,
        cleanTitle: titleSan.value,
        fromPeer,
        kind,
        metadata: o.metadata,
        correlationId: o.correlationId,
        redacted,
        skipInboxFallback: o.skipInboxFallback === true,
      });
    }

    // 其它平台宿主（claude-code / codex / zcode 等）：若在线且支持 federation/deliver 则直推，否则诚实入队信箱
    const online = findOnlineHost(targetHost);
    if (online && hasCap(online, 'federation')) {
      try {
        const res = await execHost(online.id, 'federation', 'deliver', {
          workspace: route.workspace || null,
          sessionId: route.sessionId || null,
          message: {
            fromPeer,
            toPeer: targetHost,
            kind,
            title: titleSan.value,
            body: msgSan.value,
            metadata: o.metadata || null,
          },
        });
        if (!res || res.ok !== false) {
          const resolvedSid = String((res && (res.resolvedSessionId || res.sessionId)) || route.sessionId || '').trim() || null;
          if (resolvedSid) {
            updateRouteMapping({ host: targetHost, workspace: route.workspace, resolvedSessionId: resolvedSid, originalSessionId: route.sessionId || null, healed: Boolean(res && res.healed) });
          }
          stats.succeeded += 1;
          return {
            ok: true,
            delivered: true,
            host: targetHost,
            hostId: online.id,
            channel: 'federation/deliver',
            healed: Boolean(res && res.healed),
            workspace: route.workspace || null,
            originalSessionId: route.sessionId || null,
            requestedSessionId: route.sessionId || null,
            resolvedSessionId: resolvedSid,
            redacted,
            receipt: res || null,
          };
        }
      } catch { /* fall through to offline inbox queue */ }
    }

    stats.queuedOffline += 1;
    const queued = o.skipInboxFallback === true
      ? { queued: false, messageId: null }
      : await queueOfflineToInbox({
          fromPeer,
          targetHost,
          kind,
          title: titleSan.value,
          message: msgSan.value,
          workspace: route.workspace,
          sessionId: route.sessionId,
          correlationId: o.correlationId,
          metadata: o.metadata,
        });
    const out = {
      ok: false,
      delivered: false,
      healed: false,
      queuedToInbox: queued.queued,
      inboxMessageId: queued.messageId,
      code: 'HOST_OFFLINE',
      host: targetHost,
      workspace: route.workspace || null,
      originalSessionId: route.sessionId || null,
      requestedSessionId: route.sessionId || null,
      resolvedSessionId: null,
      redacted,
      error: `目标宿主 ${targetHost} 当前离线或不支持实时会话推送，已落盘入队联邦信箱`,
    };
    recordDeliverySummary({ host: targetHost, ok: false, code: 'HOST_OFFLINE', workspace: out.workspace, queuedToInbox: out.queuedToInbox });
    return out;
  }

  function getHostWorkspaces() {
    const hw = {};
    for (const [k, v] of hostConfigs.entries()) {
      const online = (k === 'antigravity' || k === 'dsh') ? findOnlineHost(k) : null;
      hw[k] = {
        ...v,
        online: k === 'native'
          ? Boolean(store)
          : (k === 'aurabot' ? Boolean(resolveAurabotService() || isKernelAurabotReady() || resolveOutboxService()) : Boolean(online)),
        liveHostId: online ? online.id : null,
        liveSessionId: online && online.state ? (online.state.sessionId || null) : null,
      };
    }
    return {
      ok: true,
      hostWorkspaces: hw,
      routes: [...workspaceSessionMap.values()].map((r) => ({ ...r })),
      recentDeliveries: recentDeliveries.slice(-20).reverse(),
      stats: { ...stats },
    };
  }

  return {
    deliverToHostSession,
    configureHostWorkspace,
    getHostWorkspaces,
    resolveRoute,
    updateRouteMapping,
    setFederationMesh(m) {
      meshRef = m || null;
    },
    setAurabotProvider(fn) {
      aurabotProviderRef = typeof fn === 'function' ? fn : null;
    },
    setOutboxProvider(fn) {
      outboxProviderRef = typeof fn === 'function' ? fn : null;
    },
    files: Object.freeze({ routesFile }),
  };
}
