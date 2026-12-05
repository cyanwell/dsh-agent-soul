/**
 * agy-agent-soul-bridge —— Antigravity 宿主侧的控制通道桥接（对标 dsh-agent-soul-bridge）
 *
 * 职责：
 *   1. 长连接 ws://127.0.0.1:7310/control，hello 自报 host="antigravity" 与真实能力
 *   2. 监听本地回环 http://127.0.0.1:7319（内存态），接收 Antigravity hooks 推来的会话/LS 上下文
 *      并向 v4 上报 state（注意：ANTIGRAVITY_CSRF_TOKEN 仅驻留内存，绝不写盘）
 *   3. 响应 v4 发来的 exec（agy-sessions/list, agy-sessions/read, agy-session/get|create），每条必回 result
 *   4. 断线指数退避重连（1s -> 2s -> ... -> 30s）
 */

import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { connectWs } from '../dsh-agent-soul-bridge/ws.js';

// ★ 2026-12-02 复核修（PR #37）：兼容源码树与安装包（app/<ver>/src）两种目录布局。
async function loadAntigravityModule() {
  const here = path.dirname(fileURLToPath(import.meta.url));
  const cands = [path.resolve(here, '../../src/migrate/antigravity.mjs')];
  try {
    const ver = fs.readFileSync(path.resolve(here, '../../app/current.txt'), 'utf8').trim();
    if (ver && !/[\\/]|\.\./.test(ver)) cands.push(path.resolve(here, '../../app', ver, 'src/migrate/antigravity.mjs'));
  } catch { /* 不是安装包布局 */ }
  for (const c of cands) if (fs.existsSync(c)) return import(pathToFileURL(c).href);
  throw new Error('找不到 src/migrate/antigravity.mjs（试过：' + cands.join(' ; ') + '）');
}
const {
  defaultAntigravityRoot,
  listAntigravityConversations,
  resolveTranscriptPath,
  readAntigravityTranscript,
  toAgyFrames,
} = await loadAntigravityModule();

async function loadAgySyncModule() {
  const here = path.dirname(fileURLToPath(import.meta.url));
  const cands = [path.resolve(here, '../../tools/agy-sync.mjs')];
  try {
    const ver = fs.readFileSync(path.resolve(here, '../../app/current.txt'), 'utf8').trim();
    if (ver && !/[\\/]|\.\./.test(ver)) cands.push(path.resolve(here, '../../app', ver, 'tools/agy-sync.mjs'));
  } catch {}
  for (const c of cands) if (fs.existsSync(c)) return import(pathToFileURL(c).href);
  return null;
}
const agySyncMod = await loadAgySyncModule();
const syncAntigravity = agySyncMod && typeof agySyncMod.syncAntigravity === 'function' ? agySyncMod.syncAntigravity : null;

const VERSION = '0.1.0';
const TAG = '[agy-bridge]';
const CONTROL_URL = process.env.SOUL_CONTROL_URL || 'ws://127.0.0.1:7310/control';
const BRIDGE_PORT = Number(process.env.AGY_BRIDGE_PORT) || 7319;
const DATA_DIR = process.env.AGENT_SOUL_DATA || path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../data');
const LOCK_FILE = path.join(DATA_DIR, 'agy-bridge.lock');

function pidAlive(pid) {
  if (!Number.isInteger(pid) || pid <= 0 || pid === process.pid) return false;
  try { process.kill(pid, 0); return true; } catch { return false; }
}

function acquireSingleLock() {
  try {
    if (fs.existsSync(LOCK_FILE)) {
      const prev = JSON.parse(fs.readFileSync(LOCK_FILE, 'utf8'));
      if (pidAlive(Number(prev?.pid))) {
        return { ok: false, pid: prev.pid };
      }
    }
  } catch {}
  try {
    fs.mkdirSync(path.dirname(LOCK_FILE), { recursive: true });
    fs.writeFileSync(LOCK_FILE, JSON.stringify({ pid: process.pid, port: BRIDGE_PORT, at: new Date().toISOString() }), 'utf8');
  } catch {}
  return { ok: true };
}

