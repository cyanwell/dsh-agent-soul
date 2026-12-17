// src/harness/run-store.mjs
// Durable TaskRun persistence built on src/db/engine.mjs (SQLite WAL + synchronous=FULL)
// with optional append-only checksummed JSONL journal and atomic snapshot writes.

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { openDatabase, configureConnection, checkpointWal } from '../db/engine.mjs';

export const TERMINAL_TOOL_PHASES = Object.freeze(
  new Set(['completed', 'failed', 'cancelled', 'timed_out', 'outcome_unknown']),
);

function safeJsonStringify(value) {
  if (value === undefined) return null;
  return JSON.stringify(value);
}

function safeJsonParse(text, fallback = null) {
  if (text === null || text === undefined || text === '') return fallback;
  try {
    return JSON.parse(text);
  } catch {
    return fallback;
  }
}

/**
 * Crash-safe atomic file write: write temp file in same directory -> fsync -> rename.
 */
export function atomicWriteFileSync(filePath, content) {
  const dir = path.dirname(filePath);
  fs.mkdirSync(dir, { recursive: true });
  const tmpPath = path.join(
    dir,
    `.${path.basename(filePath)}.tmp.${process.pid}.${crypto.randomBytes(6).toString('hex')}`,
  );
  const data = Buffer.isBuffer(content) ? content : Buffer.from(String(content), 'utf8');
  let fd;
  try {
    fd = fs.openSync(tmpPath, 'w');
    fs.writeSync(fd, data, 0, data.length);
    fs.fsyncSync(fd);
  } finally {
    if (fd !== undefined) {
      try { fs.closeSync(fd); } catch { /* ignore */ }
    }
  }
  fs.renameSync(tmpPath, filePath);
}

export function atomicWriteJsonSync(filePath, value) {
  atomicWriteFileSync(filePath, JSON.stringify(value, null, 2) + '\n');
}

/**
 * Append one checksummed NDJSON line to an append-only journal file with fsync.
 */
export function appendJournalRecordSync(filePath, record) {
  const dir = path.dirname(filePath);
  fs.mkdirSync(dir, { recursive: true });
  const payload = { ...record };
  delete payload._checksum;
  const bodyJson = JSON.stringify(payload);
  const checksum = crypto.createHash('sha256').update(bodyJson, 'utf8').digest('hex').slice(0, 16);
  const line = JSON.stringify({ ...payload, _checksum: checksum }) + '\n';
  const fd = fs.openSync(filePath, 'a');
  try {
    fs.writeSync(fd, line, undefined, 'utf8');
    fs.fsyncSync(fd);
  } finally {
    try { fs.closeSync(fd); } catch { /* ignore */ }
  }
  return { checksum, bytes: Buffer.byteLength(line, 'utf8') };
}

const SCHEMA_SQL = `
CREATE TABLE IF NOT EXISTS runs (
  run_id TEXT PRIMARY KEY,
  parent_run_id TEXT,
  session_id TEXT,
  status TEXT NOT NULL,
  revision INTEGER NOT NULL DEFAULT 1,
  goal TEXT NOT NULL DEFAULT '',
  stop_reason TEXT,
  budget_json TEXT,
  usage_json TEXT,
  policy_json TEXT,
  config_json TEXT,
  workspace_id TEXT,
  lease_epoch INTEGER NOT NULL DEFAULT 1,
  preset_revision TEXT,
  metadata_json TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_runs_parent ON runs(parent_run_id);
CREATE INDEX IF NOT EXISTS idx_runs_status ON runs(status);

CREATE TABLE IF NOT EXISTS run_steps (
  run_id TEXT NOT NULL,
  step_id TEXT NOT NULL,
  ordinal INTEGER NOT NULL DEFAULT 0,
  title TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'pending',
  depends_on_json TEXT,
  agent_id TEXT,
  started_at INTEGER,
  finished_at INTEGER,
  duration_ms INTEGER,
  evidence_json TEXT,
  error_json TEXT,
  PRIMARY KEY (run_id, step_id)
);

CREATE INDEX IF NOT EXISTS idx_run_steps_order ON run_steps(run_id, ordinal);

CREATE TABLE IF NOT EXISTS run_events (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id TEXT NOT NULL,
  event_type TEXT NOT NULL,
  payload_json TEXT,
  created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_run_events_run_seq ON run_events(run_id, seq);

CREATE TABLE IF NOT EXISTS tool_executions (
  exec_key TEXT PRIMARY KEY,
  run_id TEXT NOT NULL,
  turn_id TEXT,
  step_id TEXT,
  call_id TEXT,
  attempt INTEGER NOT NULL DEFAULT 1,
  parent_exec_key TEXT,
  tool_name TEXT NOT NULL,
  effect TEXT NOT NULL DEFAULT 'unknown',
  args_hash TEXT,
  args_summary_json TEXT,
  phase TEXT NOT NULL DEFAULT 'intent',
  ok INTEGER,
  result_json TEXT,
  error_json TEXT,
  pre_hash TEXT,
  expected_post_hash TEXT,
  actual_post_hash TEXT,
  projected_seq INTEGER,
  started_at INTEGER NOT NULL,
  finished_at INTEGER,
  duration_ms INTEGER
);

CREATE INDEX IF NOT EXISTS idx_tool_exec_run_phase ON tool_executions(run_id, phase);

CREATE TABLE IF NOT EXISTS run_checkpoints (
  checkpoint_id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL,
  version INTEGER NOT NULL DEFAULT 1,
  event_seq INTEGER NOT NULL DEFAULT 0,
  reason TEXT NOT NULL DEFAULT 'periodic',
  state_json TEXT NOT NULL,
  checksum TEXT NOT NULL,
  valid INTEGER NOT NULL DEFAULT 1,
  invalid_reason TEXT,
  created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_run_checkpoints_run ON run_checkpoints(run_id, created_at DESC);

CREATE TABLE IF NOT EXISTS run_error_counters (
  run_id TEXT NOT NULL,
  fingerprint TEXT NOT NULL,
  call_signature TEXT,
  tool_name TEXT NOT NULL,
  count INTEGER NOT NULL DEFAULT 0,
  frozen INTEGER NOT NULL DEFAULT 0,
  last_error TEXT,
  last_error_code TEXT,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (run_id, fingerprint)
);

CREATE TABLE IF NOT EXISTS coding_state (
  key TEXT PRIMARY KEY,
  value_json TEXT NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS coding_reviews (
  review_id TEXT PRIMARY KEY,
  run_id TEXT,
  trigger TEXT NOT NULL,
  preset TEXT,
  model TEXT,
  target_ref TEXT,
  status TEXT NOT NULL,
  round INTEGER NOT NULL DEFAULT 1,
  max_rounds INTEGER NOT NULL DEFAULT 5,
  review_until_clean INTEGER NOT NULL DEFAULT 0,
  counts_json TEXT,
  blocking INTEGER NOT NULL DEFAULT 0,
  findings_json TEXT,
  receipt_json TEXT,
  idempotency_key TEXT,
  started_at INTEGER NOT NULL,
  finished_at INTEGER
);

CREATE INDEX IF NOT EXISTS idx_coding_reviews_started ON coding_reviews(started_at DESC);
CREATE INDEX IF NOT EXISTS idx_coding_reviews_idem ON coding_reviews(idempotency_key);

CREATE TABLE IF NOT EXISTS coding_worktrees (
  worktree_id TEXT PRIMARY KEY,
  task_id TEXT,
  run_id TEXT,
  branch TEXT NOT NULL,
  base_ref TEXT NOT NULL,
  workspace_rel TEXT,
  worktree_path TEXT,
  dirty INTEGER NOT NULL DEFAULT 0,
  locked INTEGER NOT NULL DEFAULT 0,
  lock_reason TEXT,
  disk_bytes INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'active',
  metadata_json TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_coding_worktrees_updated ON coding_worktrees(updated_at DESC);
`;

