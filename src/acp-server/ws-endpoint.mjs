// src/acp-server/ws-endpoint.mjs —— PC 端通用 ACP v1 WebSocket 端点 (/api/acp/ws)
//
// 严格对齐草案 §1、§2、§3、§5、§6、§7：
//   - 复用手机通道 8898 端口、Host 白名单（421）、配对凭证（Authorization: Bearer / 兼容 X-Chat-Token，401 PAIRING_REQUIRED）；
//   - 放行不带 Origin 的原生 App，拒绝跨源 Origin（403）；
//   - 端点未开启返回 404 {"code":"NOT_FOUND"}；已配对但关闭远程灵魂返回 403 {"code":"REMOTE_DISABLED"}；
//   - 单文本帧上限 1 MiB，自动回 Pong 保活，断线不取消正在运行的回合与未决审批；
//   - 绝不向日志写入 Authorization 头或明文凭证。

import crypto from 'node:crypto';
import os from 'node:os';
import { accept } from '../control/ws.mjs';
import { presentedChatTokens } from '../chat/pairing.mjs';
import { hostAllowed, originAllowed } from '../web/host-guard.mjs';
import {
  ACP_MAX_FRAME_BYTES,
  ACP_PROTOCOL_VERSION,
  EXT_METHODS_V1,
  EXT_NOTIFICATIONS_V1,
  RPC_ERR,
  buildInitializeResult,
  formatError,
  formatResult,
  isPlainObject,
  parseJsonRpcFrame,
} from './protocol.mjs';
import { createApprovalBridge, DEFAULT_APPROVAL_TIMEOUT_MS } from './approval-bridge.mjs';
import { createExtensionsHandler } from './extensions.mjs';
import { createSessionBridge } from './session-bridge.mjs';

export const ACP_WS_PATH = '/api/acp/ws';
const DEFAULT_IDLE_TIMEOUT_MS = 90 * 1000;
const IDLE_SWEEP_INTERVAL_MS = 25 * 1000;

/** 从升级请求提取候选配对凭证（Authorization: Bearer 优先，兼容 X-Chat-Token 与 Cookie）。 */
export function extractAcpBearerTokens(req) {
  const out = [];
  const h = (req && req.headers) || {};
  const auth = h.authorization;
  if (typeof auth === 'string') {
    const m = /^Bearer\s+(.+)$/i.exec(auth.trim());
    if (m && m[1] && m[1].trim()) out.push(m[1].trim());
  }
  for (const t of presentedChatTokens(req)) {
    if (t && !out.includes(t)) out.push(t);
  }
  return out;
}

function writeHttpReject(socket, statusCode, reasonText, payload) {
  try {
    const body = JSON.stringify(payload || { code: 'REJECTED' });
    const raw =
      `HTTP/1.1 ${statusCode} ${reasonText}\r\n` +
      'Content-Type: application/json; charset=utf-8\r\n' +
      `Content-Length: ${Buffer.byteLength(body)}\r\n` +
      'Cache-Control: no-store\r\n' +
      'Connection: close\r\n\r\n' +
      body;
    socket.end(raw);
  } catch {
    try { socket.destroy(); } catch { /* ignore */ }
  }
}

