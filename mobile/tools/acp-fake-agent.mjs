#!/usr/bin/env node
// 只在测试里用的最小 ACP agent（Agent Client Protocol v1，见 agentclientprotocol.com）。
//
// 【用途】
//   给 soul-llm 的 ACP 客户端做端到端测试用的假 agent。行为完全确定，客户端测试可以逐帧比对输出。
//   这不是产品代码：不接模型，不读写文件，不联网。单文件，只用 Node 内置模块，不引任何依赖。
//
// 【运行】
//   node tools/acp-fake-agent.mjs
//   - 传输是 stdio：stdin / stdout 上按行收发 JSON-RPC 2.0，每行一条消息（UTF-8，行尾 \n，容忍 \r\n）。
//   - stdout 只写协议消息，每条一行（JSON.stringify 后加 \n），都带 "jsonrpc":"2.0"；日志（很少）只写 stderr。
//   - stdin 关闭后，等已写出的消息冲刷完，以退出码 0 退出（还挂着的回合直接丢弃）。
//
// 【协议要点（本文件实现的子集）】
//   - 消息分三类：有 method 有 id = 请求；有 method 无 id = 通知；无 method、有 id、且有 result 或 error = 响应
//     （回给 agent 自己发出的请求）。
//   - 解析失败回 -32700 "Parse error"（id 为 null）；是对象但既不是请求 / 通知也不是响应，回 -32600 "Invalid request"。
//   - agent 发出的请求用字符串 id："agent-1"、"agent-2"……全局递增。
//   - 客户端 → agent 的请求：initialize、session/new、session/list、session/load、session/prompt、
//     扩展请求 _dev.agentsoul/ledger/stats；通知：session/cancel、$/cancel_request。
//   - agent → 客户端：通知 session/update、扩展通知 _dev.agentsoul/affect；
//     请求 session/request_permission、elicitation/create。
//   - 其余以 `_` 开头的请求、不认识的标准请求回 -32601 "Method not found"；不认识的通知一律忽略。
//   - 错误码：-32602 Invalid params、-32002 Resource not found（会话不存在）、-32800 Request cancelled。
//
// 【确定性行为（客户端测试逐帧比对，改动前先改测试）】
//   - 内置种子会话 sess_seed（cwd "/soul"，title「种子会话」），历史 4 条（seq 1..4）：
//     user m_seed_u1「你好」、agent m_seed_a1「你好，我在。」、user m_seed_u2「今天记了什么」、agent m_seed_a2「记了两条。」。
//   - 新会话 id 依次 sess_1、sess_2……，title 为 null；所有会话 updatedAt 固定 "2026-12-10T00:00:00Z"。
//   - initialize：不论客户端协议版本，都回固定的能力（protocolVersion 1，loadSession，sessionCapabilities.list，
//     _meta 里声明 dev.agentsoul/ext 扩展）和 agentInfo。
//   - session/list：按创建顺序（种子最前），可按 cwd 精确过滤；每页 2 条，cursor 为 "page:<偏移>"，
//     还有下一页才带 nextCursor；cursor 解析不了回 -32602。
//   - session/load：逐条用 session/update 回放历史（user_message_chunk / agent_message_chunk，
//     带 messageId 和 _meta["dev.agentsoul/seq"]），再回 {}；_meta["dev.agentsoul/afterSeq"] 为数字 k 时只回放 seq > k 的。
//   - session/prompt：把 prompt 里 text 块的文字拼成 T；该会话第 n 个回合（每个会话从 1 数）。
//     先把用户消息记进历史（m_<sid>_<n>_u），发 _dev.agentsoul/affect { mood: "calm" }，再按 T 依次判断：
//       A. 含「慢」：发「我想想……」，然后一直等；本会话的 session/cancel → stopReason cancelled；
//          针对本请求 id 的 $/cancel_request → 回错误 -32800。
//       B. 含「工具」：思考「想一想」、消息「收到：」、tool_call call_<n>（读账本），再发 session/request_permission 等回应：
//          allow → tool_call_update in_progress、completed（「三条记录」），然后同 D 的回显、plan、usage、end_turn；
//          reject → tool_call_update failed、消息「好的，不读了。」、end_turn；
//          cancelled / 错误回应 / 等待中收到本会话 session/cancel → tool_call_update failed、stopReason cancelled。
//       C. 含「问我」：发 elicitation/create（表单问「想叫你什么？」）等回应：
//          accept 且 content.name 是字符串 X → 消息「好的，X。」；其余（decline / cancel / 错误）→「那就不问了。」；然后 end_turn。
//       D. 其余：思考「想一想」、消息「收到：」、消息 T、plan、usage_update（used = 100*n，size 1000）、end_turn。
//     回合结束时（含取消），把本回合 agent_message_chunk 的文字拼成一条 agent 消息记进历史（m_<sid>_<n>_a），空串不记。
//     思考块 messageId 为 m_<sid>_<n>_t，消息块为 m_<sid>_<n>_a；实时发的块不带 seq。
//   - 输出顺序完全确定：收到的消息逐条处理，每处理完一条先让在跑回合的后续逻辑跑到「再次等待」或「结束」，
//     再处理下一条，所以结果不受 stdin 分包方式影响。

