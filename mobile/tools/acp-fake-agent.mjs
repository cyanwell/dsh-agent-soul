#!/usr/bin/env node
// 只在测试里用的最小 ACP agent（Agent Client Protocol v1，见 agentclientprotocol.com）。
//
// 【用途】
//   给 soul-llm 的 ACP 客户端做端到端测试用的假 agent，也给手机端连上来实测（WebSocket 模式）。
//   行为完全确定，客户端测试可以逐帧比对输出。这不是产品代码：不接模型，不读写文件，除了 WebSocket 监听不联网。
//   单文件，只用 Node 内置模块，不引任何依赖。
//
// 【运行】
//   stdio：node tools/acp-fake-agent.mjs
//   - stdin / stdout 上按行收发 JSON-RPC 2.0，每行一条消息（UTF-8，行尾 \n，容忍 \r\n）。
//   - stdout 只写协议消息，每条一行（JSON.stringify 后加 \n），都带 "jsonrpc":"2.0"；日志（很少）只写 stderr。
//   - stdin 关闭后，等已写出的消息冲刷完，以退出码 0 退出（还挂着的回合直接丢弃）。
//
//   WebSocket：node tools/acp-fake-agent.mjs --ws 127.0.0.1:0 [--token <假凭证>] [--auth bearer|x-chat-token] [--path <路径>]
//   - 监听 ws://<地址>:<端口>/api/acp/ws（电脑端 ACP 适配器的端点），也认 /acp（RFD 的示例）；给了 --path 就只认它。
//     升级握手和分帧用 node:http、node:crypto 手写（ACP RFD「Streamable HTTP & WebSocket」的 WS 部分）：
//     一个文本帧一条 JSON-RPC 消息；二进制帧忽略；回 Ping；客户端帧必须带掩码；单条上限 16 MiB。
//   - 启动后 stdout 第一行打印 `listening ws://<地址>:<端口>/api/acp/ws`（端口给 0 时是系统分的），之后 stdout 不再写；
//     日志只写 stderr。
//   - 给了 --token：默认要 `Authorization: Bearer <token>`（--auth x-chat-token 时改成 `X-Chat-Token: <token>`），
//     对不上回 401，JSON 体 {"code":"PAIRING_REQUIRED"}。路径不对回 404 {"code":"NOT_FOUND"}；
//     不是升级请求的普通 HTTP 回 426（Streamable HTTP 没做）。
//   - 101 应答带 Acp-Connection-Id。每个 WebSocket 是一条连接；会话表跨连接共享（测断线重连补拉）。
//   - 一直跑到进程被杀（不看 stdin）。手机实测：--ws 0.0.0.0:<端口>，stderr 会列出本机的局域网地址。
//
// 【协议要点（本文件实现的子集）】
//   - 消息分三类：有 method 有 id = 请求；有 method 无 id = 通知；无 method、有 id、且有 result 或 error = 响应
//     （回给 agent 自己发出的请求）。
//   - 解析失败回 -32700 "Parse error"（id 为 null）；是对象但既不是请求 / 通知也不是响应（含 JSON 数组），
//     回 -32600 "Invalid request"。
//   - agent 发出的请求用字符串 id："agent-1"、"agent-2"……全局递增（跨连接）。
//   - 客户端 → agent 的请求：initialize、session/new、session/list、session/load、session/resume、session/prompt、
//     扩展请求 _dev.agentsoul/ledger/stats、ledger/list、echo/search、pointer/open（只读，见【扩展】）；
//     通知：session/cancel、$/cancel_request。
//   - agent → 客户端：通知 session/update、扩展通知 _dev.agentsoul/affect、_dev.agentsoul/memory_recall；
//     请求 session/request_permission、elicitation/create。
//   - 其余以 `_` 开头的请求、不认识的标准请求回 -32601 "Method not found"；不认识的通知一律忽略。
//   - 错误码：-32602 Invalid params、-32002 Resource not found（会话不存在）、-32800 Request cancelled。
//
// 【连接和会话】
//   - 会话记着「最近一次挂上它的连接」：session/new、session/load、session/resume、session/prompt 都会把会话挂到发请求的连接上。
//     回合的流式更新和 agent 发出的请求都发给这条连接；prompt 的结果回给发 prompt 的那条连接。连接断了就不发（丢掉）。
//   - 连接断开不取消回合：挂着的审批 / 提问、慢回合照样等着。别的连接 load / resume 这个会话后，把还没回应的
//     agent 请求换一个新 id 重发给新连接一次（旧 id 作废，迟到的回应丢掉），新 id 的回应照常生效。
//     stdio 模式只有一条连接，不涉及这些。
//
// 【扩展（只读，数据是固定的假数据）】
//   - 假账本 3 行：1 fact「喜欢喝乌龙茶」、2 promise「周五前把模块 A 的日志整理好」（refs v4log:sess_seed#seq=2）、
//     3 fact「模块 A 的日志在 logs/a 下面」。门牌：会话消息 v4log:<会话>#seq=<n>，账本行 墨:<行号>。
//   - _dev.agentsoul/ledger/stats {} → { rows: 3 }。
//   - _dev.agentsoul/ledger/list { after?: 行号（默认 0）, limit?: 1..200（默认 50）, type? } → { rows: [{ row, type, text, refs?, at }], hasMore }。
//   - _dev.agentsoul/echo/search { query, mode?: all | any（默认 all）, surfaces?: [sessions, ledger, docs]（默认全部）, limit?: 1..50（默认 10）}
//     → { hits: [{ ptr, kind: session | ledger, snippet }] }：按空白切词、不分大小写包含；会话按创建顺序、seq 顺序在前，账本在后。
//   - _dev.agentsoul/pointer/open { ptr, context?: 0..20（默认 1）} → { kind, source, segments: [{ ptr, label, text, focus }], truncated }：
//     会话消息带前后各 context 条；账本行只有它自己。格式不对 -32602，找不到 -32002。
//   - 参数不对一律 -32602。
//
// 【确定性行为（客户端测试逐帧比对，改动前先改测试）】
//   - 内置种子会话 sess_seed（cwd "/soul"，title「种子会话」），历史 4 条（seq 1..4）：
//     user m_seed_u1「你好」、agent m_seed_a1「你好，我在。」、user m_seed_u2「今天记了什么」、agent m_seed_a2「记了两条。」。
//   - 新会话 id 依次 sess_1、sess_2……，title 为 null；所有会话 updatedAt 固定 "2026-12-10T00:00:00Z"。
//   - initialize：不论客户端协议版本，都回固定的能力（protocolVersion 1，loadSession，sessionCapabilities 的 list 和 resume，
//     agentCapabilities._meta["dev.agentsoul/ext"] 声明扩展：version、methods、notifications，
//     以及 defaultCwd "/soul"（手机新建会话用）），和 agentInfo。
//   - session/list：按创建顺序（种子最前），可按 cwd 精确过滤；每页 2 条，cursor 为 "page:<偏移>"，
//     还有下一页才带 nextCursor；cursor 解析不了回 -32602。
//   - session/load：逐条用 session/update 回放历史（user_message_chunk / agent_message_chunk，
//     带 messageId 和 _meta["dev.agentsoul/seq"]；用户消息当初带了 requestId 的，_meta 里再加
//     "dev.agentsoul/requestId"），再回 {}；_meta["dev.agentsoul/afterSeq"] 为数字 k 时只回放 seq > k 的。
//   - session/resume：会话存在就回 {}，不回放；不存在回 -32002。
//   - session/prompt 按 _meta["dev.agentsoul/requestId"] 去重（同一会话内）：同一个 requestId 再来时不开新回合，
//     原回合还在跑就等它结束、回同样的结果（stopReason 或错误），已经结束就直接回原来的结果；重复的请求也会把会话挂到
//     发它的连接上。在等的重复请求收到针对它的 $/cancel_request 时，只撤回它自己（回 -32800），原回合照跑。
//     去重检查在「会话忙」之前：会话有别的回合在跑、又来一个新的 requestId（或没带 requestId），回 -32602。
//   - session/prompt：把 prompt 里 text 块的文字拼成 T；该会话第 n 个回合（每个会话从 1 数）。
//     先把用户消息记进历史（m_<sid>_<n>_u；prompt 的 _meta["dev.agentsoul/requestId"] 是字符串就一起记下），
//     发 _dev.agentsoul/affect { mood: "calm" }；T 含「想起」时再发 _dev.agentsoul/memory_recall
//     { sessionId, items: [{ ptr: "v4log:sess_seed#seq=4", snippet: "记了两条。", reason: "提到了想起" }] }。然后按 T 依次判断：
//       A. 含「慢」：发「我想想……」，然后一直等；本会话的 session/cancel → stopReason cancelled；
//          针对本请求 id 的 $/cancel_request → 回错误 -32800。
//       B. 含「工具」：思考「想一想」、消息「收到：」、tool_call call_<n>（读账本），再发 session/request_permission 等回应：
//          allow → tool_call_update in_progress、completed（「三条记录」），然后同 D 的回显、plan、usage、end_turn；
//          reject → tool_call_update failed、消息「好的，不读了。」、end_turn；
//          cancelled / 错误回应 / 等待中收到本会话 session/cancel → tool_call_update failed、stopReason cancelled。
//       C. 含「问我」：发 elicitation/create（表单问「想叫你什么？」）等回应：
//          accept 且 content.name 是字符串 X → 消息「好的，X。」；其余（decline / cancel / 错误）→「那就不问了。」；然后 end_turn。
//       E. 含「断线」：思考「想一想」、消息「收到：」，然后（只在 WebSocket 模式）关掉发这个 prompt 的连接
//          （不发关闭帧，模拟断网）；回合照常跑完 D 的其余部分，发不出去的丢掉，历史照记。stdio 模式就是 D。
//       D. 其余：思考「想一想」、消息「收到：」、消息 T、plan、usage_update（used = 100*n，size 1000）、end_turn。
//     回合结束时（含取消），把本回合 agent_message_chunk 的文字拼成一条 agent 消息记进历史（m_<sid>_<n>_a），空串不记。
//     思考块 messageId 为 m_<sid>_<n>_t，消息块为 m_<sid>_<n>_a；实时发的块不带 seq。
//   - 输出顺序完全确定：收到的消息（所有连接共用一个收件队列）逐条处理，每处理完一条先让在跑回合的后续逻辑跑到
//     「再次等待」或「结束」，再处理下一条，所以结果不受分包方式影响。

