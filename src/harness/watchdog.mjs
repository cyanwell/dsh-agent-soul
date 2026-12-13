// src/harness/watchdog.mjs
// Bounded-window anti-loop & anti-silent-stall task watchdog (DS7 W6-K).
// - Deterministic failure fingerprinting across canonical args & error heads
// - 2x identical failure => emit PIVOT_REQUIRED & freeze operation
// - 3rd identical request => reject before handler execution
// - Transport/LLM 429 retries tracked separately so they never pollute business failure fingerprints
// - Loud no-progress warnings (90s) and hard stop (180s) + ordered timeout event sequences

import crypto from 'node:crypto';

export const DEFAULT_WATCHDOG_CONFIG = Object.freeze({
  repeatFailureThreshold: 2,
  toolTimeoutMs: 30_000,
  gitTimeoutMs: 60_000,
  verifyTimeoutMs: 180_000,
  llmFirstTokenTimeoutMs: 45_000,
  llmStreamStallTimeoutMs: 30_000,
  llmTotalTimeoutMs: 180_000,
  noProgressWarnMs: 90_000,
  noProgressStopMs: 180_000,
  noProgressStepLimit: 8,
  cancelGraceMs: 5_000,
  heartbeatIntervalMs: 5_000,
  windowSize: 128,
  maxTrackedFingerprints: 512,
});

const VOLATILE_ARG_KEYS = new Set([
  '_ts',
  'timestamp',
  'ts',
  'requestId',
  'request_id',
  'nonce',
  'traceId',
  'trace_id',
]);

const NON_PROGRESS_KINDS = new Set([
  'heartbeat',
  'duplicate_log',
  'same_output',
  'noop',
  'retry_transport',
]);

export function canonicalizeArgs(value) {
  if (value === null || value === undefined) return 'null';
  const t = typeof value;
  if (t === 'number' || t === 'boolean') return JSON.stringify(value);
  if (t === 'string') return JSON.stringify(value);
  if (Array.isArray(value)) {
    return '[' + value.map((v) => canonicalizeArgs(v)).join(',') + ']';
  }
  if (t === 'object') {
    const keys = Object.keys(value)
      .filter((k) => !VOLATILE_ARG_KEYS.has(k) && value[k] !== undefined)
      .sort();
    return '{' + keys.map((k) => JSON.stringify(k) + ':' + canonicalizeArgs(value[k])).join(',') + '}';
  }
  return JSON.stringify(String(value));
}

export function normalizeErrorHead(rawError) {
  if (rawError === null || rawError === undefined) return '';
  const str = typeof rawError === 'string'
    ? rawError
    : (rawError && typeof rawError.message === 'string' ? rawError.message : String(rawError));
  const firstLine = str.split(/\r?\n/)[0].trim();
  // Normalize volatile timestamps and hex pointers so cosmetic changes don't dodge fingerprint matching.
  return firstLine
    .replace(/\b\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:\.\d+)?Z?\b/g, '<TS>')
    .replace(/\b0x[0-9a-fA-F]{6,}\b/g, '<HEX>')
    .replace(/\s+/g, ' ')
    .slice(0, 200);
}

export function computeFailureFingerprint({
  toolName = '',
  args = {},
  errorCode = '',
  errorHead = '',
  workspaceHash = '',
} = {}) {
  const payload = [
    String(toolName || '').trim(),
    canonicalizeArgs(args),
    String(errorCode || '').trim().toUpperCase(),
    normalizeErrorHead(errorHead),
    String(workspaceHash || '').trim(),
  ].join('\0');
  return crypto.createHash('sha256').update(payload, 'utf8').digest('hex');
}

/**
 * Compute an input fingerprint (tool + canonical args + workspaceHash) used
 * before execution to block calls already frozen by repeated identical failures.
 */
export function computeCallSignature({
  toolName = '',
  args = {},
  workspaceHash = '',
} = {}) {
  const payload = [
    String(toolName || '').trim(),
    canonicalizeArgs(args),
    String(workspaceHash || '').trim(),
  ].join('\0');
  return crypto.createHash('sha256').update(payload, 'utf8').digest('hex');
}

