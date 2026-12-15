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
import os from 'node:os';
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

export function isLsReady(rt = runtime) {
  return Boolean(rt && rt.lsAddress && rt.csrfToken);
}

export function buildHello(rt = runtime) {
  // ★ P2 诚实能力声明：根据实际 lsReady（lsAddress + csrfToken）声明 agy-session 投递能力；
  //   lsReady=false 时绝不谎报 'agy-session/deliver': true，放入 stubs 并从 caps 中移除 agy-session，
  //   避免 ControlHub 盲派投递导致 33/33 全败。当 /state 收到 LS 凭据后主动重发 hello 升级能力。
  const lsReady = isLsReady(rt);
  const capabilities = {
    mcp: true,
    sessionSync: true,
    hostStatus: true,
    controlChannel: true,
    lsReady,
    sessionDeliver: lsReady,
    'agy-session/deliver': lsReady,
    'agy-session': lsReady,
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
  const caps = lsReady ? ['agy-sessions', 'agy-session'] : ['agy-sessions'];
  const stubs = lsReady ? [] : ['agy-session', 'agy-session/deliver'];
  return {
    type: 'hello',
    host: 'antigravity',
    caps,
    capabilities,
    meta: {
      plugin: 'agy-agent-soul-bridge',
      version: VERSION,
      pid: process.pid,
      lsReady,
      stubs,
      capabilities,
      runtime: 'antigravity',
      bridgePort: BRIDGE_PORT,
      note: lsReady
        ? 'Antigravity SQLite + transcript + ConversationService bridge (status/session/deliver + MCP)'
        : 'Antigravity SQLite + transcript bridge (LS unavailable: agy-session/deliver disabled until LS ready)',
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

const DEFAULT_INBOX_GROUP = '信箱工作组';

function isInboxWorkspaceHint(ws, group) {
  const g = String(group || '').trim();
  const w = String(ws || '').trim();
  if (g) return true;
  if (!w) return true;
  return /信箱工作组|federation[-_\s]?inbox/i.test(w);
}

/**
 * 在 Antigravity 项目注册表（~/.gemini/config/projects/*.json）与 conversation_summaries.db 中
 * 按工作区名/目录片段反查已绑定的真实项目 UUID（全程只读）。
 * 只要用户在 Antigravity 添加了「信箱工作组」工作区，哪怕里面还没有任何对话，也能立刻命中其专属 projectId。
 */
export function findProjectIdByWorkspaceHint(hint, agyRoot = defaultAntigravityRoot()) {
  const raw = String(hint || '').trim();
  if (!raw) return '';
  const baseName = raw.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || raw;
  const needles = [...new Set([raw.toLowerCase(), baseName.toLowerCase()].filter(Boolean))];
  const normPath = raw.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();

  // 1) 优先扫 ~/.gemini/config/projects/*.json（无需已有对话即可命中新建工作区）
  const projectDirs = [
    path.join(path.dirname(agyRoot), 'config', 'projects'),
    path.join(os.homedir(), '.gemini', 'config', 'projects'),
  ];
  const seenDirs = new Set();
  for (const pDir of projectDirs) {
    const key = path.resolve(pDir).toLowerCase();
    if (seenDirs.has(key)) continue;
    seenDirs.add(key);
    try {
      if (!fs.existsSync(pDir)) continue;
      for (const fname of fs.readdirSync(pDir)) {
        if (!fname.endsWith('.json')) continue;
        let obj = null;
        try { obj = JSON.parse(fs.readFileSync(path.join(pDir, fname), 'utf8')); } catch { continue; }
        const pid = String((obj && obj.id) || '').trim();
        if (!pid || pid === 'outside-of-project' || (obj && obj.sidecar)) continue;
        const pname = String((obj && obj.name) || '').trim().toLowerCase();
        if (pname && needles.some((n) => pname === n || pname.includes(n))) {
          return pid;
        }
        const resources = (obj && obj.projectResources && Array.isArray(obj.projectResources.resources))
          ? obj.projectResources.resources
          : [];
        for (const r of resources) {
          const uri = String((r && r.folderUri) || '');
          let decoded = uri;
          try { decoded = decodeURIComponent(uri); } catch {}
          const dLow = decoded.toLowerCase();
          if (
            (normPath && dLow.includes(normPath))
            || needles.some((n) => dLow.endsWith('/' + n) || dLow.includes('/' + n + '/'))
          ) {
            return pid;
          }
        }
      }
    } catch {}
  }

  // 2) 回落扫 conversation_summaries.db
  try {
    const res = listAntigravityConversations(agyRoot);
    if (!res || !res.ok || !Array.isArray(res.conversations)) return '';
    for (const c of res.conversations) {
      const pid = String(c && c.projectId || '').trim();
      if (!pid || pid === 'outside-of-project') continue;
      const uris = String(c && c.workspaceUris || '').toLowerCase();
      let decodedUris = uris;
      try { decodedUris = decodeURIComponent(uris).toLowerCase(); } catch {}
      const title = String(c && c.title || '').toLowerCase();
      if (needles.some((n) => decodedUris.includes(n) || uris.includes(encodeURIComponent(n).toLowerCase()) || title.includes(`[${n}]`))) {
        return pid;
      }
    }
  } catch {}
  return '';
}

/**
 * Antigravity 会话真实投递与自愈拉起：
 *   1. 若 lsAddress / csrfToken 未就绪，诚实回传 { ok: false, delivered: false, stage: 'ls_unavailable' }；
 *   2. Antigravity ConversationService/UpdateConversation 仅支持修改 annotations、不支持 prompt 投递，
 *      因此不再做无效的 UpdateConversation(prompt) 调用；
 *   3. 若指定了 sessionId，可先调 GetConversation 校验存在性并提取 projectId；随后统一经 CreateConversation
 *      在指定 projectId/工作区拉起承接会话携带 prompt（autoHeal=false 时诚实回报 direct_deliver_unsupported）；
 *   4. 独立「信箱工作组」隔离：当未显式指定主工作区 projectId（或 workspace 指向「信箱工作组」）时，
 *      优先按工作区名自动匹配「信箱工作组」专属 projectId；若尚未在 UI 绑定独立项目，则绝不借用主工作区 rt.projectId，
 *      改以独立标签 + 标题前缀 + UpdateConversation(conversationGroupId='信箱工作组') 隔离归组，避免污染主工作区侧栏。
 */
export async function deliverAgySession(args = {}, deps = {}) {
  const a = args && typeof args === 'object' ? args : {};
  const rt = deps.runtime || runtime;
  const callSvc = typeof deps.callService === 'function'
    ? deps.callService
    : (method, body) => callConversationService(method, body, { runtime: rt, fetchImpl: deps.fetchImpl, timeoutMs: deps.timeoutMs });
  const findProjectByHint = typeof deps.findProjectIdByWorkspaceHint === 'function'
    ? deps.findProjectIdByWorkspaceHint
    : findProjectIdByWorkspaceHint;

  const requestedSessionId = String(a.sessionId || a.conversationId || '').trim();
  const rawCid = requestedSessionId.replace(/^agy-/, '').trim();
  const workspace = String(a.workspace || '').trim();
  const explicitProjectId = String(a.projectId || '').trim();
  const explicitGroup = String(a.conversationGroup || (a.metadata && a.metadata.conversationGroup) || '').trim();
  const inboxMode = !explicitProjectId && isInboxWorkspaceHint(workspace, explicitGroup);
  const inboxGroupName = explicitGroup || (inboxMode ? DEFAULT_INBOX_GROUP : '');
  let targetProjectId = explicitProjectId
    || (inboxMode ? String(findProjectByHint(inboxGroupName || workspace || DEFAULT_INBOX_GROUP) || '').trim() : '')
    || (!inboxMode ? String(workspace || rt.projectId || '').trim() : '');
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
      // ConversationService/UpdateConversation 仅修改 annotations，不支持向已有会话投递 prompt；
      // 避免无效 RPC 失败，直接承接 projectId 并转入 CreateConversation 路径（autoHeal=false 时诚实拒收）。
      const convObj = conv && conv.conversation && typeof conv.conversation === 'object' ? conv.conversation : conv;
      if (!targetProjectId && convObj && convObj.projectId) {
        targetProjectId = String(convObj.projectId).trim();
      }
      if (!autoHeal) {
        return {
          ok: false,
          delivered: false,
          healed: false,
          stage: 'direct_deliver_unsupported',
          code: 'AGY_DIRECT_DELIVER_UNSUPPORTED',
          requestedSessionId,
          originalSessionId: requestedSessionId,
          resolvedSessionId: null,
          workspace: workspace || null,
          projectId: targetProjectId || null,
          error: 'UpdateConversation only supports annotations and cannot deliver prompts; enable autoHeal to deliver via CreateConversation',
        };
      }
      healReason = 'direct-deliver-unsupported';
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

  // 自愈链路：在指定 projectId / 独立信箱工作组拉起全新 Antigravity 会话并立即执行 prompt
  const healContextNote = rawCid
    ? `[AgentSoul 跨平台自愈承接] 目标会话 ${requestedSessionId} 不可用（${healReason}），已在指定工作区 ${workspace || targetProjectId || inboxGroupName || 'default'} 自动拉起新会话承接：\n\n`
    : '';
  const rawTitle = String(a.title || (a.from ? `[${a.from}] 跨平台协作` : 'AgentSoul 跨平台协作')).trim();
  const finalTitle = (inboxGroupName && !rawTitle.includes(inboxGroupName)
    ? `[${inboxGroupName}] ${rawTitle}`
    : rawTitle).slice(0, 120);
  const baseTags = Array.isArray(a.tags) && a.tags.length
    ? a.tags.map((t) => String(t))
    : ['agent-soul', 'federation', ...(a.kind ? [String(a.kind)] : [])];
  const finalTags = [...new Set([...(inboxGroupName ? [inboxGroupName] : []), ...baseTags])].slice(0, 12);
  const createBody = {
    ...(targetProjectId ? { projectId: targetProjectId } : {}),
    title: finalTitle,
    tags: finalTags,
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
    let grouped = false;
    if (inboxGroupName) {
      try {
        await callSvc('UpdateConversation', {
          conversationId: createdId,
          annotations: {
            title: finalTitle,
            tags: finalTags,
            conversationGroupId: inboxGroupName,
          },
        });
        grouped = true;
      } catch {
        // 服务端若暂不认自定义 conversationGroupId，优雅降级保留 tags 与标题前缀
      }
    }
    if (!inboxMode) {
      rt.conversationId = createdId;
      if (targetProjectId && !rt.projectId) rt.projectId = targetProjectId;
    }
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
      workspace: workspace || inboxGroupName || null,
      conversationGroup: inboxGroupName || null,
      grouped,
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

export function applyStateUpdate(patch = {}, deps = {}) {
  const rt = deps.runtime || runtime;
  const sock = deps.ws !== undefined ? deps.ws : ws;
  const prevLsReady = isLsReady(rt);
  const j = patch && typeof patch === 'object' ? patch : {};
  if (j.conversationId) rt.conversationId = String(j.conversationId).replace(/^agy-/, '');
  if (j.lsAddress !== undefined) rt.lsAddress = j.lsAddress ? String(j.lsAddress) : null;
  if (j.csrfToken !== undefined) rt.csrfToken = j.csrfToken ? String(j.csrfToken) : null;
  if (j.projectId) rt.projectId = String(j.projectId);
  if (j.stateVia) rt.stateVia = String(j.stateVia);
  rt.lastStateAt = new Date().toISOString();
  const nextLsReady = isLsReady(rt);
  let helloResent = false;
  if (prevLsReady !== nextLsReady && sock && sock.open && typeof sock.send === 'function') {
    helloResent = sock.send(buildHello(rt)) !== false;
  }
  const sendStateFn = typeof deps.sendState === 'function' ? deps.sendState : sendState;
  const sent = sendStateFn(rt.stateVia);
  return {
    ok: true,
    sent,
    lsReady: nextLsReady,
    lsReadyChanged: prevLsReady !== nextLsReady,
    helloResent,
    wsConnected: Boolean(sock && sock.open && (deps.wsReady !== undefined ? deps.wsReady : wsReady)),
  };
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
        lsReady: isLsReady(runtime),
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
          const out = applyStateUpdate(j);
          res.writeHead(200, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify(out));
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
