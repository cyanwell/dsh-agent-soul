// src/harness/tool-executor.mjs
// Unified tool execution pipeline (DS4 W6-B + DS7 W6-J/W6-K).
// Fixes all 3 audit pitfalls:
//   1. Inner { ok: false } / non-zero exitCode / isError always normalized to outer ok: false.
//   2. Timeout / cancel triggers AbortSignal and blocks late handler settlements from polluting state.
//   3. Stable execution key: execKey = sha256(runId + turnId + step + callId + attempt)
//      prevents cross-turn callId reuse from overwriting historical tool logs.

import crypto from 'node:crypto';
import {
  DEFAULT_POLICY,
  evaluateToolPolicy,
  partitionToolBatch,
} from './tool-policy.mjs';
import { canonicalizeArgs, normalizeErrorHead } from './watchdog.mjs';
import { createToolReceiptV1 } from './run-context.mjs';

export const DEFAULT_EXECUTOR_CONFIG = Object.freeze({
  defaultTimeoutMs: 30_000,
  ringBufferSize: 2048,
});

/**
 * Compute deterministic execution key:
 *   sha256(runId + '\0' + turnId + '\0' + step + '\0' + callId + '\0' + attempt)
 */
export function computeExecKey({
  runId = '',
  turnId = '',
  step = '',
  stepId = '',
  callId = '',
  attempt = 1,
} = {}) {
  const stepPart = step !== '' && step !== undefined && step !== null
    ? String(step)
    : String(stepId || '');
  const payload = [
    String(runId || ''),
    String(turnId || ''),
    stepPart,
    String(callId || ''),
    String(attempt ?? 1),
  ].join('\0');
  return crypto.createHash('sha256').update(payload, 'utf8').digest('hex');
}

/**
 * Compute deterministic child execution key for nested / PTC sub-calls.
 */
export function computeChildExecKey(parentExecKey, childOrdinal) {
  const payload = `${String(parentExecKey || '')}\0${String(childOrdinal ?? 0)}`;
  return crypto.createHash('sha256').update(payload, 'utf8').digest('hex');
}

export function computeArgsHash(args) {
  return crypto.createHash('sha256').update(canonicalizeArgs(args ?? {}), 'utf8').digest('hex');
}

