// src/acp-server/approval-bridge.mjs —— QuestionStore ↔ ACP 远程审批/提问双向桥
//
// 严格对齐草案 §4.2、§4.3、§4.4、§6.3 与单主权威原则：
//   1. 手机远程审批仅暴露 allow_once / reject_once，永不放行 allow_always / reject_always（策略修改权归 PC 独占）；
//   2. 先答者生效：PC 本机（Web/Rust 桌面端）先答或回合撤回时，向手机发 $/cancel_request 撤回卡片；
//   3. 断线不取消：连接断开时不撤回未决审批；重连后 session/load 或 session/resume 时换全新请求 id 重发，旧 id 作废；
//   4. 手机回 outcome="cancelled" 不视为拒绝（草案 §4.2）；
//   5. 每次手机审批决策均落盘至 <dataDir>/acp-approval-audit.jsonl 审计日志。

import fs from 'node:fs';
import path from 'node:path';
import {
  classifyRiskLevel,
  classifyToolKind,
  formatNotification,
  formatRequest,
  isPlainObject,
  truncateMobileText,
} from './protocol.mjs';

export const DEFAULT_APPROVAL_TIMEOUT_MS = 5 * 60 * 1000; // 5 分钟（对齐 §9 拍板第 5 项）

function pickOneShotAnswer(origOptions, decision) {
  const opts = Array.isArray(origOptions) ? origOptions.map(String) : [];
  if (decision === 'allow') {
    const hit = opts.find((o) =>
      /^(允许一次|允许|同意|放行|allow once|allow)$/i.test(o.trim())
      && !/always|总是|始终|同类|本会话/i.test(o)
    );
    return hit || '允许一次';
  }
  const hit = opts.find((o) => /^(拒绝|否|deny|reject)$/i.test(o.trim()) && !/always|总是|始终/i.test(o));
  return hit || '拒绝';
}

