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
  // Issue #40 全过程行为监督参数
  maxRepeatedErrors: 3,
  errorContainmentMin: 0.78,
  maxSameTestWithoutEdit: 2,
  maxAnyTestWithoutEdit: 3,
  maxExtraTestsAfterPass: 2,
  maxRepeatedTestFailures: 3,
  activeWriteStepBonus: 5,
  cooldownMs: 60_000,
  cooldownMinSteps: 3,
  maxNudges: 2,
  autoBreakOnMaxNudges: true,
});

const GRAM_SIZE = 4;
const WRITE_TOOL_RE = /^(?:write|edit|multi_edit|write_file|write_to_file|edit_file|multi_replace_file_content|replace_file_content|apply_patch|patch_file|create_file|delete_file|str_replace|file_write|file_edit|fs_write)$/i;
const SHELL_OR_CODE_TOOL_RE = /^(?:pwsh|run_shell|run_command|bash|shell|exec|terminal|command|run_code|execute_command|powershell)$/i;
const TEST_CMD_RE = /\b(?:node\s+--test|npm\s+(?:run\s+)?test\b|pnpm\s+(?:run\s+)?test\b|yarn\s+test\b|npx\s+(?:vitest|jest|mocha|playwright)|vitest\b|jest\b|mocha\b|pytest\b|python(?:\d)?\s+-m\s+(?:pytest|unittest)|cargo\s+test\b|go\s+test\b|mvn\s+test\b|gradle\s+test\b|dotnet\s+test\b|ctest\b|rspec\b|phpunit\b)/i;
const PTC_WRITE_RE = /\b(?:write_file|edit_file|apply_patch|writeFileSync|writeFile|appendFileSync|fs\.write|replace_file|create_file)\b/;
const FAIL_OUT_RE = /(?:✖|✗|\bAssertionError\b|\bERR_ASSERTION\b|Traceback \(most recent|\bFAILED\b|Command exited with code [1-9]|exit(?:ed)? with code [1-9]|\bfail(?:ed|ures?)?\s*[:=]?\s*[1-9]\d*|ℹ\s+fail\s+[1-9]\d*|^\[失败\])/im;
const PASS_OUT_RE = /(?:ℹ\s+fail\s+0|\b0\s+failed?\b|\bfail(?:ed|ures?)?\s*[:=]?\s*0\b|\ball\s+\d*\s*tests?\s+passed\b|\btest result:\s*ok\b|✔.*\bpass\b|\b\d+\s+passed\b)/i;

export function grams(text, size = GRAM_SIZE) {
  const s = String(text || '');
  const n = size || GRAM_SIZE;
  const out = new Set();
  for (let i = 0; i + n <= s.length; i++) out.add(s.slice(i, i + n));
  return out;
}

export function containment(a, b) {
  if (!a || !b || a.size === 0 || b.size === 0) return 0;
  const [small, large] = a.size <= b.size ? [a, b] : [b, a];
  let shared = 0;
  for (const g of small) if (large.has(g)) shared++;
  return shared / small.size;
}

export function extractCommandOrCode(args) {
  if (args === null || args === undefined) return '';
  if (typeof args === 'object' && !Array.isArray(args)) {
    const cand = args.command || args.CommandLine || args.cmd || args.code || args.script;
    if (typeof cand === 'string') return cand;
    return canonicalizeArgs(args);
  }
  const raw = String(args).trim();
  if (!raw) return '';
  try {
    const parsed = JSON.parse(raw);
    if (parsed && typeof parsed === 'object') {
      const cand = parsed.command || parsed.CommandLine || parsed.cmd || parsed.code || parsed.script;
      if (typeof cand === 'string') return cand;
    }
  } catch {
    // 非 JSON 则按原始命令文本处理
  }
  return raw;
}

export function normalizeCommandText(raw) {
  return String(raw || '')
    .replace(/\s+/g, ' ')
    .replace(/\b\d{10,13}\b/g, '<ts>')
    .trim()
    .slice(0, 320);
}

export function classifyBehaviorToolCall(toolName, args) {
  const name = String(toolName || '').trim();
  const cmdText = extractCommandOrCode(args);
  const isShellOrCode = SHELL_OR_CODE_TOOL_RE.test(name);
  const isTest = isShellOrCode && TEST_CMD_RE.test(cmdText);
  const isWrite = WRITE_TOOL_RE.test(name)
    || (name.toLowerCase() === 'run_code' && PTC_WRITE_RE.test(cmdText));
  const rawArgsText = isShellOrCode
    ? cmdText
    : (typeof args === 'string' ? args : canonicalizeArgs(args));
  const normArgs = normalizeCommandText(rawArgsText);
  return {
    name,
    isShellOrCode,
    isWrite,
    isTest,
    commandPreview: cmdText.replace(/\s+/g, ' ').trim().slice(0, 140),
    signature: name.toLowerCase() + '::' + normArgs.toLowerCase(),
  };
}

export function normalizeCommandSignature(toolName, args) {
  return classifyBehaviorToolCall(toolName, args).signature;
}

export function classifyBehaviorToolOutput(text, explicitError = false) {
  const s = String(text || '');
  if (explicitError || FAIL_OUT_RE.test(s)) return 'fail';
  if (PASS_OUT_RE.test(s)) return 'pass';
  return 'unknown';
}

export function normalizeBehaviorErrorText(text) {
  return String(text || '')
    .replace(/\b\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2}(?:\.\d+)?Z?\b/g, '<TS>')
    .replace(/\b\d+(?:\.\d+)?\s*(?:ms|s)\b/gi, '<dur>')
    .replace(/:\d+:\d+/g, ':<line>')
    .replace(/\b\d{10,13}\b/g, '<ts>')
    .replace(/\b0x[0-9a-fA-F]{6,}\b/g, '<HEX>')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, 1200);
}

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

    // Issue #40 全过程行为监督状态（4-gram 相似报错归并 + 重复测试探测 + 写宽限 + 冷却轻推/硬刹车）
    this._behaviorStep = 0;
    this._writeCallsInWindow = 0;
    this._testCallsInWindow = 0;
    this._recentErrors = [];
    this._recentTestFailures = [];
    this._consecutiveTestsNoEdit = 0;
    this._consecutiveSameTestNoEdit = 0;
    this._lastTestSigNoEdit = '';
    this._lastTestCmdPreview = '';
    this._sawPassingTestNoEdit = false;
    this._extraTestsAfterPass = 0;
    this._nudgeCount = 0;
    this._lastNudgeAt = 0;
    this._lastNudgeStep = -Infinity;
    this._activeSignals = [];
    this._lastBehaviorSignal = null;
    this._behaviorBroken = false;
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

  _checkConsecutiveSimilarErrors(list, thresholdCount, minContainment) {
    if (!Array.isArray(list) || list.length < thresholdCount) return null;
    const tail = list.slice(-thresholdCount);
    let minSim = 1;
    for (let i = 1; i < tail.length; i++) {
      const a = tail[i - 1];
      const b = tail[i];
      const sim = (a.grams.size === 0 && b.grams.size === 0)
        ? (a.text === b.text && a.text.length > 0 ? 1 : 0)
        : containment(a.grams, b.grams);
      if (sim < minSim) minSim = sim;
      if (sim < minContainment) return null;
    }
    return {
      count: tail.length,
      similarity: Number(minSim.toFixed(3)),
      sample: tail[tail.length - 1].text.slice(0, 160),
    };
  }

  /**
   * Issue #40 全过程行为监督单步观察：
   *   1. 相似报错 4-gram 模糊归并（error_loop，containment >= 0.78，剥离耗时与行列号）
   *   2. 无意义重复测试探测（redundant_testing：test_without_edit / over_testing_after_pass / repeated_test_failure，正常 TDD 零误报）
   *   3. 命令/脚本语义归一化（command/CommandLine/cmd/code/script，清洗空白与 10-13 位时间戳）
   *   4. 活跃写操作宽限（activeWriteStepBonus=5）+ 渐进式冷却轻推（cooldownMs=60000 / cooldownMinSteps=3 / maxNudges=2 后硬刹车 breakTurn）
   */
  observeToolOutcome({
    toolName = '',
    args = {},
    ok = true,
    output = '',
    error = '',
    errorHead = '',
    isError = false,
    step = null,
  } = {}) {
    const now = this._now();
    this._behaviorStep = Number.isFinite(Number(step)) && Number(step) > this._behaviorStep
      ? Math.floor(Number(step))
      : this._behaviorStep + 1;

    const cls = classifyBehaviorToolCall(toolName, args);
    const combinedText = [output, error, errorHead]
      .filter((x) => x !== null && x !== undefined && String(x).trim() !== '')
      .join('\n');
    const explicitError = Boolean(isError || ok === false);
    const outcome = classifyBehaviorToolOutput(combinedText, explicitError);

    // 1. 工具类型状态更新（正常改→测→改→测 TDD 在每次写操作后立即清零未改代码测试计数）
    if (cls.isWrite) {
      if (ok !== false) {
        this._writeCallsInWindow += 1;
      }
      this._consecutiveTestsNoEdit = 0;
      this._consecutiveSameTestNoEdit = 0;
      this._lastTestSigNoEdit = '';
      this._sawPassingTestNoEdit = false;
      this._extraTestsAfterPass = 0;
    } else if (cls.isTest) {
      this._testCallsInWindow += 1;
      this._consecutiveTestsNoEdit += 1;
      this._lastTestCmdPreview = cls.commandPreview;
      if (cls.signature === this._lastTestSigNoEdit) {
        this._consecutiveSameTestNoEdit += 1;
      } else {
        this._lastTestSigNoEdit = cls.signature;
        this._consecutiveSameTestNoEdit = 1;
      }
      if (this._sawPassingTestNoEdit) {
        this._extraTestsAfterPass += 1;
      }
    }

    // 2. 输出归类：失败累积至 4-gram 相似报错窗口；成功/通过则清空连续错误链
    if (outcome === 'fail') {
      const normErr = normalizeBehaviorErrorText(combinedText || `${cls.name} failed`);
      const entry = {
        step: this._behaviorStep,
        toolName: cls.name,
        text: normErr,
        grams: grams(normErr, GRAM_SIZE),
        isTest: cls.isTest,
        at: now,
      };
      this._recentErrors.push(entry);
      if (this._recentErrors.length > 32) this._recentErrors.shift();
      if (cls.isTest) {
        this._recentTestFailures.push(entry);
        if (this._recentTestFailures.length > 32) this._recentTestFailures.shift();
      }
    } else {
      this._recentErrors.length = 0;
      if (cls.isTest && outcome === 'pass') {
        this._sawPassingTestNoEdit = true;
        this._recentTestFailures.length = 0;
      }
    }

    const signals = [];
    const maxRepeatedErrors = Math.max(2, Number(this.config.maxRepeatedErrors) || 3);
    const errorContainmentMin = Number.isFinite(Number(this.config.errorContainmentMin))
      ? Number(this.config.errorContainmentMin)
      : 0.78;
    const maxSameTestWithoutEdit = Math.max(2, Number(this.config.maxSameTestWithoutEdit) || 2);
    const maxAnyTestWithoutEdit = Math.max(2, Number(this.config.maxAnyTestWithoutEdit) || 3);
    const maxExtraTestsAfterPass = Math.max(1, Number(this.config.maxExtraTestsAfterPass) || 2);
    const maxRepeatedTestFailures = Math.max(2, Number(this.config.maxRepeatedTestFailures) || 3);

    // 3. 信号 A：4-gram 相似报错归并（error_loop）
    const errLoop = this._checkConsecutiveSimilarErrors(
      this._recentErrors,
      maxRepeatedErrors,
      errorContainmentMin,
    );
    if (errLoop) {
      signals.push({
        kind: 'error_loop',
        severity: 'high',
        summary: `连续 ${errLoop.count} 次工具执行触发高度相似报错（4-gram 相似度 ${(errLoop.similarity * 100).toFixed(0)}%）`,
        evidence: errLoop,
      });
    }

    // 4. 信号 B：无意义重复测试探测（3 种互斥/互补子模式）
    if (cls.isTest) {
      if (this._sawPassingTestNoEdit && this._extraTestsAfterPass >= maxExtraTestsAfterPass) {
        signals.push({
          kind: 'redundant_testing',
          subkind: 'over_testing_after_pass',
          severity: 'medium',
          summary: `测试已全部通过后未再修改代码，仍连续追加 ${this._extraTestsAfterPass} 轮重复测试`,
          evidence: {
            extraTestsAfterPass: this._extraTestsAfterPass,
            command: this._lastTestCmdPreview,
            signature: cls.signature,
          },
        });
      } else if (this._consecutiveSameTestNoEdit >= maxSameTestWithoutEdit) {
        signals.push({
          kind: 'redundant_testing',
          subkind: 'test_without_edit',
          severity: 'medium',
          summary: `未修改代码的情况下连续 ${this._consecutiveSameTestNoEdit} 次重复运行同一测试命令 (${this._lastTestCmdPreview || 'test'})`,
          evidence: {
            count: this._consecutiveSameTestNoEdit,
            command: this._lastTestCmdPreview,
            signature: cls.signature,
          },
        });
      } else if (this._consecutiveTestsNoEdit >= maxAnyTestWithoutEdit) {
        signals.push({
          kind: 'redundant_testing',
          subkind: 'test_without_edit',
          severity: 'medium',
          summary: `未修改代码的情况下连续执行了 ${this._consecutiveTestsNoEdit} 次测试命令`,
          evidence: {
            count: this._consecutiveTestsNoEdit,
            lastCommand: this._lastTestCmdPreview,
            signature: cls.signature,
          },
        });
      }

      const repTestFail = this._checkConsecutiveSimilarErrors(
        this._recentTestFailures,
        maxRepeatedTestFailures,
        errorContainmentMin,
      );
      if (repTestFail) {
        signals.push({
          kind: 'redundant_testing',
          subkind: 'repeated_test_failure',
          severity: 'high',
          summary: `同一类测试连续失败 ${repTestFail.count} 次且报错高度雷同（相似度 ${(repTestFail.similarity * 100).toFixed(0)}%）`,
          evidence: repTestFail,
        });
      }
    }

    const rank = { high: 3, medium: 2, low: 1 };
    signals.sort((a, b) => (rank[b.severity] || 0) - (rank[a.severity] || 0));
    this._activeSignals = signals;

    const maxNudges = Math.max(1, Number(this.config.maxNudges) || 2);
    const cooldownMs = Math.max(0, Number.isFinite(Number(this.config.cooldownMs)) ? Number(this.config.cooldownMs) : 60_000);
    const cooldownMinSteps = Math.max(1, Number(this.config.cooldownMinSteps) || 3);

    if (signals.length === 0) {
      return {
        triggered: false,
        action: 'ALLOW',
        nudge: false,
        breakTurn: false,
        stopped: this.stopped,
        signals: [],
        primary: null,
        nudgeCount: this._nudgeCount,
        maxNudges,
        classification: cls,
        outcome,
      };
    }

    const primary = signals[0];
    this._lastBehaviorSignal = { ...primary, at: now, step: this._behaviorStep };

    // 5. 渐进式冷却轻推 -> 满 maxNudges (2) 次后硬刹车 breakTurn
    if (this._nudgeCount > 0) {
      const elapsedMs = Math.max(0, now - this._lastNudgeAt);
      const stepDelta = Math.max(0, this._behaviorStep - this._lastNudgeStep);
      const cooledDown = elapsedMs >= cooldownMs || stepDelta >= cooldownMinSteps;
      if (!cooledDown) {
        return {
          triggered: true,
          action: 'COOLDOWN',
          inCooldown: true,
          nudge: false,
          breakTurn: false,
          stopped: this.stopped,
          signals,
          primary,
          nudgeCount: this._nudgeCount,
          maxNudges,
          cooldownRemainingMs: Math.max(0, cooldownMs - elapsedMs),
          cooldownRemainingSteps: Math.max(0, cooldownMinSteps - stepDelta),
          classification: cls,
          outcome,
        };
      }
    }

    if (this._nudgeCount >= maxNudges && this.config.autoBreakOnMaxNudges !== false) {
      this.stopped = true;
      this.stopReason = 'watchdog_behavior_break';
      this._behaviorBroken = true;
      const reason = `Watchdog 行为监督在 ${this._nudgeCount}/${maxNudges} 次轻推后仍未收敛（${primary.kind}${primary.subkind ? '/' + primary.subkind : ''}：${primary.summary}），已触发硬刹车`;
      const event = this._emit('watchdog.behavior_break', {
        signal: 'BEHAVIOR_BREAK',
        stopReason: this.stopReason,
        nudgeCount: this._nudgeCount,
        maxNudges,
        primary,
        signals,
        reason,
      });
      if (this._onStop) {
        try { this._onStop(event); } catch { /* ignore */ }
      }
      return {
        triggered: true,
        action: 'BREAK_TURN',
        nudge: false,
        breakTurn: true,
        stopped: true,
        stopReason: this.stopReason,
        signals,
        primary,
        nudgeCount: this._nudgeCount,
        maxNudges,
        reason,
        event,
        classification: cls,
        outcome,
      };
    }

    this._nudgeCount += 1;
    this._lastNudgeAt = now;
    this._lastNudgeStep = this._behaviorStep;
    const isFinal = this._nudgeCount >= maxNudges;
    const hint = [
      `[WATCHDOG_NUDGE ${this._nudgeCount}/${maxNudges}] 行为监督检测到异常（${primary.kind}${primary.subkind ? '/' + primary.subkind : ''}）：${primary.summary}。`,
      isFinal
        ? '这是最后一次温和纠偏提醒：请立刻停止重复尝试或空跑测试，切换根因排查思路或汇报阻塞；再次触发将硬刹车中断当前回合。'
        : '请先分析根因、修改代码或更换方案，不要继续重复相同测试/报错路径。',
    ].join(' ');
    const event = this._emit('watchdog.behavior_nudge', {
      signal: 'BEHAVIOR_NUDGE',
      nudgeCount: this._nudgeCount,
      maxNudges,
      isFinal,
      primary,
      signals,
      reason: primary.summary,
    });
    return {
      triggered: true,
      action: 'NUDGE',
      nudge: true,
      breakTurn: false,
      stopped: false,
      signals,
      primary,
      nudgeCount: this._nudgeCount,
      maxNudges,
      hint,
      event,
      classification: cls,
      outcome,
    };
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

    const activeWriteBonus = this._writeCallsInWindow > 0
      ? Math.max(0, Number(this.config.activeWriteStepBonus) || 0)
      : 0;
    const effectiveNoProgressStepLimit = this.config.noProgressStepLimit + activeWriteBonus;
    const hitTimeStop = idleMs >= this.config.noProgressStopMs;
    const hitStepStop = this.consecutiveNoProgressSteps >= effectiveNoProgressStepLimit;

    if (hitTimeStop || hitStepStop) {
      this.stopped = true;
      this.stopReason = hitTimeStop ? 'timeout' : 'loop_guard';
      const event = this._emit('watchdog.stall_stop', {
        signal: 'STALL_STOP',
        stopReason: this.stopReason,
        idleMs,
        consecutiveNoProgressSteps: this.consecutiveNoProgressSteps,
        effectiveNoProgressStepLimit,
        activeWriteStepBonus: activeWriteBonus,
        lastProgressSummary: this.lastProgressSummary,
        reason: hitTimeStop
          ? `no task progress for ${idleMs}ms (limit ${this.config.noProgressStopMs}ms)`
          : `${this.consecutiveNoProgressSteps} consecutive steps without progress (limit ${effectiveNoProgressStepLimit})`,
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
    const activeWriteBonus = this._writeCallsInWindow > 0
      ? Math.max(0, Number(this.config.activeWriteStepBonus) || 0)
      : 0;
    return {
      startedAt: this.startedAt,
      lastProgressAt: this.lastProgressAt,
      lastProgressSummary: this.lastProgressSummary,
      consecutiveNoProgressSteps: this.consecutiveNoProgressSteps,
      effectiveNoProgressStepLimit: this.config.noProgressStepLimit + activeWriteBonus,
      trackedFingerprints: this._failures.size,
      frozenCount: this._frozenCalls.size,
      transportRetryCount: this._transportRetries.length,
      windowLength: this._window.length,
      stopped: this.stopped,
      stopReason: this.stopReason,
      behaviorStep: this._behaviorStep,
      writeCallsInWindow: this._writeCallsInWindow,
      testCallsInWindow: this._testCallsInWindow,
      activeWriteStepBonus: activeWriteBonus,
      nudgeCount: this._nudgeCount,
      maxNudges: Math.max(1, Number(this.config.maxNudges) || 2),
      lastNudgeAt: this._lastNudgeAt || null,
      behaviorBroken: this._behaviorBroken,
      activeSignals: this._activeSignals.slice(),
      lastBehaviorSignal: this._lastBehaviorSignal ? { ...this._lastBehaviorSignal } : null,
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
      behaviorStep: this._behaviorStep,
      writeCallsInWindow: this._writeCallsInWindow,
      testCallsInWindow: this._testCallsInWindow,
      nudgeCount: this._nudgeCount,
      lastNudgeAt: this._lastNudgeAt,
      lastNudgeStep: Number.isFinite(this._lastNudgeStep) ? this._lastNudgeStep : null,
      behaviorBroken: this._behaviorBroken,
      lastBehaviorSignal: this._lastBehaviorSignal ? { ...this._lastBehaviorSignal } : null,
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
    if (Number.isFinite(snap.behaviorStep)) this._behaviorStep = snap.behaviorStep;
    if (Number.isFinite(snap.writeCallsInWindow)) this._writeCallsInWindow = snap.writeCallsInWindow;
    if (Number.isFinite(snap.testCallsInWindow)) this._testCallsInWindow = snap.testCallsInWindow;
    if (Number.isFinite(snap.nudgeCount)) this._nudgeCount = snap.nudgeCount;
    if (Number.isFinite(snap.lastNudgeAt)) this._lastNudgeAt = snap.lastNudgeAt;
    if (Number.isFinite(snap.lastNudgeStep)) this._lastNudgeStep = snap.lastNudgeStep;
    if (typeof snap.behaviorBroken === 'boolean') this._behaviorBroken = snap.behaviorBroken;
    if (snap.lastBehaviorSignal && typeof snap.lastBehaviorSignal === 'object') {
      this._lastBehaviorSignal = { ...snap.lastBehaviorSignal };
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
