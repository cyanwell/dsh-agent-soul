// src/harness/task-run.mjs
// Durable TaskRun engineering state machine (DS4 W6-A):
//   queued -> running -> paused / blocked -> recovering -> completed / failed / cancelled
// Also supports extended engineering phases (planning / verifying / reviewing / fixing),
// optimistic revision locking, pause/resume/cancel, cascade cancellation, parent-child
// budget inheritance & rollup, and async event stream subscription.

import crypto from 'node:crypto';
import { createCheckpoint, reconcileOnColdStart } from './checkpoint.mjs';
import { DEFAULT_POLICY, intersectPermissions, normalizePolicy } from './tool-policy.mjs';

export const RUN_STATUS = Object.freeze({
  QUEUED: 'queued',
  PLANNING: 'planning',
  RUNNING: 'running',
  VERIFYING: 'verifying',
  REVIEWING: 'reviewing',
  FIXING: 'fixing',
  PAUSED: 'paused',
  BLOCKED: 'blocked',
  RECOVERING: 'recovering',
  COMPLETED: 'completed',
  FAILED: 'failed',
  CANCELLED: 'cancelled',
});

export const TERMINAL_RUN_STATUSES = Object.freeze(
  new Set([RUN_STATUS.COMPLETED, RUN_STATUS.FAILED, RUN_STATUS.CANCELLED]),
);

export const STOP_REASONS = Object.freeze({
  COMPLETED: 'completed',
  STEP_LIMIT: 'step_limit',
  HUANQI_BREAK: 'huanqi_break',
  LOOP_GUARD: 'loop_guard',
  TIMEOUT: 'timeout',
  BUDGET_EXHAUSTED: 'budget_exhausted',
  USER_PAUSED: 'user_paused',
  USER_CANCELLED: 'user_cancelled',
  PARENT_CANCELLED: 'parent_cancelled',
  UNVERIFIED_SIDE_EFFECT: 'unverified_side_effect',
  WATCHDOG_PIVOT_EXHAUSTED: 'watchdog_pivot_exhausted',
  ERROR: 'error',
});

export const ALLOWED_TRANSITIONS = Object.freeze({
  [RUN_STATUS.QUEUED]: new Set([
    RUN_STATUS.PLANNING,
    RUN_STATUS.RUNNING,
    RUN_STATUS.PAUSED,
    RUN_STATUS.BLOCKED,
    RUN_STATUS.CANCELLED,
    RUN_STATUS.FAILED,
  ]),
  [RUN_STATUS.PLANNING]: new Set([
    RUN_STATUS.RUNNING,
    RUN_STATUS.PAUSED,
    RUN_STATUS.BLOCKED,
    RUN_STATUS.CANCELLED,
    RUN_STATUS.FAILED,
  ]),
  [RUN_STATUS.RUNNING]: new Set([
    RUN_STATUS.VERIFYING,
    RUN_STATUS.REVIEWING,
    RUN_STATUS.FIXING,
    RUN_STATUS.PAUSED,
    RUN_STATUS.BLOCKED,
    RUN_STATUS.RECOVERING,
    RUN_STATUS.COMPLETED,
    RUN_STATUS.FAILED,
    RUN_STATUS.CANCELLED,
  ]),
  [RUN_STATUS.VERIFYING]: new Set([
    RUN_STATUS.REVIEWING,
    RUN_STATUS.FIXING,
    RUN_STATUS.RUNNING,
    RUN_STATUS.PAUSED,
    RUN_STATUS.BLOCKED,
    RUN_STATUS.RECOVERING,
    RUN_STATUS.COMPLETED,
    RUN_STATUS.FAILED,
    RUN_STATUS.CANCELLED,
  ]),
  [RUN_STATUS.REVIEWING]: new Set([
    RUN_STATUS.FIXING,
    RUN_STATUS.VERIFYING,
    RUN_STATUS.RUNNING,
    RUN_STATUS.PAUSED,
    RUN_STATUS.BLOCKED,
    RUN_STATUS.RECOVERING,
    RUN_STATUS.COMPLETED,
    RUN_STATUS.FAILED,
    RUN_STATUS.CANCELLED,
  ]),
  [RUN_STATUS.FIXING]: new Set([
    RUN_STATUS.RUNNING,
    RUN_STATUS.VERIFYING,
    RUN_STATUS.PAUSED,
    RUN_STATUS.BLOCKED,
    RUN_STATUS.RECOVERING,
    RUN_STATUS.FAILED,
    RUN_STATUS.CANCELLED,
  ]),
  [RUN_STATUS.PAUSED]: new Set([
    RUN_STATUS.RECOVERING,
    RUN_STATUS.RUNNING,
    RUN_STATUS.CANCELLED,
    RUN_STATUS.FAILED,
  ]),
  [RUN_STATUS.BLOCKED]: new Set([
    RUN_STATUS.RECOVERING,
    RUN_STATUS.RUNNING,
    RUN_STATUS.PAUSED,
    RUN_STATUS.CANCELLED,
    RUN_STATUS.FAILED,
  ]),
  [RUN_STATUS.RECOVERING]: new Set([
    RUN_STATUS.RUNNING,
    RUN_STATUS.PAUSED,
    RUN_STATUS.BLOCKED,
    RUN_STATUS.FAILED,
    RUN_STATUS.CANCELLED,
  ]),
  [RUN_STATUS.COMPLETED]: new Set(),
  [RUN_STATUS.FAILED]: new Set(),
  [RUN_STATUS.CANCELLED]: new Set(),
});