import crypto from 'node:crypto';
import http from 'node:http';
import os from 'node:os';
import process from 'node:process';

// ---------- 常量 ----------

/** 所有会话固定的更新时间（确定性输出）。 */
const FIXED_UPDATED_AT = '2026-12-10T00:00:00Z';
/** session/list 每页条数。 */
const PAGE_SIZE = 2;
/** 新建会话默认用的 cwd（initialize 的扩展声明 dev.agentsoul/ext 里的 defaultCwd 告诉手机）。 */
const DEFAULT_CWD = '/soul';
/** WebSocket 单条消息上限。 */
const WS_MAX_MESSAGE = 16 * 1024 * 1024;
/** RFC 6455 握手用的固定 GUID。 */
const WS_GUID = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11';

/** 用到的 JSON-RPC / ACP 错误：[code, message]。 */
const ERR = {
  PARSE: [-32700, 'Parse error'],
  INVALID_REQUEST: [-32600, 'Invalid request'],
  METHOD_NOT_FOUND: [-32601, 'Method not found'],
  INVALID_PARAMS: [-32602, 'Invalid params'],
  INTERNAL: [-32603, 'Internal error'],
  NOT_FOUND: [-32002, 'Resource not found'],
  CANCELLED: [-32800, 'Request cancelled'],
};

/** initialize 的固定回应。每次新建一份，键的顺序就是输出顺序，别调整。 */
function initializeResult() {
  return {
    protocolVersion: 1,
    agentCapabilities: {
      loadSession: true,
      promptCapabilities: { image: false, audio: false, embeddedContext: false },
      mcpCapabilities: { http: false, sse: false },
      sessionCapabilities: { list: {}, resume: {} },
      _meta: {
        'dev.agentsoul/ext': {
          version: 1,
          methods: ['_dev.agentsoul/ledger/stats', '_dev.agentsoul/ledger/list', '_dev.agentsoul/echo/search', '_dev.agentsoul/pointer/open'],
          notifications: ['_dev.agentsoul/affect', '_dev.agentsoul/memory_recall'],
          defaultCwd: DEFAULT_CWD,
        },
      },
    },
    authMethods: [],
    agentInfo: { name: 'agentsoul-fake-agent', title: 'AgentSoul 测试用假 agent', version: '0.1.0' },
  };
}

/** 假账本（只读扩展用）。 */
const LEDGER = [
  { row: 1, type: 'fact', text: '喜欢喝乌龙茶', at: '2026-12-01T08:00:00Z' },
  { row: 2, type: 'promise', text: '周五前把模块 A 的日志整理好', refs: ['v4log:sess_seed#seq=2'], at: '2026-12-02T09:30:00Z' },
  { row: 3, type: 'fact', text: '模块 A 的日志在 logs/a 下面', at: '2026-12-03T10:15:00Z' },
];

// ---------- 小工具 ----------

function hasOwn(obj, key) {
  return Object.prototype.hasOwnProperty.call(obj, key);
}

/** 是不是普通 JSON 对象（排除 null 和数组）。 */
function isObject(v) {
  return v !== null && typeof v === 'object' && !Array.isArray(v);
}

/** JSON-RPC 允许的 id：字符串、数字或 null。 */
function isValidId(v) {
  return v === null || typeof v === 'string' || typeof v === 'number';
}

/** 日志只写 stderr，尽量少。 */
function log(...parts) {
  process.stderr.write(`[acp-fake-agent] ${parts.join(' ')}\n`);
}

// ---------- 连接与输出 ----------

/**
 * 一条客户端连接。stdio 模式只有一条；WebSocket 模式每个 socket 一条。
 * send(text) 发出一条已经序列化好的消息；drop() 模拟断网（只有 WebSocket 连接有）。
 */