export class RunStore {
  constructor(options = {}) {
    this.dbPath = options.dbPath || ':memory:';
    this.isMemory = this.dbPath === ':memory:';
    this.readOnly = options.readOnly === true && !this.isMemory;
    this.journalDir = options.journalDir || null;
    if (!this.isMemory && !this.readOnly) {
      fs.mkdirSync(path.dirname(this.dbPath), { recursive: true });
    }
    this.db = openDatabase(this.dbPath, { readOnly: this.readOnly });
    this.pragmaInfo = configureConnection(this.db, {
      memory: this.isMemory,
      readOnly: this.readOnly,
      timeoutMs: options.busyTimeoutMs ?? 5000,
    });
    if (!this.isMemory && !this.readOnly) {
      // DS4 W6-B: critical execution state transactions require synchronous=FULL.
      this.db.exec('PRAGMA synchronous = FULL');
    }
    if (!this.readOnly) {
      this.db.exec(SCHEMA_SQL);
    }
    this._closed = false;
    this._writeOpsSinceCheckpoint = 0;
    this._checkpointEveryWrites = Math.max(50, Math.floor(Number(options.checkpointEveryWrites) || 200));
  }

  getJournalPath(runId) {
    if (!this.journalDir) return null;
    const safeId = String(runId || 'default').replace(/[^a-zA-Z0-9._-]/g, '_');
    return path.join(this.journalDir, `${safeId}.journal.jsonl`);
  }

  _mirrorJournal(runId, record) {
    const jp = this.getJournalPath(runId);
    if (!jp) return;
    appendJournalRecordSync(jp, record);
  }

  transaction(fn) {
    this.db.exec('BEGIN IMMEDIATE');
    let result;
    try {
      result = fn();
      this.db.exec('COMMIT');
    } catch (err) {
      try { this.db.exec('ROLLBACK'); } catch { /* ignore */ }
      throw err;
    }
    if (!this.isMemory && !this.readOnly) {
      this._writeOpsSinceCheckpoint += 1;
      if (this._writeOpsSinceCheckpoint >= this._checkpointEveryWrites) {
        this._writeOpsSinceCheckpoint = 0;
        try { checkpointWal(this.db, { mode: 'PASSIVE' }); } catch { /* ignore */ }
      }
    }
    return result;
  }

  _mapRunRow(row) {
    if (!row) return null;
    return {
      runId: row.run_id,
      parentRunId: row.parent_run_id || null,
      sessionId: row.session_id || null,
      status: row.status,
      revision: row.revision,
      goal: row.goal,
      stopReason: row.stop_reason || null,
      budget: safeJsonParse(row.budget_json, null),
      usage: safeJsonParse(row.usage_json, { steps: 0, toolCalls: 0, tokens: 0, durationMs: 0, costUsd: 0 }),
      policy: safeJsonParse(row.policy_json, null),
      config: safeJsonParse(row.config_json, {}),
      workspaceId: row.workspace_id || null,
      leaseEpoch: row.lease_epoch,
      presetRevision: row.preset_revision || null,
      metadata: safeJsonParse(row.metadata_json, {}),
      createdAt: row.created_at,
      updatedAt: row.updated_at,
    };
  }