const BUDGET_DIMENSIONS = Object.freeze([
  { budgetKey: 'maxSteps', usageKey: 'steps' },
  { budgetKey: 'maxToolCalls', usageKey: 'toolCalls' },
  { budgetKey: 'maxTokens', usageKey: 'tokens' },
  { budgetKey: 'maxDurationMs', usageKey: 'durationMs' },
  { budgetKey: 'maxCostUsd', usageKey: 'costUsd' },
]);

/**
 * DS4 invariant: ONLY runs in `completed` status may be counted as successful.
 * `step_limit`, `huanqi_break`, `loop_guard`, `timeout`, etc. are NEVER successful.
 */
export function isSuccessfulRun(run) {
  if (!run) return false;
  return run.status === RUN_STATUS.COMPLETED
    && (run.stopReason === null || run.stopReason === undefined || run.stopReason === STOP_REASONS.COMPLETED);
}

export function canTransitionStatus(fromStatus, toStatus) {
  const allowed = ALLOWED_TRANSITIONS[fromStatus];
  return Boolean(allowed && allowed.has(toStatus));
}

export function normalizeBudget(raw = null) {
  if (!raw || typeof raw !== 'object') return null;
  const out = {};
  for (const { budgetKey } of BUDGET_DIMENSIONS) {
    if (Number.isFinite(raw[budgetKey]) && raw[budgetKey] >= 0) {
      out[budgetKey] = raw[budgetKey];
    }
  }
  return Object.keys(out).length > 0 ? out : null;
}

export function computeRemainingBudget(budget, usage = {}) {
  if (!budget) return null;
  const rem = {};
  for (const { budgetKey, usageKey } of BUDGET_DIMENSIONS) {
    if (Number.isFinite(budget[budgetKey])) {
      const used = Number.isFinite(usage[usageKey]) ? usage[usageKey] : 0;
      rem[budgetKey] = Math.max(0, budget[budgetKey] - used);
    }
  }
  return rem;
}

/**
 * Parent-child monotonic budget inheritance:
 * A child run's budget can NEVER exceed the parent's current remaining budget.
 */
export function inheritChildBudget(parentBudget, parentUsage, childRequestedBudget) {
  const parentRem = computeRemainingBudget(parentBudget, parentUsage);
  const requested = normalizeBudget(childRequestedBudget);
  if (!parentRem && !requested) return null;
  if (!parentRem) return requested;
  if (!requested) return { ...parentRem };

  const effective = {};
  for (const { budgetKey } of BUDGET_DIMENSIONS) {
    const hasParent = Number.isFinite(parentRem[budgetKey]);
    const hasChild = Number.isFinite(requested[budgetKey]);
    if (hasParent && hasChild) {
      effective[budgetKey] = Math.min(parentRem[budgetKey], requested[budgetKey]);
    } else if (hasParent) {
      effective[budgetKey] = parentRem[budgetKey];
    } else if (hasChild) {
      effective[budgetKey] = requested[budgetKey];
    }
  }
  return Object.keys(effective).length > 0 ? effective : null;
}