function tryParseJsonObject(str) {
  if (typeof str !== 'string') return null;
  const trimmed = str.trim();
  if (!trimmed.startsWith('{') || !trimmed.endsWith('}')) return null;
  try {
    const parsed = JSON.parse(trimmed);
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

const EXECUTOR_SENSITIVE_KEY_RE = /(?:^|[_-])(?:token|apikey|api_key|secret|cookie|authorization|password|passwd|private_key|privatekey|credential|cred|access_token|accesstoken|signing_secret|signingsecret|httptoken|wstoken)(?:$|[_-])/i;

function safeSerializeToolResult(value) {
  if (typeof value === 'string') return value;
  const seen = new WeakSet();
  try {
    const serialized = JSON.stringify(value === undefined ? null : value, (key, val) => {
      if (key && EXECUTOR_SENSITIVE_KEY_RE.test(key)) return '[REDACTED]';
      if (typeof val === 'bigint') return String(val);
      if (val && typeof val === 'object') {
        if (seen.has(val)) return '[CIRCULAR]';
        seen.add(val);
      }
      return val;
    });
    return typeof serialized === 'string' ? serialized : String(value ?? '');
  } catch {
    return String(value ?? '');
  }
}

function deriveStructuredFallbackContent(obj) {
  if (!obj || typeof obj !== 'object') {
    return typeof obj === 'string' ? obj : '';
  }
  if (typeof obj.content === 'string' && obj.content.trim().length > 0) {
    return obj.content;
  }
  const serialized = safeSerializeToolResult(obj);
  if (serialized && serialized !== '{}' && serialized !== '[]' && serialized !== 'null') {
    return serialized;
  }
  if (typeof obj.note === 'string' && obj.note.trim().length > 0) {
    return obj.note.trim();
  }
  return serialized || '';
}

/**
 * Audit Fix #1: Normalize handler output so inner failure representations
 * ({ ok: false }, { success: false }, { isError: true }, non-zero exitCode,
 * or JSON-encoded { ok: false }) NEVER slip through as outer ok: true.
 */
export function normalizeToolOutcome(rawResult) {
  let inspected = rawResult;
  if (typeof rawResult === 'string') {
    const parsed = tryParseJsonObject(rawResult);
    if (parsed) inspected = parsed;
  }

  let ok = true;
  let error = null;
  let errorCode = null;
  let exitCode = null;

  if (inspected && typeof inspected === 'object') {
    if (typeof inspected.exitCode === 'number') exitCode = inspected.exitCode;
    else if (typeof inspected.exit_code === 'number') exitCode = inspected.exit_code;
    else if (typeof inspected.code === 'number' && inspected.ok === undefined && inspected.status === undefined) {
      // Only treat numeric `code` as exitCode when accompanied by stdout/stderr/cmd hints.
      if ('stdout' in inspected || 'stderr' in inspected || 'command' in inspected) {
        exitCode = inspected.code;
      }
    }

    if (inspected.ok === false || inspected.success === false || inspected.isError === true) {
      ok = false;
      errorCode = String(inspected.errorCode || inspected.code || 'TOOL_RETURNED_FAILURE');
      error = String(
        inspected.error
        || inspected.reason
        || inspected.message
        || inspected.stderr
        || 'tool returned failure status',
      );
    } else if (typeof inspected.status === 'string' && /^(?:error|failed|denied|rejected|timeout)$/i.test(inspected.status)) {
      ok = false;
      errorCode = String(inspected.errorCode || inspected.code || 'TOOL_STATUS_FAILURE');
      error = String(inspected.error || inspected.reason || inspected.message || `tool status=${inspected.status}`);
    } else if (typeof exitCode === 'number' && exitCode !== 0) {
      ok = false;
      errorCode = String(inspected.errorCode || 'NON_ZERO_EXIT');
      error = String(
        inspected.error
        || (inspected.stderr ? normalizeErrorHead(inspected.stderr) : '')
        || `tool exited with non-zero exitCode ${exitCode}`,
      );
    }
  }

  const wrappedRegistryResult = rawResult && typeof rawResult === 'object'
    && typeof rawResult.content === 'string' && Object.prototype.hasOwnProperty.call(rawResult, 'rawResult');
  let content;
  if (wrappedRegistryResult) {
    content = rawResult.content;
    if (!content.trim()) {
      const inner = rawResult.rawResult;
      const fallback = (inner && typeof inner === 'object')
        ? deriveStructuredFallbackContent(inner)
        : (typeof inner === 'string' && inner.trim() ? inner : (typeof rawResult.note === 'string' ? rawResult.note.trim() : ''));
      if (fallback) content = fallback;
    }
  } else if (typeof rawResult === 'string') {
    content = rawResult;
  } else if (rawResult && typeof rawResult === 'object') {
    content = safeSerializeToolResult(rawResult);
    if ((!content || content === '{}') && typeof rawResult.note === 'string' && rawResult.note.trim()) {
      content = rawResult.note.trim();
    }
  } else {
    content = safeSerializeToolResult(rawResult === undefined ? null : rawResult);
  }
  const logicalRawResult = wrappedRegistryResult ? rawResult.rawResult : rawResult;
  const origBytes = Buffer.byteLength(content, 'utf8');
  const origLines = content.length === 0 ? 0 : content.split(/\r?\n/).length;
  const contentHash = crypto.createHash('sha256').update(content, 'utf8').digest('hex');

  return {
    ok,
    exitCode,
    error,
    errorCode,
    errorHead: ok ? null : normalizeErrorHead(error),
    content,
    rawResult: logicalRawResult,
    origBytes,
    origLines,
    contentHash,
  };
}

class RingBuffer {
  constructor(capacity) {
    this.capacity = Math.max(1, capacity);
    this._buf = [];
  }

  push(item) {
    this._buf.push(item);
    if (this._buf.length > this.capacity) {
      this._buf.shift();
    }
  }

  toArray() {
    return this._buf.slice();
  }

  get length() {
    return this._buf.length;
  }
}

export class ToolExecutor {
  constructor(options = {}) {
    this.tools = new Map(); // name -> def
    this.guards = []; // monotonic guards: (exec) => string | undefined
    this.preHooks = [];
    this.postHooks = [];
    this.policy = options.policy || DEFAULT_POLICY;
    this.customEffectMap = options.customEffectMap || null;
    this.defaultTimeoutMs = Number.isFinite(options.defaultTimeoutMs)
      ? options.defaultTimeoutMs
      : DEFAULT_EXECUTOR_CONFIG.defaultTimeoutMs;
    this.runStore = options.runStore || null;
    this.watchdog = options.watchdog || null;
    this.checkOwnership = typeof options.checkOwnership === 'function' ? options.checkOwnership : null;
    this.onEvent = typeof options.onEvent === 'function' ? options.onEvent : null;
    this.onProject = typeof options.onProject === 'function' ? options.onProject : null;
    this.log = new RingBuffer(options.ringBufferSize || DEFAULT_EXECUTOR_CONFIG.ringBufferSize);
    this.lateSettlements = [];
  }

  register(def) {
    if (!def || typeof def.name !== 'string' || !def.name.trim() || typeof def.handler !== 'function') {
      throw new Error('tool definition requires non-empty name and handler function');
    }
    if (this.tools.has(def.name)) {
      throw new Error(`duplicate tool registration: ${def.name}`);
    }
    this.tools.set(def.name, { ...def });
    return () => this.tools.delete(def.name);
  }

  getTool(name) {
    return this.tools.get(name) || null;
  }

  specs() {
    return Array.from(this.tools.values(), (tool) => ({
      type: 'function',
      function: { name: tool.name, description: tool.description || '', parameters: tool.parameters || { type: 'object', properties: {} } },
    }));
  }

  guard(fn) {
    if (typeof fn !== 'function') throw new Error('guard must be a function');
    this.guards.push(fn);
    return () => {
      const idx = this.guards.indexOf(fn);
      if (idx >= 0) this.guards.splice(idx, 1);
    };
  }

  addPreHook(fn) {
    if (typeof fn !== 'function') throw new Error('preHook must be a function');
    this.preHooks.push(fn);
    return () => {
      const idx = this.preHooks.indexOf(fn);
      if (idx >= 0) this.preHooks.splice(idx, 1);
    };
  }

  addPostHook(fn) {
    if (typeof fn !== 'function') throw new Error('postHook must be a function');
    this.postHooks.push(fn);
    return () => {
      const idx = this.postHooks.indexOf(fn);
      if (idx >= 0) this.postHooks.splice(idx, 1);
    };
  }

  _emit(type, payload) {
    if (!this.onEvent) return;
    try {
      this.onEvent({ type, at: Date.now(), ...payload });
    } catch { /* ignore listener error */ }
  }

  _recordLog(entry) {
    this.log.push(entry);
  }

  /**
   * Execute a single tool call through the 6-stage durable pipeline.
   */
  async execute(name, args = {}, ctx = {}) {
    const safeArgs = args && typeof args === 'object' ? args : {};
    const runId = ctx.runId || 'ephemeral-run';
    const turnId = ctx.turnId || 'turn-0';
    const step = ctx.step !== undefined ? ctx.step : (ctx.stepId || 'step-0');
    const callId = ctx.callId || `call-${Date.now()}`;
    const attempt = Number.isInteger(ctx.attempt) && ctx.attempt > 0 ? ctx.attempt : 1;
    const execKey = ctx.execKey || computeExecKey({ runId, turnId, step, callId, attempt });
    const argsHash = computeArgsHash(safeArgs);
    const workspaceHash = ctx.workspaceHash || '';
    const startedAt = Date.now();

    const def = this.tools.get(name) || null;
    const activePolicy = ctx.policy || this.policy;
    const policyEval = evaluateToolPolicy(name, safeArgs, activePolicy, {
      toolDef: def,
      customMap: this.customEffectMap,
      approved: ctx.approved === true,
      approvedTools: ctx.approvedTools,
    });

    const baseReceipt = {
      execKey,
      runId,
      turnId,
      step,
      stepId: String(ctx.stepId || step),
      callId,
      attempt,
      toolName: name,
      effect: policyEval.effect,
      parentExecKey: ctx.parentExecKey || undefined,
      providerCallId: ctx.providerCallId || undefined,
      workspaceId: ctx.workspaceId || undefined,
      leaseEpoch: Number(ctx.leaseEpoch) || 0,
      domain: ctx.domain || 'owner_private',
      effects: policyEval.effects,
      argsHash,
      startedAt,
    };

    // Idempotency fast-path if runStore already holds a terminal outcome for this exact execKey.
    if (this.runStore && typeof this.runStore.getToolExecution === 'function' && ctx.skipIdempotency !== true) {
      const existing = this.runStore.getToolExecution(execKey);
      if (existing && ['completed', 'failed', 'cancelled', 'timed_out', 'outcome_unknown'].includes(existing.phase)) {
        if (existing.phase !== 'completed' && existing.phase !== 'failed') {
          const replayBlocked = {
            ...baseReceipt,
            ok: false,
            phase: existing.phase,
            error: 'This execution key already has a terminal outcome and requires a new attempt or explicit reconciliation',
            errorCode: existing.phase === 'outcome_unknown' ? 'OUTCOME_REQUIRES_RECONCILIATION' : 'EXECUTION_ALREADY_TERMINAL',
            durationMs: existing.durationMs || 0,
            timedOut: existing.phase === 'timed_out',
            cancelled: existing.phase === 'cancelled',
            outcomeUnknown: existing.phase === 'outcome_unknown',
            replayedFromStore: true,
          };
          replayBlocked.toolReceipt = createToolReceiptV1(replayBlocked);
          return replayBlocked;
        }
        const replayed = {
          ...baseReceipt,
          ok: existing.ok === true,
          replayedFromStore: true,
          phase: existing.phase,
          content: existing.result?.content ?? '',
          rawResult: existing.result?.rawResult ?? existing.result ?? null,
          error: existing.error?.message || null,
          errorCode: existing.error?.code || null,
          durationMs: existing.durationMs || 0,
          timedOut: false,
          cancelled: false,
        };
        replayed.toolReceipt = createToolReceiptV1(replayed);
        return replayed;
      }
    }

    // Stage 1: Persist execution intent before running guards or handler.
    if (this.runStore && typeof this.runStore.recordToolIntent === 'function') {
      this.runStore.recordToolIntent({
        execKey,
        runId,
        turnId,
        stepId: String(step),
        callId,
        attempt,
        parentExecKey: ctx.parentExecKey || null,
        toolName: name,
        effect: policyEval.effect,
        argsHash,
        argsSummary: safeArgs,
        preHash: ctx.preHash || null,
        expectedPostHash: ctx.expectedPostHash || null,
        startedAt,
      });
    }

    const finalizeEarlyFailure = async ({
      code,
      reason,
      denied = false,
      requiresApproval = false,
      phase = 'failed',
      skipWatchdogRecord = false,
    }) => {
      const durationMs = Math.max(0, Date.now() - startedAt);
      const receipt = {
        ...baseReceipt,
        ok: false,
        denied,
        requiresApproval,
        phase,
        error: reason,
        errorCode: code,
        errorHead: normalizeErrorHead(reason),
        content: JSON.stringify({ ok: false, error: reason, code }),
        rawResult: null,
        durationMs,
        timedOut: false,
        cancelled: false,
      };
      receipt.toolReceipt = createToolReceiptV1(receipt);
      if (this.runStore && typeof this.runStore.recordToolOutcome === 'function') {
        this.runStore.recordToolOutcome(execKey, {
          phase,
          ok: false,
          error: { code, message: reason },
          durationMs,
          finishedAt: Date.now(),
        });
      }
      if (!skipWatchdogRecord && this.watchdog && typeof this.watchdog.recordToolFailure === 'function') {
        receipt.watchdog = this.watchdog.recordToolFailure({
          toolName: name,
          args: safeArgs,
          errorCode: code,
          errorHead: reason,
          workspaceHash,
        });
      }
      this._recordLog({ execKey, toolName: name, ok: false, code, durationMs, at: startedAt });
      this._emit('tool.finished', { receipt });
      if (this.onProject) {
        try { await this.onProject(receipt); } catch { /* ignore */ }
      }
      return receipt;
    };

    // Stage 2a: Watchdog pre-check (blocks 3rd+ call of already frozen failing operation before handler runs).
    const activeWatchdog = ctx.watchdog || this.watchdog;
    if (activeWatchdog && typeof activeWatchdog.beforeToolCall === 'function') {
      const preCheck = activeWatchdog.beforeToolCall({
        toolName: name,
        args: safeArgs,
        workspaceHash,
      });
      if (!preCheck.allow) {
        return finalizeEarlyFailure({
          code: preCheck.code,
          reason: preCheck.reason,
          denied: true,
          skipWatchdogRecord: true,
        });
      }
    }

    // Stage 2b: Policy enforcement (fail-closed for unknown/denied/approval-required tools).
    if (!policyEval.allowed) {
      return finalizeEarlyFailure({
        code: policyEval.code,
        reason: policyEval.reason,
        denied: policyEval.decision === 'deny',
        requiresApproval: policyEval.decision === 'require_approval',
        skipWatchdogRecord: true,
      });
    }

    // Stage 2c: Ensure tool handler is registered.
    if (!def) {
      return finalizeEarlyFailure({
        code: 'TOOL_NOT_FOUND',
        reason: `tool "${name}" is not registered`,
        skipWatchdogRecord: false,
      });
    }

    // Stage 2d: Monotonic guards.
    const guardInput = { name, args: safeArgs, at: startedAt, sessionId: ctx.sessionId || null, runId, execKey };
    for (const guardFn of this.guards) {
      let reason;
      try {
        reason = guardFn(guardInput);
      } catch (err) {
        return finalizeEarlyFailure({
          code: 'GUARD_EXCEPTION',
          reason: `[guard exception] ${String((err && err.message) || err)}`,
          denied: true,
          skipWatchdogRecord: true,
        });
      }
      if (typeof reason === 'string' && reason.length > 0) {
        return finalizeEarlyFailure({
          code: 'GUARD_DENIED',
          reason,
          denied: true,
          skipWatchdogRecord: true,
        });
      }
    }

    // Stage 2e: Ownership / lease validation hook for mutating operations.
    if (policyEval.requiresWriteLock && this.checkOwnership) {
      try {
        const own = await this.checkOwnership({ toolName: name, args: safeArgs, ctx, policyEval });
        if (own && own.ok === false) {
          return finalizeEarlyFailure({
            code: own.code || 'OWNERSHIP_CONFLICT',
            reason: own.reason || 'file ownership lease verification failed',
            denied: true,
            skipWatchdogRecord: true,
          });
        }
      } catch (err) {
        return finalizeEarlyFailure({
          code: 'OWNERSHIP_ERROR',
          reason: String((err && err.message) || err),
          denied: true,
          skipWatchdogRecord: true,
        });
      }
    }

    // Stage 2f: Pre-hooks.
    for (const hook of this.preHooks) {
      try {
        const res = await hook({ toolName: name, args: safeArgs, ctx, execKey, policyEval });
        if (res && res.block === true) {
          return finalizeEarlyFailure({
            code: res.code || 'PRE_HOOK_BLOCKED',
            reason: res.reason || 'blocked by pre-tool hook',
            denied: true,
            skipWatchdogRecord: true,
          });
        }
      } catch (err) {
        return finalizeEarlyFailure({
          code: 'PRE_HOOK_ERROR',
          reason: String((err && err.message) || err),
          denied: true,
          skipWatchdogRecord: true,
        });
      }
    }

    // Mark running in store
    if (this.runStore && typeof this.runStore.markToolRunning === 'function') {
      this.runStore.markToolRunning(execKey);
    }
    this._emit('tool.started', { execKey, runId, toolName: name, effect: policyEval.effect });

    // Stage 3: Execute with AbortSignal + Timeout + Late-Result Isolation Fence (Audit Fix #2).
    const timeoutMs = ctx.timeoutMs !== undefined
      ? ctx.timeoutMs
      : (def.timeoutMs !== undefined ? def.timeoutMs : this.defaultTimeoutMs);
    const controller = new AbortController();
    const externalSignal = ctx.signal || null;

    let settled = false;
    let timer = null;
    let abortedByExternal = false;
    let timedOut = false;

    const onExternalAbort = () => {
      abortedByExternal = true;
      const reason = externalSignal && externalSignal.reason
        ? String(externalSignal.reason)
        : 'external_abort';
      if (!controller.signal.aborted) {
        controller.abort(reason);
      }
    };

    if (externalSignal) {
      if (externalSignal.aborted) {
        onExternalAbort();
      } else {
        externalSignal.addEventListener('abort', onExternalAbort, { once: true });
      }
    }

    const cleanupSignals = () => {
      if (timer) {
        clearTimeout(timer);
        timer = null;
      }
      if (externalSignal) {
        externalSignal.removeEventListener('abort', onExternalAbort);
      }
    };

    const execCtx = {
      ...ctx,
      runId,
      turnId,
      step,
      callId,
      attempt,
      execKey,
      signal: controller.signal,
    };

    const rawOutcome = await new Promise((resolve) => {
      const settleOnce = (result) => {
        if (settled) {
          // Audit Fix #2: Block late handler resolution/rejection from mutating state.
          const lateEntry = {
            execKey,
            toolName: name,
            at: Date.now(),
            kind: result.kind,
          };
          this.lateSettlements.push(lateEntry);
          this._emit('tool.late_result_ignored', lateEntry);
          return;
        }
        settled = true;
        cleanupSignals();
        resolve(result);
      };

      if (controller.signal.aborted) {
        settleOnce({
          kind: 'cancelled',
          reason: String(controller.signal.reason || 'aborted'),
        });
        return;
      }

      if (externalSignal) {
        externalSignal.addEventListener('abort', () => {
          settleOnce({
            kind: 'cancelled',
            reason: String(controller.signal.reason || 'external_abort'),
          });
        }, { once: true });
      }

      if (Number.isFinite(timeoutMs) && timeoutMs > 0) {
        timer = setTimeout(() => {
          timedOut = true;
          const reason = `tool "${name}" timed out after ${timeoutMs}ms`;
          if (!controller.signal.aborted) {
            controller.abort(reason);
          }
          settleOnce({ kind: 'timeout', reason });
        }, timeoutMs);
      }

      Promise.resolve()
        .then(() => {
          if (typeof ctx.isContextCurrent === 'function' && !ctx.isContextCurrent()) {
            return { ok: false, denied: true, errorCode: 'CONTEXT_CHANGED', error: 'context changed' };
          }
          return def.handler(safeArgs, execCtx);
        })
        .then(
          (value) => settleOnce({ kind: 'resolved', value }),
          (err) => settleOnce({ kind: 'rejected', err }),
        );
    });

    // Stage 4: Normalize outcome & persist durably.
    const durationMs = Math.max(0, Date.now() - startedAt);
    let receipt;

    if (rawOutcome.kind === 'timeout' || rawOutcome.kind === 'cancelled') {
      const isTimeout = rawOutcome.kind === 'timeout' || timedOut;
      const unknownOutcome = policyEval.hasSideEffect && isTimeout;
      const phase = unknownOutcome
        ? 'outcome_unknown'
        : (isTimeout ? 'timed_out' : 'cancelled');
      const code = isTimeout ? 'TIMEOUT' : 'ABORTED';

      let watchdogReport = null;
      if (isTimeout && activeWatchdog && typeof activeWatchdog.reportTimeout === 'function') {
        watchdogReport = activeWatchdog.reportTimeout({
          target: 'tool',
          toolName: name,
          execKey,
          elapsedMs: durationMs,
          hasSideEffect: policyEval.hasSideEffect,
          cancelledCleanly: !unknownOutcome,
        });
      }

      receipt = {
        ...baseReceipt,
        ok: false,
        phase,
        error: rawOutcome.reason,
        errorCode: code,
        errorHead: normalizeErrorHead(rawOutcome.reason),
        content: JSON.stringify({ ok: false, error: rawOutcome.reason, code, phase }),
        rawResult: null,
        durationMs,
        timedOut: isTimeout,
        cancelled: !isTimeout || abortedByExternal,
        outcomeUnknown: unknownOutcome,
        watchdogReport,
      };
    } else if (rawOutcome.kind === 'rejected') {
      const errMsg = String((rawOutcome.err && rawOutcome.err.message) || rawOutcome.err || 'tool threw exception');
      const errCode = String((rawOutcome.err && rawOutcome.err.code) || 'TOOL_EXCEPTION');
      receipt = {
        ...baseReceipt,
        ok: false,
        phase: 'failed',
        error: errMsg,
        errorCode: errCode,
        errorHead: normalizeErrorHead(errMsg),
        content: JSON.stringify({ ok: false, error: errMsg, code: errCode }),
        rawResult: null,
        durationMs,
        timedOut: false,
        cancelled: false,
        outcomeUnknown: false,
      };
    } else {
      const norm = normalizeToolOutcome(rawOutcome.value);
      receipt = {
        ...(rawOutcome.value && typeof rawOutcome.value === 'object' ? rawOutcome.value : {}),
        ...baseReceipt,
        ok: norm.ok,
        phase: norm.ok ? 'completed' : 'failed',
        exitCode: norm.exitCode,
        error: norm.error,
        errorCode: norm.errorCode,
        errorHead: norm.errorHead,
        content: norm.content,
        rawResult: norm.rawResult,
        origBytes: norm.origBytes,
        origLines: norm.origLines,
        contentHash: norm.contentHash,
        durationMs,
        timedOut: false,
        cancelled: false,
        outcomeUnknown: false,
      };
    }

    // Persist terminal outcome to runStore (monotone: never overwritten by late settlements).
    if (this.runStore && typeof this.runStore.recordToolOutcome === 'function') {
      this.runStore.recordToolOutcome(execKey, {
        phase: receipt.phase,
        ok: receipt.ok,
        result: receipt.ok
          ? { content: receipt.content, contentHash: receipt.contentHash, origBytes: receipt.origBytes, origLines: receipt.origLines }
          : null,
        error: receipt.ok ? null : { code: receipt.errorCode, message: receipt.error },
        actualPostHash: ctx.actualPostHash || null,
        durationMs,
        finishedAt: Date.now(),
      });
    }

    // Stage 5: Update watchdog on failure or meaningful success.
    if (activeWatchdog) {
      if (!receipt.ok && !receipt.cancelled && typeof activeWatchdog.recordToolFailure === 'function') {
        receipt.watchdog = activeWatchdog.recordToolFailure({
          toolName: name,
          args: safeArgs,
          errorCode: receipt.errorCode || 'TOOL_ERROR',
          errorHead: receipt.errorHead || receipt.error || '',
          workspaceHash,
        });
      } else if (receipt.ok && typeof activeWatchdog.recordProgress === 'function' && ctx.countProgress !== false) {
        activeWatchdog.recordProgress({
          kind: 'tool_succeeded',
          summary: `${name} succeeded`,
          artifactHash: receipt.contentHash || null,
        });
      }
    }

    // Stage 6: Post-hooks, ring log, event emission & ordered projection.
    for (const hook of this.postHooks) {
      try {
        await hook({ receipt, args: safeArgs, ctx });
      } catch { /* post-hook errors do not corrupt already committed tool receipt */ }
    }

    this._recordLog({
      execKey,
      toolName: name,
      ok: receipt.ok,
      phase: receipt.phase,
      errorCode: receipt.errorCode || null,
      durationMs,
      at: startedAt,
    });
    this._emit('tool.finished', { receipt });

    if (this.onProject) {
      try {
        await this.onProject(receipt);
      } catch { /* ignore projection hook failure */ }
    }

    receipt.toolReceipt = createToolReceiptV1(receipt);

    return receipt;
  }

  /**
   * Execute a batch of tool calls using concurrency partitioning:
   * - Adjacent read-only calls run in parallel (bounded by policy maxConcurrency)
   * - Mutating/unknown calls run serially
   * - Final receipts are ALWAYS returned in original call order.
   */
  async executeBatch(toolCalls = [], baseCtx = {}) {
    const activePolicy = baseCtx.policy || this.policy;
    const waves = partitionToolBatch(toolCalls, {
      maxConcurrency: activePolicy.maxConcurrency,
      getToolDef: (name) => this.tools.get(name) || null,
      customMap: this.customEffectMap,
    });

    const orderedResults = new Array(toolCalls.length);
    for (const wave of waves) {
      if (wave.mode === 'parallel') {
        const settled = await Promise.all(
          wave.items.map(({ index, call }) =>
            this.execute(call.name, call.args, {
              ...baseCtx,
              callId: call.callId || `batch-${index}`,
              attempt: call.attempt || 1,
            }),
          ),
        );
        for (let i = 0; i < wave.items.length; i += 1) {
          orderedResults[wave.items[i].index] = settled[i];
        }
      } else {
        for (const { index, call } of wave.items) {
          orderedResults[index] = await this.execute(call.name, call.args, {
            ...baseCtx,
            callId: call.callId || `batch-${index}`,
            attempt: call.attempt || 1,
          });
        }
      }
    }
    return orderedResults;
  }
}

export function createToolExecutor(options = {}) {
  return new ToolExecutor(options);
}
