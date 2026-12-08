// 原生零依赖 MCP Client Hub —— 让 AgentSoul 作为一等 MCP Client 聚合任意外部 MCP Server
//
// ★ 支持两种标准传输：
//   1. stdio：子进程 + JSON-RPC 2.0 换行分隔帧（initialize → notifications/initialized → tools/list → tools/call）
//   2. http（Streamable HTTP / JSON-RPC over HTTP）：POST JSON-RPC + Mcp-Session-Id + JSON / SSE 响应解析
//
// ★ 隔离与清理原则：
//   · 工具挂载到 ToolRegistry 时统一加命名空间前缀 `mcp_<serverId>__<toolName>`，彻底防止重名冲突；
//   · 每个 server 独立熔断隔离：单个外部 MCP 挂了绝不影响其他 server 或主进程；
//   · disconnect / removeServer / reconnect / disposeAll 均通过 disposer 干净摘除旧工具，0 残留。

import { spawn } from 'node:child_process';

const DEFAULT_PROTOCOL_VERSION = '2024-11-05';
const DEFAULT_TIMEOUT_MS = 15000;
const MAX_STDERR_CHARS = 2048;
const MAX_LIST_PAGES = 20;

const CLIENT_INFO = Object.freeze({
  name: 'agent-soul-harness',
  version: '4.0.0',
});

/** 禁止通过自定义 headers 覆盖的危险或底层传输头 */
const BLOCKED_HEADERS = new Set([
  'host',
  'content-length',
  'transfer-encoding',
  'connection',
  'upgrade',
  'keep-alive',
  'proxy-authorization',
]);

/** 敏感头名（绝不写入日志或状态视图） */
const SENSITIVE_HEADER_RE = /^(authorization|cookie|set-cookie|x-api-key|x-soul-token|x-auth-token|api-key)$/i;

/** 将 serverId / toolName 规范化为合法工具命名空间片段 */
export function sanitizeNamespaceSegment(raw, fallback = 'item') {
  const s = String(raw == null ? '' : raw)
    .trim()
    .replace(/[^a-zA-Z0-9_-]+/g, '_')
    .replace(/^_+|_+$/g, '');
  return s || fallback;
}

/** 构造挂载到 ToolRegistry 的带命名空间工具名：mcp_<serverId>__<toolName> */
export function buildNamespacedToolName(serverId, toolName) {
  return 'mcp_' + sanitizeNamespaceSegment(serverId, 'server') + '__' + sanitizeNamespaceSegment(toolName, 'tool');
}

function normalizeTransport(raw) {
  const t = String(raw || '').trim().toLowerCase();
  if (t === 'stdio') return 'stdio';
  if (t === 'http' || t === 'streamable-http' || t === 'streamable_http' || t === 'sse') return 'http';
  throw new Error('不支持的 MCP 传输类型: ' + raw + '（仅支持 stdio / http）');
}

function sanitizeHeaders(rawHeaders) {
  const out = {};
  if (!rawHeaders || typeof rawHeaders !== 'object' || Array.isArray(rawHeaders)) return out;
  for (const [k, v] of Object.entries(rawHeaders)) {
    const key = String(k || '').trim();
    if (!key || /[\r\n:]/.test(key)) continue;
    const lower = key.toLowerCase();
    if (BLOCKED_HEADERS.has(lower)) continue;
    if (v === undefined || v === null) continue;
    const val = String(v);
    if (/[\r\n]/.test(val)) continue;
    out[key] = val;
  }
  return out;
}

