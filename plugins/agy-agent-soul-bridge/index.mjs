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
};

let ws = null;
let wsReady = false;
let backoffMs = 1000;
let reconnectTimer = null;
let stopping = false;

function buildHello() {
  // ★ 2026-12-02：显式声明 Antigravity 真实能力矩阵 —— 支持只读状态/会话感知/MCP，
  //   明确声明不支持 events/subscribe、followup、context/surgery，消除虚假故障计数风暴。
  const capabilities = {
    mcp: true,
    sessionSync: true,
    hostStatus: true,
    controlChannel: true,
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
      note: 'Antigravity SQLite + transcript + ConversationService bridge (read-only status/session + MCP)',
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

async function callConversationService(method, body) {
  if (!runtime.lsAddress || !runtime.csrfToken) {
    const err = new Error('ANTIGRAVITY_LS_ADDRESS or ANTIGRAVITY_CSRF_TOKEN unavailable in bridge memory');
    err.stage = 'ls_unavailable';
    throw err;
  }
  const url = `http://${runtime.lsAddress}/product.v1.ConversationService/${method}`;
  const res = await fetch(url, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'Connect-Protocol-Version': '1',
      'x-antigravity-csrf-token': runtime.csrfToken,
    },
    body: JSON.stringify(body || {}),
    signal: AbortSignal.timeout(8000),
  });
  const text = await res.text();
  if (!res.ok) {
    const err = new Error(`ConversationService/${method} HTTP ${res.status}: ${text.slice(0, 200)}`);
    err.stage = 'ls_http_error';
    throw err;
  }
  return text ? JSON.parse(text) : {};
}

async function handleExec(msg) {
  const { id, cap, action, args = {} } = msg;
  const reply = (ok, payload) => {
    if (!ws || !ws.open) return;
    ws.send({ type: 'result', id, ok, ...payload });
  };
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
      const data = await callConversationService('GetConversation', { conversationId: cid });
      return reply(true, { data });
    }
    if (cap === 'agy-session' && action === 'create') {
      const body = { ...(args || {}) };
      if (!body.projectId && runtime.projectId) body.projectId = runtime.projectId;
      const data = await callConversationService('CreateConversation', body);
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
  srv.listen(BRIDGE_PORT, '127.0.0.1', () => {
    connect();
    hb = setInterval(() => {
      if (ws && ws.open && wsReady) sendState('heartbeat');
    }, 30000);
    hb.unref?.();
  });

  const stop = () => {
    stopping = true;
    if (hb) clearInterval(hb);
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