import process from 'node:process';

// ---------- 常量 ----------

/** 所有会话固定的更新时间（确定性输出）。 */
const FIXED_UPDATED_AT = '2026-12-10T00:00:00Z';
/** session/list 每页条数。 */
const PAGE_SIZE = 2;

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
      sessionCapabilities: { list: {} },
      _meta: {
        'dev.agentsoul/ext': {
          version: 1,
          methods: ['_dev.agentsoul/ledger/stats'],
          notifications: ['_dev.agentsoul/affect'],
        },
      },
    },
    authMethods: [],
    agentInfo: { name: 'agentsoul-fake-agent', title: 'AgentSoul 测试用假 agent', version: '0.1.0' },
  };
}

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

// ---------- 输出 ----------

// 还没写完（回调没回来）的帧数；stdin 关闭后要等它归零再退出，免得异步管道里的数据丢掉。
let unflushedFrames = 0;
// stdin 已关闭且之前的输入都处理完了。
let inputDone = false;

function maybeExit() {
  if (inputDone && unflushedFrames === 0) process.exit(0);
}

function onFrameWritten() {
  unflushedFrames -= 1;
  maybeExit();
}

/** 写一帧：JSON.stringify 会把字符串里的换行转义，所以一帧恰好一行。 */
function writeFrame(frame) {
  unflushedFrames += 1;
  process.stdout.write(`${JSON.stringify(frame)}\n`, onFrameWritten);
}

function sendResult(id, result) {
  writeFrame({ jsonrpc: '2.0', id, result });
}

function sendError(id, [code, message]) {
  writeFrame({ jsonrpc: '2.0', id, error: { code, message } });
}

function sendNotification(method, params) {
  writeFrame({ jsonrpc: '2.0', method, params });
}

function sendRequest(id, method, params) {
  writeFrame({ jsonrpc: '2.0', id, method, params });
}

process.stdout.on('error', (err) => {
  // 客户端先关了读端：当作对方已离开，安静退出。
  if (err && err.code === 'EPIPE') process.exit(0);
  log('stdout 出错：', err && err.message);
  process.exit(1);
});

// ---------- 会话 ----------

/**
 * 会话表。Map 保留插入顺序，正好就是 session/list 要的创建顺序（种子会话最前）。
 * 每个会话：{ sessionId, cwd, title, updatedAt, history: [{ seq, role, messageId, text }], turns, turn }
 * turns 是已开过的回合数，turn 是正在跑的回合（没有就是 null）。
 */
const sessions = new Map();
let newSessionCount = 0;

function createSession(sessionId, cwd, title) {
  const session = { sessionId, cwd, title, updatedAt: FIXED_UPDATED_AT, history: [], turns: 0, turn: null };
  sessions.set(sessionId, session);
  return session;
}