function redactErrorText(err) {
  return String((err && err.message) || err || '未知错误')
    .replace(/bearer\s+[A-Za-z0-9._\-]{6,}/gi, 'Bearer ***')
    .replace(/\b(?:sk|rk|pk)-[A-Za-z0-9._\-]{6,}/g, 'key-***')
    .replace(/\b(api[_-]?key|token|secret|password)\s*[=:]\s*[^\s,;'"}]+/gi, '$1=***')
    .slice(0, 300);
}

function summarizeTarget(spec) {
  if (spec.transport === 'stdio') {
    const cmd = String(spec.command || '').split(/[\\/]/).pop() || 'stdio';
    return 'stdio://' + cmd;
  }
  try {
    const u = new URL(spec.url);
    return u.origin + u.pathname;
  } catch {
    return 'http://(invalid)';
  }
}

function normalizeHttpUrl(rawUrl) {
  const s = String(rawUrl || '').trim();
  let u;
  try { u = new URL(s); } catch { throw new Error('无效的 MCP HTTP URL: ' + s); }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') {
    throw new Error('MCP HTTP URL 仅允许 http/https 协议: ' + u.protocol);
  }
  return u.toString();
}

/** 规范化单条 server 配置 */
function normalizeServerSpec(raw) {
  if (!raw || typeof raw !== 'object') throw new Error('MCP server 配置必须是对象');
  const id = String(raw.id || '').trim();
  if (!id) throw new Error('MCP server 必须提供非空 id');
  if (!/^[a-zA-Z0-9._-]{1,64}$/.test(id)) {
    throw new Error('MCP server id 仅允许字母/数字/._-（1~64 字符）: ' + id);
  }
  const transport = normalizeTransport(raw.transport || (raw.url ? 'http' : (raw.command ? 'stdio' : '')));
  const timeoutMs = Number.isFinite(Number(raw.timeoutMs)) && Number(raw.timeoutMs) > 0
    ? Math.min(Math.floor(Number(raw.timeoutMs)), 300000)
    : DEFAULT_TIMEOUT_MS;

  const base = {
    id,
    name: String(raw.name || id).trim(),
    transport,
    enabled: raw.enabled !== false,
    timeoutMs,
  };

  if (transport === 'stdio') {
    const command = String(raw.command || '').trim();
    if (!command) throw new Error('stdio MCP server 必须提供 command: ' + id);
    const args = Array.isArray(raw.args) ? raw.args.map((x) => String(x)) : [];
    const cwd = raw.cwd ? String(raw.cwd) : undefined;
    const env = (raw.env && typeof raw.env === 'object' && !Array.isArray(raw.env)) ? { ...raw.env } : null;
    return { ...base, command, args, cwd, env };
  }

  const url = normalizeHttpUrl(raw.url);
  const headers = sanitizeHeaders(raw.headers);
  return { ...base, url, headers };
}

/** 从 MCP tools/call 结果提取可读文本 */
function extractCallResultText(result) {
  if (!result || typeof result !== 'object') {
    return result == null ? '' : String(result);
  }
  if (Array.isArray(result.content)) {
    const parts = [];
    for (const block of result.content) {
      if (!block) continue;
      if (typeof block === 'string') { parts.push(block); continue; }
      if (block.type === 'text' && typeof block.text === 'string') {
        parts.push(block.text);
      } else if (block.type === 'resource' && block.resource) {
        if (typeof block.resource.text === 'string') parts.push(block.resource.text);
        else parts.push(JSON.stringify(block.resource));
      } else {
        try { parts.push(JSON.stringify(block)); } catch { /* ignore */ }
      }
    }
    if (parts.length) return parts.join('\n');
  }
  if (result.structuredContent !== undefined) {
    try { return JSON.stringify(result.structuredContent); } catch { /* ignore */ }
  }
  try { return JSON.stringify(result); } catch { return String(result); }
}

/**
 * 解析 text/event-stream（SSE）响应，找到对应 JSON-RPC id 的消息后立即返回并取消流。
 */
async function readSseRpcResponse(resp, expectedId) {
  if (!resp.body || typeof resp.body.getReader !== 'function') {
    const text = await resp.text();
    return parseSseText(text, expectedId);
  }
  const reader = resp.body.getReader();
  const decoder = new TextDecoder();
  let buf = '';
  let dataLines = [];
  let fallback = null;

  const tryFlushEvent = () => {
    if (!dataLines.length) return null;
    const payload = dataLines.join('\n').trim();
    dataLines = [];
    if (!payload || payload === '[DONE]') return null;
    let parsed;
    try { parsed = JSON.parse(payload); } catch { return null; }
    const candidates = Array.isArray(parsed) ? parsed : [parsed];
    for (const msg of candidates) {
      if (!msg || typeof msg !== 'object') continue;
      if (expectedId !== undefined && msg.id === expectedId) return msg;
      if (msg.result !== undefined || msg.error !== undefined) fallback = msg;
    }
    return null;
  };

  try {
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      buf += decoder.decode(value, { stream: true });
      let nl;
      while ((nl = buf.indexOf('\n')) >= 0) {
        let line = buf.slice(0, nl);
        buf = buf.slice(nl + 1);
        if (line.endsWith('\r')) line = line.slice(0, -1);
        if (line === '') {
          const hit = tryFlushEvent();
          if (hit) {
            try { await reader.cancel(); } catch { /* ignore */ }
            return hit;
          }
          continue;
        }
        if (line.startsWith(':')) continue;
        if (line.startsWith('data:')) {
          dataLines.push(line.slice(5).trimStart());
        }
      }
    }
    buf += decoder.decode();
    if (buf.startsWith('data:')) dataLines.push(buf.slice(5).trimStart());
    const hit = tryFlushEvent();
    return hit || fallback;
  } finally {
    try { reader.releaseLock(); } catch { /* ignore */ }
  }
}