class Conn {
  constructor(label, send, drop = null) {
    this.label = label;
    this.send = send;
    this.dropImpl = drop;
    this.open = true;
  }

  write(frame) {
    if (this.open) this.send(JSON.stringify(frame));
  }

  /** 关掉这条连接（不发关闭帧）。返回是否真的关了（stdio 连接关不了）。 */
  drop() {
    if (!this.open || !this.dropImpl) return false;
    this.open = false;
    this.dropImpl();
    return true;
  }
}

function sendResult(conn, id, result) {
  conn.write({ jsonrpc: '2.0', id, result });
}

function sendError(conn, id, [code, message]) {
  conn.write({ jsonrpc: '2.0', id, error: { code, message } });
}

function sendNotification(conn, method, params) {
  conn.write({ jsonrpc: '2.0', method, params });
}

function sendRequest(conn, id, method, params) {
  conn.write({ jsonrpc: '2.0', id, method, params });
}

/** 回一个回合的结果：{ result } 或 { error: ERR.* }。 */
function replyOutcome(conn, id, outcome) {
  if (outcome.error) sendError(conn, id, outcome.error);
  else sendResult(conn, id, outcome.result);
}

// ---------- 会话 ----------

/**
 * 会话表。Map 保留插入顺序，正好就是 session/list 要的创建顺序（种子会话最前）。
 * 每个会话：{ sessionId, cwd, title, updatedAt, history: [{ seq, role, messageId, text, requestId }], turns, turn, conn }
 * turns 是已开过的回合数，turn 是正在跑的回合（没有就是 null），conn 是最近一次挂上它的连接。
 */
const sessions = new Map();
let newSessionCount = 0;

function createSession(sessionId, cwd, title) {
  // prompts：带 requestId 的回合，requestId → { outcome（跑完以后的结果）, waiters（重复请求在等的 { conn, id }）}
  const session = { sessionId, cwd, title, updatedAt: FIXED_UPDATED_AT, history: [], turns: 0, turn: null, conn: null, prompts: new Map() };
  sessions.set(sessionId, session);
  return session;
}

/** 往历史里追加一条，seq 接着排（从 1 开始）。 */
function appendHistory(session, role, messageId, text, requestId = null) {
  session.history.push({ seq: session.history.length + 1, role, messageId, text, requestId });
}

/** 把会话挂到这条连接上；还没回应的 agent 请求如果当初发给的是别的连接，换新 id 重发一次（旧 id 作废）。 */
function attach(session, conn) {
  session.conn = conn;
  const turn = session.turn;
  if (!turn) return;
  for (const req of turn.requests.values()) {
    if (req.sentTo === conn) continue;
    const wireId = nextAgentRequestId();
    outgoing.delete(req.wireId);
    abandoned.add(req.wireId);
    outgoing.set(wireId, turn);
    req.wireId = wireId;
    req.sentTo = conn;
    sendRequest(conn, wireId, req.method, req.params);
  }
}

// 种子会话：给 session/list、session/load 的测试用。
{
  const seed = createSession('sess_seed', '/soul', '种子会话');
  appendHistory(seed, 'user', 'm_seed_u1', '你好');
  appendHistory(seed, 'agent', 'm_seed_a1', '你好，我在。');
  appendHistory(seed, 'user', 'm_seed_u2', '今天记了什么');
  appendHistory(seed, 'agent', 'm_seed_a2', '记了两条。');
}

// ---------- agent 发出的请求 ----------

let agentRequestCount = 0;
function nextAgentRequestId() {
  agentRequestCount += 1;
  return `agent-${agentRequestCount}`;
}
/** 等回应的 agent 请求：线上的 id → 发出它的回合。 */
const outgoing = new Map();
/** 回合已结束、但客户端可能还会回的请求 id（例如 session/cancel 之后才到的审批回应），到了就静默丢弃。 */
const abandoned = new Set();

// ---------- 回合 ----------

/**
 * 一次 session/prompt 的执行过程。
 * 需要等外部输入时用 nextEvent() 挂起；外部事件由分发器经 deliver() 送进来：
 *   { kind: 'response', id, msg }   —— 本回合发出的请求收到了回应
 *   { kind: 'session_cancel' }      —— 收到本会话的 session/cancel
 *   { kind: 'cancel_request' }      —— 收到针对本 prompt 请求的 $/cancel_request
 */
class Turn {
  constructor(session, conn, requestId, text, clientRequestId = null) {
    this.session = session;
    this.conn = conn; // 发 prompt 的连接：结果回给它
    this.requestId = requestId; // session/prompt 请求的 JSON-RPC id
    this.clientRequestId = clientRequestId; // _meta["dev.agentsoul/requestId"]（手机生成的发送 id），没有是 null
    this.text = text; // T：prompt 里 text 块拼起来
    session.turns += 1;
    this.n = session.turns; // 本会话第几个回合
    this.agentTexts = []; // 本回合发出的 agent_message_chunk 文字
    // 本回合发出、还没回应的请求：第一次发的 id（回合里认它）→ { method, params, sentTo, wireId（当前线上的 id，重发会换）}
    this.requests = new Map();
    this.resolveWait = null;
    this.finished = false;
  }

  messageId(suffix) {
    return `m_${this.session.sessionId}_${this.n}_${suffix}`;
  }

  /** 流式更新和 agent 请求发给会话当前挂着的连接。 */
  get out() {
    return this.session.conn;
  }

  // ----- 输出 -----

  update(update) {
    sendNotification(this.out, 'session/update', { sessionId: this.session.sessionId, update });
  }

  thought(text) {
    this.update({ sessionUpdate: 'agent_thought_chunk', content: { type: 'text', text }, messageId: this.messageId('t') });
  }

  say(text) {
    this.agentTexts.push(text);
    this.update({ sessionUpdate: 'agent_message_chunk', content: { type: 'text', text }, messageId: this.messageId('a') });
  }

  /** 向客户端发请求，返回请求 id。 */
  request(method, params) {
    const id = nextAgentRequestId();
    const conn = this.out;
    this.requests.set(id, { method, params, sentTo: conn, wireId: id });
    outgoing.set(id, this);
    sendRequest(conn, id, method, params);
    return id;
  }

  // ----- 等待 -----

  nextEvent() {
    return new Promise((resolve) => {
      this.resolveWait = resolve;
    });
  }

  /** 分发器送事件进来；回合没在等时返回 false。 */
  deliver(event) {
    const resolve = this.resolveWait;
    if (!resolve) return false;
    this.resolveWait = null;
    resolve(event);
    return true;
  }

  /** 等某个请求的回应，或者等到取消（两种取消事件原样返回）。 */
  async waitFor(requestId) {
    for (;;) {
      const event = await this.nextEvent();
      if (event.kind !== 'response' || event.id === requestId) return event;
    }
  }

  /** 只等取消事件。 */
  async waitForCancel() {
    for (;;) {
      const event = await this.nextEvent();
      if (event.kind !== 'response') return event;
    }
  }

  // ----- 结束 -----