export class TaskRunManager {
  constructor(options = {}) {
    if (!options.store) {
      throw new Error('TaskRunManager requires a RunStore instance');
    }
    this.store = options.store;
    this.checkpointEverySteps = Number.isFinite(options.checkpointEverySteps)
      ? Math.max(1, Math.floor(options.checkpointEverySteps))
      : 5;
    this.keepCheckpoints = Number.isFinite(options.keepCheckpoints)
      ? Math.max(1, Math.floor(options.keepCheckpoints))
      : 3;

    // Active AbortControllers for live in-process runs: runId -> AbortController
    this._controllers = new Map();
    // Live event subscribers: runId -> Set<(event) => void>
    this._subscribers = new Map();
    // Completed-step counters since last checkpoint: runId -> number
    this._stepsSinceCheckpoint = new Map();
  }

  _ensureController(runId) {
    let ctrl = this._controllers.get(runId);
    if (!ctrl || ctrl.signal.aborted) {
      ctrl = new AbortController();
      this._controllers.set(runId, ctrl);
    }
    return ctrl;
  }

  getSignal(runId) {
    return this._ensureController(runId).signal;
  }

  _notifySubscribers(runId, event) {
    if (!event) return;
    const set = this._subscribers.get(runId);
    if (!set || set.size === 0) return;
    for (const listener of set) {
      try { listener(event); } catch { /* ignore listener failure */ }
    }
  }

  _emitStoreEvent(runId, eventType, payload) {
    const ev = this.store.appendEvent(runId, eventType, payload);
    this._notifySubscribers(runId, ev);
    return ev;
  }

  /**
   * Create (and optionally immediately start) a durable TaskRun.
   * Automatically enforces parent-child budget & permission attenuation when parentRunId is set.
   */
  startRun(spec = {}) {
    const runId = spec.runId || `run_${crypto.randomBytes(8).toString('hex')}`;
    let effectiveBudget = normalizeBudget(spec.budget);
    let effectivePolicy = spec.policy ? normalizePolicy(spec.policy) : normalizePolicy(DEFAULT_POLICY);

    if (spec.parentRunId) {
      const parent = this.store.getRun(spec.parentRunId);
      if (!parent) {
        const err = new Error(`parent run not found: ${spec.parentRunId}`);
        err.code = 'PARENT_RUN_NOT_FOUND';
        throw err;
      }
      if (TERMINAL_RUN_STATUSES.has(parent.status)) {
        const err = new Error(`cannot spawn child under terminal parent run "${spec.parentRunId}" (${parent.status})`);
        err.code = 'PARENT_RUN_TERMINAL';
        throw err;
      }
      effectiveBudget = inheritChildBudget(parent.budget, parent.usage, spec.budget);
      const parentPolicy = parent.policy || DEFAULT_POLICY;
      effectivePolicy = intersectPermissions(parentPolicy, spec.policy || parentPolicy);
    }

    const created = this.store.createRun({
      runId,
      parentRunId: spec.parentRunId || null,
      sessionId: spec.sessionId || `session_${runId}`,
      status: RUN_STATUS.QUEUED,
      goal: spec.goal || '',
      budget: effectiveBudget,
      policy: effectivePolicy,
      config: spec.config || {},
      workspaceId: spec.workspaceId || `ws_${runId}`,
      leaseEpoch: 1,
      presetRevision: spec.presetRevision || 'v4.0',
      metadata: spec.metadata || {},
      steps: spec.steps || [],
    });

    this._ensureController(runId);
    this._stepsSinceCheckpoint.set(runId, 0);

    if (spec.parentRunId) {
      this._emitStoreEvent(spec.parentRunId, 'run.child_spawned', {
        childRunId: runId,
        budget: effectiveBudget,
      });
    }

    if (spec.autoStart === false) {
      return this.getRunSnapshot(runId);
    }

    return this.transition(runId, RUN_STATUS.RUNNING, {
      reason: 'auto_start',
      eventType: 'run.started',
    });
  }