export class TaskWatchdog {
  constructor(options = {}) {
    this.config = { ...DEFAULT_WATCHDOG_CONFIG, ...(options.config || options) };
    this._now = typeof options.now === 'function' ? options.now : () => Date.now();
    this._onEvent = typeof options.onEvent === 'function' ? options.onEvent : null;
    this._onStop = typeof options.onStop === 'function' ? options.onStop : null;
    this._store = options.store || null;
    this._runId = options.runId || null;

    const startTs = this._now();
    this.startedAt = startTs;
    this.lastProgressAt = startTs;
    this.lastHeartbeatAt = startTs;
    this.lastProgressSummary = 'initialized';
    this.consecutiveNoProgressSteps = 0;
    this.warnEmittedForCurrentStall = false;
    this.stopped = false;
    this.stopReason = null;

    // Bounded sliding window of recent observations
    this._window = [];
    // Failure fingerprint map: fp -> { count, frozen, toolName, callSignature, lastError, lastErrorCode, updatedAt }
    this._failures = new Map();
    // Frozen call signatures: callSignature -> { fingerprint, toolName, count, reason, frozenAt }
    this._frozenCalls = new Map();
    // Separate transport retry telemetry (429 / 5xx / transient network)
    this._transportRetries = [];
    this._monitorTimer = null;
  }

  _emit(type, payload = {}) {
    const event = {
      type,
      at: this._now(),
      runId: this._runId,
      ...payload,
    };
    this._pushWindow({ kind: 'event', type, at: event.at, summary: payload.reason || payload.summary || '' });
    if (this._onEvent) {
      try { this._onEvent(event); } catch { /* ignore listener failure */ }
    }
    return event;
  }

  _pushWindow(entry) {
    this._window.push(entry);
    const maxLen = Math.max(8, this.config.windowSize || DEFAULT_WATCHDOG_CONFIG.windowSize);
    if (this._window.length > maxLen) {
      this._window.splice(0, this._window.length - maxLen);
    }
  }

  _trimTrackedFingerprints() {
    const cap = Math.max(16, this.config.maxTrackedFingerprints || DEFAULT_WATCHDOG_CONFIG.maxTrackedFingerprints);
    if (this._failures.size <= cap) return;
    // Evict oldest non-frozen entries first; never silently evict frozen ones unless over cap.
    const entries = Array.from(this._failures.entries()).sort((a, b) => a[1].updatedAt - b[1].updatedAt);
    for (const [fp, rec] of entries) {
      if (this._failures.size <= cap) break;
      if (!rec.frozen) this._failures.delete(fp);
    }
    if (this._failures.size > cap) {
      for (const [fp] of entries) {
        if (this._failures.size <= cap) break;
        this._failures.delete(fp);
      }
    }
  }

  /**
   * Pre-execution check. If an identical tool+args+workspace signature is already
   * frozen due to reaching repeatFailureThreshold, reject BEFORE the handler runs.
   */
  beforeToolCall({ toolName, args = {}, workspaceHash = '' } = {}) {
    if (this.stopped) {
      return {
        allow: false,
        action: 'REJECT_STOPPED',
        code: 'WATCHDOG_STOPPED',
        reason: `watchdog already stopped run (${this.stopReason || 'stopped'})`,
        pivotRequired: false,
        frozen: true,
      };
    }

    const callSignature = computeCallSignature({ toolName, args, workspaceHash });
    const frozen = this._frozenCalls.get(callSignature);
    if (frozen) {
      const event = this._emit('watchdog.rejected_frozen', {
        toolName,
        callSignature,
        fingerprint: frozen.fingerprint,
        count: frozen.count,
        reason: `blocked 3rd+ attempt of frozen failing operation "${toolName}" — pivot required`,
      });
      return {
        allow: false,
        action: 'REJECT_FROZEN',
        code: 'WATCHDOG_FROZEN_FAILURE',
        fingerprint: frozen.fingerprint,
        callSignature,
        count: frozen.count,
        pivotRequired: true,
        frozen: true,
        reason: event.reason,
        event,
      };
    }

    return {
      allow: true,
      action: 'ALLOW',
      code: 'WATCHDOG_OK',
      callSignature,
      pivotRequired: false,
      frozen: false,
    };
  }

