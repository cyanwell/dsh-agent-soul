// src/acp-server/session-bridge.mjs —— ACP v1 标准会话管理、流式桥接与回合解耦核心
//
// 严格对齐草案 §3、§4.1、§6：
//   - 会话运行态独立于 WebSocket 连接，断线绝不取消回合（§6.3）；
//   - 一个会话的实时推送发给最近一次 new / load / resume / prompt 它的连接（§6.4）；
//   - session/load 支持 _meta["dev.agentsoul/afterSeq"] 增量补拉，消息片带 messageId、seq 与原 requestId（§6.1 & §6.2）；
//   - session/prompt 支持 _meta["dev.agentsoul/requestId"] 幂等去重（运行中等同一结果、已完成直返原 stopReason）；
//   - 复用 harnessRuntime（天然支持 PC 原生模型与已接入的外部 acp-harness CLI 后端）。

import path from 'node:path';
import { FRAME, extractText } from '../session/frame.mjs';
import { listSelectableModels } from '../llm/providers.mjs';
import {
  REQUEST_ID_RE,
  RPC_ERR,
  buildSessionConfigPayload,
  classifyToolKind,
  formatError,
  formatNotification,
  formatResult,
  isPlainObject,
  parseModelOptionValue,
  toIsoTimestamp,
  truncateMobileText,
} from './protocol.mjs';
import { DEFAULT_APPROVAL_TIMEOUT_MS } from './approval-bridge.mjs';

const LIST_PAGE_SIZE = 50;
const MAX_REQUEST_ID_CACHE = 500;

function makeRpcFailure(code, message, dataCode) {
  const err = new Error(message);
  err.rpcCode = code;
  err.dataCode = dataCode;
  return err;
}