  _mapStepRow(row) {
    if (!row) return null;
    return {
      runId: row.run_id,
      stepId: row.step_id,
      ordinal: row.ordinal,
      title: row.title,
      status: row.status,
      dependsOn: safeJsonParse(row.depends_on_json, []),
      agentId: row.agent_id || null,
      startedAt: row.started_at ?? null,
      finishedAt: row.finished_at ?? null,
      durationMs: row.duration_ms ?? null,
      evidence: safeJsonParse(row.evidence_json, null),
      error: safeJsonParse(row.error_json, null),
    };
  }

  _mapToolRow(row) {
    if (!row) return null;
    return {
      execKey: row.exec_key,
      runId: row.run_id,
      turnId: row.turn_id,
      stepId: row.step_id,
      callId: row.call_id,
      attempt: row.attempt,
      parentExecKey: row.parent_exec_key || null,
      toolName: row.tool_name,
      effect: row.effect,
      argsHash: row.args_hash,
      argsSummary: safeJsonParse(row.args_summary_json, null),
      phase: row.phase,
      ok: row.ok === null || row.ok === undefined ? null : row.ok === 1,
      result: safeJsonParse(row.result_json, null),
      error: safeJsonParse(row.error_json, null),
      preHash: row.pre_hash || null,
      expectedPostHash: row.expected_post_hash || null,
      actualPostHash: row.actual_post_hash || null,
      projectedSeq: row.projected_seq ?? null,
      startedAt: row.started_at,
      finishedAt: row.finished_at ?? null,
      durationMs: row.duration_ms ?? null,
    };
  }

  _mapCheckpointRow(row) {
    if (!row) return null;
    return {
      checkpointId: row.checkpoint_id,
      runId: row.run_id,
      version: row.version,
      eventSeq: row.event_seq,
      reason: row.reason,
      stateJson: row.state_json,
      state: safeJsonParse(row.state_json, null),
      checksum: row.checksum,
      valid: row.valid === 1,
      invalidReason: row.invalid_reason || null,
      createdAt: row.created_at,
    };
  }

  createRun(spec) {
    const now = spec.createdAt || Date.now();
    const runId = spec.runId || `run_${crypto.randomBytes(8).toString('hex')}`;
    const initialUsage = spec.usage || { steps: 0, toolCalls: 0, tokens: 0, durationMs: 0, costUsd: 0 };
    const status = spec.status || 'queued';
    const leaseEpoch = Number.isInteger(spec.leaseEpoch) ? spec.leaseEpoch : 1;

    return this.transaction(() => {
      this.db.prepare(`
        INSERT INTO runs (
          run_id, parent_run_id, session_id, status, revision, goal, stop_reason,
          budget_json, usage_json, policy_json, config_json, workspace_id,
          lease_epoch, preset_revision, metadata_json, created_at, updated_at
        ) VALUES (?, ?, ?, ?, 1, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
      `).run(
        runId,
        spec.parentRunId || null,
        spec.sessionId || null,
        status,
        spec.goal || '',
        spec.stopReason || null,
        safeJsonStringify(spec.budget || null),
        safeJsonStringify(initialUsage),
        safeJsonStringify(spec.policy || null),
        safeJsonStringify(spec.config || {}),
        spec.workspaceId || null,
        leaseEpoch,
        spec.presetRevision || null,
        safeJsonStringify(spec.metadata || {}),
        now,
        now,
      );

      if (Array.isArray(spec.steps) && spec.steps.length > 0) {
        const stmt = this.db.prepare(`
          INSERT INTO run_steps (
            run_id, step_id, ordinal, title, status, depends_on_json, agent_id
          ) VALUES (?, ?, ?, ?, ?, ?, ?)
        `);
        spec.steps.forEach((st, idx) => {
          stmt.run(
            runId,
            st.stepId || `step-${idx + 1}`,
            st.ordinal ?? idx,
            st.title || '',
            st.status || 'pending',
            safeJsonStringify(st.dependsOn || []),
            st.agentId || null,
          );
        });
      }

      const ev = this._insertEventNoTx(runId, 'run.created', {
        status,
        goal: spec.goal || '',
        parentRunId: spec.parentRunId || null,
        workspaceId: spec.workspaceId || null,
        leaseEpoch,
      }, now);
      this._mirrorJournal(runId, { kind: 'event', ...ev });
      return this.getRun(runId);
    });
  }

  getRun(runId) {
    const row = this.db.prepare('SELECT * FROM runs WHERE run_id = ?').get(runId);
    return this._mapRunRow(row);
  }

  listRuns(filter = {}) {
    const clauses = [];
    const params = [];
    if (filter.status) {
      clauses.push('status = ?');
      params.push(filter.status);
    }
    if (filter.sessionId) {
      clauses.push('session_id = ?');
      params.push(String(filter.sessionId));
    }
    if (filter.parentRunId !== undefined) {
      if (filter.parentRunId === null) clauses.push('parent_run_id IS NULL');
      else {
        clauses.push('parent_run_id = ?');
        params.push(filter.parentRunId);
      }
    }
    const where = clauses.length ? `WHERE ${clauses.join(' AND ')}` : '';
    const rows = this.db.prepare(`SELECT * FROM runs ${where} ORDER BY created_at DESC`).all(...params);
    return rows.map((r) => this._mapRunRow(r));
  }