  getRunSnapshot(runId) {
    const run = this.store.getRun(runId);
    if (!run) return null;
    return {
      ...run,
      success: isSuccessfulRun(run),
      remainingBudget: computeRemainingBudget(run.budget, run.usage),
      steps: this.store.getSteps(runId),
      latestEventSeq: this.store.getLatestEventSeq(runId),
      children: this.store.listChildRuns(runId).map((c) => ({
        runId: c.runId,
        status: c.status,
        stopReason: c.stopReason,
      })),
    };
  }

  /**
   * Build a unified RunContext (DS4 W6-A) bound to this run's live AbortSignal and leaseEpoch.
   */
  createRunContext(runId, overrides = {}) {
    const run = this.store.getRun(runId);
    if (!run) {
      const err = new Error(`run not found: ${runId}`);
      err.code = 'RUN_NOT_FOUND';
      throw err;
    }
    return {
      runId: run.runId,
      sessionId: overrides.sessionId || run.sessionId,
      turnId: overrides.turnId || `turn_${crypto.randomBytes(6).toString('hex')}`,
      stepId: overrides.stepId || 'step-0',
      waveId: overrides.waveId,
      agentId: overrides.agentId || 'lead',
      workspaceId: overrides.workspaceId || run.workspaceId,
      leaseEpoch: run.leaseEpoch,
      execKey: String(overrides.execKey || ''),
      domain: String(overrides.domain || 'unknown'),
      budgets: run.budget || {},
      presetRevision: run.presetRevision,
      policy: run.policy || DEFAULT_POLICY,
      signal: this.getSignal(runId),
    };
  }

  transition(runId, nextStatus, options = {}) {
    const current = this.store.getRun(runId);
    if (!current) {
      const err = new Error(`run not found: ${runId}`);
      err.code = 'RUN_NOT_FOUND';
      throw err;
    }
    if (!canTransitionStatus(current.status, nextStatus)) {
      const err = new Error(`invalid task-run transition: ${current.status} -> ${nextStatus}`);
      err.code = 'INVALID_TRANSITION';
      err.fromStatus = current.status;
      err.toStatus = nextStatus;
      throw err;
    }

    const patch = {
      status: nextStatus,
      ...(options.stopReason !== undefined ? { stopReason: options.stopReason } : {}),
      ...(options.leaseEpoch !== undefined ? { leaseEpoch: options.leaseEpoch } : {}),
      ...(options.metadata ? { metadata: options.metadata } : {}),
    };

    const { run, event } = this.store.updateRun(runId, patch, {
      expectedRevision: options.expectedRevision,
      eventType: options.eventType || `run.${nextStatus}`,
      eventPayload: {
        reason: options.reason || null,
        ...(options.eventPayload || {}),
      },
    });
    this._notifySubscribers(runId, event);
    return this.getRunSnapshot(run.runId);
  }

  /**
   * Consume budget on a run and roll up usage across the entire parent chain.
   */
  consumeBudget(runId, delta = {}) {
    const applyOne = (id) => {
      const run = this.store.getRun(id);
      if (!run) return { ok: false, code: 'RUN_NOT_FOUND' };
      const nextUsage = { ...(run.usage || { steps: 0, toolCalls: 0, tokens: 0, durationMs: 0, costUsd: 0 }) };
      for (const { usageKey } of BUDGET_DIMENSIONS) {
        if (Number.isFinite(delta[usageKey])) {
          nextUsage[usageKey] = (Number.isFinite(nextUsage[usageKey]) ? nextUsage[usageKey] : 0) + delta[usageKey];
        }
      }

      const exceeded = [];
      if (run.budget) {
        for (const { budgetKey, usageKey } of BUDGET_DIMENSIONS) {
          if (Number.isFinite(run.budget[budgetKey]) && nextUsage[usageKey] > run.budget[budgetKey]) {
            exceeded.push({
              dimension: budgetKey,
              limit: run.budget[budgetKey],
              used: nextUsage[usageKey],
            });
          }
        }
      }

      this.store.updateRun(id, { usage: nextUsage }, {
        eventType: 'run.budget_updated',
        eventPayload: { delta, usage: nextUsage, exceeded },
      });

      return {
        ok: exceeded.length === 0,
        runId: id,
        parentRunId: run.parentRunId,
        usage: nextUsage,
        remaining: computeRemainingBudget(run.budget, nextUsage),
        exceeded,
      };
    };

    const chain = [];
    let currentId = runId;
    let firstViolation = null;
    while (currentId) {
      const res = applyOne(currentId);
      chain.push(res);
      if (!res.ok && !firstViolation) {
        firstViolation = res;
      }
      currentId = res.parentRunId || null;
    }

    return {
      ok: firstViolation === null,
      stopReason: firstViolation ? STOP_REASONS.BUDGET_EXHAUSTED : null,
      violation: firstViolation,
      chain,
    };
  }

