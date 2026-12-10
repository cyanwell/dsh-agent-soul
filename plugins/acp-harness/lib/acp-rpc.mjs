/**
 * Pure Node 22 Standard ACP v1 (Agent Client Protocol) JSON-RPC 2.0 over stdio Transport (< 400 lines, HPA §9.1).
 *
 * - Strictly negotiates ACP protocolVersion === 1.
 * - Handles full bidirectional RPC:
 *     Client -> Agent: initialize, session/new, session/resume|load, session/list,
 *                      session/close, session/prompt, session/cancel,
 *                      session/set_config_option, session/set_mode
 *     Agent -> Client: session/update notifications + session/request_permission & elicitation/create requests
 * - Normalizes configOptions across heterogeneous ACP agents (thought_level/reasoning_effort -> effort, mode -> permission).
 * - Cleans up entire child process tree on Windows (`taskkill /T /F`) and POSIX.
 */

import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import readline from 'node:readline';
import { buildCleanChildEnv } from './acp-profiles.mjs';

export const ACP_AUTH_REQUIRED = -32000;

export function makeTypedError(code, message, extra = {}) {
  const err = new Error(String(message || code));
  err.code = String(code || 'ACP_ERROR');
  Object.assign(err, extra);
  return err;
}

export function normalizeConfigOptions(options = []) {
  return (Array.isArray(options) ? options : []).map((opt) => {
    if (!opt || typeof opt !== 'object') return opt;
    const rawCat = String(opt.category || '').toLowerCase();
    const rawId = String(opt.id || '').toLowerCase();
    let category = opt.category || '';
    if (rawCat === 'thought_level' || rawCat === 'reasoning_effort' || rawId === 'thought_level' || rawId === 'effort') {
      category = 'effort';
    } else if (rawCat === 'mode' || rawId === 'mode' || rawId === 'permission' || rawId === 'permission_mode') {
      category = 'permission';
    } else if (rawCat === 'model' || rawId === 'model') {
      category = 'model';
    }
    return { ...opt, category };
  });
}

function killProcessTree(proc) {
  if (!proc || !proc.pid) return;
  try {
    if (process.platform === 'win32') {
      spawnSync('taskkill.exe', ['/PID', String(proc.pid), '/T', '/F'], {
        windowsHide: true,
        stdio: 'ignore',
        timeout: 5000,
      });
    } else {
      proc.kill('SIGTERM');
    }
  } catch { /* ignore */ }
}

