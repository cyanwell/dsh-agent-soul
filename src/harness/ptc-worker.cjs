'use strict';

/**
 * AgentSoul v3.2.0 — Isolated PTC Worker (Worker Thread + node:vm dual sandbox)
 *
 * Security invariants:
 * - Runs inside a dedicated worker_threads Worker spawned with env: {}, execArgv: [],
 *   and V8 heap cap (maxOldGenerationSizeMb: 256).
 * - Executes user script inside a clean vm.createContext(sandbox, { codeGeneration: { strings: false, wasm: false } })
 *   so eval(), new Function(), WebAssembly, and constructor.constructor escapes are blocked at V8 level.
 * - ZERO host Function/Object prototypes are exposed on sandbox globals: every sandbox-visible function
 *   (tools proxy, checkpoint, abortRun, console.*, setTimeout/clearTimeout) is constructed INSIDE the vm
 *   context and closes over an unreachable host bridge, defeating `fn.constructor.constructor('return process')()`.
 * - process / require / import / fetch / Buffer / fs / child_process are strictly unreachable.
 * - Supports true Promise.all concurrency over parentPort RPC.
 */

const { parentPort, workerData } = require('node:worker_threads');
const vm = require('node:vm');

if (!parentPort) {
  throw new Error('ptc-worker.cjs must be executed inside a worker_threads Worker');
}

const MAX_SERIALIZE_DEPTH = 12;
const MAX_CHECKPOINTS_DEFAULT = 32;
const MAX_CHECKPOINT_BYTES_DEFAULT = 8 * 1024;
const MAX_LOG_ENTRIES = 200;
const MAX_LOG_BYTES_DEFAULT = 32 * 1024;

function sanitizeClone(value, depth = 0, seen = new WeakSet()) {
  if (value === null || value === undefined) return value;
  const t = typeof value;
  if (t === 'boolean' || t === 'string') return value;
  if (t === 'number') return Number.isFinite(value) ? value : String(value);
  if (t === 'bigint') return value.toString();
  if (t === 'symbol' || t === 'function') return `[${t}]`;
  if (depth >= MAX_SERIALIZE_DEPTH) return '[MaxDepth]';

  if (value instanceof Error || (typeof value === 'object' && typeof value.message === 'string' && typeof value.name === 'string' && typeof value.stack === 'string')) {
    return {
      name: String(value.name || 'Error'),
      message: String(value.message || ''),
      ...(value.code ? { code: String(value.code) } : {}),
    };
  }
  if (value instanceof Date || (typeof value === 'object' && Object.prototype.toString.call(value) === '[object Date]')) {
    const ms = Number(value.getTime ? value.getTime() : NaN);
    return Number.isFinite(ms) ? new Date(ms).toISOString() : '[InvalidDate]';
  }
  if (value instanceof RegExp || (typeof value === 'object' && Object.prototype.toString.call(value) === '[object RegExp]')) {
    return String(value);
  }

  if (typeof value === 'object') {
    if (seen.has(value)) return '[Circular]';
    seen.add(value);
    if (Array.isArray(value)) {
      const arr = [];
      const len = Math.min(value.length, 2000);
      for (let i = 0; i < len; i++) {
        arr.push(sanitizeClone(value[i], depth + 1, seen));
      }
      if (value.length > len) arr.push(`[+${value.length - len} more items]`);
      seen.delete(value);
      return arr;
    }
    const tag = Object.prototype.toString.call(value);
    if (tag === '[object Map]' && typeof value.entries === 'function') {
      const obj = {};
      let count = 0;
      for (const [k, v] of value.entries()) {
        if (count++ >= 500) break;
        obj[String(k)] = sanitizeClone(v, depth + 1, seen);
      }
      seen.delete(value);
      return obj;
    }
    if (tag === '[object Set]' && typeof value.values === 'function') {
      const arr = [];
      let count = 0;
      for (const v of value.values()) {
        if (count++ >= 500) break;
        arr.push(sanitizeClone(v, depth + 1, seen));
      }
      seen.delete(value);
      return arr;
    }
    const out = {};
    const keys = Object.keys(value);
    const len = Math.min(keys.length, 500);
    for (let i = 0; i < len; i++) {
      const k = keys[i];
      if (k === '__proto__' || k === 'constructor' || k === 'prototype') continue;
      try {
        out[k] = sanitizeClone(value[k], depth + 1, seen);
      } catch {
        out[k] = '[Unreadable]';
      }
    }
    seen.delete(value);
    return out;
  }
  return String(value);
}