export function createApprovalBridge({
  questionStore = null,
  dataDir = '',
  getOwnerConn = () => null,
  log = () => {},
} = {}) {
  let reqSeq = 0;
  // questionId -> { questionId, sessionId, rec, rpcId, conn, sentAt }
  const activeByQuestion = new Map();
  // rpcId -> questionId
  const questionByRpcId = new Map();
  // 已作废的旧 rpcId（迟到应答静默丢弃，最多留最近 500 个防内存增长）
  const abandonedRpcIds = new Set();
  const auditFile = dataDir ? path.join(dataDir, 'acp-approval-audit.jsonl') : '';

  function rememberAbandoned(rpcId) {
    if (!rpcId) return;
    abandonedRpcIds.add(rpcId);
    if (abandonedRpcIds.size > 500) {
      const first = abandonedRpcIds.values().next().value;
      if (first !== undefined) abandonedRpcIds.delete(first);
    }
  }

  function appendAudit(entry) {
    if (!auditFile) return;
    try {
      fs.mkdirSync(path.dirname(auditFile), { recursive: true });
      fs.appendFileSync(auditFile, JSON.stringify({ at: new Date().toISOString(), ...entry }) + '\n', 'utf8');
    } catch { /* 审计落盘异常不阻断主流程 */ }
  }

  function nextRpcId() {
    reqSeq += 1;
    return `agent-${reqSeq}`;
  }

  function sendPermissionToConn(rec, conn) {
    if (!rec || !conn || !conn.open) return null;
    const qid = String(rec.id || '');
    if (!qid) return null;

    // 若此前曾在旧连接/旧 id 上发过，先作废旧 id 并撤回旧卡片
    const prev = activeByQuestion.get(qid);
    if (prev && prev.rpcId) {
      questionByRpcId.delete(prev.rpcId);
      rememberAbandoned(prev.rpcId);
      if (prev.conn && prev.conn.open && prev.conn !== conn) {
        try {
          prev.conn.send(formatNotification('$/cancel_request', { requestId: prev.rpcId }));
        } catch { /* ignore */ }
      }
    }

    const rpcId = nextRpcId();
    const title = String(rec.question || '需要审批确认').slice(0, 320);
    const detail = String(rec.detail || '');
    const kind = classifyToolKind(title);
    const level = classifyRiskLevel(title, detail);
    const toolCall = {
      toolCallId: 'q_' + qid,
      title,
      kind,
      status: 'pending',
      ...(detail ? {
        content: [{ type: 'content', content: { type: 'text', text: truncateMobileText(detail, 4000) } }],
      } : {}),
    };

    // 单主权威红线：手机端仅暴露一次性 allow_once / reject_once，绝不下发 allow_always / reject_always
    const params = {
      sessionId: String(rec.sessionId || 'default'),
      toolCall,
      options: [
        { optionId: 'allow', name: '允许一次', kind: 'allow_once' },
        { optionId: 'reject', name: '拒绝', kind: 'reject_once' },
      ],
      _meta: { 'dev.agentsoul/level': level },
    };

    const ok = conn.send(formatRequest(rpcId, 'session/request_permission', params));
    if (!ok) return null;

    activeByQuestion.set(qid, {
      questionId: qid,
      sessionId: String(rec.sessionId || 'default'),
      rec,
      rpcId,
      conn,
      sentAt: Date.now(),
    });
    questionByRpcId.set(rpcId, qid);
    return rpcId;
  }

  function cancelActiveForQuestion(questionId, { notifyClient = true } = {}) {
    const rec = activeByQuestion.get(questionId);
    if (!rec) return;
    activeByQuestion.delete(questionId);
    if (rec.rpcId) {
      questionByRpcId.delete(rec.rpcId);
      rememberAbandoned(rec.rpcId);
      if (notifyClient && rec.conn && rec.conn.open) {
        try {
          rec.conn.send(formatNotification('$/cancel_request', { requestId: rec.rpcId }));
        } catch { /* ignore */ }
      }
    }
  }

  // 订阅 QuestionStore 生命周期：挂起即推手机，PC 抢答/撤回即发 $/cancel_request
  const unsubs = [];
  if (questionStore) {
    if (typeof questionStore.onAdd === 'function') {
      unsubs.push(questionStore.onAdd((rec) => {
        if (!rec || rec.stage !== 'approval-pending') return;
        const conn = getOwnerConn(rec.sessionId);
        if (conn && conn.open) sendPermissionToConn(rec, conn);
      }));
    }
    if (typeof questionStore.onAnswer === 'function') {
      unsubs.push(questionStore.onAnswer((ev) => {
        if (!ev || !ev.questionId) return;
        const entry = activeByQuestion.get(ev.questionId);
        if (!entry) return;
        // 如果不是刚才由本连接答复的（例如 PC 桌面端先答了），撤回手机卡片
        const answeredByThisMobile = typeof ev.by === 'string'
          && entry.answeredLocally === true;
        cancelActiveForQuestion(ev.questionId, { notifyClient: !answeredByThisMobile });
      }));
    }
    if (typeof questionStore.onWithdraw === 'function') {
      unsubs.push(questionStore.onWithdraw((ev) => {
        if (!ev || !ev.questionId) return;
        cancelActiveForQuestion(ev.questionId, { notifyClient: true });
      }));
    }
  }

  /** 重连或切到会话后（session/load / session/resume）：对挂着的未决审批换全新 id 重发。 */
  function resendPendingForSession(sessionId, conn) {
    if (!questionStore || !conn || !conn.open) return 0;
    const sid = String(sessionId || '').trim();
    if (!sid) return 0;
    let openList = [];
    try {
      const d = typeof questionStore.digest === 'function' ? questionStore.digest(sid) : null;
      openList = Array.isArray(d && d.open) ? d.open : [];
    } catch { openList = []; }

    let count = 0;
    for (const q of openList) {
      if (!q || q.status !== 'open' || q.stage !== 'approval-pending') continue;
      const rpcId = sendPermissionToConn({ ...q, sessionId: sid }, conn);
      if (rpcId) count += 1;
    }
    return count;
  }

  /** 断线时仅解绑旧连接上的 rpcId，绝不取消/拒绝 QuestionStore 中仍挂起的审批（草案 §6.3）。 */
  function onConnectionClosed(conn) {
    for (const [qid, entry] of activeByQuestion.entries()) {
      if (entry.conn !== conn) continue;
      if (entry.rpcId) {
        questionByRpcId.delete(entry.rpcId);
        rememberAbandoned(entry.rpcId);
      }
      entry.conn = null;
      entry.rpcId = null;
      activeByQuestion.set(qid, entry);
    }
  }

  /** 处理手机发回给 agent 请求的 JSON-RPC response。 */
  function handleClientResponse(conn, msg) {
    const rpcId = msg && msg.id;
    const qid = questionByRpcId.get(rpcId);
    if (!qid) {
      // 迟到回应或已撤回/重发后的旧 id：按草案 §4.4 / §6.3 静默丢弃
      abandonedRpcIds.delete(rpcId);
      return false;
    }
    const entry = activeByQuestion.get(qid);
    questionByRpcId.delete(rpcId);
    if (!entry || entry.conn !== conn) {
      rememberAbandoned(rpcId);
      return false;
    }

    // 错误响应（含 -32800）或 outcome=cancelled：草案 §4.2 明确不视为拒绝，保留问题继续等待或交 PC 处理
    if (msg.error !== undefined && msg.error !== null) {
      entry.rpcId = null;
      return true;
    }
    const outcome = isPlainObject(msg.result) ? msg.result.outcome : null;
    if (!isPlainObject(outcome) || outcome.outcome !== 'selected') {
      entry.rpcId = null;
      return true;
    }

    const optId = String(outcome.optionId || '').trim().toLowerCase();
    // 手机只允许 allow（一次性）或 reject（一次性）；任何越权值一律拒绝执行
    if (optId !== 'allow' && optId !== 'reject') {
      log(`拒绝来自手机的非法审批 optionId: ${optId}`);
      entry.rpcId = null;
      return true;
    }

    const mappedAnswer = pickOneShotAnswer(entry.rec?.options, optId);
    entry.answeredLocally = true;
    activeByQuestion.delete(qid);

    const byTag = `mobile:${String(conn.deviceLabel || conn.deviceId || 'phone').slice(0, 30)}`;
    appendAudit({
      deviceId: conn.deviceId || null,
      deviceLabel: conn.deviceLabel || null,
      sessionId: entry.sessionId,
      questionId: qid,
      title: String(entry.rec?.question || '').slice(0, 200),
      decision: optId === 'allow' ? 'allow_once' : 'reject_once',
    });

    if (questionStore && typeof questionStore.answer === 'function') {
      try {
        questionStore.answer(qid, mappedAnswer, byTag);
      } catch (e) {
        log(`写回手机审批结果失败: ${String((e && e.message) || e)}`);
      }
    }
    return true;
  }

  /** Count pending mobile approval records without exposing prompts or credentials. */
  function pendingCount() {
    const ids = new Set(activeByQuestion.keys());
    if (questionStore && typeof questionStore.list === 'function') {
      try {
        const all = questionStore.list({ status: 'open' });
        if (Array.isArray(all)) {
          for (const item of all) {
            const id = String(item?.id || item?.questionId || '').trim();
            if (id) ids.add(id);
          }
        }
      } catch { /* telemetry remains best effort */ }
    }
    return ids.size;
  }

  function dispose() {
    for (const off of unsubs) {
      try { off(); } catch { /* ignore */ }
    }
    unsubs.length = 0;
    for (const qid of [...activeByQuestion.keys()]) {
      cancelActiveForQuestion(qid, { notifyClient: false });
    }
    activeByQuestion.clear();
    questionByRpcId.clear();
  }

  return {
    resendPendingForSession,
    onConnectionClosed,
    handleClientResponse,
    pendingCount,
    dispose,
  };
}