  addSteps(runId, steps) {
    return this.store.upsertSteps(runId, steps);
  }

  startStep(runId, stepId, agentId = null) {
    return this.store.updateStep(runId, stepId, {
      status: 'in_progress',
      agentId,
      startedAt: Date.now(),
    });
  }

  completeStep(runId, stepId, options = {}) {
    const existing = this.store.getSteps(runId).find((s) => s.stepId === stepId);
    const now = Date.now();
    const durationMs = existing && existing.startedAt ? Math.max(0, now - existing.startedAt) : 0;
    const updated = this.store.updateStep(runId, stepId, {
      status: 'done',
      finishedAt: now,
      durationMs,
      evidence: options.evidence ?? null,
    });

    const count = (this._stepsSinceCheckpoint.get(runId) || 0) + 1;
    let checkpoint = null;
    if (count >= this.checkpointEverySteps) {
      this._stepsSinceCheckpoint.set(runId, 0);
      checkpoint = createCheckpoint(this.store, runId, {
        reason: `periodic_${this.checkpointEverySteps}_steps`,
        keepCount: this.keepCheckpoints,
        watchdogSnapshot: options.watchdogSnapshot || null,
      });
    } else {
      this._stepsSinceCheckpoint.set(runId, count);
    }

    return { step: updated, checkpoint };
  }

  failStep(runId, stepId, error) {
    const existing = this.store.getSteps(runId).find((s) => s.stepId === stepId);
    const now = Date.now();
    const durationMs = existing && existing.startedAt ? Math.max(0, now - existing.startedAt) : 0;
    return this.store.updateStep(runId, stepId, {
      status: 'failed',
      finishedAt: now,
      durationMs,
      error: typeof error === 'string' ? { message: error } : error,
    });
  }

  pauseRun(runId, reason = 'user_paused', options = {}) {
    const ctrl = this._controllers.get(runId);
    if (ctrl && !ctrl.signal.aborted) {
      ctrl.abort(`paused:${reason}`);
    }
    const snap = this.transition(runId, RUN_STATUS.PAUSED, {
      expectedRevision: options.expectedRevision,
      stopReason: STOP_REASONS.USER_PAUSED,
      reason,
    });
    const cp = createCheckpoint(this.store, runId, {
      reason: `pause:${reason}`,
      keepCount: this.keepCheckpoints,
      watchdogSnapshot: options.watchdogSnapshot || null,
      snapshotPath: options.snapshotPath || null,
    });
    return { ...snap, checkpoint: cp.checkpoint };
  }

  blockRun(runId, reason, options = {}) {
    const ctrl = this._controllers.get(runId);
    if (ctrl && !ctrl.signal.aborted) {
      ctrl.abort(`blocked:${reason}`);
    }
    const snap = this.transition(runId, RUN_STATUS.BLOCKED, {
      expectedRevision: options.expectedRevision,
      stopReason: options.stopReason || STOP_REASONS.UNVERIFIED_SIDE_EFFECT,
      reason,
      metadata: options.details ? { blockDetails: options.details } : undefined,
    });
    const cp = createCheckpoint(this.store, runId, {
      reason: `blocked:${reason}`,
      keepCount: this.keepCheckpoints,
      watchdogSnapshot: options.watchdogSnapshot || null,
    });
    return { ...snap, checkpoint: cp.checkpoint };
  }