  /**
   * Record a tool business failure.
   * - 1st occurrence: preserve evidence, allow 1 meaningful retry.
   * - 2nd occurrence (repeatFailureThreshold): emit PIVOT_REQUIRED + watchdog.pivot and freeze operation.
   */
  recordToolFailure({
    toolName,
    args = {},
    errorCode = 'TOOL_ERROR',
    errorHead = '',
    workspaceHash = '',
  } = {}) {
    const fingerprint = computeFailureFingerprint({
      toolName,
      args,
      errorCode,
      errorHead,
      workspaceHash,
    });
    const callSignature = computeCallSignature({ toolName, args, workspaceHash });
    const now = this._now();

    const prev = this._failures.get(fingerprint);
    const count = (prev ? prev.count : 0) + 1;
    const threshold = Math.max(1, this.config.repeatFailureThreshold || 2);
    const frozen = count >= threshold;

    const record = {
      fingerprint,
      callSignature,
      toolName,
      count,
      frozen,
      lastError: normalizeErrorHead(errorHead),
      lastErrorCode: String(errorCode || 'TOOL_ERROR'),
      updatedAt: now,
    };
    this._failures.set(fingerprint, record);
    this._trimTrackedFingerprints();

    if (this._store && this._runId && typeof this._store.upsertErrorCounter === 'function') {
      try {
        this._store.upsertErrorCounter(this._runId, record);
      } catch { /* ignore store write error in optional sync */ }
    }

    this._pushWindow({ kind: 'failure', toolName, fingerprint, count, at: now });
    this.consecutiveNoProgressSteps += 1;

    if (frozen) {
      const reason = `identical failure repeated ${count} times for "${toolName}" (${record.lastErrorCode}: ${record.lastError}) — PIVOT_REQUIRED`;
      this._frozenCalls.set(callSignature, {
        fingerprint,
        toolName,
        count,
        reason,
        frozenAt: now,
      });
      const event = this._emit('watchdog.pivot', {
        signal: 'PIVOT_REQUIRED',
        toolName,
        fingerprint,
        callSignature,
        count,
        errorCode: record.lastErrorCode,
        errorHead: record.lastError,
        reason,
      });
      return {
        action: 'PIVOT_REQUIRED',
        pivotRequired: true,
        frozen: true,
        count,
        fingerprint,
        callSignature,
        reason,
        event,
      };
    }

    return {
      action: 'ALLOW_RETRY',
      pivotRequired: false,
      frozen: false,
      count,
      fingerprint,
      callSignature,
      reason: `first failure recorded for "${toolName}"; one meaningful retry allowed`,
    };
  }

  /**
   * Record a network/LLM transport retry (429 / 408 / 5xx).
   * Explicitly isolated from business failure fingerprints per DS7 W6-K.
   */
  recordTransportRetry({ provider = 'llm', statusCode = 429, attempt = 1, retryAfterMs = 0, reason = '' } = {}) {
    const entry = {
      provider,
      statusCode,
      attempt,
      retryAfterMs,
      reason,
      at: this._now(),
    };
    this._transportRetries.push(entry);
    if (this._transportRetries.length > this.config.windowSize) {
      this._transportRetries.shift();
    }
    this._emit('watchdog.transport_retry', entry);
    return { totalTransportRetries: this._transportRetries.length, entry };
  }

  /**
   * Record task progress. Heartbeats, duplicate logs, and identical outputs
   * NEVER reset the stall timer or consecutive no-progress counter.
   */
  recordProgress({ kind = 'step_completed', summary = '', artifactHash = null } = {}) {
    const now = this._now();
    if (kind === 'heartbeat') {
      this.lastHeartbeatAt = now;
      this._pushWindow({ kind: 'heartbeat', at: now });
      return { counted: false, reason: 'heartbeat does not count as task progress' };
    }
    if (NON_PROGRESS_KINDS.has(kind)) {
      this.consecutiveNoProgressSteps += 1;
      this._pushWindow({ kind, summary, at: now, counted: false });
      return { counted: false, reason: `kind "${kind}" does not count as meaningful progress` };
    }

    this.lastProgressAt = now;
    this.lastProgressSummary = summary || kind;
    this.consecutiveNoProgressSteps = 0;
    this.warnEmittedForCurrentStall = false;
    this._pushWindow({ kind, summary: this.lastProgressSummary, artifactHash, at: now, counted: true });
    return { counted: true, lastProgressAt: now, summary: this.lastProgressSummary };
  }