  listChildRuns(parentRunId) {
    const rows = this.db.prepare('SELECT * FROM runs WHERE parent_run_id = ? ORDER BY created_at ASC').all(parentRunId);
    return rows.map((r) => this._mapRunRow(r));
  }

  /**
   * Optimistically update run fields in a single atomic transaction.
   * Throws an error with code REVISION_CONFLICT if expectedRevision mismatches.
   */
  updateRun(runId, patch = {}, options = {}) {
    return this.transaction(() => {
      const current = this.getRun(runId);
      if (!current) {
        const err = new Error(`run not found: ${runId}`);
        err.code = 'RUN_NOT_FOUND';
        throw err;
      }
      if (options.expectedRevision !== undefined && options.expectedRevision !== null) {
        if (current.revision !== options.expectedRevision) {
          const err = new Error(
            `revision conflict for run "${runId}": expected ${options.expectedRevision}, actual ${current.revision}`,
          );
          err.code = 'REVISION_CONFLICT';
          err.expectedRevision = options.expectedRevision;
          err.actualRevision = current.revision;
          throw err;
        }
      }

      const now = Date.now();
      const nextStatus = patch.status !== undefined ? patch.status : current.status;
      const nextStopReason = patch.stopReason !== undefined ? patch.stopReason : current.stopReason;
      const nextBudget = patch.budget !== undefined ? patch.budget : current.budget;
      const nextUsage = patch.usage !== undefined ? patch.usage : current.usage;
      const nextPolicy = patch.policy !== undefined ? patch.policy : current.policy;
      const nextConfig = patch.config !== undefined ? patch.config : current.config;
      const nextLeaseEpoch = patch.leaseEpoch !== undefined ? patch.leaseEpoch : current.leaseEpoch;
      const nextMetadata = patch.metadata !== undefined
        ? { ...(current.metadata || {}), ...patch.metadata }
        : current.metadata;
      const nextRevision = current.revision + 1;

      this.db.prepare(`
        UPDATE runs
        SET status = ?, revision = ?, stop_reason = ?, budget_json = ?, usage_json = ?,
            policy_json = ?, config_json = ?, lease_epoch = ?, metadata_json = ?, updated_at = ?
        WHERE run_id = ? AND revision = ?
      `).run(
        nextStatus,
        nextRevision,
        nextStopReason,
        safeJsonStringify(nextBudget),
        safeJsonStringify(nextUsage),
        safeJsonStringify(nextPolicy),
        safeJsonStringify(nextConfig),
        nextLeaseEpoch,
        safeJsonStringify(nextMetadata),
        now,
        runId,
        current.revision,
      );

      let event = null;
      if (options.eventType) {
        event = this._insertEventNoTx(runId, options.eventType, {
          fromStatus: current.status,
          toStatus: nextStatus,
          revision: nextRevision,
          stopReason: nextStopReason,
          ...(options.eventPayload || {}),
        }, now);
        this._mirrorJournal(runId, { kind: 'event', ...event });
      }

      return { run: this.getRun(runId), event };
    });
  }

  _insertEventNoTx(runId, eventType, payload = {}, createdAt = Date.now()) {
    const info = this.db.prepare(`
      INSERT INTO run_events (run_id, event_type, payload_json, created_at)
      VALUES (?, ?, ?, ?)
    `).run(runId, eventType, safeJsonStringify(payload), createdAt);
    return {
      seq: Number(info.lastInsertRowid),
      runId,
      eventType,
      payload,
      createdAt,
    };
  }

  appendEvent(runId, eventType, payload = {}) {
    return this.transaction(() => {
      const ev = this._insertEventNoTx(runId, eventType, payload, Date.now());
      this._mirrorJournal(runId, { kind: 'event', ...ev });
      return ev;
    });
  }

  getEvents(runId, afterSeq = 0, limit = 10_000) {
    const rows = this.db.prepare(`
      SELECT seq, run_id, event_type, payload_json, created_at
      FROM run_events
      WHERE run_id = ? AND seq > ?
      ORDER BY seq ASC
      LIMIT ?
    `).all(runId, Math.max(0, Number(afterSeq) || 0), Math.max(1, limit));
    return rows.map((r) => ({
      seq: r.seq,
      runId: r.run_id,
      eventType: r.event_type,
      payload: safeJsonParse(r.payload_json, {}),
      createdAt: r.created_at,
    }));
  }

  getLatestEventSeq(runId) {
    const row = this.db.prepare('SELECT COALESCE(MAX(seq), 0) AS max_seq FROM run_events WHERE run_id = ?').get(runId);
    return row ? Number(row.max_seq || 0) : 0;
  }