function releaseLock() {
  try {
    if (fs.existsSync(LOCK_FILE)) {
      const prev = JSON.parse(fs.readFileSync(LOCK_FILE, 'utf8'));
      if (Number(prev?.pid) === process.pid) fs.rmSync(LOCK_FILE, { force: true });
    }
  } catch {}
}

const runtime = {
  lsAddress: process.env.ANTIGRAVITY_LS_ADDRESS || null,
  csrfToken: process.env.ANTIGRAVITY_CSRF_TOKEN || null,
  conversationId: process.env.ANTIGRAVITY_CONVERSATION_ID || null,
  projectId: process.env.ANTIGRAVITY_PROJECT_ID || null,
  title: null,
  stepCount: null,
  stateVia: 'boot',
  lastStateAt: null,
  lastSyncAt: null,
  lastSyncFrames: 0,
  lastSyncError: null,
};

let syncInFlight = false;
async function runIncrementalAgySync(why = 'timer') {
  if (!syncAntigravity || stopping || syncInFlight) return;
  syncInFlight = true;
  try {
    const res = await syncAntigravity({ quiet: true, timeoutMs: 12000 });
    runtime.lastSyncAt = new Date().toISOString();
    runtime.lastSyncFrames = Number(res && res.framesWritten) || 0;
    runtime.lastSyncError = null;
    if (runtime.lastSyncFrames > 0) {
      console.log(`${TAG} synced ${res.syncedConversations} conversations (+${runtime.lastSyncFrames} frames, via ${why})`);
    }
  } catch (e) {
    runtime.lastSyncError = String((e && e.message) || e).slice(0, 200);
    console.error(`${TAG} agy-sync failed (${why}): ${runtime.lastSyncError}`);
  } finally {
    syncInFlight = false;
  }
}

let ws = null;
let wsReady = false;
let backoffMs = 1000;
let reconnectTimer = null;
let stopping = false;

export function buildHello() {
  // ★ 2026-12-02：显式声明 Antigravity 真实能力矩阵 —— 支持只读状态/会话感知/MCP/会话投递与自愈，
  //   明确声明不支持 events/subscribe、followup、context/surgery，消除虚假故障计数风暴。
  const capabilities = {
    mcp: true,
    sessionSync: true,
    hostStatus: true,
    controlChannel: true,
    sessionDeliver: true,
    'agy-session/deliver': true,
    eventsSubscribe: false,
    'events/subscribe': false,
    events: false,
    followup: false,
    activeWake: false,
    contextSurgery: false,
    'context/surgery': false,
    pruner: false,
    huanqi: false,
  };
  return {
    type: 'hello',
    host: 'antigravity',
    caps: ['agy-sessions', 'agy-session'],
    capabilities,
    meta: {
      plugin: 'agy-agent-soul-bridge',
      version: VERSION,
      pid: process.pid,
      stubs: [],
      capabilities,
      runtime: 'antigravity',
      bridgePort: BRIDGE_PORT,
      note: 'Antigravity SQLite + transcript + ConversationService bridge (status/session/deliver + MCP)',
    },
  };
}

function refreshLatestFromDb() {
  try {
    const res = listAntigravityConversations(defaultAntigravityRoot());
    if (res.ok && res.conversations.length) {
      const target = runtime.conversationId
        ? res.conversations.find((c) => c.conversationId === runtime.conversationId) || res.conversations[0]
        : res.conversations[0];
      if (target) {
        if (!runtime.conversationId) runtime.conversationId = target.conversationId;
        runtime.title = target.title || target.preview || null;
        runtime.stepCount = target.stepCount;
      }
    }
  } catch {}
}

function sendState(via) {
  if (!ws || !ws.open || !wsReady) return false;
  refreshLatestFromDb();
  if (!runtime.conversationId) return false;
  const msg = {
    type: 'state',
    sessionId: 'agy-' + runtime.conversationId,
    sessionTitle: runtime.title || null,
    isSub: false,
    step: runtime.stepCount,
    contextTokens: null,
    contextWindow: null,
    watermarkSource: null,
    stateVia: via || runtime.stateVia || 'antigravity-sqlite',
    fallback: false,
  };
  return ws.send(msg);
}