  /** 结束回合：记 agent 消息、清理挂着的请求、回 prompt。只会生效一次。 */
  end(outcome) {
    if (this.finished) return;
    this.finished = true;
    const text = this.agentTexts.join('');
    if (text !== '') appendHistory(this.session, 'agent', this.messageId('a'), text);
    for (const req of this.requests.values()) {
      outgoing.delete(req.wireId);
      abandoned.add(req.wireId);
    }
    this.requests.clear();
    this.resolveWait = null;
    this.session.turn = null;
    replyOutcome(this.conn, this.requestId, outcome);
    // 同一个 requestId 的重复请求：回同样的结果，之后再来的直接回这个
    if (this.clientRequestId !== null) {
      const seen = this.session.prompts.get(this.clientRequestId);
      if (seen) {
        seen.outcome = outcome;
        for (const w of seen.waiters) replyOutcome(w.conn, w.id, outcome);
        seen.waiters = [];
      }
    }
  }

  endWith(stopReason) {
    this.end({ result: { stopReason } });
  }

  /** 按取消事件的来源结束：session/cancel → cancelled；$/cancel_request → -32800。 */
  endCancelled(kind) {
    if (kind === 'cancel_request') this.end({ error: ERR.CANCELLED });
    else this.endWith('cancelled');
  }

  /** 内部出错时兜底，免得 prompt 永远没回应。 */
  crash(err) {
    log('回合内部错误：', (err && err.stack) || err);
    this.end({ error: ERR.INTERNAL });
  }

  // ----- 主流程 -----

  async run() {
    const sessionId = this.session.sessionId;
    sendNotification(this.out, '_dev.agentsoul/affect', { sessionId, mood: 'calm' });
    if (this.text.includes('想起')) {
      sendNotification(this.out, '_dev.agentsoul/memory_recall', {
        sessionId,
        items: [{ ptr: 'v4log:sess_seed#seq=4', snippet: '记了两条。', reason: '提到了想起' }],
      });
    }

    // 按顺序判断，先命中的生效。
    if (this.text.includes('慢')) return this.slowBranch();
    if (this.text.includes('工具')) return this.toolBranch();
    if (this.text.includes('问我')) return this.askBranch();
    if (this.text.includes('断线')) return this.dropBranch();
    return this.defaultBranch();
  }

  /** A：先说一句，然后一直等取消。 */
  async slowBranch() {
    this.say('我想想……');
    const event = await this.waitForCancel();
    this.endCancelled(event.kind);
  }

  /** B：工具调用 + 审批。 */
  async toolBranch() {
    const sessionId = this.session.sessionId;
    const toolCallId = `call_${this.n}`;
    this.thought('想一想');
    this.say('收到：');
    this.update({
      sessionUpdate: 'tool_call',
      toolCallId,
      title: '读账本',
      kind: 'read',
      status: 'pending',
      rawInput: { limit: 3 },
    });
    const permissionId = this.request('session/request_permission', {
      sessionId,
      toolCall: { toolCallId, title: '读账本', kind: 'read', status: 'pending' },
      options: [
        { optionId: 'allow', name: '允许一次', kind: 'allow_once' },
        { optionId: 'reject', name: '拒绝', kind: 'reject_once' },
      ],
      _meta: { 'dev.agentsoul/level': 'L1' },
    });

    const event = await this.waitFor(permissionId);
    const decision = event.kind === 'response' ? permissionDecision(event.msg) : event.kind;

    if (decision === 'allow') {
      this.update({ sessionUpdate: 'tool_call_update', toolCallId, status: 'in_progress' });
      this.update({
        sessionUpdate: 'tool_call_update',
        toolCallId,
        status: 'completed',
        content: [{ type: 'content', content: { type: 'text', text: '三条记录' } }],
        rawOutput: { rows: 3 },
      });
      this.echoPlanUsageEnd();
      return;
    }

    this.update({ sessionUpdate: 'tool_call_update', toolCallId, status: 'failed' });
    if (decision === 'reject') {
      this.say('好的，不读了。');
      this.endWith('end_turn');
    } else {
      // 'cancelled'（审批答 cancelled、错误回应、看不懂的回应）/ 'session_cancel' / 'cancel_request'
      this.endCancelled(decision);
    }
  }

  /** C：表单问一句称呼。 */
  async askBranch() {
    const elicitationId = this.request('elicitation/create', {
      sessionId: this.session.sessionId,
      mode: 'form',
      message: '想叫你什么？',
      requestedSchema: {
        type: 'object',
        properties: { name: { type: 'string', title: '称呼' } },
        required: ['name'],
      },
    });

    const event = await this.waitFor(elicitationId);
    if (event.kind !== 'response') {
      this.endCancelled(event.kind);
      return;
    }
    const name = acceptedName(event.msg);
    this.say(name === null ? '那就不问了。' : `好的，${name}。`);
    this.endWith('end_turn');
  }

  /** E：说半句就断网（只在 WebSocket 模式真的断），回合照常跑完。 */
  dropBranch() {
    this.thought('想一想');
    this.say('收到：');
    if (this.conn.drop()) log(`「断线」：关掉了连接 ${this.conn.label}`);
    this.echoPlanUsageEnd();
  }

  /** D：默认回合。 */
  defaultBranch() {
    this.thought('想一想');
    this.say('收到：');
    this.echoPlanUsageEnd();
  }

  /** D 的第 3 步起（B 的 allow、E 也走这里）：回显 T、plan、usage_update、end_turn。 */
  echoPlanUsageEnd() {
    this.say(this.text);
    this.update({ sessionUpdate: 'plan', entries: [{ content: '回答', priority: 'high', status: 'completed' }] });
    this.update({ sessionUpdate: 'usage_update', used: 100 * this.n, size: 1000 });
    this.endWith('end_turn');
  }
}

/** 判断是不是错误回应（error 字段非空）。 */
function isErrorResponse(msg) {
  return msg.error !== undefined && msg.error !== null;
}

/** 审批回应 → 'allow' / 'reject' / 'cancelled'。错误回应、看不懂的回应都按 cancelled 处理。 */
function permissionDecision(msg) {
  if (isErrorResponse(msg)) return 'cancelled';
  const outcome = isObject(msg.result) ? msg.result.outcome : undefined;
  if (isObject(outcome) && outcome.outcome === 'selected') {
    if (outcome.optionId === 'allow') return 'allow';
    if (outcome.optionId === 'reject') return 'reject';
  }
  return 'cancelled';
}

/** 表单回应里接受的称呼；不是 accept、没给字符串 name、错误回应，都返回 null。 */
function acceptedName(msg) {
  if (isErrorResponse(msg) || !isObject(msg.result)) return null;
  const { action, content } = msg.result;
  if (action !== 'accept' || !isObject(content) || typeof content.name !== 'string') return null;
  return content.name;
}

// ---------- 请求处理 ----------

function onSessionNew(conn, id, params) {
  if (!isObject(params) || typeof params.cwd !== 'string') return sendError(conn, id, ERR.INVALID_PARAMS);
  newSessionCount += 1;
  const sessionId = `sess_${newSessionCount}`;
  createSession(sessionId, params.cwd, null).conn = conn;
  return sendResult(conn, id, { sessionId });
}

