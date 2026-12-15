// src/harness/checkpoint.mjs
// Checkpoint generation, SHA-256 integrity verification, truncated/corrupt tail
// journal repair, cold-start reconciliation, and idempotent replay (DS4 W6-B).

import crypto from 'node:crypto';
import fs from 'node:fs';
import { atomicWriteJsonSync, TERMINAL_TOOL_PHASES } from './run-store.mjs';
import { TOOL_EFFECTS } from './tool-policy.mjs';

export const CHECKPOINT_SCHEMA_VERSION = 1;
export const DEFAULT_KEEP_CHECKPOINTS = 3;

const SENSITIVE_KEY_PATTERN = /^(?:reasoning|reasoning_content|thinking|api_?key|access_?token|auth_?token|secret|secret_?key|password|passwd|authorization|cookie|private_?key|client_?secret)$/i;

/**
 * Deterministic key-sorted JSON stringify so identical states always produce
 * identical SHA-256 digests.
 */
export function canonicalStringify(value) {
  if (value === null || value === undefined) return 'null';
  const t = typeof value;
  if (t === 'number' || t === 'boolean' || t === 'string') return JSON.stringify(value);
  if (Array.isArray(value)) {
    return '[' + value.map((item) => canonicalStringify(item)).join(',') + ']';
  }
  if (t === 'object') {
    const keys = Object.keys(value).filter((k) => value[k] !== undefined).sort();
    return '{' + keys.map((k) => JSON.stringify(k) + ':' + canonicalStringify(value[k])).join(',') + '}';
  }
  return JSON.stringify(String(value));
}

export function computeChecksum(payload) {
  const serialized = typeof payload === 'string' ? payload : canonicalStringify(payload);
  return crypto.createHash('sha256').update(serialized, 'utf8').digest('hex');
}

/**
 * Strip model internal reasoning and plaintext credentials before persisting a
 * checkpoint (DS4 W6-B requirement).
 */
export function sanitizeCheckpointState(value) {
  if (value === null || value === undefined) return value;
  if (Array.isArray(value)) return value.map((item) => sanitizeCheckpointState(item));
  if (typeof value !== 'object') return value;
  const out = {};
  for (const key of Object.keys(value)) {
    if (SENSITIVE_KEY_PATTERN.test(key)) continue;
    out[key] = sanitizeCheckpointState(value[key]);
  }
  return out;
}

/**
 * Verify a stored checkpoint's SHA-256 integrity.
 */
export function verifyCheckpoint(checkpoint) {
  if (!checkpoint || typeof checkpoint.stateJson !== 'string' || typeof checkpoint.checksum !== 'string') {
    return { valid: false, reason: 'missing_fields', expected: null, actual: null };
  }
  let parsed;
  try {
    parsed = JSON.parse(checkpoint.stateJson);
  } catch {
    return { valid: false, reason: 'corrupt_json', expected: checkpoint.checksum, actual: null };
  }
  const actual = computeChecksum(parsed);
  if (actual !== checkpoint.checksum) {
    return {
      valid: false,
      reason: 'checksum_mismatch',
      expected: checkpoint.checksum,
      actual,
    };
  }
  return { valid: true, reason: 'ok', expected: checkpoint.checksum, actual };
}

/**
 * Create a structured, sanitized, SHA-256-verified checkpoint for a run and
 * retain the latest `keepCount` (default 3) valid checkpoints.
 */