export function createSessionBridge({
  store,
  harnessRuntime = null,
  loop = null,
  config = null,
  approvalBridge = null,
  extensions = null,
  defaultCwd = '',
  approvalTimeoutMs = DEFAULT_APPROVAL_TIMEOUT_MS,
  log = () => {},
} = {}) {
  const resolvedDefaultCwd = String(
    defaultCwd
    || (config && config.dataDir ? path.join(path.dirname(config.dataDir), 'workspace') : process.cwd())
  );

  // sessionId -> 当前持有该会话实时推送/审批路由的 WS conn
  const ownerConnBySession = new Map();
  // sessionId -> 正在通过 ACP 跑的回合状态
  const activeAcpTurns = new Map();
  // `${sessionId}\0${requestId}` -> { status: 'running'|'done', promise, stopReason }
  const requestIdCache = new Map();
  let turnCounter = 0;

  function rememberRequestId(key, record) {
    requestIdCache.set(key, record);
    if (requestIdCache.size > MAX_REQUEST_ID_CACHE) {
      const oldest = requestIdCache.keys().next().value;
      if (oldest !== undefined) requestIdCache.delete(oldest);
    }
  }

  function getOwnerConn(sessionId) {
    const conn = ownerConnBySession.get(String(sessionId || ''));
    return conn && conn.open ? conn : null;
  }

  function setOwnerConn(sessionId, conn) {
    const sid = String(sessionId || '');
    if (sid && conn && conn.open) ownerConnBySession.set(sid, conn);
  }

  function emitUpdate(sessionId, update) {
    const conn = getOwnerConn(sessionId);
    if (!conn) return false;
    return conn.send(formatNotification('session/update', { sessionId, update }));
  }

  function collectAvailableModels() {
    let nativeModels = [];
    try {
      const cfg = (loop && loop.config) || config || {};
      nativeModels = listSelectableModels(cfg, { includeUnconfigured: false });
    } catch { nativeModels = []; }
    let extModels = [];
    try {
      if (harnessRuntime && typeof harnessRuntime.listExternalModels === 'function') {
        extModels = harnessRuntime.listExternalModels() || [];
      }
    } catch { extModels = []; }
    return [...nativeModels, ...extModels];
  }

  function buildConfigForSession(sessionId) {
    const models = collectAvailableModels();
    const sessionCfg = harnessRuntime && typeof harnessRuntime.getSessionModelConfig === 'function'
      ? harnessRuntime.getSessionModelConfig(sessionId)
      : {};
    return buildSessionConfigPayload({
      models,
      sessionConfig: sessionCfg,
      permissionMode: sessionCfg.permissionMode || 'default',
    });
  }

  function listSessions(rawParams) {
    const p = rawParams === undefined || rawParams === null ? {} : rawParams;
    if (!isPlainObject(p)) throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '参数必须是对象', 'INVALID_PARAMS');

    let offset = 0;
    if (p.cursor !== undefined && p.cursor !== null) {
      const m = typeof p.cursor === 'string' ? /^page:(\d+)$/.exec(p.cursor) : null;
      const val = m ? Number(m[1]) : NaN;
      if (!Number.isSafeInteger(val) || val < 0) {
        throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '无效的 cursor', 'INVALID_CURSOR');
      }
      offset = val;
    }

    const cwdFilter = p.cwd !== undefined && p.cwd !== null ? String(p.cwd) : null;
    const all = (store && typeof store.list === 'function' ? store.list({ fresh: true }) : [])
      .filter((s) => s && s.id && (cwdFilter === null || String(s.cwd || '') === cwdFilter));

    const slice = all.slice(offset, offset + LIST_PAGE_SIZE);
    const sessions = slice.map((s) => ({
      sessionId: String(s.id),
      cwd: String(s.cwd || resolvedDefaultCwd),
      title: s.title ? String(s.title) : null,
      updatedAt: toIsoTimestamp(s.mtime || s.createdAt),
    }));
    const result = { sessions };
    if (offset + LIST_PAGE_SIZE < all.length) result.nextCursor = `page:${offset + LIST_PAGE_SIZE}`;
    return result;
  }

  function newSession(conn, rawParams) {
    if (!isPlainObject(rawParams)) throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '参数必须是对象', 'INVALID_PARAMS');
    const cwd = typeof rawParams.cwd === 'string' && rawParams.cwd.trim()
      ? rawParams.cwd.trim()
      : resolvedDefaultCwd;
    const hdr = store.create(cwd, null, {});
    const sid = String(hdr.id);
    setOwnerConn(sid, conn);
    const { configOptions, modes } = buildConfigForSession(sid);
    return { sessionId: sid, configOptions, modes };
  }

  function loadSession(conn, rawParams) {
    if (!isPlainObject(rawParams) || typeof rawParams.sessionId !== 'string' || !rawParams.sessionId.trim()) {
      throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'sessionId 必须是非空字符串', 'INVALID_PARAMS');
    }
    const sid = rawParams.sessionId.trim();
    const loaded = store.load(sid);
    if (!loaded || !Array.isArray(loaded.frames)) {
      throw makeRpcFailure(RPC_ERR.NOT_FOUND, `会话不存在：${sid}`, 'SESSION_NOT_FOUND');
    }

    const afterRaw = isPlainObject(rawParams._meta) ? rawParams._meta['dev.agentsoul/afterSeq'] : undefined;
    let afterSeq = null;
    if (afterRaw !== undefined && afterRaw !== null) {
      if (!Number.isInteger(afterRaw) || afterRaw < 0) {
        throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'afterSeq 必须是非负整数', 'INVALID_PARAMS');
      }
      afterSeq = afterRaw;
    }

    // 严格按草案 §3.3：先用 session/update 逐条回放历史，回放完再返回结果
    for (const f of loaded.frames) {
      if (!f || f.type === FRAME.SESSION) continue;
      if (afterSeq !== null && !(Number(f.seq) > afterSeq)) continue;
      const meta = { 'dev.agentsoul/seq': Number(f.seq) };
      if (f.type === FRAME.USER) {
        const text = extractText(f);
        if (f.requestId) meta['dev.agentsoul/requestId'] = String(f.requestId);
        conn.send(formatNotification('session/update', {
          sessionId: sid,
          update: {
            sessionUpdate: 'user_message_chunk',
            messageId: `m_${sid}_${f.seq}_u`,
            content: { type: 'text', text },
            _meta: meta,
          },
        }));
      } else if (f.type === FRAME.ASSISTANT) {
        if (f.reasoning) {
          conn.send(formatNotification('session/update', {
            sessionId: sid,
            update: {
              sessionUpdate: 'agent_thought_chunk',
              messageId: `m_${sid}_${f.seq}_t`,
              content: { type: 'text', text: String(f.reasoning) },
              _meta: meta,
            },
          }));
        }
        const text = extractText(f);
        if (text) {
          conn.send(formatNotification('session/update', {
            sessionId: sid,
            update: {
              sessionUpdate: 'agent_message_chunk',
              messageId: `m_${sid}_${f.seq}_a`,
              content: { type: 'text', text },
              _meta: meta,
            },
          }));
        }
      } else if (f.type === FRAME.TOOL_CALL) {
        const calls = Array.isArray(f.calls) ? f.calls : (f.name ? [{ id: f.callId || `c_${f.seq}`, name: f.name, args: f.args }] : []);
        for (let i = 0; i < calls.length; i++) {
          const c = calls[i];
          const tcId = String(c.id || `tc_${f.seq}_${i}`);
          conn.send(formatNotification('session/update', {
            sessionId: sid,
            update: {
              sessionUpdate: 'tool_call',
              toolCallId: tcId,
              title: String(c.name || 'tool'),
              kind: classifyToolKind(c.name),
              status: 'in_progress',
              ...(c.args ? { rawInput: c.args } : {}),
              _meta: meta,
            },
          }));
        }
      } else if (f.type === FRAME.TOOL_RESULT) {
        const tcId = String(f.callId || `tc_${f.seq}`);
        const outText = truncateMobileText(extractText(f) || String(f.content || ''), 16000);
        conn.send(formatNotification('session/update', {
          sessionId: sid,
          update: {
            sessionUpdate: 'tool_call_update',
            toolCallId: tcId,
            status: f.ok === false ? 'failed' : 'completed',
            content: [{ type: 'content', content: { type: 'text', text: outText } }],
            _meta: meta,
          },
        }));
      }
    }

    setOwnerConn(sid, conn);
    if (approvalBridge) approvalBridge.resendPendingForSession(sid, conn);
    return buildConfigForSession(sid);
  }

  function resumeSession(conn, rawParams) {
    if (!isPlainObject(rawParams) || typeof rawParams.sessionId !== 'string' || !rawParams.sessionId.trim()) {
      throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'sessionId 必须是非空字符串', 'INVALID_PARAMS');
    }
    const sid = rawParams.sessionId.trim();
    const loaded = store.load(sid);
    if (!loaded) throw makeRpcFailure(RPC_ERR.NOT_FOUND, `会话不存在：${sid}`, 'SESSION_NOT_FOUND');

    setOwnerConn(sid, conn);
    if (approvalBridge) approvalBridge.resendPendingForSession(sid, conn);
    return buildConfigForSession(sid);
  }

  function setConfigOption(conn, rawParams) {
    if (!isPlainObject(rawParams) || typeof rawParams.sessionId !== 'string' || typeof rawParams.configId !== 'string') {
      throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, 'sessionId 与 configId 必填', 'INVALID_PARAMS');
    }
    const sid = rawParams.sessionId.trim();
    if (!store.load(sid)) throw makeRpcFailure(RPC_ERR.NOT_FOUND, `会话不存在：${sid}`, 'SESSION_NOT_FOUND');
    if (!harnessRuntime || typeof harnessRuntime.setSessionModelConfig !== 'function') {
      throw makeRpcFailure(RPC_ERR.INTERNAL, 'HarnessRuntime 未就绪', 'RUNTIME_UNAVAILABLE');
    }

    const cid = rawParams.configId.trim();
    const val = rawParams.value;
    let res;
    if (cid === 'model') {
      const parsed = parseModelOptionValue(val);
      if (!parsed.model) throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, '无效的模型值', 'INVALID_PARAMS');
      res = harnessRuntime.setSessionModelConfig(sid, {
        ...(parsed.provider ? { provider: parsed.provider } : {}),
        model: parsed.model,
      });
    } else if (cid === 'effort' || cid === 'thought_level') {
      res = harnessRuntime.setSessionModelConfig(sid, { reasoningEffort: String(val || 'off') });
    } else {
      throw makeRpcFailure(RPC_ERR.INVALID_PARAMS, `不支持的配置项：${cid}`, 'UNSUPPORTED_CONFIG');
    }

    if (!res || res.ok === false) {
      const errCode = res && res.code === 'PROVIDER_UNCONFIGURED' ? RPC_ERR.AUTH_BACKEND_REQUIRED : RPC_ERR.INVALID_PARAMS;
      throw makeRpcFailure(errCode, (res && res.error) || '切换配置失败', (res && res.code) || 'CONFIG_FAILED');
    }

    const { configOptions } = buildConfigForSession(sid);
    emitUpdate(sid, { sessionUpdate: 'config_option_update', configOptions });
    return { configOptions };
  }

  /** 启动一轮对话（异步完成后给原 promptConn 回 result/error；连接断开则回合照常跑完）。 */
  function promptSession(conn, rpcId, rawParams) {
    if (!isPlainObject(rawParams) || typeof rawParams.sessionId !== 'string' || !Array.isArray(rawParams.prompt)) {
      conn.send(formatError(rpcId, RPC_ERR.INVALID_PARAMS, 'sessionId 与 prompt 数组必填', 'INVALID_PARAMS'));
      return;
    }
    const sid = rawParams.sessionId.trim();
    if (!store.load(sid)) {
      conn.send(formatError(rpcId, RPC_ERR.NOT_FOUND, `会话不存在：${sid}`, 'SESSION_NOT_FOUND'));
      return;
    }

    const reqIdRaw = isPlainObject(rawParams._meta) ? rawParams._meta['dev.agentsoul/requestId'] : undefined;
    let requestId = null;
    if (reqIdRaw !== undefined && reqIdRaw !== null && reqIdRaw !== '') {
      if (typeof reqIdRaw !== 'string' || !REQUEST_ID_RE.test(reqIdRaw)) {
        conn.send(formatError(rpcId, RPC_ERR.INVALID_PARAMS, 'requestId 格式非法（1..64 位字母数字_-）', 'INVALID_REQUEST_ID'));
        return;
      }
      requestId = reqIdRaw;
    }

    // 1) 按 requestId 幂等去重（草案 §3.5 & §6.2）
    const cacheKey = requestId ? `${sid}\0${requestId}` : null;
    if (cacheKey && requestIdCache.has(cacheKey)) {
      const existing = requestIdCache.get(cacheKey);
      setOwnerConn(sid, conn);
      if (existing.status === 'done') {
        conn.send(formatResult(rpcId, { stopReason: existing.stopReason }));
      } else if (existing.promise) {
        existing.promise.then((stopReason) => {
          if (conn.open) conn.send(formatResult(rpcId, { stopReason }));
        });
      }
      return;
    }

    // 2) 同会话并发冲突保护（拍板 #4：已有回合在跑直接拒绝 SESSION_BUSY）
    const runtimeBusy = harnessRuntime && harnessRuntime.activeTurns && harnessRuntime.activeTurns.has(sid);
    if (activeAcpTurns.has(sid) || runtimeBusy) {
      conn.send(formatError(rpcId, RPC_ERR.SESSION_BUSY, '该会话正在执行中，请等待完成或先中止', 'SESSION_BUSY'));
      return;
    }

    const text = rawParams.prompt
      .filter((b) => isPlainObject(b) && b.type === 'text' && typeof b.text === 'string')
      .map((b) => b.text)
      .join('');
    if (!text.trim()) {
      conn.send(formatError(rpcId, RPC_ERR.INVALID_PARAMS, '发送内容不能为空', 'EMPTY_PROMPT'));
      return;
    }
    if (!harnessRuntime || typeof harnessRuntime.runTurn !== 'function') {
      conn.send(formatError(rpcId, RPC_ERR.INTERNAL, 'HarnessRuntime 未就绪', 'RUNTIME_UNAVAILABLE'));
      return;
    }

    setOwnerConn(sid, conn);

    // 3) 先落盘带 requestId 与来源标记的 USER 帧（§6.2 & §6.5）
    const deviceLabel = String(conn.deviceLabel || '手机').slice(0, 40);
    const userFrame = store.append(sid, FRAME.USER, {
      text,
      ...(requestId ? { requestId } : {}),
      origin: 'mobile',
      originDevice: deviceLabel,
    });

    turnCounter += 1;
    const tSeq = turnCounter;
    const msgIdAgent = `m_${sid}_t${tSeq}_a`;
    const msgIdThought = `m_${sid}_t${tSeq}_t`;

    let resolveDone = () => {};
    const donePromise = new Promise((r) => { resolveDone = r; });

    const turnRec = {
      sessionId: sid,
      requestId,
      promptRpcId: rpcId,
      promptConn: conn,
      cancelledByRequest: false,
      donePromise,
      resolveDone,
    };
    activeAcpTurns.set(sid, turnRec);
    if (cacheKey) rememberRequestId(cacheKey, { status: 'running', promise: donePromise, stopReason: null });

    let toolSeq = 0;
    const activeToolIdByName = new Map();

    const onEvent = (ev) => {
      if (!ev || typeof ev !== 'object') return;
      if (ev.kind === 'delta') {
        const delta = String(ev.delta || '');
        if (!delta) return;
        if (ev.type === 'reasoning') {
          emitUpdate(sid, {
            sessionUpdate: 'agent_thought_chunk',
            messageId: msgIdThought,
            content: { type: 'text', text: delta },
          });
        } else {
          emitUpdate(sid, {
            sessionUpdate: 'agent_message_chunk',
            messageId: msgIdAgent,
            content: { type: 'text', text: delta },
          });
        }
        return;
      }
      if (ev.kind === 'tool') {
        toolSeq += 1;
        const tcId = String(ev.callId || `call_${tSeq}_${toolSeq}`);
        const name = String(ev.name || 'tool');
        activeToolIdByName.set(name, tcId);
        emitUpdate(sid, {
          sessionUpdate: 'tool_call',
          toolCallId: tcId,
          title: name,
          kind: classifyToolKind(name),
          status: 'in_progress',
          ...(ev.args ? { rawInput: ev.args } : {}),
        });
        return;
      }
      if (ev.kind === 'tool_result') {
        const name = String(ev.name || 'tool');
        const tcId = String(ev.callId || activeToolIdByName.get(name) || `call_${tSeq}_${toolSeq}`);
        const contentText = truncateMobileText(ev.content || '', 16000);
        emitUpdate(sid, {
          sessionUpdate: 'tool_call_update',
          toolCallId: tcId,
          status: ev.ok === false ? 'failed' : 'completed',
          content: [{ type: 'content', content: { type: 'text', text: contentText } }],
        });
        return;
      }
      if (ev.kind === 'hmm_push' && extensions) {
        const payload = extensions.formatMemoryRecallNotification(sid, ev);
        const owner = getOwnerConn(sid);
        if (payload && owner) owner.send(formatNotification('_dev.agentsoul/memory_recall', payload));
      }
    };

    Promise.resolve(harnessRuntime.runTurn(sid, null, {
      userText: text,
      userSeq: userFrame.seq,
      onEvent,
      approvalTimeoutMs,
    }))
      .then((res) => {
        activeAcpTurns.delete(sid);
        let stopReason = 'end_turn';
        if (res && res.aborted) stopReason = 'cancelled';
        else if (res && res.maxStepsReached) stopReason = 'max_turn_requests';
        else if (res && res.ok === false && /auth|api key|login|PROVIDER_UNCONFIGURED/i.test(String(res.error || res.code || ''))) {
          if (cacheKey) requestIdCache.delete(cacheKey);
          resolveDone('refusal');
          if (turnRec.promptConn.open) {
            turnRec.promptConn.send(formatError(rpcId, RPC_ERR.AUTH_BACKEND_REQUIRED, '请先在电脑上配置或登录模型后端', 'AUTH_REQUIRED'));
          }
          return;
        }
        if (cacheKey) rememberRequestId(cacheKey, { status: 'done', promise: null, stopReason });
        resolveDone(stopReason);
        if (!turnRec.promptConn.open) return;
        if (turnRec.cancelledByRequest) {
          turnRec.promptConn.send(formatError(rpcId, RPC_ERR.CANCELLED, 'Request cancelled', 'REQUEST_CANCELLED'));
        } else {
          turnRec.promptConn.send(formatResult(rpcId, { stopReason }));
        }
      })
      .catch((err) => {
        activeAcpTurns.delete(sid);
        if (cacheKey) requestIdCache.delete(cacheKey);
        log(`ACP 回合异常 (${sid}): ${String((err && err.message) || err)}`);
        resolveDone('refusal');
        if (turnRec.promptConn.open) {
          turnRec.promptConn.send(formatError(rpcId, RPC_ERR.INTERNAL, String((err && err.message) || '回合执行失败'), 'TURN_FAILED'));
        }
      });
  }

  function cancelSession(rawParams) {
    if (!isPlainObject(rawParams) || typeof rawParams.sessionId !== 'string') return;
    const sid = rawParams.sessionId.trim();
    if (!sid) return;
    if (harnessRuntime && typeof harnessRuntime.abort === 'function') {
      try { harnessRuntime.abort(sid, 'remote_cancelled'); } catch { /* ignore */ }
    }
  }

  function cancelRequest(conn, rawParams) {
    if (!isPlainObject(rawParams) || !Object.prototype.hasOwnProperty.call(rawParams, 'requestId')) return;
    const targetId = rawParams.requestId;
    for (const [sid, t] of activeAcpTurns.entries()) {
      if (t.promptConn === conn && t.promptRpcId === targetId) {
        t.cancelledByRequest = true;
        if (harnessRuntime && typeof harnessRuntime.abort === 'function') {
          try { harnessRuntime.abort(sid, 'request_cancelled'); } catch { /* ignore */ }
        }
        return;
      }
    }
  }

  /** 连接断开时只清理 owner 引用，绝不中止正在跑的回合（草案 §6.3）。 */
  function onConnectionClosed(conn) {
    for (const [sid, owner] of ownerConnBySession.entries()) {
      if (owner === conn) ownerConnBySession.delete(sid);
    }
  }

  /** 只读运行时遥测：活跃会话数（已关联在线连接或正在运行回合的去重会话集合）与运行中回合数。 */
  function getTelemetry() {
    const activeSet = new Set();
    for (const [sid, owner] of ownerConnBySession.entries()) {
      if (owner && owner.open) activeSet.add(sid);
    }
    for (const sid of activeAcpTurns.keys()) {
      activeSet.add(sid);
    }
    return {
      activeSessions: activeSet.size,
      activeTurns: activeAcpTurns.size,
    };
  }

  return {
    defaultCwd: resolvedDefaultCwd,
    getOwnerConn,
    getTelemetry,
    listSessions,
    newSession,
    loadSession,
    resumeSession,
    setConfigOption,
    promptSession,
    cancelSession,
    cancelRequest,
    onConnectionClosed,
  };
}