function parseSseText(text, expectedId) {
  let dataLines = [];
  let fallback = null;
  const flush = () => {
    if (!dataLines.length) return null;
    const payload = dataLines.join('\n').trim();
    dataLines = [];
    if (!payload) return null;
    try {
      const parsed = JSON.parse(payload);
      const list = Array.isArray(parsed) ? parsed : [parsed];
      for (const m of list) {
        if (!m || typeof m !== 'object') continue;
        if (expectedId !== undefined && m.id === expectedId) return m;
        if (m.result !== undefined || m.error !== undefined) fallback = m;
      }
    } catch { /* ignore */ }
    return null;
  };
  for (const rawLine of String(text || '').split(/\r?\n/)) {
    if (rawLine === '') {
      const hit = flush();
      if (hit) return hit;
    } else if (rawLine.startsWith('data:')) {
      dataLines.push(rawLine.slice(5).trimStart());
    }
  }
  return flush() || fallback;
}

// ── Stdio Transport ──────────────────────────────────────────────────────────

class StdioMcpConnection {
  constructor(spec, { log, onUnexpectedClose }) {
    this.spec = spec;
    this.log = log;
    this.onUnexpectedClose = onUnexpectedClose;
    this.child = null;
    this.nextId = 1;
    this.pending = new Map();
    this.stdoutBuf = '';
    this.stderrTail = '';
    this.closed = false;
    this.closing = false;
  }

  async start() {
    if (this.child) return;
    const env = this.spec.env ? { ...process.env, ...this.spec.env } : { ...process.env };
    const child = spawn(this.spec.command, this.spec.args, {
      cwd: this.spec.cwd || process.cwd(),
      env,
      stdio: ['pipe', 'pipe', 'pipe'],
      windowsHide: true,
    });
    this.child = child;
    this.closed = false;
    this.closing = false;

    const failAll = (err) => {
      for (const [, p] of [...this.pending]) {
        clearTimeout(p.timer);
        p.reject(err);
      }
      this.pending.clear();
    };

    const handleTermination = (reason) => {
      if (this.closed) return;
      this.closed = true;
      const tail = this.stderrTail.trim();
      const msg = reason + (tail ? ' | stderr: ' + tail.slice(-240) : '');
      failAll(new Error(msg));
      if (!this.closing && typeof this.onUnexpectedClose === 'function') {
        try { this.onUnexpectedClose(msg); } catch { /* ignore */ }
      }
    };

    // 必须绑定 error，防止 ENOENT / EPIPE 成为未捕获异常拖垮主进程
    child.on('error', (err) => {
      handleTermination('stdio 子进程启动/运行出错: ' + redactErrorText(err));
    });
    if (child.stdin) child.stdin.on('error', () => { /* 交由 close/exit 处理 */ });
    if (child.stdout) child.stdout.on('error', () => { /* 交由 close/exit 处理 */ });
    if (child.stderr) {
      child.stderr.setEncoding('utf8');
      child.stderr.on('error', () => {});
      child.stderr.on('data', (chunk) => {
        this.stderrTail = (this.stderrTail + chunk).slice(-MAX_STDERR_CHARS);
      });
    }

    if (child.stdout) {
      child.stdout.setEncoding('utf8');
      child.stdout.on('data', (chunk) => this.#onStdoutData(chunk));
    }

    child.on('close', (code, signal) => {
      handleTermination('stdio 子进程已退出（code=' + code + (signal ? ', signal=' + signal : '') + '）');
    });

    // 等一个微周期捕获同步级 spawn 错误（如 ENOENT）
    await new Promise((r) => setImmediate(r));
    if (this.closed) {
      throw new Error('stdio 子进程未能保持运行: ' + (this.stderrTail.trim().slice(-240) || '立即退出'));
    }
  }

  #onStdoutData(chunk) {
    this.stdoutBuf += chunk;
    let idx;
    while ((idx = this.stdoutBuf.indexOf('\n')) >= 0) {
      const line = this.stdoutBuf.slice(0, idx).trim();
      this.stdoutBuf = this.stdoutBuf.slice(idx + 1);
      if (!line) continue;
      let msg;
      try { msg = JSON.parse(line); } catch { continue; }
      if (!msg || typeof msg !== 'object') continue;
      if (msg.id === undefined || msg.id === null) continue;
      const p = this.pending.get(msg.id);
      if (!p) continue;
      clearTimeout(p.timer);
      this.pending.delete(msg.id);
      if (msg.error) {
        const e = new Error(String(msg.error.message || 'MCP JSON-RPC 错误'));
        e.code = msg.error.code;
        e.data = msg.error.data;
        p.reject(e);
      } else {
        p.resolve(msg.result);
      }
    }
  }