export function createCheckpoint(store, runId, options = {}) {
  const run = store.getRun(runId);
  if (!run) {
    const err = new Error(`cannot create checkpoint: run "${runId}" not found`);
    err.code = 'RUN_NOT_FOUND';
    throw err;
  }

  const steps = store.getSteps(runId);
  const executions = store.listToolExecutions(runId);
  const errorCounters = store.getErrorCounters(runId);
  const eventSeq = store.getLatestEventSeq(runId);

  const compactExecutions = executions.map((ex) => ({
    execKey: ex.execKey,
    toolName: ex.toolName,
    effect: ex.effect,
    phase: ex.phase,
    ok: ex.ok,
    stepId: ex.stepId,
    callId: ex.callId,
    attempt: ex.attempt,
    preHash: ex.preHash,
    expectedPostHash: ex.expectedPostHash,
    actualPostHash: ex.actualPostHash,
    projectedSeq: ex.projectedSeq,
    contentHash: ex.result?.contentHash || null,
  }));

  const rawState = {
    schemaVersion: CHECKPOINT_SCHEMA_VERSION,
    run: {
      runId: run.runId,
      parentRunId: run.parentRunId,
      sessionId: run.sessionId,
      status: run.status,
      revision: run.revision,
      goal: run.goal,
      stopReason: run.stopReason,
      budget: run.budget,
      usage: run.usage,
      policy: run.policy,
      workspaceId: run.workspaceId,
      leaseEpoch: run.leaseEpoch,
      presetRevision: run.presetRevision,
      metadata: run.metadata,
    },
    eventSeq,
    steps,
    executions: compactExecutions,
    errorCounters,
    watchdog: options.watchdogSnapshot || null,
    summary: options.summary || null,
    evidencePointers: Array.isArray(options.evidencePointers) ? options.evidencePointers : [],
  };

  const sanitized = sanitizeCheckpointState(rawState);
  const stateJson = canonicalStringify(sanitized);
  const checksum = computeChecksum(sanitized);

  const saved = store.saveCheckpoint({
    runId,
    version: CHECKPOINT_SCHEMA_VERSION,
    eventSeq,
    reason: options.reason || 'periodic',
    stateJson,
    checksum,
  });

  const keepCount = Number.isFinite(options.keepCount)
    ? Math.max(1, Math.floor(options.keepCount))
    : DEFAULT_KEEP_CHECKPOINTS;
  const pruneResult = store.pruneCheckpoints(runId, keepCount);

  if (options.snapshotPath) {
    atomicWriteJsonSync(options.snapshotPath, {
      checkpointId: saved.checkpointId,
      runId,
      eventSeq,
      checksum,
      state: sanitized,
    });
  }

  return {
    checkpoint: saved,
    checksum,
    pruned: pruneResult.pruned,
  };
}

/**
 * Load the newest valid checkpoint; automatically mark and skip corrupt
 * snapshots to roll back to the previous intact checkpoint.
 */
export function loadLatestValidCheckpoint(store, runId) {
  const candidates = store.listCheckpoints(runId, { validOnly: false });
  const invalidCheckpointIds = [];

  for (const cp of candidates) {
    if (!cp.valid) {
      invalidCheckpointIds.push(cp.checkpointId);
      continue;
    }
    const check = verifyCheckpoint(cp);
    if (check.valid) {
      return {
        checkpoint: cp,
        rolledBackCount: invalidCheckpointIds.length,
        invalidCheckpointIds,
      };
    }
    store.markCheckpointInvalid(cp.checkpointId, check.reason);
    invalidCheckpointIds.push(cp.checkpointId);
  }

  return {
    checkpoint: null,
    rolledBackCount: invalidCheckpointIds.length,
    invalidCheckpointIds,
  };
}

/**
 * Inspect an append-only JSONL journal file and repair a partial/corrupt tail
 * frame caused by a mid-write crash by truncating strictly to the last valid
 * frame boundary. Corrupt middle frames are reported loudly rather than silently dropped.
 */