export async function callConversationService(method, body, opts = {}) {
  const rt = opts.runtime || runtime;
  const fetchFn = typeof opts.fetchImpl === 'function' ? opts.fetchImpl : fetch;
  if (!rt.lsAddress || !rt.csrfToken) {
    const err = new Error('ANTIGRAVITY_LS_ADDRESS or ANTIGRAVITY_CSRF_TOKEN unavailable in bridge memory');
    err.stage = 'ls_unavailable';
    err.code = 'LS_UNAVAILABLE';
    throw err;
  }
  const url = `http://${rt.lsAddress}/product.v1.ConversationService/${method}`;
  const res = await fetchFn(url, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'Connect-Protocol-Version': '1',
      'x-antigravity-csrf-token': rt.csrfToken,
    },
    body: JSON.stringify(body || {}),
    signal: AbortSignal.timeout(Number(opts.timeoutMs) || 8000),
  });
  const text = await res.text();
  if (!res.ok) {
    const err = new Error(`ConversationService/${method} HTTP ${res.status}: ${text.slice(0, 200)}`);
    err.stage = 'ls_http_error';
    err.status = res.status;
    err.responseText = text.slice(0, 400);
    throw err;
  }
  return text ? JSON.parse(text) : {};
}

function isConversationArchivedOrInvalid(conv) {
  if (!conv || typeof conv !== 'object') return true;
  const target = conv.conversation && typeof conv.conversation === 'object' ? conv.conversation : conv;
  if (target.archived === true || target.deleted === true || target.isArchived === true) return true;
  const st = String(target.status || target.state || '').trim().toLowerCase();
  return st === 'archived' || st === 'deleted' || st === 'closed' || st === 'expired';
}

function isMissingConversationError(err) {
  if (!err) return false;
  if (Number(err.status) === 404) return true;
  const msg = String(err.message || '') + ' ' + String(err.responseText || '');
  return /\b404\b|not[_ -]?found|no[_ -]?such|does not exist|archived|deleted|unknown conversation/i.test(msg);
}

/**
 * Antigravity 会话真实投递与自愈拉起：
 *   1. 若 lsAddress / csrfToken 未就绪，诚实回传 { ok: false, delivered: false, stage: 'ls_unavailable' }；
 *   2. 若指定了 sessionId，先调 GetConversation 校验会话是否存在且未归档，存在且支持直推时优先 UpdateConversation 投递；
 *   3. 若目标会话不存在/已归档/无法直推且 autoHeal !== false，自动在指定 projectId/工作区调用 CreateConversation
 *      携带上下文说明 + 原消息 prompt 拉起全新会话承接，回传结构化自愈回执！
 */