export function createAcpRpcClient({
  executable,
  args = [],
  cwd = os.homedir(),
  extraEnv = {},
  clientInfo = { name: 'agentsoul-acp-harness', version: '1.0.0' },
  onUpdate = () => {},
  onRequest = null,
  onLog = () => {},
  onExit = () => {},
} = {}) {
  let proc = null;
  let rl = null;
  let nextId = 1;
  let started = false;
  let closed = false;
  let initResult = null;
  const pending = new Map();
  const stderrRing = [];

  function rejectAllPending(err) {
    for (const [id, item] of pending.entries()) {
      if (item.timer) clearTimeout(item.timer);
      pending.delete(id);
      item.reject(err);
    }
  }

  function writeMessage(obj) {
    if (!proc || !proc.stdin || proc.stdin.destroyed || !proc.stdin.writable) {
      throw makeTypedError('ACP_NOT_CONNECTED', 'ACP 进程未运行或 stdin 已关闭');
    }
    proc.stdin.write(JSON.stringify(obj) + '\n');
  }

  function sendRequest(method, params = {}, timeoutMs = 45000) {
    return new Promise((resolve, reject) => {
      if (!proc || closed) {
        return reject(makeTypedError('ACP_NOT_CONNECTED', `ACP 客户端未连接，无法调用 ${method}`));
      }
      const id = nextId++;
      const timer = timeoutMs > 0
        ? setTimeout(() => {
            pending.delete(id);
            reject(makeTypedError('ACP_RPC_TIMEOUT', `ACP RPC 超时 (${method}, ${timeoutMs}ms)`));
          }, timeoutMs)
        : null;
      if (timer && timer.unref) timer.unref();
      pending.set(id, { resolve, reject, timer, method });
      try {
        writeMessage({ jsonrpc: '2.0', id, method, params });
      } catch (e) {
        if (timer) clearTimeout(timer);
        pending.delete(id);
        reject(e);
      }
    });
  }

  function sendNotification(method, params = {}) {
    if (!proc || closed) return;
    try { writeMessage({ jsonrpc: '2.0', method, params }); } catch { /* ignore */ }
  }

  async function handleLine(line) {
    const trimmed = String(line || '').trim();
    if (!trimmed) return;
    let msg;
    try { msg = JSON.parse(trimmed); } catch { return; }
    if (!msg || typeof msg !== 'object') return;

    // 1. Response to outgoing client request
    if (msg.id !== undefined && msg.id !== null && ('result' in msg || 'error' in msg)) {
      const item = pending.get(msg.id);
      if (!item) return;
      pending.delete(msg.id);
      if (item.timer) clearTimeout(item.timer);
      if (msg.error) {
        const isAuth = msg.error.code === ACP_AUTH_REQUIRED;
        const code = isAuth ? 'ACP_AUTH_REQUIRED' : 'ACP_RPC_ERROR';
        const message = isAuth
          ? '该 ACP 后端需要先在本机完成官方登录授权'
          : String(msg.error.message || `ACP error ${msg.error.code}`);
        item.reject(makeTypedError(code, message, { rpcCode: msg.error.code, data: msg.error.data }));
      } else {
        item.resolve(msg.result);
      }
      return;
    }

    // 2. Agent -> Client notification
    if ((msg.id === undefined || msg.id === null) && typeof msg.method === 'string') {
      if (msg.method === 'session/update') {
        try { await onUpdate(msg.params || {}); }
        catch (e) { onLog(`处理 session/update 异常: ${String(e?.message || e)}`, 'warn'); }
      }
      return;
    }

    // 3. Agent -> Client interactive request
    if (msg.id !== undefined && msg.id !== null && typeof msg.method === 'string') {
      if (typeof onRequest !== 'function') {
        try {
          writeMessage({
            jsonrpc: '2.0',
            id: msg.id,
            error: { code: -32601, message: `Unsupported client method: ${msg.method}` },
          });
        } catch { /* ignore */ }
        return;
      }
      try {
        const result = await onRequest(msg.method, msg.params || {});
        writeMessage({ jsonrpc: '2.0', id: msg.id, result: result ?? {} });
      } catch (e) {
        try {
          writeMessage({
            jsonrpc: '2.0',
            id: msg.id,
            error: {
              code: Number.isInteger(e?.rpcCode) ? e.rpcCode : -32000,
              message: String(e?.message || e || 'Client request handler failed'),
            },
          });
        } catch { /* ignore */ }
      }
    }
  }

  async function start() {
    if (started && proc && !closed) return initResult;
    closed = false;
    const resolvedCwd = cwd && fs.existsSync(cwd) ? cwd : os.homedir();
    proc = spawn(executable, args, {
      cwd: resolvedCwd,
      env: buildCleanChildEnv(extraEnv),
      stdio: ['pipe', 'pipe', 'pipe'],
      windowsHide: true,
    });

    proc.on('error', (err) => {
      onLog(`ACP 子进程错误: ${String(err?.message || err)}`, 'error');
      rejectAllPending(makeTypedError('ACP_SPAWN_FAILED', err?.message || 'ACP 子进程启动失败'));
    });

    proc.stderr.on('data', (chunk) => {
      const text = chunk.toString('utf8').trim();
      if (!text) return;
      stderrRing.push(text.slice(0, 300));
      if (stderrRing.length > 20) stderrRing.shift();
    });

    rl = readline.createInterface({ input: proc.stdout, crlfDelay: Infinity });
    rl.on('line', (line) => {
      handleLine(line).catch((e) => onLog(`ACP 报文派发异常: ${String(e?.message || e)}`, 'warn'));
    });

    proc.on('exit', (code, signal) => {
      const wasStarted = started;
      started = false;
      proc = null;
      if (rl) {
        try { rl.close(); } catch { /* ignore */ }
        rl = null;
      }
      rejectAllPending(makeTypedError('ACP_EXITED', `ACP 进程已退出 (code=${code}, signal=${signal})`));
      if (wasStarted && !closed) {
        onExit({ code, signal, stderrTail: stderrRing.slice(-4) });
      }
    });

    const result = await sendRequest(
      'initialize',
      {
        protocolVersion: 1,
        clientCapabilities: {
          elicitation: { form: {} },
          session: { configOptions: { boolean: {} } },
        },
        clientInfo,
      },
      25000
    );

    if (!result || result.protocolVersion !== 1) {
      await close();
      throw makeTypedError('ACP_VERSION_UNSUPPORTED', `不支持的 ACP 协议版本: ${result?.protocolVersion}`);
    }
    initResult = result;
    started = true;
    return result;
  }

  async function close() {
    closed = true;
    started = false;
    const p = proc;
    proc = null;
    if (rl) {
      try { rl.close(); } catch { /* ignore */ }
      rl = null;
    }
    rejectAllPending(makeTypedError('ACP_CLOSED', 'ACP 客户端已关闭'));
    if (p) {
      try { p.stdin?.end(); } catch { /* ignore */ }
      killProcessTree(p);
    }
  }

  return {
    get started() { return started && Boolean(proc) && !closed; },
    get pid() { return proc ? proc.pid : null; },
    get initResult() { return initResult; },
    get capabilities() { return initResult?.agentCapabilities || {}; },
    get agentInfo() { return initResult?.agentInfo || null; },
    get stderrTail() { return stderrRing.slice(-6); },
    start,
    close,
    async newSession({ cwd: sessionCwd, mcpServers = [] } = {}) {
      const res = await sendRequest('session/new', { cwd: sessionCwd, mcpServers }, 45000);
      return { ...res, configOptions: normalizeConfigOptions(res?.configOptions) };
    },
    async resumeSession({ sessionId, cwd: sessionCwd, mcpServers = [] } = {}) {
      const caps = initResult?.agentCapabilities || {};
      const method = caps.sessionCapabilities?.resume !== undefined
        ? 'session/resume'
        : (caps.loadSession ? 'session/load' : null);
      if (!method) throw makeTypedError('ACP_RESUME_UNSUPPORTED', '当前 ACP 后端未声明会话恢复能力');
      const res = await sendRequest(method, { sessionId, cwd: sessionCwd, mcpServers }, 45000);
      return {
        ...res,
        sessionId: res?.sessionId || sessionId,
        configOptions: normalizeConfigOptions(res?.configOptions),
      };
    },
    async listSessions({ cwd: filterCwd, cursor } = {}) {
      const caps = initResult?.agentCapabilities || {};
      if (caps.sessionCapabilities?.list === undefined) return { sessions: [] };
      const params = {};
      if (filterCwd) params.cwd = filterCwd;
      if (cursor) params.cursor = cursor;
      return sendRequest('session/list', params, 20000);
    },
    async closeSession({ sessionId }) {
      const caps = initResult?.agentCapabilities || {};
      if (caps.sessionCapabilities?.close === undefined) return { ok: true, skipped: true };
      return sendRequest('session/close', { sessionId }, 15000);
    },
    async prompt({ sessionId, prompt }) {
      return sendRequest('session/prompt', { sessionId, prompt }, 0);
    },
    cancel({ sessionId }) {
      sendNotification('session/cancel', { sessionId });
    },
    async setConfigOption({ sessionId, configId, value }) {
      const res = await sendRequest('session/set_config_option', { sessionId, configId, value }, 20000);
      return { ...res, configOptions: normalizeConfigOptions(res?.configOptions) };
    },
    async setMode({ sessionId, modeId }) {
      return sendRequest('session/set_mode', { sessionId, modeId }, 20000);
    },
  };
}