export function repairTruncatedJournal(filePath) {
  if (!filePath || !fs.existsSync(filePath)) {
    return {
      exists: false,
      repaired: false,
      validLines: 0,
      truncatedBytes: 0,
      droppedTail: null,
      corruptMiddleLines: [],
      records: [],
    };
  }

  const rawBuf = fs.readFileSync(filePath);
  const totalBytes = rawBuf.length;
  if (totalBytes === 0) {
    return {
      exists: true,
      repaired: false,
      validLines: 0,
      truncatedBytes: 0,
      droppedTail: null,
      corruptMiddleLines: [],
      records: [],
    };
  }

  const records = [];
  const corruptMiddleLines = [];
  let offset = 0;
  let lastValidEndOffset = 0;
  let lineNumber = 0;
  let droppedTail = null;

  while (offset < totalBytes) {
    const nlIdx = rawBuf.indexOf(0x0a, offset); // '\n'
    const isLastSegment = nlIdx === -1;
    const endOffset = isLastSegment ? totalBytes : nlIdx + 1;
    const lineBuf = rawBuf.subarray(offset, isLastSegment ? totalBytes : nlIdx);
    const lineStr = lineBuf.toString('utf8').replace(/\r$/, '');
    lineNumber += 1;

    // Blank trailing newline is benign.
    if (lineStr.trim().length === 0 && !isLastSegment) {
      lastValidEndOffset = endOffset;
      offset = endOffset;
      continue;
    }

    let parsed = null;
    let frameValid = false;
    let parseErr = null;
    try {
      parsed = JSON.parse(lineStr);
      if (parsed && typeof parsed === 'object') {
        if (typeof parsed._checksum === 'string') {
          const body = { ...parsed };
          const expected = body._checksum;
          delete body._checksum;
          const actual = crypto.createHash('sha256').update(JSON.stringify(body), 'utf8').digest('hex').slice(0, 16);
          frameValid = actual === expected;
          if (!frameValid) parseErr = 'tail_checksum_mismatch';
        } else {
          frameValid = true;
        }
      } else {
        parseErr = 'not_an_object';
      }
    } catch (e) {
      parseErr = e && e.message ? e.message : 'invalid_json';
    }

    // A frame without trailing newline is treated as incomplete if invalid, or valid only when complete JSON + checksum.
    if (frameValid) {
      records.push(parsed);
      lastValidEndOffset = endOffset;
      offset = endOffset;
      continue;
    }

    if (isLastSegment || endOffset === totalBytes) {
      droppedTail = { lineNumber, reason: parseErr || 'incomplete_tail', rawPreview: lineStr.slice(0, 120) };
      break;
    }

    // Corrupt frame in the middle of the log: record loudly.
    corruptMiddleLines.push({ lineNumber, offset, reason: parseErr || 'corrupt_middle_frame' });
    offset = endOffset;
  }

  let repaired = false;
  let truncatedBytes = 0;
  if (droppedTail !== null && corruptMiddleLines.length === 0) {
    truncatedBytes = totalBytes - lastValidEndOffset;
    fs.truncateSync(filePath, lastValidEndOffset);
    repaired = true;
  }

  return {
    exists: true,
    repaired,
    validLines: records.length,
    truncatedBytes,
    droppedTail,
    corruptMiddleLines,
    records,
  };
}

/**
 * Cold-start reconciliation and exact breakpoint recovery (DS4 W6-B):
 *   1. Repair any partial/corrupt tail in the append-only journal.
 *   2. Load newest SHA-256-valid checkpoint (auto-rollback if newest is corrupt).
 *   3. Replay all run_events with seq > checkpoint.eventSeq.
 *   4. Reconcile in-flight tool executions strictly by side-effect rules:
 *      - read: REPLAY_SAFE
 *      - write: check preHash / expectedPostHash (complete if written, retry if untouched, else blocked)
 *      - network/exec/destructive/unknown: query idempotent status; if unknown => outcome_unknown & blocked (NEVER blind retry)
 *   5. Restore watchdog error counters & backfill missed idempotent projections.
 */