export async function deliverAgySession(args = {}, deps = {}) {
  const a = args && typeof args === 'object' ? args : {};
  const rt = deps.runtime || runtime;
  const callSvc = typeof deps.callService === 'function'
    ? deps.callService
    : (method, body) => callConversationService(method, body, { runtime: rt, fetchImpl: deps.fetchImpl, timeoutMs: deps.timeoutMs });

  const requestedSessionId = String(a.sessionId || a.conversationId || '').trim();
  const rawCid = requestedSessionId.replace(/^agy-/, '').trim();
  const workspace = String(a.workspace || '').trim();
  const targetProjectId = String(a.projectId || workspace || rt.projectId || '').trim();
  const promptText = String(a.message ?? a.text ?? '').trim();
  const autoHeal = a.autoHeal !== false;

  if (!promptText) {
    return {
      ok: false,
      delivered: false,
      healed: false,
      stage: 'args',
      code: 'EMPTY_MESSAGE',
      requestedSessionId: requestedSessionId || null,
      originalSessionId: requestedSessionId || null,
      resolvedSessionId: null,
      workspace: workspace || null,
      projectId: targetProjectId || null,
      error: 'missing message/text for agy-session/deliver',
    };
  }

  if (!deps.callService && (!rt.lsAddress || !rt.csrfToken)) {
    return {
      ok: false,
      delivered: false,
      healed: false,
      stage: 'ls_unavailable',
      code: 'LS_UNAVAILABLE',
      requestedSessionId: requestedSessionId || null,
      originalSessionId: requestedSessionId || null,
      resolvedSessionId: null,
      workspace: workspace || null,
      projectId: targetProjectId || null,
      error: 'ANTIGRAVITY_LS_ADDRESS or ANTIGRAVITY_CSRF_TOKEN unavailable in bridge memory',
    };
  }

  let healReason = '';

  if (rawCid) {
    let conv = null;
    let getErr = null;
    try {
      conv = await callSvc('GetConversation', { conversationId: rawCid });
    } catch (e) {
      getErr = e;
    }

    if (getErr) {
      if (getErr.stage === 'ls_unavailable') {
        return {
          ok: false,
          delivered: false,
          healed: false,
          stage: 'ls_unavailable',
          code: 'LS_UNAVAILABLE',
          requestedSessionId,
          originalSessionId: requestedSessionId,
          resolvedSessionId: null,
          workspace: workspace || null,
          projectId: targetProjectId || null,
          error: getErr.message || 'LS unavailable',
        };
      }
      const missing = isMissingConversationError(getErr);
      if (!autoHeal) {
        return {
          ok: false,
          delivered: false,
          healed: false,
          stage: missing ? 'session_not_found' : (getErr.stage || 'ls_http_error'),
          code: missing ? 'SESSION_NOT_FOUND' : 'AGY_GET_FAILED',
          requestedSessionId,
          originalSessionId: requestedSessionId,
          resolvedSessionId: null,
          workspace: workspace || null,
          projectId: targetProjectId || null,
          error: getErr.message || String(getErr),
        };
      }
      healReason = missing ? 'session-not-found' : 'get-conversation-failed';
    } else if (isConversationArchivedOrInvalid(conv)) {
      if (!autoHeal) {
        return {
          ok: false,
          delivered: false,
          healed: false,
          stage: 'session_archived',
          code: 'SESSION_ARCHIVED',
          requestedSessionId,
          originalSessionId: requestedSessionId,
          resolvedSessionId: null,
          workspace: workspace || null,
          projectId: targetProjectId || null,
          error: `conversation ${rawCid} is archived or inactive`,
        };
      }
      healReason = 'session-archived';
    } else {
      // 目标会话存在且活跃：优先尝试通过 UpdateConversation 直推该会话
      try {
        const updBody = {
          conversationId: rawCid,
          prompt: [{ text: promptText }],
          ...(a.title ? { title: String(a.title).slice(0, 120) } : {}),
          ...(a.metadata && typeof a.metadata === 'object' ? { metadata: a.metadata } : {}),
        };
        const upd = await callSvc('UpdateConversation', updBody);
        if (upd && upd.ok === false) {
          throw new Error(upd.error || upd.reason || 'UpdateConversation rejected prompt delivery');
        }
        rt.conversationId = rawCid;
        if (typeof deps.onStateUpdated === 'function') deps.onStateUpdated('agy-session-deliver');
        const convObj = conv.conversation && typeof conv.conversation === 'object' ? conv.conversation : conv;
        return {
          ok: true,
          delivered: true,
          healed: false,
          healAction: null,
          healReason: null,
          requestedSessionId,
          originalSessionId: requestedSessionId,
          resolvedSessionId: rawCid,
          workspace: workspace || null,
          projectId: targetProjectId || convObj?.projectId || null,
          method: 'UpdateConversation',
          data: upd,
        };
      } catch (updErr) {
        if (updErr && updErr.stage === 'ls_unavailable') {
          return {
            ok: false,
            delivered: false,
            healed: false,
            stage: 'ls_unavailable',
            code: 'LS_UNAVAILABLE',
            requestedSessionId,
            originalSessionId: requestedSessionId,
            resolvedSessionId: null,
            workspace: workspace || null,
            projectId: targetProjectId || null,
            error: updErr.message || 'LS unavailable',
          };
        }
        if (!autoHeal) {
          return {
            ok: false,
            delivered: false,
            healed: false,
            stage: (updErr && updErr.stage) || 'deliver_failed',
            code: 'AGY_UPDATE_FAILED',
            requestedSessionId,
            originalSessionId: requestedSessionId,
            resolvedSessionId: null,
            workspace: workspace || null,
            projectId: targetProjectId || null,
            error: (updErr && updErr.message) || String(updErr),
          };
        }
        healReason = 'direct-deliver-unsupported';
      }
    }
  } else {
    if (!autoHeal) {
      return {
        ok: false,
        delivered: false,
        healed: false,
        stage: 'args',
        code: 'SESSION_REQUIRED',
        requestedSessionId: null,
        originalSessionId: null,
        resolvedSessionId: null,
        workspace: workspace || null,
        projectId: targetProjectId || null,
        error: 'missing sessionId and autoHeal is disabled',
      };
    }
    healReason = 'no-session-specified';
  }

  // 自愈链路：在指定 projectId / 工作区拉起全新 Antigravity 会话并立即执行 prompt
  const healContextNote = rawCid
    ? `[AgentSoul 跨平台自愈承接] 目标会话 ${requestedSessionId} 不可用（${healReason}），已在指定工作区 ${workspace || targetProjectId || 'default'} 自动拉起新会话承接：\n\n`
    : '';
  const createBody = {
    ...(targetProjectId ? { projectId: targetProjectId } : {}),
    title: String(a.title || (a.from ? `[${a.from}] 跨平台协作` : 'AgentSoul 跨平台协作')).slice(0, 120),
    tags: Array.isArray(a.tags) && a.tags.length
      ? a.tags.map((t) => String(t)).slice(0, 12)
      : ['agent-soul', 'federation', ...(a.kind ? [String(a.kind)] : [])],
    prompt: [{ text: healContextNote + promptText }],
  };

  try {
    const created = await callSvc('CreateConversation', createBody);
    const createdId = String(
      created?.id || created?.conversationId || created?.conversation?.id || ''
    ).trim();
    if (!createdId) {
      return {
        ok: false,
        delivered: false,
        healed: false,
        stage: 'create_missing_id',
        code: 'CREATE_MISSING_ID',
        requestedSessionId: requestedSessionId || null,
        originalSessionId: requestedSessionId || null,
        resolvedSessionId: null,
        workspace: workspace || null,
        projectId: targetProjectId || null,
        error: 'CreateConversation returned no conversation id',
        data: created,
      };
    }
    rt.conversationId = createdId;
    if (targetProjectId && !rt.projectId) rt.projectId = targetProjectId;
    if (typeof deps.onStateUpdated === 'function') deps.onStateUpdated('agy-session-deliver');
    return {
      ok: true,
      delivered: true,
      healed: true,
      healAction: 'created-in-workspace',
      healReason: healReason || 'created-new-session',
      requestedSessionId: requestedSessionId || null,
      originalSessionId: requestedSessionId || null,
      resolvedSessionId: createdId,
      workspace: workspace || null,
      projectId: targetProjectId || created?.projectId || null,
      method: 'CreateConversation',
      data: created,
    };
  } catch (createErr) {
    return {
      ok: false,
      delivered: false,
      healed: false,
      stage: (createErr && createErr.stage) || 'create_failed',
      code: (createErr && createErr.code) || 'AGY_CREATE_FAILED',
      requestedSessionId: requestedSessionId || null,
      originalSessionId: requestedSessionId || null,
      resolvedSessionId: null,
      workspace: workspace || null,
      projectId: targetProjectId || null,
      error: (createErr && createErr.message) || String(createErr),
    };
  }
}