  request(method, params, timeoutMs) {
    const tms = Number.isFinite(timeoutMs) && timeoutMs > 0 ? timeoutMs : this.spec.timeoutMs;
    if (this.closed || !this.child || !this.child.stdin || this.child.stdin.destroyed) {
      return Promise.reject(new Error('stdio 连接未就绪或已断开'));
    }
    const id = this.nextId++;
    const payload = JSON.stringify({ jsonrpc: '2.0', id, method, ...(params !== undefined ? { params } : {}) }) + '\n';
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        const e = new Error('MCP stdio 请求超时（' + method + ', ' + tms + 'ms）');
        e.code = 'TIMEOUT';
        reject(e);
      }, tms);
      if (timer.unref) timer.unref();
      this.pending.set(id, { resolve, reject, timer });
      try {
        this.child.stdin.write(payload, 'utf8', (err) => {
          if (!err) return;
          const p = this.pending.get(id);
          if (!p) return;
          clearTimeout(p.timer);
          this.pending.delete(id);
          p.reject(new Error('MCP stdio 写入失败: ' + redactErrorText(err)));
        });
      } catch (err) {
        clearTimeout(timer);
        this.pending.delete(id);
        reject(new Error('MCP stdio 写入异常: ' + redactErrorText(err)));
      }
    });
  }

  notify(method, params) {
    if (this.closed || !this.child || !this.child.stdin || this.child.stdin.destroyed) return;
    const payload = JSON.stringify({ jsonrpc: '2.0', method, ...(params !== undefined ? { params } : {}) }) + '\n';
    try { this.child.stdin.write(payload, 'utf8'); } catch { /* ignore */ }
  }

  async close() {
    this.closing = true;
    const child = this.child;
    this.child = null;

    for (const [, p] of [...this.pending]) {
      clearTimeout(p.timer);
      p.reject(new Error('MCP stdio 连接已关闭'));
    }
    this.pending.clear();

    if (!child) {
      this.closed = true;
      return;
    }

    try { if (child.stdin && !child.stdin.destroyed) child.stdin.end(); } catch { /* ignore */ }

    if (child.exitCode !== null || child.killed) {
      this.closed = true;
      return;
    }

    await new Promise((resolve) => {
      let done = false;
      const finish = () => {
        if (done) return;
        done = true;
        clearTimeout(killTimer);
        clearTimeout(hardTimer);
        this.closed = true;
        resolve();
      };
      child.once('close', finish);
      child.once('exit', finish);
      try { child.kill(); } catch { /* ignore */ }
      const killTimer = setTimeout(() => {
        try { if (child.exitCode === null) child.kill('SIGKILL'); } catch { /* ignore */ }
      }, 600);
      if (killTimer.unref) killTimer.unref();
      const hardTimer = setTimeout(finish, 1500);
      if (hardTimer.unref) hardTimer.unref();
    });
  }
}

// ── Streamable HTTP Transport ────────────────────────────────────────────────

class HttpMcpConnection {
  constructor(spec, { fetchImpl }) {
    this.spec = spec;
    this.fetchImpl = typeof fetchImpl === 'function' ? fetchImpl : globalThis.fetch;
    this.nextId = 1;
    this.sessionId = null;
    this.activeControllers = new Set();
    this.closed = false;
  }

  async start() {
    this.closed = false;
    this.sessionId = null;
  }