  upsertSteps(runId, steps = []) {
    return this.transaction(() => {
      const stmt = this.db.prepare(`
        INSERT INTO run_steps (
          run_id, step_id, ordinal, title, status, depends_on_json, agent_id,
          started_at, finished_at, duration_ms, evidence_json, error_json
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(run_id, step_id) DO UPDATE SET
          ordinal = excluded.ordinal,
          title = excluded.title,
          status = excluded.status,
          depends_on_json = excluded.depends_on_json,
          agent_id = excluded.agent_id,
          started_at = COALESCE(excluded.started_at, run_steps.started_at),
          finished_at = COALESCE(excluded.finished_at, run_steps.finished_at),
          duration_ms = COALESCE(excluded.duration_ms, run_steps.duration_ms),
          evidence_json = COALESCE(excluded.evidence_json, run_steps.evidence_json),
          error_json = COALESCE(excluded.error_json, run_steps.error_json)
      `);
      steps.forEach((st, idx) => {
        stmt.run(
          runId,
          st.stepId,
          st.ordinal ?? idx,
          st.title || '',
          st.status || 'pending',
          safeJsonStringify(st.dependsOn || []),
          st.agentId || null,
          st.startedAt ?? null,
          st.finishedAt ?? null,
          st.durationMs ?? null,
          safeJsonStringify(st.evidence ?? null),
          safeJsonStringify(st.error ?? null),
        );
      });
      return this.getSteps(runId);
    });
  }

  updateStep(runId, stepId, patch = {}) {
    return this.transaction(() => {
      const existing = this.db.prepare('SELECT * FROM run_steps WHERE run_id = ? AND step_id = ?').get(runId, stepId);
      if (!existing) {
        const err = new Error(`step not found: ${runId}/${stepId}`);
        err.code = 'STEP_NOT_FOUND';
        throw err;
      }
      const cur = this._mapStepRow(existing);
      const next = {
        status: patch.status !== undefined ? patch.status : cur.status,
        title: patch.title !== undefined ? patch.title : cur.title,
        agentId: patch.agentId !== undefined ? patch.agentId : cur.agentId,
        startedAt: patch.startedAt !== undefined ? patch.startedAt : cur.startedAt,
        finishedAt: patch.finishedAt !== undefined ? patch.finishedAt : cur.finishedAt,
        durationMs: patch.durationMs !== undefined ? patch.durationMs : cur.durationMs,
        evidence: patch.evidence !== undefined ? patch.evidence : cur.evidence,
        error: patch.error !== undefined ? patch.error : cur.error,
      };
      this.db.prepare(`
        UPDATE run_steps
        SET status = ?, title = ?, agent_id = ?, started_at = ?, finished_at = ?,
            duration_ms = ?, evidence_json = ?, error_json = ?
        WHERE run_id = ? AND step_id = ?
      `).run(
        next.status,
        next.title,
        next.agentId,
        next.startedAt,
        next.finishedAt,
        next.durationMs,
        safeJsonStringify(next.evidence),
        safeJsonStringify(next.error),
        runId,
        stepId,
      );
      const ev = this._insertEventNoTx(runId, 'step.updated', {
        stepId,
        status: next.status,
        durationMs: next.durationMs,
      });
      this._mirrorJournal(runId, { kind: 'event', ...ev });
      return this._mapStepRow(
        this.db.prepare('SELECT * FROM run_steps WHERE run_id = ? AND step_id = ?').get(runId, stepId),
      );
    });
  }

  getSteps(runId) {
    const rows = this.db.prepare('SELECT * FROM run_steps WHERE run_id = ? ORDER BY ordinal ASC, step_id ASC').all(runId);
    return rows.map((r) => this._mapStepRow(r));
  }

  /**
   * Idempotently record a tool execution intent before running the tool.
   */
  recordToolIntent(intent) {
    return this.transaction(() => {
      const existing = this.getToolExecution(intent.execKey);
      if (existing) {
        return { existed: true, record: existing };
      }
      const startedAt = intent.startedAt || Date.now();
      this.db.prepare(`
        INSERT INTO tool_executions (
          exec_key, run_id, turn_id, step_id, call_id, attempt, parent_exec_key,
          tool_name, effect, args_hash, args_summary_json, phase,
          pre_hash, expected_post_hash, started_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'intent', ?, ?, ?)
      `).run(
        intent.execKey,
        intent.runId,
        intent.turnId || null,
        intent.stepId || null,
        intent.callId || null,
        intent.attempt ?? 1,
        intent.parentExecKey || null,
        intent.toolName,
        intent.effect || 'unknown',
        intent.argsHash || null,
        safeJsonStringify(intent.argsSummary ?? null),
        intent.preHash || null,
        intent.expectedPostHash || null,
        startedAt,
      );
      const ev = this._insertEventNoTx(intent.runId, 'tool.intent', {
        execKey: intent.execKey,
        toolName: intent.toolName,
        effect: intent.effect || 'unknown',
        callId: intent.callId || null,
        stepId: intent.stepId || null,
      }, startedAt);
      this._mirrorJournal(intent.runId, { kind: 'event', ...ev });
      return { existed: false, record: this.getToolExecution(intent.execKey) };
    });
  }

  markToolRunning(execKey) {
    return this.transaction(() => {
      const existing = this.getToolExecution(execKey);
      if (!existing) return null;
      if (TERMINAL_TOOL_PHASES.has(existing.phase)) return existing;
      this.db.prepare("UPDATE tool_executions SET phase = 'running' WHERE exec_key = ?").run(execKey);
      return this.getToolExecution(execKey);
    });
  }

  resetToolExecutionForReplay(execKey, { allowWrite = false } = {}) {
    return this.transaction(() => {
      const existing = this.getToolExecution(execKey);
      if (!existing) return { updated: false, reason: 'not_found', record: null };
      if (existing.effect !== 'read' && allowWrite !== true) return { updated: false, reason: 'write_replay_not_authorized', record: existing };
      if (!['intent', 'running'].includes(existing.phase)) return { updated: false, reason: 'terminal_outcome', record: existing };
      this.db.prepare(`
        UPDATE tool_executions SET phase = 'intent', ok = NULL, result_json = NULL, error_json = NULL,
          actual_post_hash = NULL, finished_at = NULL, duration_ms = NULL WHERE exec_key = ?
      `).run(execKey);
      const event = this._insertEventNoTx(existing.runId, 'tool.replay_scheduled', { execKey, toolName: existing.toolName, effect: existing.effect });
      this._mirrorJournal(existing.runId, { kind: 'event', ...event });
      return { updated: true, record: this.getToolExecution(execKey) };
    });
  }