  /**
   * Emit the DS7 ordered timeout sequence loudly:
   *   1. watchdog.timeout
   *   2. tool.cancel_requested
   *   3. tool.cancelled | tool.outcome_unknown
   *   4. run.recovering | run.blocked
   */
  reportTimeout({
    target = 'tool',
    toolName = '',
    execKey = null,
    elapsedMs = 0,
    hasSideEffect = false,
    cancelledCleanly = true,
  } = {}) {
    const events = [];
    const nextRunState = hasSideEffect && !cancelledCleanly ? 'run.blocked' : 'run.recovering';
    const cancelOutcome = hasSideEffect && !cancelledCleanly ? 'tool.outcome_unknown' : 'tool.cancelled';

    events.push(this._emit('watchdog.timeout', {
      target,
      toolName,
      execKey,
      elapsedMs,
      lastProgressSummary: this.lastProgressSummary,
      nextAction: nextRunState === 'run.blocked' ? 'manual_verification_required' : 'recover_and_pivot',
      reason: `${target}${toolName ? ` "${toolName}"` : ''} timed out after ${elapsedMs}ms`,
    }));
    events.push(this._emit('tool.cancel_requested', {
      toolName,
      execKey,
      graceMs: this.config.cancelGraceMs,
    }));
    events.push(this._emit(cancelOutcome, {
      toolName,
      execKey,
      hasSideEffect,
      cancelledCleanly,
    }));
    events.push(this._emit(nextRunState, {
      toolName,
      execKey,
      reason: nextRunState === 'run.blocked'
        ? 'side-effect outcome unknown after timeout'
        : 'recovering after clean cancellation',
    }));

    return {
      events,
      outcomeEvent: cancelOutcome,
      runStateEvent: nextRunState,
    };
  }

  /**
   * Check stall / no-progress conditions against current clock.
   * Returns loud warnings at 90s and forces stop/degrade at 180s or step limit.
   */
  checkHealth() {
    const now = this._now();
    const idleMs = Math.max(0, now - this.lastProgressAt);

    if (this.stopped) {
      return { status: 'stopped', idleMs, stopReason: this.stopReason, lastProgressSummary: this.lastProgressSummary };
    }

    const hitTimeStop = idleMs >= this.config.noProgressStopMs;
    const hitStepStop = this.consecutiveNoProgressSteps >= this.config.noProgressStepLimit;

    if (hitTimeStop || hitStepStop) {
      this.stopped = true;
      this.stopReason = hitTimeStop ? 'timeout' : 'loop_guard';
      const event = this._emit('watchdog.stall_stop', {
        signal: 'STALL_STOP',
        stopReason: this.stopReason,
        idleMs,
        consecutiveNoProgressSteps: this.consecutiveNoProgressSteps,
        lastProgressSummary: this.lastProgressSummary,
        reason: hitTimeStop
          ? `no task progress for ${idleMs}ms (limit ${this.config.noProgressStopMs}ms)`
          : `${this.consecutiveNoProgressSteps} consecutive steps without progress (limit ${this.config.noProgressStepLimit})`,
      });
      if (this._onStop) {
        try { this._onStop(event); } catch { /* ignore */ }
      }
      return {
        status: 'stop',
        stopReason: this.stopReason,
        idleMs,
        consecutiveNoProgressSteps: this.consecutiveNoProgressSteps,
        event,
      };
    }

    if (idleMs >= this.config.noProgressWarnMs) {
      let event = null;
      if (!this.warnEmittedForCurrentStall) {
        this.warnEmittedForCurrentStall = true;
        event = this._emit('watchdog.stall_warning', {
          signal: 'NO_PROGRESS_WARN',
          idleMs,
          warnThresholdMs: this.config.noProgressWarnMs,
          stopThresholdMs: this.config.noProgressStopMs,
          lastProgressSummary: this.lastProgressSummary,
          reason: `no task progress for ${idleMs}ms (warn threshold ${this.config.noProgressWarnMs}ms)`,
        });
      }
      return {
        status: 'warn',
        idleMs,
        consecutiveNoProgressSteps: this.consecutiveNoProgressSteps,
        event,
      };
    }

    return {
      status: 'healthy',
      idleMs,
      consecutiveNoProgressSteps: this.consecutiveNoProgressSteps,
    };
  }