/** 往历史里追加一条，seq 接着排（从 1 开始）。 */
function appendHistory(session, role, messageId, text) {
  session.history.push({ seq: session.history.length + 1, role, messageId, text });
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
/** 等回应的 agent 请求：id → 发出它的回合。 */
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
  constructor(session, requestId, text) {
    this.session = session;
    this.requestId = requestId; // session/prompt 请求的 id
    this.text = text; // T：prompt 里 text 块拼起来
    session.turns += 1;
    this.n = session.turns; // 本会话第几个回合
    this.agentTexts = []; // 本回合发出的 agent_message_chunk 文字
    this.pending = new Set(); // 本回合发出、还没回应的请求 id
    this.resolveWait = null;
    this.finished = false;
  }

  messageId(suffix) {
    return `m_${this.session.sessionId}_${this.n}_${suffix}`;
  }

  // ----- 输出 -----

  update(update) {
    sendNotification('session/update', { sessionId: this.session.sessionId, update });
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
    agentRequestCount += 1;
    const id = `agent-${agentRequestCount}`;
    this.pending.add(id);
    outgoing.set(id, this);
    sendRequest(id, method, params);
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
    for (const id of this.pending) {
      outgoing.delete(id);
      abandoned.add(id);
    }
    this.pending.clear();
    this.resolveWait = null;
    this.session.turn = null;
    if (outcome.error) sendError(this.requestId, outcome.error);
    else sendResult(this.requestId, outcome.result);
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
    appendHistory(this.session, 'user', this.messageId('u'), this.text);
    sendNotification('_dev.agentsoul/affect', { sessionId, mood: 'calm' });

    // 按顺序判断，先命中的生效。
    if (this.text.includes('慢')) return this.slowBranch();
    if (this.text.includes('工具')) return this.toolBranch();
    if (this.text.includes('问我')) return this.askBranch();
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

  /** D：默认回合。 */
  defaultBranch() {
    this.thought('想一想');
    this.say('收到：');
    this.echoPlanUsageEnd();
  }

  /** D 的第 3 步起（B 的 allow 也走这里）：回显 T、plan、usage_update、end_turn。 */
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

function onSessionNew(id, params) {
  if (!isObject(params) || typeof params.cwd !== 'string') return sendError(id, ERR.INVALID_PARAMS);
  newSessionCount += 1;
  const sessionId = `sess_${newSessionCount}`;
  createSession(sessionId, params.cwd, null);
  return sendResult(id, { sessionId });
}

function onSessionList(id, params) {
  const p = params === undefined || params === null ? {} : params;
  if (!isObject(p)) return sendError(id, ERR.INVALID_PARAMS);

  // cwd / cursor 缺省或 null 都表示不用。
  const cwd = p.cwd === undefined ? null : p.cwd;
  if (cwd !== null && typeof cwd !== 'string') return sendError(id, ERR.INVALID_PARAMS);

  let offset = 0;
  if (p.cursor !== undefined && p.cursor !== null) {
    const m = typeof p.cursor === 'string' ? /^page:(\d+)$/.exec(p.cursor) : null;
    const value = m ? Number(m[1]) : NaN;
    if (!Number.isSafeInteger(value)) return sendError(id, ERR.INVALID_PARAMS);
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
  return sendResult(id, result);
}

function onSessionLoad(id, params) {
  if (!isObject(params) || typeof params.sessionId !== 'string') return sendError(id, ERR.INVALID_PARAMS);
  const session = sessions.get(params.sessionId);
  if (!session) return sendError(id, ERR.NOT_FOUND);

  const afterSeqRaw = isObject(params._meta) ? params._meta['dev.agentsoul/afterSeq'] : undefined;
  const afterSeq = typeof afterSeqRaw === 'number' ? afterSeqRaw : null;

  for (const entry of session.history) {
    if (afterSeq !== null && !(entry.seq > afterSeq)) continue;
    sendNotification('session/update', {
      sessionId: session.sessionId,
      update: {
        sessionUpdate: entry.role === 'user' ? 'user_message_chunk' : 'agent_message_chunk',
        content: { type: 'text', text: entry.text },
        messageId: entry.messageId,
        _meta: { 'dev.agentsoul/seq': entry.seq },
      },
    });
  }
  return sendResult(id, {});
}

function onSessionPrompt(id, params) {
  if (!isObject(params) || typeof params.sessionId !== 'string') return sendError(id, ERR.INVALID_PARAMS);
  const session = sessions.get(params.sessionId);
  if (!session) return sendError(id, ERR.NOT_FOUND);
  if (!Array.isArray(params.prompt)) return sendError(id, ERR.INVALID_PARAMS);
  // 同一会话同时只跑一个回合（规范没规定并发 prompt 怎么办，这里直接拒）。
  if (session.turn) return sendError(id, ERR.INVALID_PARAMS);

  const text = params.prompt
    .filter((block) => isObject(block) && block.type === 'text' && typeof block.text === 'string')
    .map((block) => block.text)
    .join('');

  const turn = new Turn(session, id, text);
  session.turn = turn;
  turn.run().catch((err) => turn.crash(err));
  return undefined;
}

function handleRequest(id, method, params) {
  switch (method) {
    case 'initialize':
      return sendResult(id, initializeResult());
    case 'session/new':
      return onSessionNew(id, params);
    case 'session/list':
      return onSessionList(id, params);
    case 'session/load':
      return onSessionLoad(id, params);
    case 'session/prompt':
      return onSessionPrompt(id, params);
    case '_dev.agentsoul/ledger/stats':
      return sendResult(id, { rows: 3 });
    default:
      // 其他 `_` 扩展请求、不认识的标准请求（含把通知当请求发来的）。
      return sendError(id, ERR.METHOD_NOT_FOUND);
  }
}

// ---------- 通知处理 ----------

function onSessionCancel(params) {
  if (!isObject(params) || typeof params.sessionId !== 'string') return;
  const session = sessions.get(params.sessionId);
  if (session && session.turn) session.turn.deliver({ kind: 'session_cancel' });
  // 没有在跑的回合就忽略。
}

function onCancelRequest(params) {
  if (!isObject(params) || !hasOwn(params, 'requestId')) return;
  for (const session of sessions.values()) {
    if (session.turn && session.turn.requestId === params.requestId) {
      session.turn.deliver({ kind: 'cancel_request' });
      return;
    }
  }
  // 不是在跑的 prompt 请求：忽略（其他请求都是当场回完的）。
}

function handleNotification(method, params) {
  if (method === 'session/cancel') onSessionCancel(params);
  else if (method === '$/cancel_request') onCancelRequest(params);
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
  turn.pending.delete(msg.id);
  if (!turn.deliver({ kind: 'response', id: msg.id, msg })) log('回合没在等，丢弃回应：', JSON.stringify(msg.id));
}

// ---------- 分发 ----------

function handleLine(rawLine) {
  const line = rawLine.endsWith('\r') ? rawLine.slice(0, -1) : rawLine;
  if (line.trim() === '') return; // 空行忽略

  let msg;
  try {
    msg = JSON.parse(line);
  } catch {
    sendError(null, ERR.PARSE);
    return;
  }
  if (!isObject(msg)) {
    sendError(null, ERR.INVALID_REQUEST);
    return;
  }

  const hasId = hasOwn(msg, 'id');
  const replyId = hasId && isValidId(msg.id) ? msg.id : null;

  if (hasOwn(msg, 'method')) {
    if (typeof msg.method !== 'string' || (hasId && !isValidId(msg.id))) {
      sendError(replyId, ERR.INVALID_REQUEST);
      return;
    }
    if (hasId) handleRequest(msg.id, msg.method, msg.params);
    else handleNotification(msg.method, msg.params);
    return;
  }

  if (hasId && (hasOwn(msg, 'result') || hasOwn(msg, 'error'))) {
    handleResponse(msg);
    return;
  }

  sendError(replyId, ERR.INVALID_REQUEST);
}

// 收件队列：一次只处理一行，处理完让出到下一个宏任务（setImmediate）。
// 回合的后续逻辑都是 Promise 微任务，宏任务之间会被跑完，于是处理下一行之前，
// 在跑的回合一定已经「再次挂起等待」或「结束」，输出顺序与 stdin 怎么分包无关。
const END_OF_INPUT = Symbol('end-of-input');
const inbox = [];
let pumpScheduled = false;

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
    inputDone = true;
    maybeExit();
    return;
  }
  try {
    handleLine(item);
  } catch (err) {
    log('处理消息出错：', (err && err.stack) || err);
  }
  if (inbox.length > 0) setImmediate(pump);
  else pumpScheduled = false;
}

// ---------- stdin ----------

let partial = '';
process.stdin.setEncoding('utf8'); // 内部用 StringDecoder，多字节字符跨分包也不会被切坏

process.stdin.on('data', (chunk) => {
  partial += chunk;
  let nl = partial.indexOf('\n');
  while (nl !== -1) {
    enqueue(partial.slice(0, nl));
    partial = partial.slice(nl + 1);
    nl = partial.indexOf('\n');
  }
});

let inputEnded = false;
function onInputEnd() {
  if (inputEnded) return;
  inputEnded = true;
  if (partial !== '') enqueue(partial); // 最后一行没有换行也照常处理
  partial = '';
  enqueue(END_OF_INPUT);
}

process.stdin.on('end', onInputEnd);
process.stdin.on('error', (err) => {
  log('stdin 出错：', err && err.message);
  onInputEnd();
});