  /**
   * Monotonically record a tool execution outcome.
   * Terminal records cannot be overwritten by late settlements unless forceReconcile=true.
   */
  recordToolOutcome(execKey, outcome = {}, options = {}) {
    return this.transaction(() => {
      const existing = this.getToolExecution(execKey);
      if (!existing) {
        return { updated: false, reason: 'not_found', record: null };
      }
      if (TERMINAL_TOOL_PHASES.has(existing.phase) && options.forceReconcile !== true) {
        return { updated: false, reason: 'already_terminal', record: existing };
      }
      const phase = outcome.phase || (outcome.ok ? 'completed' : 'failed');
      const finishedAt = outcome.finishedAt || Date.now();
      const durationMs = outcome.durationMs !== undefined
        ? outcome.durationMs
        : Math.max(0, finishedAt - existing.startedAt);
      const okInt = outcome.ok === undefined || outcome.ok === null ? null : (outcome.ok ? 1 : 0);

      this.db.prepare(`
        UPDATE tool_executions
        SET phase = ?, ok = ?, result_json = ?, error_json = ?,
            actual_post_hash = COALESCE(?, actual_post_hash),
            finished_at = ?, duration_ms = ?
        WHERE exec_key = ?
      `).run(
        phase,
        okInt,
        safeJsonStringify(outcome.result ?? null),
        safeJsonStringify(outcome.error ?? null),
        outcome.actualPostHash ?? null,
        finishedAt,
        durationMs,
        execKey,
      );

      const ev = this._insertEventNoTx(existing.runId, 'tool.outcome', {
        execKey,
        toolName: existing.toolName,
        phase,
        ok: okInt === 1,
        durationMs,
      }, finishedAt);
      this._mirrorJournal(existing.runId, { kind: 'event', ...ev });
      return { updated: true, record: this.getToolExecution(execKey) };
    });
  }

  getToolExecution(execKey) {
    const row = this.db.prepare('SELECT * FROM tool_executions WHERE exec_key = ?').get(execKey);
    return this._mapToolRow(row);
  }

  listToolExecutions(runId, filter = {}) {
    const clauses = ['run_id = ?'];
    const params = [runId];
    if (filter.phase) {
      clauses.push('phase = ?');
      params.push(filter.phase);
    }
    if (filter.unprojectedOnly) {
      clauses.push('projected_seq IS NULL');
    }
    const rows = this.db.prepare(`
      SELECT * FROM tool_executions
      WHERE ${clauses.join(' AND ')}
      ORDER BY started_at ASC, exec_key ASC
    `).all(...params);
    return rows.map((r) => this._mapToolRow(r));
  }

  markExecutionProjected(execKey, projectedSeq) {
    return this.transaction(() => {
      const res = this.db.prepare(`
        UPDATE tool_executions
        SET projected_seq = ?
        WHERE exec_key = ? AND projected_seq IS NULL
      `).run(projectedSeq, execKey);
      return { updated: res.changes > 0 };
    });
  }

  saveCheckpoint(cp) {
    return this.transaction(() => {
      const createdAt = cp.createdAt || Date.now();
      const checkpointId = cp.checkpointId || `cp_${crypto.randomBytes(8).toString('hex')}`;
      this.db.prepare(`
        INSERT INTO run_checkpoints (
          checkpoint_id, run_id, version, event_seq, reason, state_json, checksum, valid, created_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, 1, ?)
      `).run(
        checkpointId,
        cp.runId,
        cp.version ?? 1,
        cp.eventSeq ?? 0,
        cp.reason || 'periodic',
        cp.stateJson,
        cp.checksum,
        createdAt,
      );
      const ev = this._insertEventNoTx(cp.runId, 'checkpoint.created', {
        checkpointId,
        eventSeq: cp.eventSeq ?? 0,
        reason: cp.reason || 'periodic',
        checksum: cp.checksum,
      }, createdAt);
      this._mirrorJournal(cp.runId, { kind: 'event', ...ev });
      return this.getCheckpoint(checkpointId);
    });
  }

  getCheckpoint(checkpointId) {
    const row = this.db.prepare('SELECT * FROM run_checkpoints WHERE checkpoint_id = ?').get(checkpointId);
    return this._mapCheckpointRow(row);
  }

  listCheckpoints(runId, options = {}) {
    const where = options.validOnly ? 'WHERE run_id = ? AND valid = 1' : 'WHERE run_id = ?';
    const rows = this.db.prepare(`
      SELECT * FROM run_checkpoints
      ${where}
      ORDER BY event_seq DESC, created_at DESC, rowid DESC
    `).all(runId);
    return rows.map((r) => this._mapCheckpointRow(r));
  }

  markCheckpointInvalid(checkpointId, reason) {
    return this.transaction(() => {
      this.db.prepare(`
        UPDATE run_checkpoints SET valid = 0, invalid_reason = ? WHERE checkpoint_id = ?
      `).run(reason || 'checksum_mismatch', checkpointId);
      return this.getCheckpoint(checkpointId);
    });
  }