export async function handleExec(msg, deps = {}) {
  const { id, cap, action, args = {} } = msg;
  const replyFn = typeof deps.reply === 'function'
    ? deps.reply
    : (ok, payload) => {
        if (!ws || !ws.open) return;
        ws.send({ type: 'result', id, ok, ...payload });
      };
  const reply = (ok, payload) => replyFn(ok, payload);
  try {
    if (cap === 'agy-sessions' && action === 'list') {
      const r = listAntigravityConversations(defaultAntigravityRoot());
      if (!r.ok) return reply(false, { error: r.error || 'sqlite unreadable', stage: 'sqlite' });
      const items = r.conversations.map((c) => ({
        id: 'agy-' + c.conversationId,
        rawId: c.conversationId,
        title: c.title || c.preview || '',
        stepCount: c.stepCount,
        workspace: c.workspaceUris,
        status: c.status,
        lastModifiedTime: c.lastModifiedTime,
      }));
      return reply(true, { data: { ok: true, total: items.length, items } });
    }
    if (cap === 'agy-sessions' && action === 'read') {
      const rawSid = String(args.sessionId || '').replace(/^agy-/, '').trim();
      if (!rawSid) return reply(false, { error: 'missing sessionId', stage: 'args' });
      const tPath = resolveTranscriptPath(rawSid, defaultAntigravityRoot());
      if (!tPath) return reply(false, { error: 'transcript not found for ' + rawSid, stage: 'transcript' });
      const { records, badLines } = readAntigravityTranscript(tPath);
      const { frames } = toAgyFrames(records, { sinceStepIndex: Number.isFinite(args.sinceStepIndex) ? args.sinceStepIndex : -1 });
      const limit = Number.isFinite(args.limit) && args.limit > 0 ? Math.min(args.limit, 2000) : 400;
      return reply(true, { data: { ok: true, sessionId: 'agy-' + rawSid, count: Math.min(frames.length, limit), total: frames.length, badLines, frames: frames.slice(-limit) } });
    }
    if (cap === 'agy-session' && action === 'get') {
      const cid = String(args.conversationId || runtime.conversationId || '').replace(/^agy-/, '').trim();
      if (!cid) return reply(false, { error: 'missing conversationId', stage: 'args' });
      const data = await callConversationService('GetConversation', { conversationId: cid }, deps);
      return reply(true, { data });
    }
    if (cap === 'agy-session' && action === 'create') {
      const body = { ...(args || {}) };
      if (!body.projectId && runtime.projectId) body.projectId = runtime.projectId;
      const data = await callConversationService('CreateConversation', body, deps);
      return reply(true, { data });
    }
    if (cap === 'agy-session' && action === 'deliver') {
      const data = await deliverAgySession(args, {
        ...deps,
        onStateUpdated: deps.onStateUpdated || ((via) => { try { sendState(via); } catch {} }),
      });
      return reply(true, { data });
    }
    if (cap === 'agy-session' && action === 'update') {
      const cid = String(args.conversationId || '').replace(/^agy-/, '').trim();
      if (!cid) return reply(false, { error: 'missing conversationId', stage: 'args' });
      const annotations = (args.annotations && typeof args.annotations === 'object') ? args.annotations : {};
      const data = await callConversationService('UpdateConversation', { conversationId: cid, annotations }, deps);
      return reply(true, { data });
    }
    if (cap === 'agy-session' && action === 'delete') {
      const cid = String(args.conversationId || '').replace(/^agy-/, '').trim();
      if (!cid) return reply(false, { error: 'missing conversationId', stage: 'args' });
      const data = await callConversationService('DeleteConversation', { conversationId: cid }, deps);
      return reply(true, { data });
    }
    return reply(false, {
      unsupported: true,
      reason: 'capability_unsupported',
      error: `unsupported capability/action: ${cap}/${action}`,
      stage: 'dispatch',
    });
  } catch (e) {
    return reply(false, { error: e?.message || String(e), stage: e?.stage || 'exec' });
  }
}