export async function reconcileOnColdStart(store, runId, options = {}) {
  const run = store.getRun(runId);
  if (!run) {
    const err = new Error(`cannot reconcile: run "${runId}" not found`);
    err.code = 'RUN_NOT_FOUND';
    throw err;
  }

  const journalPath = options.journalPath || store.getJournalPath(runId);
  const journalRepair = journalPath ? repairTruncatedJournal(journalPath) : null;

  const { checkpoint, rolledBackCount, invalidCheckpointIds } = loadLatestValidCheckpoint(store, runId);
  const baseEventSeq = checkpoint ? checkpoint.eventSeq : 0;
  const replayedEvents = store.getEvents(runId, baseEventSeq);

  // Reconstruct state snapshot from checkpoint + replayed event stream.
  const restoredState = checkpoint && checkpoint.state
    ? JSON.parse(JSON.stringify(checkpoint.state))
    : {
      schemaVersion: CHECKPOINT_SCHEMA_VERSION,
      run,
      eventSeq: 0,
      steps: store.getSteps(runId),
      executions: [],
      errorCounters: [],
      watchdog: null,
    };

  let derivedStatus = restoredState.run?.status || run.status;
  for (const ev of replayedEvents) {
    if (ev.payload && typeof ev.payload.toStatus === 'string') {
      derivedStatus = ev.payload.toStatus;
    }
    restoredState.eventSeq = ev.seq;
  }
  restoredState.run = { ...run, status: run.status || derivedStatus };
  restoredState.steps = store.getSteps(runId);

  // Reconcile every in-flight tool execution (phase = intent or running).
  const executions = store.listToolExecutions(runId);
  const actions = [];
  const blockedReasons = [];

  const hashFile = typeof options.hashFile === 'function' ? options.hashFile : null;
  const queryExternalStatus = typeof options.queryExternalStatus === 'function' ? options.queryExternalStatus : null;
  const verifyGitCommit = typeof options.verifyGitCommit === 'function' ? options.verifyGitCommit : null;

  for (const ex of executions) {
    if (TERMINAL_TOOL_PHASES.has(ex.phase)) continue;

    if (ex.effect === TOOL_EFFECTS.READ) {
      store.resetToolExecutionForReplay?.(ex.execKey);
      actions.push({
        execKey: ex.execKey,
        toolName: ex.toolName,
        effect: ex.effect,
        phase: ex.phase,
        action: 'REPLAY_SAFE',
        reason: 'read-only tool interrupted mid-flight can be safely replayed',
      });
      continue;
    }

    if (ex.effect === TOOL_EFFECTS.WRITE) {
      if (ex.toolName && ex.toolName.startsWith('git_commit') && verifyGitCommit) {
        const gitRes = await verifyGitCommit(ex);
        if (gitRes && gitRes.committed === true) {
          store.recordToolOutcome(ex.execKey, {
            phase: 'completed',
            ok: true,
            result: { reconciled: true, commitHash: gitRes.commitHash || null },
          }, { forceReconcile: true });
          actions.push({
            execKey: ex.execKey,
            toolName: ex.toolName,
            action: 'RECONCILED_GIT_COMMIT',
            reason: 'verified git commit present in repository',
          });
          continue;
        }
      }

      const currentHash = hashFile ? await hashFile(ex) : null;
      if (ex.expectedPostHash && currentHash && currentHash === ex.expectedPostHash) {
        store.recordToolOutcome(ex.execKey, {
          phase: 'completed',
          ok: true,
          actualPostHash: currentHash,
          result: { reconciled: true, matchedPostHash: currentHash },
        }, { forceReconcile: true });
        actions.push({
          execKey: ex.execKey,
          toolName: ex.toolName,
          action: 'COMMIT_OBSERVED_SUCCESS',
          reason: 'target file already matches expected post-write hash; marked completed idempotently',
        });
      } else if (ex.preHash && currentHash && currentHash === ex.preHash) {
        const reset = store.resetToolExecutionForReplay?.(ex.execKey, { allowWrite: true });
        if (!reset?.updated) {
          const reason = `write tool "${ex.toolName}" (${ex.execKey.slice(0, 12)}) could not be scheduled for hash-verified retry`;
          blockedReasons.push(reason);
        }
        actions.push({
          execKey: ex.execKey,
          toolName: ex.toolName,
          action: reset?.updated ? 'CONDITIONAL_RETRY' : 'BLOCKED_RETRY_NOT_SCHEDULED',
          reason: 'target file still matches pre-write hash; safe to retry under condition',
        });
      } else {
        const reason = `write tool "${ex.toolName}" (${ex.execKey.slice(0, 12)}) interrupted with unverifiable file hash`;
        store.recordToolOutcome(ex.execKey, {
          phase: 'outcome_unknown',
          ok: false,
          error: { code: 'UNVERIFIED_WRITE_STATE', message: reason },
        }, { forceReconcile: true });
        blockedReasons.push(reason);
        actions.push({
          execKey: ex.execKey,
          toolName: ex.toolName,
          action: 'BLOCKED_HASH_MISMATCH',
          reason,
        });
      }
      continue;
    }

    // External / exec / destructive / unknown side-effects: query idempotent status; NEVER blind-retry.
    let remoteStatus = null;
    if (queryExternalStatus) {
      try {
        remoteStatus = await queryExternalStatus(ex);
      } catch {
        remoteStatus = null;
      }
    }

    if (remoteStatus && remoteStatus.state === 'completed') {
      store.recordToolOutcome(ex.execKey, {
        phase: 'completed',
        ok: true,
        result: { reconciled: true, remote: remoteStatus.detail || null },
      }, { forceReconcile: true });
      actions.push({
        execKey: ex.execKey,
        toolName: ex.toolName,
        action: 'RECONCILED_EXTERNAL_SUCCESS',
        reason: 'confirmed completed via idempotency query',
      });
    } else if (remoteStatus && remoteStatus.state === 'failed') {
      store.recordToolOutcome(ex.execKey, {
        phase: 'failed',
        ok: false,
        error: { code: 'EXTERNAL_FAILED', message: remoteStatus.reason || 'remote operation failed' },
      }, { forceReconcile: true });
      actions.push({
        execKey: ex.execKey,
        toolName: ex.toolName,
        action: 'RECONCILED_EXTERNAL_FAILURE',
        reason: 'confirmed failed via idempotency query',
      });
    } else {
      const reason = `external/mutating tool "${ex.toolName}" (${ex.effect}) has unknown outcome after crash — blind retry forbidden`;
      store.recordToolOutcome(ex.execKey, {
        phase: 'outcome_unknown',
        ok: false,
        error: { code: 'OUTCOME_UNKNOWN', message: reason },
      }, { forceReconcile: true });
      blockedReasons.push(reason);
      actions.push({
        execKey: ex.execKey,
        toolName: ex.toolName,
        action: 'BLOCKED_OUTCOME_UNKNOWN',
        reason,
      });
    }
  }

  // Restore watchdog error counters so frozen operations remain frozen across restarts.
  const persistedErrorCounters = store.getErrorCounters(runId);
  restoredState.errorCounters = persistedErrorCounters;
  if (options.watchdog && typeof options.watchdog.restore === 'function') {
    const watchdogSnap = {
      ...(restoredState.watchdog || {}),
      failures: persistedErrorCounters.length > 0
        ? persistedErrorCounters
        : (restoredState.watchdog?.failures || []),
    };
    options.watchdog.restore(watchdogSnap);
  }

  // Backfill missed projections idempotently (projected_seq IS NULL for terminal executions).
  let projectedBackfillCount = 0;
  if (typeof options.onProject === 'function') {
    const unprojected = store.listToolExecutions(runId, { unprojectedOnly: true })
      .filter((ex) => TERMINAL_TOOL_PHASES.has(ex.phase));
    for (const ex of unprojected) {
      const projRes = await options.onProject(ex);
      const seq = (projRes && Number.isInteger(projRes.seq)) ? projRes.seq : store.getLatestEventSeq(runId);
      const marked = store.markExecutionProjected(ex.execKey, seq);
      if (marked.updated) projectedBackfillCount += 1;
    }
  }

  if (journalRepair && journalRepair.corruptMiddleLines.length > 0) {
    blockedReasons.push(`journal contains ${journalRepair.corruptMiddleLines.length} corrupt middle frame(s)`);
  }

  const nextStatus = blockedReasons.length > 0 ? 'blocked' : 'running';

  store.appendEvent(runId, 'run.reconciled', {
    checkpointId: checkpoint ? checkpoint.checkpointId : null,
    rolledBackCount,
    replayedEventCount: replayedEvents.length,
    actionCount: actions.length,
    blockedCount: blockedReasons.length,
    projectedBackfillCount,
    nextStatus,
  });

  return {
    ok: blockedReasons.length === 0,
    runId,
    checkpointUsed: checkpoint ? checkpoint.checkpointId : null,
    rolledBackFromCorrupt: rolledBackCount > 0,
    rolledBackCount,
    invalidCheckpointIds,
    replayedEvents,
    journalRepair,
    actions,
    blockedReasons,
    projectedBackfillCount,
    nextStatus,
    restoredState,
  };
}