  pruneCheckpoints(runId, keepValidCount = 3) {
    const keep = Math.max(1, Math.floor(keepValidCount));
    return this.transaction(() => {
      const validList = this.listCheckpoints(runId, { validOnly: true });
      if (validList.length <= keep) return { pruned: 0 };
      const toDelete = validList.slice(keep);
      const del = this.db.prepare('DELETE FROM run_checkpoints WHERE checkpoint_id = ?');
      for (const cp of toDelete) {
        del.run(cp.checkpointId);
      }
      return { pruned: toDelete.length };
    });
  }

  upsertErrorCounter(runId, record) {
    return this.transaction(() => {
      const now = record.updatedAt || Date.now();
      this.db.prepare(`
        INSERT INTO run_error_counters (
          run_id, fingerprint, call_signature, tool_name, count, frozen,
          last_error, last_error_code, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(run_id, fingerprint) DO UPDATE SET
          call_signature = COALESCE(excluded.call_signature, run_error_counters.call_signature),
          count = excluded.count,
          frozen = excluded.frozen,
          last_error = excluded.last_error,
          last_error_code = excluded.last_error_code,
          updated_at = excluded.updated_at
      `).run(
        runId,
        record.fingerprint,
        record.callSignature || null,
        record.toolName || 'unknown',
        record.count ?? 1,
        record.frozen ? 1 : 0,
        record.lastError || null,
        record.lastErrorCode || null,
        now,
      );
      return this.getErrorCounters(runId);
    });
  }

  getErrorCounters(runId) {
    const rows = this.db.prepare(`
      SELECT * FROM run_error_counters WHERE run_id = ? ORDER BY updated_at DESC
    `).all(runId);
    return rows.map((r) => ({
      runId: r.run_id,
      fingerprint: r.fingerprint,
      callSignature: r.call_signature || null,
      toolName: r.tool_name,
      count: r.count,
      frozen: r.frozen === 1,
      lastError: r.last_error || null,
      lastErrorCode: r.last_error_code || null,
      updatedAt: r.updated_at,
    }));
  }

  writeAtomicSnapshot(filePath, runId) {
    const run = this.getRun(runId);
    if (!run) throw new Error(`run not found: ${runId}`);
    const payload = {
      schemaVersion: 1,
      exportedAt: Date.now(),
      run,
      steps: this.getSteps(runId),
      latestEventSeq: this.getLatestEventSeq(runId),
      errorCounters: this.getErrorCounters(runId),
    };
    atomicWriteJsonSync(filePath, payload);
    return payload;
  }

  // ── Wave 6.5 / v4.2 Coding Control Plane Durable State ───────────────────

  getCodingState(key, fallback = null) {
    try {
      const row = this.db.prepare('SELECT value_json FROM coding_state WHERE key = ?').get(String(key || ''));
      if (!row) return fallback;
      return safeJsonParse(row.value_json, fallback);
    } catch {
      return fallback;
    }
  }

  setCodingState(key, value) {
    return this.transaction(() => {
      const now = Date.now();
      this.db.prepare(`
        INSERT INTO coding_state (key, value_json, updated_at)
        VALUES (?, ?, ?)
        ON CONFLICT(key) DO UPDATE SET
          value_json = excluded.value_json,
          updated_at = excluded.updated_at
      `).run(String(key || ''), JSON.stringify(value ?? null), now);
      return value;
    });
  }

  _mapCodingReviewRow(row) {
    if (!row) return null;
    return {
      id: row.review_id,
      runId: row.run_id || null,
      trigger: row.trigger,
      preset: row.preset || 'Engineering Reviewer',
      model: row.model || 'independent-default',
      targetRef: row.target_ref || 'HEAD',
      status: row.status,
      round: row.round,
      maxRounds: row.max_rounds,
      reviewUntilClean: row.review_until_clean === 1,
      counts: safeJsonParse(row.counts_json, { P0: 0, P1: 0, P2: 0, P3: 0 }),
      blocking: row.blocking === 1,
      findings: safeJsonParse(row.findings_json, []),
      receipt: safeJsonParse(row.receipt_json, null),
      idempotencyKey: row.idempotency_key || null,
      startedAt: row.started_at,
      finishedAt: row.finished_at ?? null,
    };
  }

  saveReviewRun(rec) {
    return this.transaction(() => {
      this.db.prepare(`
        INSERT INTO coding_reviews (
          review_id, run_id, trigger, preset, model, target_ref, status,
          round, max_rounds, review_until_clean, counts_json, blocking,
          findings_json, receipt_json, idempotency_key, started_at, finished_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(review_id) DO UPDATE SET
          status = excluded.status,
          round = excluded.round,
          counts_json = excluded.counts_json,
          blocking = excluded.blocking,
          findings_json = excluded.findings_json,
          receipt_json = excluded.receipt_json,
          finished_at = excluded.finished_at
      `).run(
        rec.id,
        rec.runId || null,
        rec.trigger || 'manual',
        rec.preset || 'Engineering Reviewer',
        rec.model || 'independent-default',
        rec.targetRef || 'HEAD',
        rec.status || 'completed',
        Number(rec.round) || 1,
        Number(rec.maxRounds) || 5,
        rec.reviewUntilClean ? 1 : 0,
        safeJsonStringify(rec.counts || { P0: 0, P1: 0, P2: 0, P3: 0 }),
        rec.blocking ? 1 : 0,
        safeJsonStringify(Array.isArray(rec.findings) ? rec.findings : []),
        safeJsonStringify(rec.receipt || null),
        rec.idempotencyKey || null,
        Number(rec.startedAt) || Date.now(),
        rec.finishedAt ?? null,
      );
      return this.getReviewRun(rec.id);
    });
  }