function onSessionList(conn, id, params) {
  const p = params === undefined || params === null ? {} : params;
  if (!isObject(p)) return sendError(conn, id, ERR.INVALID_PARAMS);

  // cwd / cursor 缺省或 null 都表示不用。
  const cwd = p.cwd === undefined ? null : p.cwd;
  if (cwd !== null && typeof cwd !== 'string') return sendError(conn, id, ERR.INVALID_PARAMS);

  let offset = 0;
  if (p.cursor !== undefined && p.cursor !== null) {
    const m = typeof p.cursor === 'string' ? /^page:(\d+)$/.exec(p.cursor) : null;
    const value = m ? Number(m[1]) : NaN;
    if (!Number.isSafeInteger(value)) return sendError(conn, id, ERR.INVALID_PARAMS);
    offset = value;
  }

  const matched = [...sessions.values()].filter((s) => cwd === null || s.cwd === cwd);
  const result = {
    sessions: matched.slice(offset, offset + PAGE_SIZE).map((s) => ({
      sessionId: s.sessionId,
      cwd: s.cwd,
      title: s.title,
      updatedAt: s.updatedAt,
    })),
  };
  if (offset + PAGE_SIZE < matched.length) result.nextCursor = `page:${offset + PAGE_SIZE}`;
  return sendResult(conn, id, result);
}

function onSessionLoad(conn, id, params) {
  if (!isObject(params) || typeof params.sessionId !== 'string') return sendError(conn, id, ERR.INVALID_PARAMS);
  const session = sessions.get(params.sessionId);
  if (!session) return sendError(conn, id, ERR.NOT_FOUND);

  const afterSeqRaw = isObject(params._meta) ? params._meta['dev.agentsoul/afterSeq'] : undefined;
  const afterSeq = typeof afterSeqRaw === 'number' ? afterSeqRaw : null;

  for (const entry of session.history) {
    if (afterSeq !== null && !(entry.seq > afterSeq)) continue;
    const meta = { 'dev.agentsoul/seq': entry.seq };
    if (entry.requestId !== null) meta['dev.agentsoul/requestId'] = entry.requestId;
    sendNotification(conn, 'session/update', {
      sessionId: session.sessionId,
      update: {
        sessionUpdate: entry.role === 'user' ? 'user_message_chunk' : 'agent_message_chunk',
        content: { type: 'text', text: entry.text },
        messageId: entry.messageId,
        _meta: meta,
      },
    });
  }
  sendResult(conn, id, {});
  attach(session, conn);
  return undefined;
}

function onSessionResume(conn, id, params) {
  if (!isObject(params) || typeof params.sessionId !== 'string') return sendError(conn, id, ERR.INVALID_PARAMS);
  const session = sessions.get(params.sessionId);
  if (!session) return sendError(conn, id, ERR.NOT_FOUND);
  sendResult(conn, id, {});
  attach(session, conn);
  return undefined;
}

function onSessionPrompt(conn, id, params) {
  if (!isObject(params) || typeof params.sessionId !== 'string') return sendError(conn, id, ERR.INVALID_PARAMS);
  const session = sessions.get(params.sessionId);
  if (!session) return sendError(conn, id, ERR.NOT_FOUND);
  if (!Array.isArray(params.prompt)) return sendError(conn, id, ERR.INVALID_PARAMS);
  const requestIdRaw = isObject(params._meta) ? params._meta['dev.agentsoul/requestId'] : undefined;
  const requestId = typeof requestIdRaw === 'string' ? requestIdRaw : null;

  // 同一个 requestId 不跑第二轮：原回合还在跑就等它跑完回同样的结果，跑完了直接回原来的结果。
  if (requestId !== null) {
    const seen = session.prompts.get(requestId);
    if (seen) {
      attach(session, conn);
      if (seen.outcome) replyOutcome(conn, id, seen.outcome);
      else seen.waiters.push({ conn, id });
      return undefined;
    }
  }
  // 同一会话同时只跑一个回合（规范没规定并发 prompt 怎么办，这里直接拒）。
  if (session.turn) return sendError(conn, id, ERR.INVALID_PARAMS);

  const text = params.prompt
    .filter((block) => isObject(block) && block.type === 'text' && typeof block.text === 'string')
    .map((block) => block.text)
    .join('');

  attach(session, conn);
  const turn = new Turn(session, conn, id, text, requestId);
  session.turn = turn;
  if (requestId !== null) session.prompts.set(requestId, { outcome: null, waiters: [] });
  appendHistory(session, 'user', turn.messageId('u'), text, requestId);
  turn.run().catch((err) => turn.crash(err));
  return undefined;
}

// ---------- 只读扩展 ----------

/** 扩展处理函数返回 { result } 或 { error: ERR.* }。 */
function replyWith(conn, id, out) {
  if (out.error) sendError(conn, id, out.error);
  else sendResult(conn, id, out.result);
}

/** 可选整数参数：缺省或 null 用默认值；不是 [min, max] 里的整数返回 NaN。 */
function intParam(p, key, dflt, min, max) {
  const v = p[key];
  if (v === undefined || v === null) return dflt;
  return Number.isInteger(v) && v >= min && v <= max ? v : NaN;
}

function paramsObject(params) {
  if (params === undefined || params === null) return {};
  return isObject(params) ? params : null;
}

function ledgerList(params) {
  const p = paramsObject(params);
  if (!p) return { error: ERR.INVALID_PARAMS };
  const after = intParam(p, 'after', 0, 0, Number.MAX_SAFE_INTEGER);
  const limit = intParam(p, 'limit', 50, 1, 200);
  const type = p.type === undefined || p.type === null ? null : p.type;
  if (Number.isNaN(after) || Number.isNaN(limit) || (type !== null && typeof type !== 'string')) return { error: ERR.INVALID_PARAMS };
  const matched = LEDGER.filter((r) => r.row > after && (type === null || r.type === type));
  return { result: { rows: matched.slice(0, limit).map((r) => ({ ...r })), hasMore: matched.length > limit } };
}

function echoSearch(params) {
  const p = paramsObject(params);
  if (!p || typeof p.query !== 'string' || p.query.trim() === '') return { error: ERR.INVALID_PARAMS };
  const mode = p.mode === undefined || p.mode === null ? 'all' : p.mode;
  const surfaces = p.surfaces === undefined || p.surfaces === null ? ['sessions', 'ledger', 'docs'] : p.surfaces;
  const limit = intParam(p, 'limit', 10, 1, 50);
  if ((mode !== 'all' && mode !== 'any') || !Array.isArray(surfaces) || Number.isNaN(limit)) return { error: ERR.INVALID_PARAMS };
  if (!surfaces.every((s) => s === 'sessions' || s === 'ledger' || s === 'docs')) return { error: ERR.INVALID_PARAMS };
  const terms = p.query.toLowerCase().split(/\s+/).filter((t) => t !== '');
  const hit = (text) => {
    const t = text.toLowerCase();
    return mode === 'all' ? terms.every((w) => t.includes(w)) : terms.some((w) => t.includes(w));
  };
  const hits = [];
  if (surfaces.includes('sessions')) {
    for (const s of sessions.values()) {
      for (const e of s.history) {
        if (hit(e.text)) hits.push({ ptr: `v4log:${s.sessionId}#seq=${e.seq}`, kind: 'session', snippet: e.text.slice(0, 120) });
      }
    }
  }
  if (surfaces.includes('ledger')) {
    for (const r of LEDGER) if (hit(r.text)) hits.push({ ptr: `墨:${r.row}`, kind: 'ledger', snippet: r.text.slice(0, 120) });
  }
  // docs：假 agent 没有书房
  return { result: { hits: hits.slice(0, limit) } };
}