export function createAcpWsServer({
  store,
  harnessRuntime = null,
  loop = null,
  questionStore = null,
  ledgerService = null,
  config = null,
  pairing = null,
  authMode = 'pairing',
  endpointEnabled = true,
  remoteDisabled = false,
  getHostOpts = () => ({}),
  title = '',
  version = '2.6.0',
  defaultCwd = '',
  docRoots = null,
  approvalTimeoutMs = DEFAULT_APPROVAL_TIMEOUT_MS,
  idleTimeoutMs = DEFAULT_IDLE_TIMEOUT_MS,
  log = () => {},
} = {}) {
  const dataDir = String((config && config.dataDir) || (store && store.dataDir) || '').trim();
  const connections = new Set();

  let sessionBridge = null;
  const approvalBridge = createApprovalBridge({
    questionStore,
    dataDir,
    getOwnerConn: (sid) => (sessionBridge ? sessionBridge.getOwnerConn(sid) : null),
    log,
  });

  const extensions = createExtensionsHandler({
    store,
    ledgerService,
    config,
    docRoots,
  });

  sessionBridge = createSessionBridge({
    store,
    harnessRuntime,
    loop,
    config,
    approvalBridge,
    extensions,
    defaultCwd,
    approvalTimeoutMs,
    log,
  });

  const isCrossOrigin = (req) => {
    const origin = req.headers && req.headers.origin;
    if (!origin) return false; // 草案 §1.2：必须放行不带 Origin 的原生客户端
    const host = (req.headers && req.headers.host) || '';
    if (origin === 'http://' + host || origin === 'https://' + host) return false;
    return !originAllowed(origin, getHostOpts());
  };

  function handleRpcMessage(conn, rawText) {
    const parsed = parseJsonRpcFrame(rawText);
    if (parsed.kind === 'empty') return;
    if (parsed.kind === 'error') {
      conn.send(parsed.frame);
      return;
    }
    if (parsed.kind === 'response') {
      approvalBridge.handleClientResponse(conn, parsed.raw);
      return;
    }
    if (parsed.kind === 'notification') {
      if (parsed.method === 'session/cancel') sessionBridge.cancelSession(parsed.params);
      else if (parsed.method === '$/cancel_request') sessionBridge.cancelRequest(conn, parsed.params);
      return;
    }

    const { id, method, params } = parsed;
    try {
      if (method === 'initialize') {
        const pv = isPlainObject(params) ? params.protocolVersion : undefined;
        if (pv !== undefined && pv !== ACP_PROTOCOL_VERSION) {
          conn.send(formatError(id, RPC_ERR.INVALID_PARAMS, `不支持的协议版本：${String(pv)}`, 'UNSUPPORTED_PROTOCOL'));
          return;
        }
        conn.initialized = true;
        conn.send(formatResult(id, buildInitializeResult({
          title: title || (config && config.hostTitle) || os.hostname() || 'AgentSoul',
          version,
          defaultCwd: sessionBridge.defaultCwd,
          methods: EXT_METHODS_V1,
          notifications: EXT_NOTIFICATIONS_V1,
        })));
        return;
      }

      if (method === 'session/list') {
        conn.send(formatResult(id, sessionBridge.listSessions(params)));
        return;
      }
      if (method === 'session/new') {
        conn.send(formatResult(id, sessionBridge.newSession(conn, params)));
        return;
      }
      if (method === 'session/load') {
        conn.send(formatResult(id, sessionBridge.loadSession(conn, params)));
        return;
      }
      if (method === 'session/resume') {
        conn.send(formatResult(id, sessionBridge.resumeSession(conn, params)));
        return;
      }
      if (method === 'session/set_config_option') {
        conn.send(formatResult(id, sessionBridge.setConfigOption(conn, params)));
        return;
      }
      if (method === 'session/prompt') {
        sessionBridge.promptSession(conn, id, params);
        return;
      }
      if (method.startsWith('_dev.agentsoul/')) {
        const extRes = extensions.handleExtensionRequest(method, params);
        conn.send(formatResult(id, extRes));
        return;
      }

      conn.send(formatError(id, RPC_ERR.METHOD_NOT_FOUND, `Method not found: ${method}`, 'METHOD_NOT_FOUND'));
    } catch (err) {
      const code = Number(err && err.rpcCode) || RPC_ERR.INTERNAL;
      const dataCode = (err && err.dataCode) || 'INTERNAL_ERROR';
      conn.send(formatError(id, code, String((err && err.message) || 'Internal error'), dataCode));
    }
  }

  /** 处理 HTTP server 的 `upgrade` 事件；若路径不匹配返回 false。 */
  function handleUpgrade(req, socket) {
    let url;
    try { url = new URL(req.url || '/', 'http://phone.local'); } catch {
      writeHttpReject(socket, 400, 'Bad Request', { code: 'BAD_URL' });
      return true;
    }
    if (url.pathname !== ACP_WS_PATH) return false;

    // 草案 §1.1：地址不带查询串，防凭证进 URL
    if (url.search) {
      writeHttpReject(socket, 400, 'Bad Request', { code: 'QUERY_NOT_ALLOWED' });
      return true;
    }

    // 1) Host 白名单（421）
    if (!hostAllowed(req.headers && req.headers.host, getHostOpts())) {
      writeHttpReject(socket, 421, 'Misdirected Request', { code: 'MISDIRECTED_REQUEST' });
      return true;
    }

    // 2) Origin 检查（无 Origin 放行；异源 403）
    if (isCrossOrigin(req)) {
      writeHttpReject(socket, 403, 'Forbidden', { code: 'FORBIDDEN_ORIGIN' });
      return true;
    }

    // 3) 端点开关（未开端点 404）
    const enabledNow = typeof endpointEnabled === 'function' ? Boolean(endpointEnabled()) : Boolean(endpointEnabled);
    if (!enabledNow) {
      writeHttpReject(socket, 404, 'Not Found', { code: 'NOT_FOUND' });
      return true;
    }

    // 4) 配对凭证校验（401 PAIRING_REQUIRED）
    let device = { id: 'loopback', label: '本机调试' };
    if (authMode !== 'off') {
      const tokens = extractAcpBearerTokens(req);
      const verified = pairing && typeof pairing.verify === 'function' ? pairing.verify(tokens) : null;
      if (!verified) {
        writeHttpReject(socket, 401, 'Unauthorized', { code: 'PAIRING_REQUIRED' });
        return true;
      }
      device = verified;
    }

    // 5) 已配对但管理员关闭远程功能（403 REMOTE_DISABLED）
    const disabledNow = typeof remoteDisabled === 'function' ? Boolean(remoteDisabled()) : Boolean(remoteDisabled);
    if (disabledNow) {
      writeHttpReject(socket, 403, 'Forbidden', { code: 'REMOTE_DISABLED' });
      return true;
    }

    // 6) 升级为 RFC 6455 WebSocket
    const connId = 'acp_' + crypto.randomBytes(6).toString('hex');
    const conn = accept(req, socket, {
      extraHeaders: { 'Acp-Connection-Id': connId },
      maxFrameBytes: ACP_MAX_FRAME_BYTES,
    });
    if (!conn) return true;

    conn.connId = connId;
    conn.deviceId = device.id;
    conn.deviceLabel = device.label;
    conn.connectedAt = Date.now();
    conn.lastActivityAt = Date.now();
    conn.initialized = false;
    connections.add(conn);

    conn.onactivity = () => {
      conn.lastActivityAt = Date.now();
    };
    conn.onmessage = (text) => {
      conn.lastActivityAt = Date.now();
      handleRpcMessage(conn, text);
    };
    conn.onclose = () => {
      connections.delete(conn);
      sessionBridge.onConnectionClosed(conn);
      approvalBridge.onConnectionClosed(conn);
    };

    log(`ACP 远程连接已建立：${conn.deviceLabel} (${connId})`);
    return true;
  }

  // 定时清理超时无心跳的僵尸连接（.unref 绝不阻滞进程退出）
  const idleTimer = setInterval(() => {
    const now = Date.now();
    for (const conn of [...connections]) {
      if (now - (conn.lastActivityAt || 0) > idleTimeoutMs) {
        try { conn.close(1001, 'idle timeout'); } catch { /* ignore */ }
      }
    }
  }, IDLE_SWEEP_INTERVAL_MS);
  if (typeof idleTimer.unref === 'function') idleTimer.unref();

  function status() {
    const enabledNow = typeof endpointEnabled === 'function' ? Boolean(endpointEnabled()) : Boolean(endpointEnabled);
    const disabledNow = typeof remoteDisabled === 'function' ? Boolean(remoteDisabled()) : Boolean(remoteDisabled);
    const sess = sessionBridge && typeof sessionBridge.getTelemetry === 'function'
      ? sessionBridge.getTelemetry()
      : { activeSessions: 0, activeTurns: 0 };
    const pendingApprovals = approvalBridge && typeof approvalBridge.pendingCount === 'function'
      ? approvalBridge.pendingCount()
      : 0;
    return {
      path: ACP_WS_PATH,
      wsPath: ACP_WS_PATH,
      enabled: enabledNow && !disabledNow,
      endpointEnabled: enabledNow,
      remoteDisabled: disabledNow,
      activeConnections: connections.size,
      activeSessions: sess.activeSessions,
      pendingApprovals,
      protocolVersion: ACP_PROTOCOL_VERSION,
      extVersion: 1,
    };
  }

  /** 干净只读运行时遥测（零凭据泄露，供桌面端/状态面板聚合）。 */
  function getAcpStatus({ lanUrls = [], memsyncEnabled = false } = {}) {
    const st = status();
    return {
      enabled: Boolean(st.enabled),
      wsPath: ACP_WS_PATH,
      protocolVersion: st.protocolVersion,
      activeConnections: st.activeConnections,
      activeSessions: st.activeSessions,
      pendingApprovals: st.pendingApprovals,
      lanUrls: Array.isArray(lanUrls) ? lanUrls.map((u) => String(u)).filter(Boolean) : [],
      memsyncEnabled: Boolean(memsyncEnabled),
    };
  }

  function dispose() {
    clearInterval(idleTimer);
    for (const conn of [...connections]) {
      try { conn.close(1001, 'server shutdown'); } catch { /* ignore */ }
    }
    connections.clear();
    approvalBridge.dispose();
  }

  return {
    handleUpgrade,
    status,
    getAcpStatus,
    dispose,
    connections,
  };
}