  /**
   * Resume a paused, blocked, recovering, or crashed-running TaskRun via
   * optimistic revision check -> recovering -> cold-start reconciliation -> running (or blocked).
   */
  async resumeRun(runId, expectedRevision = undefined, options = {}) {
    const current = this.store.getRun(runId);
    if (!current) {
      const err = new Error(`run not found: ${runId}`);
      err.code = 'RUN_NOT_FOUND';
      throw err;
    }
    if (TERMINAL_RUN_STATUSES.has(current.status)) {
      const err = new Error(`cannot resume terminal run "${runId}" (${current.status})`);
      err.code = 'RUN_TERMINAL';
      throw err;
    }
    if (expectedRevision !== undefined && expectedRevision !== null && current.revision !== expectedRevision) {
      const err = new Error(
        `revision conflict on resumeRun("${runId}"): expected ${expectedRevision}, actual ${current.revision}`,
      );
      err.code = 'REVISION_CONFLICT';
      throw err;
    }

    // Move into recovering first (if not already recovering).
    if (current.status !== RUN_STATUS.RECOVERING) {
      this.transition(runId, RUN_STATUS.RECOVERING, {
        expectedRevision: current.revision,
        reason: options.reason || 'resume_requested',
      });
    }

    const reconciliation = await reconcileOnColdStart(this.store, runId, {
      journalPath: options.journalPath,
      hashFile: options.hashFile,
      queryExternalStatus: options.queryExternalStatus,
      verifyGitCommit: options.verifyGitCommit,
      watchdog: options.watchdog,
      onProject: options.onProject,
    });

    const afterRec = this.store.getRun(runId);
    if (!reconciliation.ok && options.forceUnblock !== true) {
      const blockedSnap = this.transition(runId, RUN_STATUS.BLOCKED, {
        expectedRevision: afterRec.revision,
        stopReason: STOP_REASONS.UNVERIFIED_SIDE_EFFECT,
        reason: reconciliation.blockedReasons.join('; '),
        metadata: { blockedReasons: reconciliation.blockedReasons },
      });
      return { ...blockedSnap, reconciliation };
    }

    const nextLeaseEpoch = (afterRec.leaseEpoch || 1) + 1;
    this._controllers.set(runId, new AbortController());

    const runningSnap = this.transition(runId, RUN_STATUS.RUNNING, {
      expectedRevision: afterRec.revision,
      stopReason: null,
      leaseEpoch: nextLeaseEpoch,
      reason: 'reconciled_and_resumed',
      eventType: 'run.resumed',
      eventPayload: { leaseEpoch: nextLeaseEpoch, checkpointUsed: reconciliation.checkpointUsed },
    });
    return { ...runningSnap, reconciliation };
  }

  /**
   * Abort / cancel a run, triggering its AbortSignal and optionally cascading
   * recursively to all non-terminal descendant runs.
   */
  abortRun(runId, reason = 'user_cancelled', options = {}) {
    const cascade = options.cascade !== false;
    const stopReason = options.stopReason || STOP_REASONS.USER_CANCELLED;
    const cancelledDescendants = [];

    const cancelOne = (id, stopRsn, rsn) => {
      const target = this.store.getRun(id);
      if (!target || TERMINAL_RUN_STATUSES.has(target.status)) return null;

      const ctrl = this._controllers.get(id);
      if (ctrl && !ctrl.signal.aborted) {
        ctrl.abort(`cancelled:${rsn}`);
      }

      const snap = this.transition(id, RUN_STATUS.CANCELLED, {
        stopReason: stopRsn,
        reason: rsn,
      });
      this._controllers.delete(id);

      if (cascade) {
        const children = this.store.listChildRuns(id);
        for (const child of children) {
          if (!TERMINAL_RUN_STATUSES.has(child.status)) {
            const childSnap = cancelOne(child.runId, STOP_REASONS.PARENT_CANCELLED, `parent ${id} cancelled: ${rsn}`);
            if (childSnap) cancelledDescendants.push(child.runId);
          }
        }
      }
      return snap;
    };

    const target = this.store.getRun(runId);
    if (!target) {
      const err = new Error(`run not found: ${runId}`);
      err.code = 'RUN_NOT_FOUND';
      throw err;
    }

    if (TERMINAL_RUN_STATUSES.has(target.status)) {
      return { ...this.getRunSnapshot(runId), cancelledDescendants };
    }

    const snap = cancelOne(runId, stopReason, reason);
    return { ...snap, cancelledDescendants };
  }