  #buildHeaders() {
    const headers = {
      ...this.spec.headers,
      'Content-Type': 'application/json',
      Accept: 'application/json, text/event-stream',
    };
    if (this.sessionId) {
      headers['Mcp-Session-Id'] = this.sessionId;
    }
    return headers;
  }

  async #sendRaw(bodyObj, { expectResponse, timeoutMs }) {
    if (this.closed) throw new Error('HTTP MCP 连接已关闭');
    if (typeof this.fetchImpl !== 'function') throw new Error('当前运行环境缺少 fetch 实现');

    const tms = Number.isFinite(timeoutMs) && timeoutMs > 0 ? timeoutMs : this.spec.timeoutMs;
    const ac = new AbortController();
    this.activeControllers.add(ac);
    const timer = setTimeout(() => ac.abort(new Error('TIMEOUT')), tms);
    if (timer.unref) timer.unref();

    try {
      const resp = await this.fetchImpl(this.spec.url, {
        method: 'POST',
        headers: this.#buildHeaders(),
        body: JSON.stringify(bodyObj),
        signal: ac.signal,
      });

      const sid = resp.headers && typeof resp.headers.get === 'function'
        ? resp.headers.get('mcp-session-id')
        : null;
      if (sid && sid.trim()) this.sessionId = sid.trim();

      if (!resp.ok) {
        const errBody = await resp.text().catch(() => '');
        throw new Error('MCP HTTP ' + resp.status + (errBody ? ': ' + errBody.slice(0, 200) : ''));
      }

      if (!expectResponse || resp.status === 202 || resp.status === 204) {
        try { if (resp.body && typeof resp.body.cancel === 'function') await resp.body.cancel(); } catch { /* ignore */ }
        return null;
      }

      const ct = String((resp.headers && resp.headers.get && resp.headers.get('content-type')) || '').toLowerCase();
      let rpcMsg;
      if (ct.includes('text/event-stream')) {
        rpcMsg = await readSseRpcResponse(resp, bodyObj.id);
      } else {
        const text = await resp.text();
        if (!text.trim()) return null;
        try {
          rpcMsg = JSON.parse(text);
        } catch {
          throw new Error('MCP HTTP 返回了无法解析的 JSON 响应');
        }
        if (Array.isArray(rpcMsg)) {
          rpcMsg = rpcMsg.find((m) => m && m.id === bodyObj.id) || rpcMsg[0] || null;
        }
      }

      if (!rpcMsg || typeof rpcMsg !== 'object') {
        throw new Error('MCP HTTP 响应缺少有效 JSON-RPC 消息');
      }
      if (rpcMsg.error) {
        const e = new Error(String(rpcMsg.error.message || 'MCP HTTP JSON-RPC 错误'));
        e.code = rpcMsg.error.code;
        e.data = rpcMsg.error.data;
        throw e;
      }
      return rpcMsg.result;
    } catch (e) {
      if (ac.signal.aborted) {
        const te = new Error('MCP HTTP 请求超时或已取消（' + (bodyObj.method || '') + ', ' + tms + 'ms）');
        te.code = 'TIMEOUT';
        throw te;
      }
      throw e;
    } finally {
      clearTimeout(timer);
      this.activeControllers.delete(ac);
    }
  }

  request(method, params, timeoutMs) {
    const id = this.nextId++;
    return this.#sendRaw(
      { jsonrpc: '2.0', id, method, ...(params !== undefined ? { params } : {}) },
      { expectResponse: true, timeoutMs }
    );
  }

  async notify(method, params) {
    try {
      await this.#sendRaw(
        { jsonrpc: '2.0', method, ...(params !== undefined ? { params } : {}) },
        { expectResponse: false, timeoutMs: Math.min(this.spec.timeoutMs, 5000) }
      );
    } catch {
      // notifications/initialized 在部分简易 HTTP server 上可能返回 400/405，不阻断主流程
    }
  }

  async close() {
    this.closed = true;
    for (const ac of [...this.activeControllers]) {
      try { ac.abort(new Error('DISCONNECTED')); } catch { /* ignore */ }
    }
    this.activeControllers.clear();
    this.sessionId = null;
  }
}

// ── Hub 主实现 ────────────────────────────────────────────────────────────────

/**
 * 创建原生零依赖 MCP Client Hub。
 *
 * @param {object} [opts]
 * @param {object} [opts.toolRegistry]  AgentSoul ToolRegistry 实例（可选）
 * @param {object} [opts.config]        配置对象（可选，读取 config.mcp.servers 或 config.mcpServers）
 * @param {Function} [opts.log]         日志函数
 * @param {Function} [opts.fetchImpl]   可选自定义 fetch（测试用）
 */