function pointerOpen(params) {
  const p = paramsObject(params);
  if (!p || typeof p.ptr !== 'string') return { error: ERR.INVALID_PARAMS };
  const context = intParam(p, 'context', 1, 0, 20);
  if (Number.isNaN(context)) return { error: ERR.INVALID_PARAMS };
  const sessionPtr = /^v4log:([^#]+)#seq=(\d+)$/.exec(p.ptr);
  if (sessionPtr) {
    const session = sessions.get(sessionPtr[1]);
    const seq = Number(sessionPtr[2]);
    if (!session || !session.history.some((e) => e.seq === seq)) return { error: ERR.NOT_FOUND };
    const segments = session.history
      .filter((e) => Math.abs(e.seq - seq) <= context)
      .map((e) => ({
        ptr: `v4log:${session.sessionId}#seq=${e.seq}`,
        label: `${e.role === 'user' ? '用户' : 'agent'} · #${e.seq}`,
        text: e.text,
        focus: e.seq === seq,
      }));
    return { result: { kind: 'session', source: session.sessionId, segments, truncated: false } };
  }
  const ledgerPtr = /^墨:(\d+)$/.exec(p.ptr);
  if (ledgerPtr) {
    const r = LEDGER.find((x) => x.row === Number(ledgerPtr[1]));
    if (!r) return { error: ERR.NOT_FOUND };
    return { result: { kind: 'ledger', source: 'ledger', segments: [{ ptr: p.ptr, label: `第 ${r.row} 行 · ${r.type}`, text: r.text, focus: true }], truncated: false } };
  }
  return { error: ERR.INVALID_PARAMS };
}

function handleRequest(conn, id, method, params) {
  switch (method) {
    case 'initialize':
      return sendResult(conn, id, initializeResult());
    case 'session/new':
      return onSessionNew(conn, id, params);
    case 'session/list':
      return onSessionList(conn, id, params);
    case 'session/load':
      return onSessionLoad(conn, id, params);
    case 'session/resume':
      return onSessionResume(conn, id, params);
    case 'session/prompt':
      return onSessionPrompt(conn, id, params);
    case '_dev.agentsoul/ledger/stats':
      return sendResult(conn, id, { rows: LEDGER.length });
    case '_dev.agentsoul/ledger/list':
      return replyWith(conn, id, ledgerList(params));
    case '_dev.agentsoul/echo/search':
      return replyWith(conn, id, echoSearch(params));
    case '_dev.agentsoul/pointer/open':
      return replyWith(conn, id, pointerOpen(params));
    default:
      // 其他 `_` 扩展请求、不认识的标准请求（含把通知当请求发来的）。
      return sendError(conn, id, ERR.METHOD_NOT_FOUND);
  }
}

// ---------- 通知处理 ----------

function onSessionCancel(params) {
  if (!isObject(params) || typeof params.sessionId !== 'string') return;
  const session = sessions.get(params.sessionId);
  if (session && session.turn) session.turn.deliver({ kind: 'session_cancel' });
  // 没有在跑的回合就忽略。
}

function onCancelRequest(conn, params) {
  if (!isObject(params) || !hasOwn(params, 'requestId')) return;
  for (const session of sessions.values()) {
    // 在等原回合结果的重复请求：只撤回它自己（回 -32800），原回合照跑
    for (const seen of session.prompts.values()) {
      const i = seen.waiters.findIndex((w) => w.conn === conn && w.id === params.requestId);
      if (i !== -1) {
        seen.waiters.splice(i, 1);
        sendError(conn, params.requestId, ERR.CANCELLED);
        return;
      }
    }
    if (session.turn && session.turn.requestId === params.requestId) {
      session.turn.deliver({ kind: 'cancel_request' });
      return;
    }
  }
  // 不是在跑的 prompt 请求：忽略（其他请求都是当场回完的）。
}

function handleNotification(conn, method, params) {
  if (method === 'session/cancel') onSessionCancel(params);
  else if (method === '$/cancel_request') onCancelRequest(conn, params);
  // 其余通知（含 `_` 开头的扩展通知）一律忽略。
}

// ---------- 响应处理（回给 agent 自己发出的请求） ----------

function handleResponse(msg) {
  const turn = outgoing.get(msg.id);
  if (!turn) {
    // 回合已结束后迟到的回应按规范是正常的，静默丢弃；真不认识的 id 记一笔。
    if (!abandoned.delete(msg.id)) log('忽略不认识的回应 id：', JSON.stringify(msg.id));
    return;
  }
  outgoing.delete(msg.id);
  // 线上 id → 回合里认的 id（重发过的请求两者不同）
  let logical = msg.id;
  for (const [id, req] of turn.requests) {
    if (req.wireId === msg.id) {
      logical = id;
      break;
    }
  }
  turn.requests.delete(logical);
  if (!turn.deliver({ kind: 'response', id: logical, msg })) log('回合没在等，丢弃回应：', JSON.stringify(msg.id));
}

// ---------- 分发 ----------

/** 处理一条收到的消息（stdio 的一行，或 WebSocket 的一个文本帧）。 */
function handleMessage(conn, text) {
  if (!conn.open) return; // 已经断开的连接，后面排着的消息不处理

  let msg;
  try {
    msg = JSON.parse(text);
  } catch {
    sendError(conn, null, ERR.PARSE);
    return;
  }
  if (!isObject(msg)) {
    sendError(conn, null, ERR.INVALID_REQUEST); // 含 JSON 数组（ACP 不用批量）
    return;
  }

  const hasId = hasOwn(msg, 'id');
  const replyId = hasId && isValidId(msg.id) ? msg.id : null;

  if (hasOwn(msg, 'method')) {
    if (typeof msg.method !== 'string' || (hasId && !isValidId(msg.id))) {
      sendError(conn, replyId, ERR.INVALID_REQUEST);
      return;
    }
    if (hasId) handleRequest(conn, msg.id, msg.method, msg.params);
    else handleNotification(conn, msg.method, msg.params);
    return;
  }

  if (hasId && (hasOwn(msg, 'result') || hasOwn(msg, 'error'))) {
    handleResponse(msg);
    return;
  }

  sendError(conn, replyId, ERR.INVALID_REQUEST);
}

// 收件队列（所有连接共用）：一次只处理一条，处理完让出到下一个宏任务（setImmediate）。
// 回合的后续逻辑都是 Promise 微任务，宏任务之间会被跑完，于是处理下一条之前，
// 在跑的回合一定已经「再次挂起等待」或「结束」，输出顺序与怎么分包无关。
const END_OF_INPUT = Symbol('end-of-input');
const inbox = [];
let pumpScheduled = false;
let onEndOfInput = () => {};

function enqueue(item) {
  inbox.push(item);
  if (!pumpScheduled) {
    pumpScheduled = true;
    setImmediate(pump);
  }
}

function pump() {
  const item = inbox.shift();
  if (item === END_OF_INPUT) {
    inbox.length = 0;
    pumpScheduled = false;
    onEndOfInput();
    return;
  }
  try {
    handleMessage(item.conn, item.text);
  } catch (err) {
    log('处理消息出错：', (err && err.stack) || err);
  }
  if (inbox.length > 0) setImmediate(pump);
  else pumpScheduled = false;
}

// ---------- stdio 模式 ----------

function runStdio() {
  // 还没写完（回调没回来）的帧数；stdin 关闭后要等它归零再退出，免得异步管道里的数据丢掉。
  let unflushedFrames = 0;
  // stdin 已关闭且之前的输入都处理完了。
  let inputDone = false;

  const maybeExit = () => {
    if (inputDone && unflushedFrames === 0) process.exit(0);
  };
  const onFrameWritten = () => {
    unflushedFrames -= 1;
    maybeExit();
  };

  /** 写一帧：JSON.stringify 会把字符串里的换行转义，所以一帧恰好一行。 */
  const conn = new Conn('stdio', (text) => {
    unflushedFrames += 1;
    process.stdout.write(`${text}\n`, onFrameWritten);
  });
  onEndOfInput = () => {
    inputDone = true;
    maybeExit();
  };

  process.stdout.on('error', (err) => {
    // 客户端先关了读端：当作对方已离开，安静退出。
    if (err && err.code === 'EPIPE') process.exit(0);
    log('stdout 出错：', err && err.message);
    process.exit(1);
  });

  let partial = '';
  process.stdin.setEncoding('utf8'); // 内部用 StringDecoder，多字节字符跨分包也不会被切坏

  const enqueueLine = (rawLine) => {
    const line = rawLine.endsWith('\r') ? rawLine.slice(0, -1) : rawLine;
    if (line.trim() === '') return; // 空行忽略
    enqueue({ conn, text: line });
  };

  let first = true;
  process.stdin.on('data', (chunk) => {
    // Windows 上经管道喂进来的输入开头可能带 BOM
    if (first) {
      first = false;
      if (chunk.startsWith('\uFEFF')) chunk = chunk.slice(1);
    }
    partial += chunk;
    let nl = partial.indexOf('\n');
    while (nl !== -1) {
      enqueueLine(partial.slice(0, nl));
      partial = partial.slice(nl + 1);
      nl = partial.indexOf('\n');
    }
  });

  let inputEnded = false;
  const onInputEnd = () => {
    if (inputEnded) return;
    inputEnded = true;
    if (partial !== '') enqueueLine(partial); // 最后一行没有换行也照常处理
    partial = '';
    enqueue(END_OF_INPUT);
  };

  process.stdin.on('end', onInputEnd);
  process.stdin.on('error', (err) => {
    log('stdin 出错：', err && err.message);
    onInputEnd();
  });
}

// ---------- WebSocket 模式 ----------

/** "127.0.0.1:0"、"0.0.0.0:8899"、"[::1]:0" → { host, port }。 */
function parseHostPort(s) {
  const m = /^\[([^\]]+)\]:(\d+)$/.exec(s) || /^([^:]+):(\d+)$/.exec(s);
  if (!m) throw new Error(`--ws 要写成 地址:端口，例如 127.0.0.1:0；收到 ${s}`);
  const port = Number(m[2]);
  if (!Number.isInteger(port) || port < 0 || port > 65535) throw new Error(`端口不对：${m[2]}`);
  return { host: m[1], port };
}

/** 回一个带 JSON 体的 HTTP 错误并关掉 socket（升级前）。 */
function rejectUpgrade(socket, status, reason, body) {
  const text = JSON.stringify(body);
  socket.end(
    `HTTP/1.1 ${status} ${reason}\r\nContent-Type: application/json\r\nContent-Length: ${Buffer.byteLength(text)}\r\n` +
      `Connection: close\r\n\r\n${text}`,
  );
}

/** 凭证比较（定长时间）。`auth` 是 'bearer'（Authorization: Bearer <token>）或 'x-chat-token'。 */
function authorized(headers, auth, want) {
  if (auth === 'bearer') {
    const m = /^Bearer\s+(.+)$/i.exec(headers.authorization || '');
    return m !== null && tokenMatches(m[1], want);
  }
  return tokenMatches(headers['x-chat-token'], want);
}

function tokenMatches(got, want) {
  if (typeof got !== 'string') return false;
  const a = Buffer.from(got, 'utf8');
  const b = Buffer.from(want, 'utf8');
  return a.length === b.length && crypto.timingSafeEqual(a, b);
}

/** 服务端发一帧（不掩码，FIN=1）。 */
function wsFrame(opcode, payload) {
  const len = payload.length;
  let header;
  if (len < 126) {
    header = Buffer.from([0x80 | opcode, len]);
  } else if (len < 65536) {
    header = Buffer.alloc(4);
    header[0] = 0x80 | opcode;
    header[1] = 126;
    header.writeUInt16BE(len, 2);
  } else {
    header = Buffer.alloc(10);
    header[0] = 0x80 | opcode;
    header[1] = 127;
    header.writeBigUInt64BE(BigInt(len), 2);
  }
  return Buffer.concat([header, payload]);
}

let wsConnCount = 0;

/** 一条升级好的 WebSocket：解帧（掩码、分片、控制帧），文本消息进收件队列。 */
function serveSocket(socket, head) {
  wsConnCount += 1;
  const label = `ws#${wsConnCount}`;
  let closing = false; // 已发关闭帧
  const write = (opcode, payload) => {
    if (!socket.destroyed && !socket.writableEnded) socket.write(wsFrame(opcode, payload));
  };
  const conn = new Conn(
    label,
    (text) => write(0x1, Buffer.from(text, 'utf8')),
    () => {
      // 模拟断网：不发关闭帧，已经写出的数据照常送达（end 会先冲刷再发 FIN）
      closing = true;
      socket.end();
    },
  );
  const fail = (code, why) => {
    if (closing) return;
    closing = true;
    conn.open = false;
    log(`${label} 关闭（${code}）：${why}`);
    const p = Buffer.alloc(2);
    p.writeUInt16BE(code, 0);
    write(0x8, p);
    socket.end();
  };

  let buf = head && head.length ? Buffer.from(head) : Buffer.alloc(0);
  let fragOpcode = 0; // 分片中的消息的 opcode；0 表示没有
  let fragments = [];
  let fragBytes = 0;
  const decoder = new TextDecoder('utf-8', { fatal: true });

  const deliver = (opcode, payload) => {
    if (opcode === 0x2) return; // 二进制帧按 RFD 忽略
    let text;
    try {
      text = decoder.decode(payload);
    } catch {
      fail(1007, '文本帧不是 UTF-8');
      return;
    }
    enqueue({ conn, text });
  };

  const onFrame = (fin, opcode, payload) => {
    if (opcode >= 0x8) {
      if (!fin || payload.length > 125) return fail(1002, '控制帧不能分片、不能超过 125 字节');
      if (opcode === 0x8) {
        // 对方关闭：回同样的码，然后关
        if (!closing) {
          closing = true;
          conn.open = false;
          write(0x8, payload.subarray(0, 2));
          socket.end();
        }
        return undefined;
      }
      if (opcode === 0x9) return write(0xa, payload); // Ping → Pong
      if (opcode === 0xa) return undefined; // Pong
      return fail(1002, `不认识的控制帧 ${opcode}`);
    }
    if (opcode === 0x0) {
      if (!fragOpcode) return fail(1002, '没有开头的续帧');
      fragBytes += payload.length;
      if (fragBytes > WS_MAX_MESSAGE) return fail(1009, '消息太大');
      fragments.push(payload);
      if (fin) {
        const op = fragOpcode;
        const all = Buffer.concat(fragments);
        fragOpcode = 0;
        fragments = [];
        fragBytes = 0;
        deliver(op, all);
      }
      return undefined;
    }
    if (opcode !== 0x1 && opcode !== 0x2) return fail(1002, `不认识的数据帧 ${opcode}`);
    if (fragOpcode) return fail(1002, '上一条分片消息还没完');
    if (fin) return deliver(opcode, payload);
    fragOpcode = opcode;
    fragments = [payload];
    fragBytes = payload.length;
    return undefined;
  };

  const onData = (chunk) => {
    buf = buf.length ? Buffer.concat([buf, chunk]) : chunk;
    while (!closing) {
      if (buf.length < 2) return;
      const b0 = buf[0];
      const b1 = buf[1];
      if (b0 & 0x70) return fail(1002, '没协商扩展却置了 RSV 位');
      if (!(b1 & 0x80)) return fail(1002, '客户端的帧必须带掩码');
      let len = b1 & 0x7f;
      let off = 2;
      if (len === 126) {
        if (buf.length < 4) return;
        len = buf.readUInt16BE(2);
        off = 4;
      } else if (len === 127) {
        if (buf.length < 10) return;
        const big = buf.readBigUInt64BE(2);
        if (big > BigInt(WS_MAX_MESSAGE)) return fail(1009, '消息太大');
        len = Number(big);
        off = 10;
      }
      if (len > WS_MAX_MESSAGE) return fail(1009, '消息太大');
      if (buf.length < off + 4 + len) return;
      const mask = buf.subarray(off, off + 4);
      const payload = Buffer.from(buf.subarray(off + 4, off + 4 + len));
      for (let i = 0; i < payload.length; i += 1) payload[i] ^= mask[i & 3];
      buf = buf.subarray(off + 4 + len);
      onFrame((b0 & 0x80) !== 0, b0 & 0x0f, payload);
    }
  };

  socket.setNoDelay(true);
  socket.on('data', onData);
  socket.on('error', (err) => log(`${label} 出错：`, err && err.message));
  socket.on('close', () => {
    conn.open = false;
    log(`${label} 断开`);
  });
  log(`${label} 已连上`);
  if (buf.length) {
    const first = buf;
    buf = Buffer.alloc(0);
    onData(first);
  }
}

function runWebSocket(hostPort, token, auth, paths) {
  const { host, port } = parseHostPort(hostPort);
  const server = http.createServer((req, res) => {
    // 普通 HTTP（不是升级）：Streamable HTTP 没做
    const path = new URL(req.url || '/', 'http://x').pathname;
    const [status, body] = paths.includes(path) ? [426, { code: 'UPGRADE_REQUIRED' }] : [404, { code: 'NOT_FOUND' }];
    const text = JSON.stringify(body);
    res.writeHead(status, { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(text) });
    res.end(text);
  });

  server.on('upgrade', (req, socket, head) => {
    socket.on('error', () => {});
    const path = new URL(req.url || '/', 'http://x').pathname;
    if (!paths.includes(path)) return rejectUpgrade(socket, 404, 'Not Found', { code: 'NOT_FOUND' });
    const key = req.headers['sec-websocket-key'];
    if ((req.headers.upgrade || '').toLowerCase() !== 'websocket' || req.headers['sec-websocket-version'] !== '13' || typeof key !== 'string') {
      return rejectUpgrade(socket, 400, 'Bad Request', { code: 'BAD_UPGRADE' });
    }
    if (token !== null && !authorized(req.headers, auth, token)) {
      return rejectUpgrade(socket, 401, 'Unauthorized', { code: 'PAIRING_REQUIRED' });
    }
    const accept = crypto.createHash('sha1').update(key + WS_GUID).digest('base64');
    socket.write(
      'HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n' +
        `Sec-WebSocket-Accept: ${accept}\r\nAcp-Connection-Id: ${crypto.randomUUID()}\r\n\r\n`,
    );
    serveSocket(socket, head);
    return undefined;
  });

  server.on('error', (err) => {
    log('监听出错：', err && err.message);
    process.exit(1);
  });

  server.listen(port, host, () => {
    const a = server.address();
    const shown = a.family === 'IPv6' ? `[${a.address}]` : a.address;
    process.stdout.write(`listening ws://${shown}:${a.port}${paths[0]}\n`);
    if (host === '0.0.0.0' || host === '::') {
      const lan = Object.values(os.networkInterfaces())
        .flat()
        .filter((n) => n && !n.internal && n.family === 'IPv4')
        .map((n) => `ws://${n.address}:${a.port}${paths[0]}`);
      log(`本机的局域网地址：${lan.join('  ') || '（没找到）'}`);
    }
    log(`认的路径：${paths.join('、')}；凭证：${token === null ? '不校验（没给 --token）' : auth === 'bearer' ? 'Authorization: Bearer' : 'X-Chat-Token'}`);
  });
}

// ---------- 入口 ----------

function main(argv) {
  const opts = { '--ws': null, '--token': null, '--auth': 'bearer', '--path': null };
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if (!hasOwn(opts, a)) {
      log(`不认识的参数：${a}`);
      process.exit(2);
    }
    const v = argv[(i += 1)];
    if (v === undefined) {
      log(`${a} 后面要跟值`);
      process.exit(2);
    }
    opts[a] = v;
  }
  const ws = opts['--ws'];
  if (ws === null) {
    if (opts['--token'] !== null) log('--token 只在 --ws 模式下有用，忽略');
    runStdio();
    return;
  }
  const auth = opts['--auth'];
  if (auth !== 'bearer' && auth !== 'x-chat-token') {
    log('--auth 只能是 bearer 或 x-chat-token');
    process.exit(2);
  }
  const path = opts['--path'];
  if (path !== null && !path.startsWith('/')) {
    log('--path 要以 / 开头');
    process.exit(2);
  }
  runWebSocket(ws, opts['--token'], auth, path === null ? ['/api/acp/ws', '/acp'] : [path]);
}

main(process.argv.slice(2));