  cancelRun(runId, reason = 'user_cancelled', options = {}) {
    return this.abortRun(runId, reason, options);
  }

  completeRun(runId, summary = null, options = {}) {
    const snap = this.transition(runId, RUN_STATUS.COMPLETED, {
      expectedRevision: options.expectedRevision,
      stopReason: STOP_REASONS.COMPLETED,
      reason: 'completed',
      metadata: summary ? { summary } : undefined,
    });
    const cp = createCheckpoint(this.store, runId, {
      reason: 'completed',
      keepCount: this.keepCheckpoints,
      summary,
      watchdogSnapshot: options.watchdogSnapshot || null,
    });
    this._controllers.delete(runId);
    return { ...snap, checkpoint: cp.checkpoint };
  }

  failRun(runId, stopReason = STOP_REASONS.ERROR, error = null, options = {}) {
    const ctrl = this._controllers.get(runId);
    if (ctrl && !ctrl.signal.aborted) {
      ctrl.abort(`failed:${stopReason}`);
    }
    const errText = error instanceof Error ? error.message : (error ? String(error) : stopReason);
    const snap = this.transition(runId, RUN_STATUS.FAILED, {
      expectedRevision: options.expectedRevision,
      stopReason,
      reason: errText,
      metadata: { error: errText },
    });
    const cp = createCheckpoint(this.store, runId, {
      reason: `failed:${stopReason}`,
      keepCount: this.keepCheckpoints,
      watchdogSnapshot: options.watchdogSnapshot || null,
    });
    this._controllers.delete(runId);
    return { ...snap, checkpoint: cp.checkpoint };
  }

  /**
   * AsyncIterable event stream: replays persisted events with seq > afterSeq,
   * then streams live events until the run reaches a terminal status or signal aborts.
   */
  async *subscribeRun(runId, afterSeq = 0, options = {}) {
    const signal = options.signal || null;
    let lastSeq = Math.max(0, Number(afterSeq) || 0);

    // 1. Replay historical events
    const history = this.store.getEvents(runId, lastSeq);
    for (const ev of history) {
      if (signal && signal.aborted) return;
      lastSeq = Math.max(lastSeq, ev.seq);
      yield ev;
    }

    const current = this.store.getRun(runId);
    if (!current || TERMINAL_RUN_STATUSES.has(current.status)) {
      return;
    }

    // 2. Stream live events
    const queue = [];
    let wakeup = null;
    let done = false;

    const push = (ev) => {
      if (ev.seq <= lastSeq) return;
      lastSeq = ev.seq;
      queue.push(ev);
      const runNow = this.store.getRun(runId);
      if (runNow && TERMINAL_RUN_STATUSES.has(runNow.status)) {
        done = true;
      }
      if (wakeup) {
        const fn = wakeup;
        wakeup = null;
        fn();
      }
    };

    if (!this._subscribers.has(runId)) {
      this._subscribers.set(runId, new Set());
    }
    this._subscribers.get(runId).add(push);

    const onAbort = () => {
      done = true;
      if (wakeup) {
        const fn = wakeup;
        wakeup = null;
        fn();
      }
    };
    if (signal) signal.addEventListener('abort', onAbort, { once: true });

    try {
      while (true) {
        while (queue.length > 0) {
          yield queue.shift();
        }
        if (done || (signal && signal.aborted)) break;
        await new Promise((resolve) => {
          wakeup = resolve;
        });
      }
    } finally {
      const set = this._subscribers.get(runId);
      if (set) {
        set.delete(push);
        if (set.size === 0) this._subscribers.delete(runId);
      }
      if (signal) signal.removeEventListener('abort', onAbort);
    }
  }
}

export function createTaskRunManager(options = {}) {
  return new TaskRunManager(options);
}