  startMonitoring(intervalMs = this.config.heartbeatIntervalMs) {
    this.stopMonitoring();
    const period = Math.max(50, Number.isFinite(intervalMs) ? intervalMs : DEFAULT_WATCHDOG_CONFIG.heartbeatIntervalMs);
    this._monitorTimer = setInterval(() => {
      this.checkHealth();
    }, period);
    if (typeof this._monitorTimer.unref === 'function') this._monitorTimer.unref();
    return () => this.stopMonitoring();
  }

  stopMonitoring() {
    if (this._monitorTimer) {
      clearInterval(this._monitorTimer);
      this._monitorTimer = null;
    }
  }

  getStats() {
    return {
      startedAt: this.startedAt,
      lastProgressAt: this.lastProgressAt,
      lastProgressSummary: this.lastProgressSummary,
      consecutiveNoProgressSteps: this.consecutiveNoProgressSteps,
      trackedFingerprints: this._failures.size,
      frozenCount: this._frozenCalls.size,
      transportRetryCount: this._transportRetries.length,
      windowLength: this._window.length,
      stopped: this.stopped,
      stopReason: this.stopReason,
    };
  }

  /**
   * Export serializable state for checkpoints and persistence.
   */
  snapshot() {
    return {
      lastProgressAt: this.lastProgressAt,
      lastProgressSummary: this.lastProgressSummary,
      consecutiveNoProgressSteps: this.consecutiveNoProgressSteps,
      stopped: this.stopped,
      stopReason: this.stopReason,
      failures: Array.from(this._failures.values()),
      frozenCalls: Array.from(this._frozenCalls.entries()).map(([callSignature, info]) => ({
        callSignature,
        ...info,
      })),
    };
  }

  /**
   * Restore persisted failure counters and frozen operations after restart.
   */
  restore(snap) {
    if (!snap || typeof snap !== 'object') return;
    if (Number.isFinite(snap.lastProgressAt)) this.lastProgressAt = snap.lastProgressAt;
    if (typeof snap.lastProgressSummary === 'string') this.lastProgressSummary = snap.lastProgressSummary;
    if (Number.isFinite(snap.consecutiveNoProgressSteps)) {
      this.consecutiveNoProgressSteps = snap.consecutiveNoProgressSteps;
    }
    if (Array.isArray(snap.failures)) {
      for (const f of snap.failures) {
        if (!f || !f.fingerprint) continue;
        this._failures.set(f.fingerprint, { ...f });
        if (f.frozen && f.callSignature) {
          this._frozenCalls.set(f.callSignature, {
            fingerprint: f.fingerprint,
            toolName: f.toolName,
            count: f.count,
            reason: `restored frozen failure for "${f.toolName}"`,
            frozenAt: f.updatedAt || this._now(),
          });
        }
      }
    }
    if (Array.isArray(snap.frozenCalls)) {
      for (const fc of snap.frozenCalls) {
        if (!fc || !fc.callSignature) continue;
        this._frozenCalls.set(fc.callSignature, {
          fingerprint: fc.fingerprint,
          toolName: fc.toolName,
          count: fc.count,
          reason: fc.reason || `restored frozen failure for "${fc.toolName}"`,
          frozenAt: fc.frozenAt || this._now(),
        });
      }
    }
  }
}

export function createTaskWatchdog(options = {}) {
  return new TaskWatchdog(options);
}