function formatLogArgs(args) {
  const parts = [];
  for (let i = 0; i < args.length; i++) {
    const item = args[i];
    if (typeof item === 'string') {
      parts.push(item);
    } else {
      try {
        parts.push(JSON.stringify(sanitizeClone(item)));
      } catch {
        parts.push(String(item));
      }
    }
  }
  return parts.join(' ');
}

function truncateUtf8(str, maxBytes) {
  const s = String(str || '');
  if (Buffer.byteLength(s, 'utf8') <= maxBytes) return { text: s, truncated: false };
  let lo = 0;
  let hi = s.length;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (Buffer.byteLength(s.slice(0, mid), 'utf8') <= maxBytes) lo = mid;
    else hi = mid - 1;
  }
  return { text: s.slice(0, lo) + '…[truncated]', truncated: true };
}

function runExecution(cfg) {
  const maxCheckpoints = Math.max(1, Math.min(32, Number(cfg.maxCheckpoints) || MAX_CHECKPOINTS_DEFAULT));
  const maxCheckpointBytes = Math.max(256, Math.min(8 * 1024, Number(cfg.maxCheckpointBytes) || MAX_CHECKPOINT_BYTES_DEFAULT));
  const maxLogBytes = Math.max(1024, Number(cfg.maxLogBytes) || MAX_LOG_BYTES_DEFAULT);
  const allowedNames = Array.isArray(cfg.toolNames) ? cfg.toolNames.map(String) : [];

  const logs = [];
  let logBytesUsed = 0;
  let logsTruncated = false;

  const checkpoints = [];
  let checkpointsTruncated = false;

  let nextReqId = 1;
  const pendingCalls = new Map();
  let nextTimerId = 1;
  const activeTimers = new Map();

  function cleanupTimers() {
    for (const t of activeTimers.values()) {
      try { clearTimeout(t); } catch {}
    }
    activeTimers.clear();
  }

  function pushLog(level, messageStr) {
    try {
      if (logs.length >= MAX_LOG_ENTRIES || logBytesUsed >= maxLogBytes) {
        logsTruncated = true;
        return;
      }
      const line = typeof messageStr === 'string' ? messageStr : String(messageStr ?? '');
      const remaining = Math.max(128, maxLogBytes - logBytesUsed);
      const clipped = truncateUtf8(line, Math.min(4096, remaining));
      if (clipped.truncated) logsTruncated = true;
      const entry = {
        level: typeof level === 'string' ? level : 'log',
        message: clipped.text,
        at: new Date().toISOString(),
      };
      logBytesUsed += Buffer.byteLength(entry.message, 'utf8') + 32;
      logs.push(entry);
    } catch {
      // Never throw host-realm errors back into VM sandbox
    }
  }

  function hostCheckpoint(labelStr, dataJson) {
    try {
      if (checkpoints.length >= maxCheckpoints) {
        checkpointsTruncated = true;
        return false;
      }
      const cleanLabel = (typeof labelStr === 'string' ? labelStr : '').trim().slice(0, 120) || `checkpoint_${checkpoints.length + 1}`;
      let parsedData = null;
      if (typeof dataJson === 'string' && dataJson.length > 0) {
        try { parsedData = JSON.parse(dataJson); } catch { parsedData = dataJson; }
      }
      let cleanData = sanitizeClone(parsedData);
      let truncated = false;
      let serialized = '';
      try {
        serialized = JSON.stringify(cleanData);
      } catch {
        cleanData = '[Unserializable]';
        serialized = JSON.stringify(cleanData);
      }
      if (Buffer.byteLength(serialized || '', 'utf8') > maxCheckpointBytes) {
        const clipped = truncateUtf8(serialized, maxCheckpointBytes - 64);
        cleanData = { _truncatedPreview: clipped.text, _originalBytes: Buffer.byteLength(serialized, 'utf8') };
        truncated = true;
      }
      const cp = {
        index: checkpoints.length + 1,
        label: cleanLabel,
        data: cleanData,
        truncated,
        at: new Date().toISOString(),
      };
      checkpoints.push(cp);
      parentPort.postMessage({ type: 'checkpoint', checkpoint: cp });
      return true;
    } catch {
      return false;
    }
  }

  function hostDispatchTool(toolName, argsJson, onResolve, onReject) {
    try {
      const id = nextReqId++;
      const safeName = typeof toolName === 'string' ? toolName : String(toolName ?? '');
      let safeArgs = {};
      if (typeof argsJson === 'string' && argsJson.length > 0) {
        try {
          const parsed = JSON.parse(argsJson);
          safeArgs = parsed && typeof parsed === 'object' ? sanitizeClone(parsed) : {};
        } catch (e) {
          try { onReject('Invalid tool arguments: ' + String(e?.message || e), 'INVALID_ARGS', safeName, null); } catch {}
          return;
        }
      }
      pendingCalls.set(id, { onResolve, onReject, toolName: safeName });
      parentPort.postMessage({
        type: 'tool_call',
        id,
        name: safeName,
        args: safeArgs,
      });
    } catch (e) {
      try { onReject('Tool dispatch failed: ' + String(e?.message || e), 'DISPATCH_ERROR', String(toolName || ''), null); } catch {}
    }
  }

  function hostSetTimeout(cb, safeMs) {
    try {
      const ms = (typeof safeMs === 'number' && Number.isFinite(safeMs))
        ? Math.max(0, Math.min(60_000, Math.floor(safeMs)))
        : 0;
      const id = nextTimerId++;
      const handle = setTimeout(() => {
        activeTimers.delete(id);
        try { cb(); } catch {}
      }, ms);
      activeTimers.set(id, handle);
      return id;
    } catch {
      return 0;
    }
  }

  function hostClearTimeout(safeId) {
    try {
      if (typeof safeId !== 'number' || !Number.isFinite(safeId)) return;
      const handle = activeTimers.get(safeId);
      if (handle !== undefined) {
        activeTimers.delete(safeId);
        try { clearTimeout(handle); } catch {}
      }
    } catch {
      // Never throw host-realm errors back into VM sandbox
    }
  }

  // Create clean vm context with codeGeneration strictly disabled
  const sandbox = Object.create(null);
  const context = vm.createContext(sandbox, {
    name: 'AgentSoul-PTC-Sandbox',
    codeGeneration: {
      strings: false,
      wasm: false,
    },
  });

  // Bootstrap all sandbox-visible globals INSIDE the vm context so every function's
  // .constructor is the vm's own locked Function (codeGeneration.strings = false).
  const bootstrapper = vm.runInContext(
    `(function bootstrap(hostBridge, allowedNamesJson) {
      'use strict';
      const allowedNames = JSON.parse(allowedNamesJson);

      class ToolCallError extends Error {
        constructor(message, code, toolName, details) {
          super(String(message || 'Tool call failed'));
          this.name = 'ToolCallError';
          this.code = String(code || 'TOOL_CALL_ERROR');
          this.toolName = toolName ? String(toolName) : '';
          this.details = details !== undefined ? details : null;
        }
      }

      class PtcAbortError extends Error {
        constructor(reason, partial) {
          super(String(reason || 'aborted'));
          this.name = 'PtcAbortError';
          this.__ptcAbort = true;
          this.reason = String(reason || 'aborted');
          this.partial = partial !== undefined ? partial : null;
        }
      }

      function vmToPlain(value, depth, seen) {
        if (value === null || value === undefined) return value;
        const t = typeof value;
        if (t === 'boolean' || t === 'string') return value;
        if (t === 'number') return Number.isFinite(value) ? value : String(value);
        if (t === 'bigint') return value.toString();
        if (t === 'symbol' || t === 'function') return '[' + t + ']';
        if (depth >= 12) return '[MaxDepth]';
        try {
          if (value instanceof Error) {
            return { name: String(value.name || 'Error'), message: String(value.message || '') };
          }
          if (value instanceof Date) {
            const ms = value.getTime();
            return Number.isFinite(ms) ? value.toISOString() : '[InvalidDate]';
          }
          if (value instanceof RegExp) return String(value);
          if (seen.has(value)) return '[Circular]';
          seen.add(value);
          if (Array.isArray(value)) {
            const arr = [];
            const len = Math.min(value.length, 2000);
            for (let i = 0; i < len; i++) {
              try { arr.push(vmToPlain(value[i], depth + 1, seen)); } catch { arr.push('[Unreadable]'); }
            }
            seen.delete(value);
            return arr;
          }
          const out = Object.create(null);
          let keys;
          try { keys = Object.keys(value); } catch { seen.delete(value); return '[Unreadable]'; }
          const len = Math.min(keys.length, 500);
          for (let i = 0; i < len; i++) {
            const k = keys[i];
            if (k === '__proto__' || k === 'constructor' || k === 'prototype') continue;
            try { out[k] = vmToPlain(value[k], depth + 1, seen); } catch { out[k] = '[Unreadable]'; }
          }
          seen.delete(value);
          return out;
        } catch {
          return '[Unreadable]';
        }
      }

      function vmSafeJson(value) {
        try {
          const s = JSON.stringify(vmToPlain(value, 0, new WeakSet()));
          return typeof s === 'string' ? s : 'null';
        } catch {
          return 'null';
        }
      }

      function vmSafeStr(value) {
        if (value === null || value === undefined) return '';
        const t = typeof value;
        if (t === 'string') return value;
        if (t === 'symbol') return '[symbol]';
        try { return String(value); } catch { return '[Unreadable]'; }
      }

      function makeToolInvoker(prop) {
        return Object.freeze(function invokeTool(args) {
          return new Promise((resolve, reject) => {
            const argsJson = args === undefined ? '{}' : vmSafeJson(args);
            hostBridge.callTool(
              prop,
              argsJson,
              (valueJson) => {
                try {
                  resolve(valueJson === undefined ? undefined : JSON.parse(valueJson));
                } catch (e) {
                  reject(new ToolCallError('Failed to decode tool response: ' + vmSafeStr(e && e.message || e), 'DECODE_ERROR', prop));
                }
              },
              (errMsg, errCode, toolName, detailsJson) => {
                let details = null;
                try { if (detailsJson) details = JSON.parse(detailsJson); } catch {}
                reject(new ToolCallError(errMsg, errCode, toolName || prop, details));
              }
            );
          });
        });
      }

      const rawTarget = Object.create(null);
      for (const n of allowedNames) {
        Object.defineProperty(rawTarget, n, {
          value: makeToolInvoker(n),
          enumerable: true,
          writable: false,
          configurable: false,
        });
      }
      Object.freeze(rawTarget);

      const tools = new Proxy(rawTarget, {
        get(target, prop) {
          if (typeof prop !== 'string') return undefined;
          if (prop === 'then' || prop === 'toJSON' || prop === 'constructor' || prop === '__proto__' || prop === 'prototype') {
            return undefined;
          }
          if (Object.prototype.hasOwnProperty.call(target, prop)) {
            return target[prop];
          }
          return makeToolInvoker(prop);
        },
        set() { throw new TypeError('tools is read-only'); },
        deleteProperty() { throw new TypeError('tools is read-only'); },
        defineProperty() { throw new TypeError('tools is read-only'); },
        setPrototypeOf() { throw new TypeError('tools is read-only'); },
      });

      function checkpoint(label, data) {
        const safeLabel = vmSafeStr(label);
        const dataJson = vmSafeJson(data === undefined ? null : data);
        return hostBridge.checkpoint(safeLabel, dataJson);
      }

      function abortRun(reason, partial) {
        throw new PtcAbortError(reason === undefined ? 'aborted' : vmSafeStr(reason), partial === undefined ? null : partial);
      }

      function vmFormatLogLine(args) {
        const parts = [];
        for (let i = 0; i < args.length; i++) {
          const item = args[i];
          if (typeof item === 'string') parts.push(item);
          else parts.push(vmSafeJson(item));
        }
        return parts.join(' ');
      }

      const safeConsole = Object.freeze({
        log: function(...a) { hostBridge.log('log', vmFormatLogLine(a)); },
        info: function(...a) { hostBridge.log('info', vmFormatLogLine(a)); },
        warn: function(...a) { hostBridge.log('warn', vmFormatLogLine(a)); },
        error: function(...a) { hostBridge.log('error', vmFormatLogLine(a)); },
        debug: function(...a) { hostBridge.log('debug', vmFormatLogLine(a)); },
      });

      function safeSetTimeout(fn, ms) {
        if (typeof fn !== 'function') {
          throw new TypeError('setTimeout requires a function callback');
        }
        // Coerce inside VM realm so Symbol/malicious valueOf throws VM-realm TypeError (never host realm)
        const numMs = ms === undefined ? 0 : Number(ms);
        const clampedMs = Number.isFinite(numMs) ? Math.max(0, Math.min(60000, Math.floor(numMs))) : 0;
        return hostBridge.setTimeout(fn, clampedMs);
      }

      function safeClearTimeout(id) {
        const numId = id === undefined ? NaN : Number(id);
        if (Number.isFinite(numId)) {
          hostBridge.clearTimeout(numId);
        }
      }

      Object.defineProperties(globalThis, {
        tools: { value: tools, enumerable: true, writable: false, configurable: false },
        checkpoint: { value: Object.freeze(checkpoint), enumerable: true, writable: false, configurable: false },
        abortRun: { value: Object.freeze(abortRun), enumerable: true, writable: false, configurable: false },
        ToolCallError: { value: ToolCallError, enumerable: true, writable: false, configurable: false },
        console: { value: safeConsole, enumerable: true, writable: false, configurable: false },
        setTimeout: { value: Object.freeze(safeSetTimeout), enumerable: true, writable: false, configurable: false },
        clearTimeout: { value: Object.freeze(safeClearTimeout), enumerable: true, writable: false, configurable: false },
      });
    })`,
    context
  );

  bootstrapper(
    {
      callTool: hostDispatchTool,
      checkpoint: hostCheckpoint,
      log: pushLog,
      setTimeout: hostSetTimeout,
      clearTimeout: hostClearTimeout,
    },
    JSON.stringify(allowedNames)
  );

  // Handle RPC tool responses from host
  parentPort.on('message', (msg) => {
    if (!msg || typeof msg !== 'object') return;
    if (msg.type === 'tool_result') {
      const pending = pendingCalls.get(msg.id);
      if (!pending) return;
      pendingCalls.delete(msg.id);
      if (msg.ok) {
        try {
          const valueJson = msg.value === undefined ? undefined : JSON.stringify(msg.value);
          pending.onResolve(valueJson);
        } catch (e) {
          pending.onReject('Failed to serialize tool response: ' + String(e?.message || e), 'ENCODE_ERROR', pending.toolName, null);
        }
      } else {
        let detailsJson = null;
        try { if (msg.details !== undefined) detailsJson = JSON.stringify(msg.details); } catch {}
        pending.onReject(msg.error || 'Tool call failed', msg.code || 'TOOL_ERROR', pending.toolName, detailsJson);
      }
    }
  });

  // Compile & execute wrapped async function
  const wrappedSource = String(cfg.wrappedCode || '') + '\n;__soul_ptc__();';
  let execPromise;
  try {
    const script = new vm.Script(wrappedSource, {
      filename: 'ptc-script.ts',
      lineOffset: -1,
    });
    execPromise = Promise.resolve(script.runInContext(context));
  } catch (compileErr) {
    cleanupTimers();
    parentPort.postMessage({
      type: 'done',
      status: 'error',
      error: {
        name: String(compileErr?.name || 'SyntaxError'),
        message: String(compileErr?.message || compileErr),
        code: 'PTC_COMPILE_ERROR',
      },
      result: null,
      checkpoints,
      checkpointsTruncated,
      logs,
      logsTruncated,
    });
    return;
  }

  execPromise.then(
    (rawResult) => {
      cleanupTimers();
      parentPort.postMessage({
        type: 'done',
        status: 'ok',
        result: sanitizeClone(rawResult === undefined ? null : rawResult),
        checkpoints,
        checkpointsTruncated,
        logs,
        logsTruncated,
      });
    },
    (err) => {
      cleanupTimers();
      if (err && err.__ptcAbort === true) {
        parentPort.postMessage({
          type: 'done',
          status: 'aborted',
          reason: String(err.reason || 'aborted'),
          result: sanitizeClone(err.partial === undefined ? null : err.partial),
          checkpoints,
          checkpointsTruncated,
          logs,
          logsTruncated,
        });
        return;
      }
      parentPort.postMessage({
        type: 'done',
        status: 'error',
        error: {
          name: String(err?.name || 'Error'),
          message: String(err?.message || err),
          code: String(err?.code || 'PTC_RUNTIME_ERROR'),
          ...(err?.toolName ? { toolName: String(err.toolName) } : {}),
        },
        result: null,
        checkpoints,
        checkpointsTruncated,
        logs,
        logsTruncated,
      });
    }
  );
}

runExecution(workerData || {});
