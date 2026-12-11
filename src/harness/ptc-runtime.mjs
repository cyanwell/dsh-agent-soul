/**
 * AgentSoul v3.2.0 — On-Demand PTC Host Runtime
 *
 * Host orchestrator for Worker Thread + node:vm isolated PTC execution with:
 * - Node 22 native TypeScript type stripping (`stripTypeScriptTypes`) preserving line numbers
 * - Five-layer hard circuit breakers:
 *   1. computeMs (default 30_000ms, polled every 25ms via worker.performance.eventLoopUtilization().active)
 *   2. wallMs (default 180_000ms, coupled with AbortSignal)
 *   3. maxToolCalls (default 30, hard cap 100)
 *   4. maxParallel (default 8; write tools auto-serialized to prevent race conditions)
 *   5. maxOutputBytes (default 64 * 1024 bytes across logs + checkpoints + result, marks truncated: true)
 * - 100% guard inheritance: every sub-tool call goes through `activeTools.execute(name, args, inheritedCtx)`
 * - Hard-deny list (no recursion, no ask_user_question, no soul_ledger write) + default allowWrite=false lock
 * - Credential redaction gate (combining guard.mjs + structured secret/private-key masking)
 */

import { Worker } from 'node:worker_threads';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import * as nodeModule from 'node:module';
import { classifyMcpCall, readonlyEnabled } from '../security/write-manifest.mjs';
import { classifyInput, redactBody } from '../organs/guard.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WORKER_PATH = path.join(HERE, 'ptc-worker.cjs');

export const DEFAULT_COMPUTE_MS = 30_000;
export const DEFAULT_WALL_MS = 180_000;
export const DEFAULT_MAX_TOOL_CALLS = 30;
export const HARD_MAX_TOOL_CALLS = 100;
export const DEFAULT_MAX_PARALLEL = 8;
export const DEFAULT_MAX_OUTPUT_BYTES = 64 * 1024;
export const DEFAULT_MAX_CHECKPOINTS = 32;
export const DEFAULT_MAX_CHECKPOINT_BYTES = 8 * 1024;
const ELU_POLL_MS = 25;

export const PTC_HARD_DENY_TOOLS = Object.freeze(new Set([
  'soul_ptc_exec',
  'soul_ptc_catalog',
  'ask_user_question',
  'ask_user',
  'request_approval',
  'confirm_action',
]));

export const PTC_WRITE_TOOLS = Object.freeze(new Set([
  'write_file',
  'patch_file',
  'edit_file',
  'delete_file',
  'apply_patch',
  'create_file',
  'run_shell',
  'run_command',
  'exec',
  'shell',
  'job_start',
  'harness_spawn_subtask',
  'harness_steer',
  'harness_abort',
  'soul_ledger_append',
  'soul_compact',
  'soul_cleanup',
]));

const LEDGER_WRITE_ACTIONS = new Set([
  'append', 'write', 'add', 'create', 'insert', 'update', 'edit', 'delete', 'remove', 'clear', 'set', 'mutate',
]);

export function isLedgerWriteCall(name, args) {
  const n = String(name || '').trim();
  if (n === 'soul_ledger_append' || n === 'soul_ledger_write' || n === 'soul_ledger_delete') {
    return true;
  }
  if (n === 'soul_ledger') {
    const a = args && typeof args === 'object' ? args : {};
    const act = String(a.action || a.op || a.mode || '').trim().toLowerCase();
    if (LEDGER_WRITE_ACTIONS.has(act)) return true;
    if (a.append || a.entry || a.write === true) return true;
  }
  return false;
}

export function isWriteToolCall(name, args) {
  const n = String(name || '').trim();
  if (!n) return false;
  if (isLedgerWriteCall(n, args)) return true;
  if (PTC_WRITE_TOOLS.has(n)) return true;
  if (/^(write_|patch_|edit_|delete_|remove_|create_|mutate_|update_|set_|run_shell|exec_)/i.test(n)) {
    return true;
  }
  try {
    const verdict = classifyMcpCall(n, args && typeof args === 'object' ? args : {});
    if (verdict && verdict.write === true && verdict.verdict === 'write') return true;
  } catch { /* ignore */ }
  return false;
}