function scheduleReconnect() {
  if (stopping || reconnectTimer) return;
  const wait = backoffMs;
  backoffMs = Math.min(30000, backoffMs * 2);
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null;
    connect();
  }, wait);
  reconnectTimer.unref?.();
}

function connect() {
  if (stopping) return;
  wsReady = false;
  try {
    ws = connectWs(CONTROL_URL, {
      onopen() {
        backoffMs = 1000;
        ws.send(buildHello());
      },
      onmessage(raw) {
        let m;
        try { m = JSON.parse(raw); } catch { return; }
        if (m.type === 'welcome') {
          wsReady = true;
          sendState('welcome');
          return;
        }
        if (m.type === 'exec') {
          handleExec(m);
        }
      },
      onclose() {
        wsReady = false;
        scheduleReconnect();
      },
      onerror() {},
    });
  } catch {
    scheduleReconnect();
  }
}

function startLocalIntake() {
  const srv = http.createServer((req, res) => {
    const u = new URL(req.url || '/', 'http://127.0.0.1');
    if (req.method === 'GET' && u.pathname === '/health') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({
        ok: true,
        host: 'antigravity',
        pid: process.pid,
        wsConnected: !!(ws && ws.open && wsReady),
        conversationId: runtime.conversationId,
        lsReady: !!(runtime.lsAddress && runtime.csrfToken),
        lastStateAt: runtime.lastStateAt,
        lastSyncAt: runtime.lastSyncAt,
        lastSyncFrames: runtime.lastSyncFrames,
        lastSyncError: runtime.lastSyncError,
      }));
      return;
    }
    if (req.method === 'POST' && u.pathname === '/state') {
      let body = '';
      req.on('data', (c) => { body += c.toString('utf8'); if (body.length > 65536) req.destroy(); });
      req.on('end', () => {
        try {
          const j = JSON.parse(body || '{}');
          if (j.conversationId) runtime.conversationId = String(j.conversationId).replace(/^agy-/, '');
          if (j.lsAddress) runtime.lsAddress = String(j.lsAddress);
          if (j.csrfToken) runtime.csrfToken = String(j.csrfToken);
          if (j.projectId) runtime.projectId = String(j.projectId);
          if (j.stateVia) runtime.stateVia = String(j.stateVia);
          runtime.lastStateAt = new Date().toISOString();
          const sent = sendState(runtime.stateVia);
          res.writeHead(200, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: true, sent, wsConnected: !!(ws && ws.open && wsReady) }));
        } catch (e) {
          res.writeHead(400, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, error: e?.message || String(e) }));
        }
      });
      return;
    }
    res.writeHead(404);
    res.end('not found');
  });
  srv.on('error', (e) => {
    if (e && e.code === 'EADDRINUSE') {
      console.log(`${TAG} port ${BRIDGE_PORT} already in use, exiting duplicate instance`);
      releaseLock();
      process.exit(0);
    }
    console.error(TAG, 'local intake error:', e?.message || e);
  });
  return srv;
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isMain) {
  const lock = acquireSingleLock();
  if (!lock.ok) {
    console.log(`${TAG} already running (pid=${lock.pid})`);
    process.exit(0);
  }
  const srv = startLocalIntake();
  let hb = null;
  let syncTimer = null;
  let bootSyncTimer = null;
  const syncIntervalMs = Math.max(15000, Number(process.env.AGY_SYNC_INTERVAL_MS) || 60000);
  srv.listen(BRIDGE_PORT, '127.0.0.1', () => {
    connect();
    hb = setInterval(() => {
      if (ws && ws.open && wsReady) sendState('heartbeat');
    }, 30000);
    hb.unref?.();
    if (syncAntigravity) {
      bootSyncTimer = setTimeout(() => { runIncrementalAgySync('boot'); }, 5000);
      bootSyncTimer.unref?.();
      syncTimer = setInterval(() => { runIncrementalAgySync('interval'); }, syncIntervalMs);
      syncTimer.unref?.();
    }
  });

  const stop = () => {
    stopping = true;
    if (hb) clearInterval(hb);
    if (syncTimer) clearInterval(syncTimer);
    if (bootSyncTimer) clearTimeout(bootSyncTimer);
    if (reconnectTimer) clearTimeout(reconnectTimer);
    try { ws?.close(); } catch {}
    try { srv.close(); } catch {}
    releaseLock();
    process.exit(0);
  };
  process.on('SIGINT', stop);
  process.on('SIGTERM', stop);
  process.on('exit', releaseLock);
}