  getReviewRun(reviewId) {
    try {
      const row = this.db.prepare('SELECT * FROM coding_reviews WHERE review_id = ?').get(String(reviewId || ''));
      return this._mapCodingReviewRow(row);
    } catch {
      return null;
    }
  }

  getReviewRunByIdempotency(idemKey) {
    if (!idemKey) return null;
    try {
      const row = this.db.prepare(
        'SELECT * FROM coding_reviews WHERE idempotency_key = ? ORDER BY started_at DESC LIMIT 1',
      ).get(String(idemKey));
      return this._mapCodingReviewRow(row);
    } catch {
      return null;
    }
  }

  listReviewRuns(limit = 50) {
    try {
      const safeLim = Math.min(200, Math.max(1, Number(limit) || 50));
      const rows = this.db.prepare(
        'SELECT * FROM coding_reviews ORDER BY started_at DESC LIMIT ?',
      ).all(safeLim);
      return rows.map((r) => this._mapCodingReviewRow(r));
    } catch {
      return [];
    }
  }

  _mapCodingWorktreeRow(row) {
    if (!row) return null;
    return {
      id: row.worktree_id,
      taskId: row.task_id || null,
      runId: row.run_id || null,
      branch: row.branch,
      baseRef: row.base_ref,
      workspaceRel: row.workspace_rel || `worktrees/${row.worktree_id}`,
      worktreePath: row.worktree_path || null,
      dirty: row.dirty === 1,
      locked: row.locked === 1,
      lockReason: row.lock_reason || null,
      diskBytes: Number(row.disk_bytes) || 0,
      status: row.status || 'active',
      metadata: safeJsonParse(row.metadata_json, {}),
      createdAt: row.created_at,
      updatedAt: row.updated_at,
    };
  }

  saveWorktreeRecord(wt) {
    return this.transaction(() => {
      const now = Date.now();
      this.db.prepare(`
        INSERT INTO coding_worktrees (
          worktree_id, task_id, run_id, branch, base_ref, workspace_rel, worktree_path,
          dirty, locked, lock_reason, disk_bytes, status, metadata_json, created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(worktree_id) DO UPDATE SET
          task_id = excluded.task_id,
          run_id = excluded.run_id,
          branch = excluded.branch,
          base_ref = excluded.base_ref,
          workspace_rel = excluded.workspace_rel,
          worktree_path = excluded.worktree_path,
          dirty = excluded.dirty,
          locked = excluded.locked,
          lock_reason = excluded.lock_reason,
          disk_bytes = excluded.disk_bytes,
          status = excluded.status,
          metadata_json = excluded.metadata_json,
          updated_at = excluded.updated_at
      `).run(
        wt.id,
        wt.taskId || null,
        wt.runId || null,
        wt.branch || 'detached',
        wt.baseRef || 'main',
        wt.workspaceRel || `worktrees/${wt.id}`,
        wt.worktreePath || null,
        wt.dirty ? 1 : 0,
        wt.locked ? 1 : 0,
        wt.lockReason || null,
        Number(wt.diskBytes) || 0,
        wt.status || 'active',
        safeJsonStringify(wt.metadata || {}),
        Number(wt.createdAt) || now,
        Number(wt.updatedAt) || now,
      );
      return this.getWorktreeRecord(wt.id);
    });
  }

  getWorktreeRecord(worktreeId) {
    try {
      const row = this.db.prepare('SELECT * FROM coding_worktrees WHERE worktree_id = ?').get(String(worktreeId || ''));
      return this._mapCodingWorktreeRow(row);
    } catch {
      return null;
    }
  }

  listWorktreeRecords(filter = {}) {
    try {
      const clauses = [];
      const params = [];
      if (filter.status) {
        clauses.push('status = ?');
        params.push(filter.status);
      }
      if (filter.excludeCleaned) {
        clauses.push("status != 'cleaned'");
      }
      const where = clauses.length ? `WHERE ${clauses.join(' AND ')}` : '';
      const rows = this.db.prepare(`SELECT * FROM coding_worktrees ${where} ORDER BY updated_at DESC`).all(...params);
      return rows.map((r) => this._mapCodingWorktreeRow(r));
    } catch {
      return [];
    }
  }

  deleteWorktreeRecord(worktreeId) {
    return this.transaction(() => {
      const res = this.db.prepare('DELETE FROM coding_worktrees WHERE worktree_id = ?').run(String(worktreeId || ''));
      return { deleted: res.changes > 0 };
    });
  }

  checkpointWal(opts = {}) {
    if (this._closed || this.isMemory || this.readOnly) {
      return { ok: true, skipped: true, reason: this._closed ? 'closed' : (this.readOnly ? 'readonly' : 'memory') };
    }
    return checkpointWal(this.db, opts);
  }

  close() {
    if (this._closed) return;
    this._closed = true;
    if (!this.isMemory && !this.readOnly) {
      try { checkpointWal(this.db, { mode: 'PASSIVE' }); } catch { /* ignore */ }
    }
    try {
      this.db.close();
    } catch { /* ignore */ }
  }
}

export function createRunStore(options = {}) {
  return new RunStore(options);
}