export function createMcpClientHub({ toolRegistry = null, config = null, log = () => {}, fetchImpl = null } = {}) {
  const logger = typeof log === 'function' ? log : () => {};
  /** @type {Map<string, object>} id -> ServerRecord */
  const servers = new Map();

  function disposeToolsFor(rec) {
    if (!rec || !Array.isArray(rec.disposers)) return 0;
    let removed = 0;
    for (const fn of rec.disposers.splice(0)) {
      try { fn(); removed++; } catch { /* ignore */ }
    }
    rec.tools = [];
    return removed;
  }

  function formatServerView(rec) {
    return {
      id: rec.spec.id,
      name: rec.spec.name,
      transport: rec.spec.transport,
      enabled: rec.spec.enabled,
      target: summarizeTarget(rec.spec),
      status: rec.status,
      toolCount: rec.tools.length,
      tools: rec.tools.map((t) => ({
        name: t.name,
        registeredName: t.registeredName,
        description: t.description,
      })),
      serverInfo: rec.serverInfo ? { ...rec.serverInfo } : null,
      protocolVersion: rec.protocolVersion || null,
      sessionIdPresent: Boolean(rec.conn && rec.conn.sessionId),
      lastError: rec.lastError,
      lastErrorAt: rec.lastErrorAt,
      connectedAt: rec.connectedAt,
      latencyMs: rec.latencyMs,
      headerKeys: rec.spec.headers
        ? Object.keys(rec.spec.headers).map((k) => (SENSITIVE_HEADER_RE.test(k) ? k + ' (redacted)' : k))
        : [],
    };
  }

  function addServer(rawSpec) {
    const spec = normalizeServerSpec(rawSpec);
    const existing = servers.get(spec.id);
    if (existing) {
      // 热更新配置：清理旧工具并关闭旧连接（异步关闭不阻塞同步 addServer）
      disposeToolsFor(existing);
      if (existing.conn) {
        const oldConn = existing.conn;
        existing.conn = null;
        Promise.resolve().then(() => oldConn.close()).catch(() => {});
      }
    }
    const rec = {
      spec,
      conn: null,
      status: 'disconnected',
      tools: [],
      disposers: [],
      serverInfo: null,
      protocolVersion: null,
      lastError: null,
      lastErrorAt: null,
      connectedAt: null,
      latencyMs: null,
    };
    servers.set(spec.id, rec);
    logger('[mcp-hub] 注册 server: ' + spec.id + ' (' + spec.transport + ')');
    return formatServerView(rec);
  }

  async function disconnect(id) {
    const key = String(id || '').trim();
    const rec = servers.get(key);
    if (!rec) return { ok: false, id: key, error: '未知 MCP server: ' + key };

    const removedTools = disposeToolsFor(rec);
    const conn = rec.conn;
    rec.conn = null;
    if (conn) {
      try { await conn.close(); } catch { /* ignore */ }
    }
    rec.status = 'disconnected';
    rec.connectedAt = null;
    logger('[mcp-hub] 断开 server: ' + key + '（摘除工具 ' + removedTools + ' 个）');
    return { ok: true, id: key, status: rec.status, removedTools };
  }

  async function removeServer(id) {
    const key = String(id || '').trim();
    if (!servers.has(key)) return { ok: false, id: key, removed: false, error: '未知 MCP server: ' + key };
    const disc = await disconnect(key);
    servers.delete(key);
    logger('[mcp-hub] 移除 server: ' + key);
    return { ok: true, id: key, removed: true, removedTools: disc.removedTools || 0 };
  }

  async function discoverTools(conn, timeoutMs) {
    const out = [];
    let cursor = undefined;
    for (let page = 0; page < MAX_LIST_PAGES; page++) {
      const params = cursor ? { cursor } : {};
      const res = await conn.request('tools/list', params, timeoutMs);
      const batch = res && Array.isArray(res.tools) ? res.tools : [];
      for (const t of batch) {
        if (!t || !t.name) continue;
        out.push({
          name: String(t.name),
          description: String(t.description || ''),
          inputSchema: (t.inputSchema && typeof t.inputSchema === 'object')
            ? t.inputSchema
            : { type: 'object', properties: {} },
        });
      }
      if (!res || !res.nextCursor) break;
      cursor = String(res.nextCursor);
    }
    return out;
  }

  function mountTools(rec, discovered) {
    disposeToolsFor(rec);
    const mounted = [];
    const seenNames = new Set();

    for (const rawTool of discovered) {
      let regName = buildNamespacedToolName(rec.spec.id, rawTool.name);
      let suffix = 2;
      while (seenNames.has(regName) || (toolRegistry && toolRegistry.tools && toolRegistry.tools.has(regName))) {
        regName = buildNamespacedToolName(rec.spec.id, rawTool.name) + '_' + (suffix++);
      }
      seenNames.add(regName);

      const entry = {
        name: rawTool.name,
        registeredName: regName,
        description: rawTool.description,
        inputSchema: rawTool.inputSchema,
      };
      mounted.push(entry);

      if (toolRegistry && typeof toolRegistry.register === 'function') {
        const descPrefix = '[MCP:' + rec.spec.id + '] ';
        const dispose = toolRegistry.register({
          name: regName,
          description: descPrefix + (rawTool.description || rawTool.name),
          parameters: rawTool.inputSchema || { type: 'object', properties: {} },
          digest: { kind: 'auto', targetArgs: [], foldPolicy: 'turn-end' },
          timeoutMs: rec.spec.timeoutMs,
          handler: async (args) => {
            const callRes = await callTool(rec.spec.id, rawTool.name, args || {});
            if (callRes.isError) {
              throw new Error(callRes.text || ('MCP 工具返回错误: ' + rawTool.name));
            }
            return callRes.text !== '' ? callRes.text : callRes.raw;
          },
        });
        if (typeof dispose === 'function') rec.disposers.push(dispose);
      }
    }

    rec.tools = mounted;
    return mounted;
  }

  async function connect(id) {
    const key = String(id || '').trim();
    const rec = servers.get(key);
    if (!rec) return { ok: false, id: key, status: 'error', error: '未知 MCP server: ' + key };

    // 先清理旧连接与旧工具，防止重复注册或僵尸进程
    disposeToolsFor(rec);
    if (rec.conn) {
      const old = rec.conn;
      rec.conn = null;
      try { await old.close(); } catch { /* ignore */ }
    }

    const t0 = Date.now();
    let conn = null;
    try {
      if (rec.spec.transport === 'stdio') {
        conn = new StdioMcpConnection(rec.spec, {
          log: logger,
          onUnexpectedClose: (reason) => {
            if (rec.conn !== conn) return;
            rec.conn = null;
            disposeToolsFor(rec);
            rec.status = 'error';
            rec.lastError = redactErrorText(reason);
            rec.lastErrorAt = new Date().toISOString();
            logger('[mcp-hub] server 异常断开: ' + key + ' · ' + rec.lastError);
          },
        });
      } else {
        conn = new HttpMcpConnection(rec.spec, { fetchImpl });
      }

      await conn.start();
      const initRes = await conn.request('initialize', {
        protocolVersion: DEFAULT_PROTOCOL_VERSION,
        capabilities: {},
        clientInfo: CLIENT_INFO,
      }, rec.spec.timeoutMs);

      await Promise.resolve(conn.notify('notifications/initialized', {}));

      const discovered = await discoverTools(conn, rec.spec.timeoutMs);
      rec.conn = conn;
      rec.serverInfo = (initRes && initRes.serverInfo && typeof initRes.serverInfo === 'object')
        ? { name: String(initRes.serverInfo.name || ''), version: String(initRes.serverInfo.version || '') }
        : null;
      rec.protocolVersion = (initRes && initRes.protocolVersion) ? String(initRes.protocolVersion) : DEFAULT_PROTOCOL_VERSION;
      mountTools(rec, discovered);

      rec.status = 'connected';
      rec.lastError = null;
      rec.lastErrorAt = null;
      rec.connectedAt = new Date().toISOString();
      rec.latencyMs = Date.now() - t0;

      logger('[mcp-hub] 已连接 ' + key + '（' + rec.spec.transport + '，发现工具 ' + rec.tools.length + ' 个，' + rec.latencyMs + 'ms）');
      return {
        ok: true,
        id: key,
        status: rec.status,
        toolCount: rec.tools.length,
        tools: rec.tools.map((t) => t.registeredName),
        latencyMs: rec.latencyMs,
      };
    } catch (err) {
      if (conn) {
        try { await conn.close(); } catch { /* ignore */ }
      }
      disposeToolsFor(rec);
      rec.conn = null;
      rec.status = 'error';
      rec.latencyMs = Date.now() - t0;
      rec.lastError = redactErrorText(err);
      rec.lastErrorAt = new Date().toISOString();
      logger('[mcp-hub] 连接失败（已隔离）' + key + ': ' + rec.lastError);
      return {
        ok: false,
        id: key,
        status: rec.status,
        toolCount: 0,
        latencyMs: rec.latencyMs,
        error: rec.lastError,
      };
    }
  }

  async function reconnect(id) {
    await disconnect(id);
    return connect(id);
  }

  async function callTool(serverId, toolName, args = {}, opts = {}) {
    const key = String(serverId || '').trim();
    const rec = servers.get(key);
    if (!rec) throw new Error('未知 MCP server: ' + key);
    if (rec.status !== 'connected' || !rec.conn) {
      throw new Error('MCP server 未连接: ' + key + '（status=' + rec.status + '）');
    }
    const name = String(toolName || '').trim();
    if (!name) throw new Error('callTool 需要非空 toolName');

    const t0 = Date.now();
    const timeoutMs = Number.isFinite(Number(opts.timeoutMs)) && Number(opts.timeoutMs) > 0
      ? Number(opts.timeoutMs)
      : rec.spec.timeoutMs;
    try {
      const result = await rec.conn.request('tools/call', {
        name,
        arguments: (args && typeof args === 'object') ? args : {},
      }, timeoutMs);
      const latencyMs = Date.now() - t0;
      rec.latencyMs = latencyMs;
      const isError = Boolean(result && result.isError === true);
      const text = extractCallResultText(result);
      return {
        ok: !isError,
        isError,
        serverId: key,
        toolName: name,
        text,
        content: Array.isArray(result && result.content) ? result.content : [],
        raw: result ?? null,
        latencyMs,
      };
    } catch (err) {
      const latencyMs = Date.now() - t0;
      rec.latencyMs = latencyMs;
      rec.lastError = redactErrorText(err);
      rec.lastErrorAt = new Date().toISOString();
      // 若底层传输已死亡，立即切 error 并摘除工具，防止继续调用僵尸连接
      if (rec.conn && rec.conn.closed) {
        rec.conn = null;
        disposeToolsFor(rec);
        rec.status = 'error';
      }
      throw new Error('MCP 工具调用失败（' + key + '/' + name + '）: ' + rec.lastError);
    }
  }

  function listServers() {
    return [...servers.values()].map(formatServerView);
  }

  async function connectAll() {
    const targets = [...servers.values()].filter((r) => r.spec.enabled);
    const results = await Promise.all(targets.map((r) => connect(r.spec.id)));
    return results;
  }

  async function disposeAll() {
    const ids = [...servers.keys()];
    await Promise.all(ids.map((id) => disconnect(id)));
    return { ok: true, disposed: ids.length };
  }

  function view() {
    const list = listServers();
    let connected = 0;
    let error = 0;
    let disconnected = 0;
    let totalTools = 0;
    for (const s of list) {
      if (s.status === 'connected') connected++;
      else if (s.status === 'error') error++;
      else disconnected++;
      totalTools += s.toolCount;
    }
    return {
      total: list.length,
      connected,
      error,
      disconnected,
      totalTools,
      servers: list,
    };
  }

  // 从初始配置装载（兼容 config.mcp.servers 与 config.mcpServers 的数组或键值对象形态）
  const initialSpecs = (config && config.mcp && config.mcp.servers) || (config && config.mcpServers) || null;
  if (initialSpecs) {
    const entries = Array.isArray(initialSpecs)
      ? initialSpecs
      : (typeof initialSpecs === 'object'
        ? Object.entries(initialSpecs).map(([id, spec]) => ({ id, ...(spec || {}) }))
        : []);
    for (const spec of entries) {
      try { addServer(spec); } catch (e) {
        logger('[mcp-hub] 跳过无效初始配置: ' + redactErrorText(e));
      }
    }
  }

  return {
    addServer,
    removeServer,
    connect,
    disconnect,
    reconnect,
    connectAll,
    listServers,
    callTool,
    disposeAll,
    view,
  };
}

export default {
  createMcpClientHub,
  sanitizeNamespaceSegment,
  buildNamespacedToolName,
};