/**
 * Strip TypeScript annotations while preserving exact line numbers.
 * Wraps user body into `async function __soul_ptc__() {\n...\n}` BEFORE stripping
 * so top-level `await` and `return` statements are always valid TS syntax.
 */
export function stripPtcTypeScript(rawCode) {
  const body = String(rawCode == null ? '' : rawCode);
  const wrappedTs = `async function __soul_ptc__() {\n${body}\n}`;
  const stripFn = typeof nodeModule.stripTypeScriptTypes === 'function'
    ? nodeModule.stripTypeScriptTypes
    : null;
  if (!stripFn) {
    return { ok: true, wrappedCode: wrappedTs, stripped: false };
  }
  try {
    const stripped = stripFn(wrappedTs, { mode: 'strip' });
    return { ok: true, wrappedCode: stripped, stripped: true };
  } catch (e) {
    return {
      ok: false,
      error: `TypeScript/JavaScript 语法解析失败：${String(e?.message || e)}`,
    };
  }
}

// ── Credential & Secret Redaction Gate ───────────────────────────────────────

const PTC_SECRET_PATTERNS = [
  [/-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----/g, '[REDACTED_PRIVATE_KEY]'],
  [/\bBearer\s+[A-Za-z0-9._~+/=-]{8,}/gi, 'Bearer ***'],
  [/\b(?:sk|rk|pk)-[A-Za-z0-9._\-]{8,}/g, 'key-***'],
  [/\b(?:gh[pousr]|glpat)_[A-Za-z0-9_\-]{12,}/g, 'key-***'],
  [/\bxox[abprs]-[A-Za-z0-9\-]{10,}/g, 'key-***'],
  [/\bAKIA[0-9A-Z]{16}\b/g, 'key-***'],
  [/\b(api[_-]?key|access[_-]?token|refresh[_-]?token|auth[_-]?token|token|secret|password|passwd|cookie|authorization)\s*[=:]\s*([^\s,;'"}]+)/gi, '$1=***'],
  [/https?:\/\/[^/\s@]+:[^/\s@]+@/g, 'http://***@'],
];

const PTC_SENSITIVE_KEY_SET = new Set([
  'apikey', 'token', 'secret', 'password', 'passwd', 'pwd', 'authorization',
  'cookie', 'credential', 'credentials', 'passphrase', 'privatekey', 'accesskey', 'jwt', 'bearer',
]);

function isSensitivePtcKey(key) {
  const norm = String(key || '').toLowerCase().replace(/[^a-z0-9]/g, '');
  if (!norm) return false;
  if (/^(monkey|turkey|donkey|keyboard|keyword|keywords|tokenizer|secretary)$/.test(norm)) return false;
  if (PTC_SENSITIVE_KEY_SET.has(norm)) return true;
  return /(apikey|token|secret|password|passwd|authorization|cookie|credential|passphrase|privatekey)$/.test(norm);
}

export function redactPtcText(input) {
  let s = String(input == null ? '' : input);
  if (!s) return s;
  // Apply guard.mjs redactBody safely when input is plain or pure JSON (avoids mixed-structured false redaction of benign logs)
  try {
    const cls = classifyInput(s);
    if (cls && (cls.kind === 'plain' || cls.kind === 'json')) {
      const guarded = redactBody(s);
      if (typeof guarded === 'string') s = guarded;
    }
  } catch { /* fall through to regex gate */ }
  for (const [re, rep] of PTC_SECRET_PATTERNS) {
    s = s.replace(re, rep);
  }
  return s;
}

export function redactPtcValue(value, depth = 0) {
  if (value === null || value === undefined) return value;
  if (typeof value === 'string') return redactPtcText(value);
  if (typeof value !== 'object' || depth > 12) return value;
  if (Array.isArray(value)) return value.map((item) => redactPtcValue(item, depth + 1));
  const out = {};
  for (const [k, v] of Object.entries(value)) {
    if (isSensitivePtcKey(k)) {
      out[k] = '***';
    } else {
      out[k] = redactPtcValue(v, depth + 1);
    }
  }
  return out;
}

function byteLenJson(val) {
  try {
    return Buffer.byteLength(JSON.stringify(val ?? null), 'utf8');
  } catch {
    return Buffer.byteLength(String(val ?? ''), 'utf8');
  }
}

function truncateStringToBytes(str, maxBytes) {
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

/**
 * Enforce unified byte budget across result + checkpoints + logs.
 */
function enforceOutputBudget({ result, checkpoints, logs, maxOutputBytes }) {
  const cap = Math.max(1024, Number(maxOutputBytes) || DEFAULT_MAX_OUTPUT_BYTES);
  let outResult = result;
  let outCheckpoints = Array.isArray(checkpoints) ? checkpoints.slice() : [];
  let outLogs = Array.isArray(logs) ? logs.slice() : [];
  let truncated = false;

  const totalBytes = () => byteLenJson(outResult) + byteLenJson(outCheckpoints) + byteLenJson(outLogs);
  if (totalBytes() <= cap) {
    return { result: outResult, checkpoints: outCheckpoints, logs: outLogs, truncated: false, outputBytes: totalBytes() };
  }

  truncated = true;
  // 1. Trim logs first (keep head & tail context within 25% of budget)
  const logsBudget = Math.max(256, Math.floor(cap * 0.25));
  if (byteLenJson(outLogs) > logsBudget) {
    const kept = [];
    let used = 2;
    for (const entry of outLogs) {
      const sz = byteLenJson(entry) + 1;
      if (used + sz > logsBudget) break;
      kept.push(entry);
      used += sz;
    }
    outLogs = kept;
  }

  // 2. Trim checkpoints if still over budget (within 30% of budget)
  const cpBudget = Math.max(256, Math.floor(cap * 0.30));
  if (totalBytes() > cap && byteLenJson(outCheckpoints) > cpBudget) {
    const kept = [];
    let used = 2;
    for (const cp of outCheckpoints) {
      const sz = byteLenJson(cp) + 1;
      if (used + sz > cpBudget) break;
      kept.push(cp);
      used += sz;
    }
    outCheckpoints = kept;
  }

  // 3. Truncate result to fit remaining budget
  const remaining = Math.max(256, cap - byteLenJson(outCheckpoints) - byteLenJson(outLogs));
  if (byteLenJson(outResult) > remaining) {
    const serialized = typeof outResult === 'string'
      ? outResult
      : (() => { try { return JSON.stringify(outResult); } catch { return String(outResult); } })();
    const clipped = truncateStringToBytes(serialized, Math.max(128, remaining - 96));
    outResult = {
      _truncated: true,
      _originalBytes: Buffer.byteLength(serialized, 'utf8'),
      preview: clipped.text,
    };
  }

  return {
    result: outResult,
    checkpoints: outCheckpoints,
    logs: outLogs,
    truncated,
    outputBytes: totalBytes(),
  };
}

function parseToolOutputForPtc(execRes) {
  if (!execRes || typeof execRes !== 'object') return null;
  if (execRes.rawResult !== undefined && execRes.rawResult !== null) {
    if (typeof execRes.rawResult === 'object') return execRes.rawResult;
    if (typeof execRes.rawResult === 'string') {
      const trimmed = execRes.rawResult.trim();
      if ((trimmed.startsWith('{') && trimmed.endsWith('}')) || (trimmed.startsWith('[') && trimmed.endsWith(']'))) {
        try { return JSON.parse(trimmed); } catch { /* fall through */ }
      }
      return execRes.rawResult;
    }
    return execRes.rawResult;
  }
  const content = String(execRes.content ?? '');
  const trimmed = content.trim();
  if ((trimmed.startsWith('{') && trimmed.endsWith('}')) || (trimmed.startsWith('[') && trimmed.endsWith(']'))) {
    try { return JSON.parse(trimmed); } catch { /* plain text */ }
  }
  return content;
}

/**
 * Execute a TS/JS PTC orchestration script inside a dual-isolated Worker+VM sandbox.
 */
export async function runPtcScript({
  code,
  activeTools,
  ctx = {},
  timeoutMs = null,
  computeMs = DEFAULT_COMPUTE_MS,
  wallMs = null,
  maxToolCalls = DEFAULT_MAX_TOOL_CALLS,
  maxParallel = DEFAULT_MAX_PARALLEL,
  maxOutputBytes = DEFAULT_MAX_OUTPUT_BYTES,
  allowWrite = false,
  readonly = null,
  signal = null,
  onCheckpoint = null,
} = {}) {
  const startedAt = Date.now();
  const rawCode = String(code == null ? '' : code);
  if (!rawCode.trim()) {
    return {
      ok: false,
      status: 'error',
      error: 'PTC 脚本 code 不能为空',
      result: null,
      checkpoints: [],
      logs: [],
      stats: { toolCalls: 0, elapsedMs: 0, computeMs: 0, truncated: false, savedTokensEstimate: 0 },
      _ptcChildren: [],
    };
  }
  if (!activeTools || typeof activeTools.execute !== 'function') {
    return {
      ok: false,
      status: 'error',
      error: 'PTC 运行时缺少有效的 activeTools 执行器',
      result: null,
      checkpoints: [],
      logs: [],
      stats: { toolCalls: 0, elapsedMs: 0, computeMs: 0, truncated: false, savedTokensEstimate: 0 },
      _ptcChildren: [],
    };
  }

  const effReadonly = readonly === true || readonlyEnabled() || Boolean(ctx && ctx.readonly);
  const effAllowWrite = !effReadonly && Boolean(allowWrite);
  const effComputeMs = Math.max(50, Math.min(120_000, Number(computeMs) || DEFAULT_COMPUTE_MS));
  const effWallMs = Math.max(
    effComputeMs,
    Math.min(300_000, Number(wallMs ?? timeoutMs) || DEFAULT_WALL_MS)
  );
  const effMaxToolCalls = Math.max(1, Math.min(HARD_MAX_TOOL_CALLS, Math.floor(Number(maxToolCalls) || DEFAULT_MAX_TOOL_CALLS)));
  const effMaxParallel = Math.max(1, Math.min(16, Math.floor(Number(maxParallel) || DEFAULT_MAX_PARALLEL)));
  const effMaxOutputBytes = Math.max(1024, Math.min(512 * 1024, Math.floor(Number(maxOutputBytes) || DEFAULT_MAX_OUTPUT_BYTES)));
  const effSignal = signal || (ctx && ctx.signal) || null;

  if (effSignal && effSignal.aborted) {
    return {
      ok: false,
      status: 'aborted_by_signal',
      error: `PTC 执行前已收到中止信号：${String(effSignal.reason || 'aborted')}`,
      result: null,
      checkpoints: [],
      logs: [],
      stats: { toolCalls: 0, elapsedMs: 0, computeMs: 0, truncated: false, savedTokensEstimate: 0 },
      _ptcChildren: [],
    };
  }

  // 1. Strip TypeScript types preserving line numbers
  const stripped = stripPtcTypeScript(rawCode);
  if (!stripped.ok) {
    return {
      ok: false,
      status: 'compile_error',
      error: redactPtcText(stripped.error),
      result: null,
      checkpoints: [],
      logs: [],
      stats: { toolCalls: 0, elapsedMs: Date.now() - startedAt, computeMs: 0, truncated: false, savedTokensEstimate: 0 },
      _ptcChildren: [],
    };
  }

  // Collect visible tool names from current activeTools (excluding hard-denied PTC/ask tools)
  const visibleSpecs = typeof activeTools.specs === 'function' ? (activeTools.specs() || []) : [];
  const toolNames = visibleSpecs
    .map((s) => (s && s.function && s.function.name) || (s && s.name) || '')
    .filter((n) => n && !PTC_HARD_DENY_TOOLS.has(n));

  let toolCallsCount = 0;
  let totalRawSubBytes = 0;
  let lastComputeMs = 0;
  const hostCheckpoints = [];
  const ptcChildren = [];

  // Concurrency semaphore + write serialization chain
  let inFlight = 0;
  const waitQueue = [];
  const acquireSlot = () => new Promise((resolve) => {
    if (inFlight < effMaxParallel) {
      inFlight += 1;
      resolve();
    } else {
      waitQueue.push(resolve);
    }
  });
  const releaseSlot = () => {
    inFlight = Math.max(0, inFlight - 1);
    const next = waitQueue.shift();
    if (next) {
      inFlight += 1;
      next();
    }
  };
  let writeChain = Promise.resolve();
  const runSerializedWrite = (fn) => {
    const p = writeChain.then(fn, fn);
    writeChain = p.then(() => {}, () => {});
    return p;
  };

  return await new Promise((resolve) => {
    let settled = false;
    let worker = null;
    let eluTimer = null;
    let wallTimer = null;
    let onAbort = null;

    const cleanup = () => {
      if (eluTimer) { clearInterval(eluTimer); eluTimer = null; }
      if (wallTimer) { clearTimeout(wallTimer); wallTimer = null; }
      if (effSignal && onAbort) {
        try { effSignal.removeEventListener('abort', onAbort); } catch {}
        onAbort = null;
      }
    };

    const finalize = ({ ok, status, result = null, checkpoints = null, logs = [], error = null, reason = null, workerTruncated = false }) => {
      if (settled) return;
      settled = true;
      cleanup();
      const elapsedMs = Math.max(0, Date.now() - startedAt);
      const safeResult = redactPtcValue(result);
      const safeCheckpoints = redactPtcValue(Array.isArray(checkpoints) && checkpoints.length ? checkpoints : hostCheckpoints);
      const safeLogs = redactPtcValue(Array.isArray(logs) ? logs : []);
      const safeError = error ? redactPtcText(typeof error === 'string' ? error : (error.message || JSON.stringify(error))) : null;

      const budgeted = enforceOutputBudget({
        result: safeResult,
        checkpoints: safeCheckpoints,
        logs: safeLogs,
        maxOutputBytes: effMaxOutputBytes,
      });
      const finalOutputBytes = budgeted.outputBytes;
      const savedBytes = Math.max(0, totalRawSubBytes - finalOutputBytes);
      const savedTokensEstimate = Math.round(savedBytes / 3.5);

      resolve({
        ok: Boolean(ok),
        status: String(status || (ok ? 'ok' : 'error')),
        ...(reason ? { reason: redactPtcText(reason) } : {}),
        ...(safeError ? { error: safeError } : {}),
        result: budgeted.result,
        checkpoints: budgeted.checkpoints,
        logs: budgeted.logs,
        stats: {
          toolCalls: toolCallsCount,
          elapsedMs,
          computeMs: Math.round(lastComputeMs),
          outputBytes: finalOutputBytes,
          truncated: Boolean(workerTruncated || budgeted.truncated),
          savedTokensEstimate,
        },
        _ptcChildren: ptcChildren,
      });
    };

    const terminateWorker = (payload) => {
      if (settled) return;
      const w = worker;
      finalize(payload);
      if (w) {
        try { w.terminate().catch(() => {}); } catch {}
      }
    };

    try {
      worker = new Worker(WORKER_PATH, {
        env: {},
        execArgv: [],
        resourceLimits: { maxOldGenerationSizeMb: 256 },
        workerData: {
          wrappedCode: stripped.wrappedCode,
          toolNames,
          maxCheckpoints: DEFAULT_MAX_CHECKPOINTS,
          maxCheckpointBytes: DEFAULT_MAX_CHECKPOINT_BYTES,
          maxLogBytes: Math.min(32 * 1024, effMaxOutputBytes),
        },
      });
    } catch (spawnErr) {
      finalize({
        ok: false,
        status: 'spawn_error',
        error: `无法启动 PTC 隔离工作线程：${String(spawnErr?.message || spawnErr)}`,
      });
      return;
    }

    // Circuit Breaker #1: computeMs via eventLoopUtilization().active every 25ms
    eluTimer = setInterval(() => {
      if (settled || !worker) return;
      try {
        const elu = worker.performance.eventLoopUtilization();
        const activeMs = Number(elu && elu.active) || 0;
        if (activeMs > lastComputeMs) lastComputeMs = activeMs;
        if (activeMs >= effComputeMs) {
          terminateWorker({
            ok: false,
            status: 'timeout_compute',
            error: `PTC 计算耗时超限（computeMs=${Math.round(activeMs)}ms >= ${effComputeMs}ms），疑似同步死循环，已强杀回收沙箱线程`,
          });
        }
      } catch { /* worker exiting */ }
    }, ELU_POLL_MS);
    if (typeof eluTimer.unref === 'function') eluTimer.unref();

    // Circuit Breaker #2: wallMs + AbortSignal
    wallTimer = setTimeout(() => {
      terminateWorker({
        ok: false,
        status: 'timeout_wall',
        error: `PTC 执行总墙钟超时（>= ${effWallMs}ms），已强杀回收沙箱线程`,
      });
    }, effWallMs);
    if (typeof wallTimer.unref === 'function') wallTimer.unref();

    if (effSignal) {
      onAbort = () => {
        terminateWorker({
          ok: false,
          status: 'aborted_by_signal',
          reason: String(effSignal.reason || 'aborted'),
          error: `PTC 执行被中止信号打断：${String(effSignal.reason || 'aborted')}`,
        });
      };
      effSignal.addEventListener('abort', onAbort, { once: true });
    }

    const postToolResult = (msg) => {
      if (settled || !worker) return;
      try { worker.postMessage(msg); } catch {}
    };

    worker.on('message', (msg) => {
      if (settled || !msg || typeof msg !== 'object') return;

      if (msg.type === 'checkpoint') {
        const cp = redactPtcValue(msg.checkpoint);
        hostCheckpoints.push(cp);
        if (typeof onCheckpoint === 'function') {
          try { onCheckpoint(cp); } catch {}
        }
        return;
      }

      if (msg.type === 'done') {
        try {
          const elu = worker.performance.eventLoopUtilization();
          if (elu && Number(elu.active) > lastComputeMs) lastComputeMs = Number(elu.active);
        } catch {}
        const w = worker;
        finalize({
          ok: msg.status === 'ok' || msg.status === 'aborted',
          status: msg.status || 'ok',
          result: msg.result,
          checkpoints: msg.checkpoints,
          logs: msg.logs,
          error: msg.error || null,
          reason: msg.reason || null,
          workerTruncated: Boolean(msg.logsTruncated || msg.checkpointsTruncated),
        });
        if (w) {
          try { w.terminate().catch(() => {}); } catch {}
        }
        return;
      }

      if (msg.type === 'tool_call') {
        const callId = msg.id;
        const toolName = String(msg.name || '').trim();
        const toolArgs = (msg.args && typeof msg.args === 'object' && !Array.isArray(msg.args)) ? msg.args : {};

        // Circuit Breaker #3: maxToolCalls
        if (toolCallsCount >= effMaxToolCalls) {
          postToolResult({
            type: 'tool_result',
            id: callId,
            ok: false,
            code: 'PTC_TOOL_CALL_LIMIT',
            error: `PTC 工具调用次数已达上限（${effMaxToolCalls}），已熔断终止`,
          });
          terminateWorker({
            ok: false,
            status: 'limit_tool_calls',
            error: `PTC 工具调用次数超过上限（maxToolCalls=${effMaxToolCalls}），已熔断终止`,
          });
          return;
        }
        toolCallsCount += 1;

        // Hard-deny list check (no recursion / no interactive ask)
        if (!toolName || PTC_HARD_DENY_TOOLS.has(toolName)) {
          postToolResult({
            type: 'tool_result',
            id: callId,
            ok: false,
            code: 'PTC_TOOL_FORBIDDEN',
            error: `PTC 沙箱禁止调用受限工具：${toolName || '(empty)'}`,
          });
          return;
        }

        // soul_ledger write block (read queries allowed)
        if (isLedgerWriteCall(toolName, toolArgs)) {
          postToolResult({
            type: 'tool_result',
            id: callId,
            ok: false,
            code: 'PTC_LEDGER_WRITE_DENIED',
            error: `PTC 沙箱禁止写账本操作（${toolName}），请退回主循环单步调用`,
          });
          return;
        }

        // Write control lock (default allowWrite=false)
        const isWrite = isWriteToolCall(toolName, toolArgs);
        if (isWrite && !effAllowWrite) {
          postToolResult({
            type: 'tool_result',
            id: callId,
            ok: false,
            code: 'PTC_WRITE_DISALLOWED',
            error: effReadonly
              ? `当前处于只读安全模式，禁止在 PTC 脚本中调用写工具：${toolName}`
              : `PTC 默认禁止调用写工具（${toolName}）；请退回主循环单步执行或在授权场景显式传入 allowWrite: true`,
          });
          return;
        }

        // Execute through activeTools.execute() so ToolRegistry.guards, coder-tools path sandbox,
        // Preset toolPolicy, readonly, and AbortSignal are 100% inherited with zero bypass!
        const dispatchExec = async () => {
          const t0 = Date.now();
          await acquireSlot();
          try {
            if (settled) return;
            const runOne = async () => {
              const inheritedCtx = {
                ...ctx,
                sessionId: ctx.sessionId || null,
                turnId: ctx.turnId || null,
                signal: effSignal || undefined,
                fromPtc: true,
              };
              return await activeTools.execute(toolName, toolArgs, inheritedCtx);
            };
            const execRes = isWrite ? await runSerializedWrite(runOne) : await runOne();
            const durationMs = Math.max(0, Date.now() - t0);
            if (settled) return;

            const rawText = execRes && execRes.content != null
              ? String(execRes.content)
              : JSON.stringify(execRes?.rawResult ?? execRes?.error ?? execRes?.reason ?? '');
            totalRawSubBytes += Buffer.byteLength(rawText, 'utf8');

            ptcChildren.push({
              callId: `ptc_${callId}`,
              toolName,
              ok: Boolean(execRes && execRes.ok),
              durationMs,
              args: redactPtcValue(toolArgs),
              errorHead: execRes && !execRes.ok ? redactPtcText(execRes.reason || execRes.error || '') : '',
              rawOutput: redactPtcText(rawText.slice(0, 8192)),
            });

            if (!execRes || !execRes.ok) {
              const denied = Boolean(execRes && execRes.denied);
              postToolResult({
                type: 'tool_result',
                id: callId,
                ok: false,
                code: denied ? 'PTC_TOOL_DENIED' : 'PTC_TOOL_ERROR',
                error: redactPtcText((execRes && (execRes.reason || execRes.error)) || `工具 ${toolName} 执行失败`),
                details: { denied, toolName },
              });
              return;
            }

            const value = redactPtcValue(parseToolOutputForPtc(execRes));
            postToolResult({
              type: 'tool_result',
              id: callId,
              ok: true,
              value,
            });
          } catch (err) {
            if (settled) return;
            postToolResult({
              type: 'tool_result',
              id: callId,
              ok: false,
              code: 'PTC_HOST_EXEC_ERROR',
              error: redactPtcText(String(err?.message || err)),
            });
          } finally {
            releaseSlot();
          }
        };

        dispatchExec().catch(() => {});
      }
    });

    worker.on('error', (err) => {
      terminateWorker({
        ok: false,
        status: 'worker_error',
        error: `PTC 工作线程异常：${String(err?.message || err)}`,
      });
    });

    worker.on('exit', (exitCode) => {
      if (!settled) {
        finalize({
          ok: false,
          status: 'worker_exited',
          error: `PTC 工作线程意外退出（code=${exitCode}）`,
        });
      }
    });
  });
}

export default {
  PTC_HARD_DENY_TOOLS,
  PTC_WRITE_TOOLS,
  isLedgerWriteCall,
  isWriteToolCall,
  stripPtcTypeScript,
  redactPtcText,
  redactPtcValue,
  runPtcScript,
};
