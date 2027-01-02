/**
 * AgentSoul Chat Room (Federation Room) — 单一持久化事务账本（SQLite WAL + BEGIN IMMEDIATE）
 *
 * 严格遵循 v1.6 架构方案：
 * - 单一权威事务存储：所有房间状态、预算预留/消耗、执行许可、正式答复、评审投票与阻断项均在同一 SQLite 事务中原子提交。
 * - `board.jsonl` 仅作为可选、可重建的脱敏导出，导出失败不影响已提交事务，也不重复扣费。
 * - 支持多房间跨实例占用检查、崩溃恢复（保留未结算预留与 STOP_UNCONFIRMED）以及幂等结算。
 */

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const { DatabaseSync } = require('node:sqlite');

export const CHAT_ROOM_STATES = Object.freeze(['active', 'paused', 'closed']);
export const SCHEDULE_POLICIES = Object.freeze(['round_robin', 'directed_qa', 'free_chat']);
export const MIN_SHARED_TURN_LIMIT = 2;

const ACTIVE_TURN_STATUSES = new Set([
  'pending_dispatch',
  'delivered',
  'model_started',
  'stop_unconfirmed',
]);

function sha256(input) {
  return crypto.createHash('sha256').update(String(input ?? ''), 'utf8').digest('hex');
}

function nowIso() {
  return new Date().toISOString();
}

function safeJsonParse(str, fallback = null) {
  if (typeof str !== 'string' || !str) return fallback;
  try {
    return JSON.parse(str);
  } catch {
    return fallback;
  }
}

export class ChatRoomStore {
  /**
   * @param {string} dbPath SQLite 文件路径（支持 ':memory:'）
   */
  constructor(dbPath) {
    this.dbPath = dbPath;
    if (dbPath && dbPath !== ':memory:') {
      fs.mkdirSync(path.dirname(dbPath), { recursive: true });
    }
    this.db = new DatabaseSync(dbPath);
    if (dbPath !== ':memory:') {
      this.db.exec('PRAGMA journal_mode = WAL;');
      this.db.exec('PRAGMA synchronous = NORMAL;');
    }
    this.db.exec('PRAGMA foreign_keys = ON;');
    this.db.exec('PRAGMA busy_timeout = 5000;');
    this._initSchema();
  }

  close() {
    try {
      this.db.close();
    } catch {
      // ignore
    }
  }

  _initSchema() {
    this.db.exec(`
      CREATE TABLE IF NOT EXISTS rooms (
        room_id TEXT PRIMARY KEY,
        title TEXT NOT NULL DEFAULT '',
        owner TEXT NOT NULL DEFAULT 'owner',
        room_state TEXT NOT NULL DEFAULT 'active',
        room_revision INTEGER NOT NULL DEFAULT 1,
        membership_revision INTEGER NOT NULL DEFAULT 1,
        topic_version INTEGER NOT NULL DEFAULT 1,
        context_epoch INTEGER NOT NULL DEFAULT 1,
        member_limit INTEGER NOT NULL DEFAULT 8,
        turn_limit INTEGER,
        turns_consumed INTEGER NOT NULL DEFAULT 0,
        turns_reserved INTEGER NOT NULL DEFAULT 0,
        burst_limit INTEGER NOT NULL DEFAULT 4,
        burst_used INTEGER NOT NULL DEFAULT 0,
        model_tier TEXT NOT NULL DEFAULT 'cheap',
        unlimited_confirmed INTEGER NOT NULL DEFAULT 0,
        schedule_policy TEXT NOT NULL DEFAULT 'round_robin',
        max_consecutive_directed INTEGER NOT NULL DEFAULT 1,
        consecutive_directed_count INTEGER NOT NULL DEFAULT 0,
        next_speaker_member_id TEXT,
        round_robin_cursor INTEGER NOT NULL DEFAULT 0,
        review_policy_json TEXT NOT NULL DEFAULT '{}',
        active_candidate_artifact_id TEXT,
        active_base_content_hash TEXT,
        active_source_artifact_hash TEXT,
        last_seq INTEGER NOT NULL DEFAULT 0,
        pinned INTEGER NOT NULL DEFAULT 0,
        pause_reason TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
      );

      CREATE TABLE IF NOT EXISTS room_members (
        room_id TEXT NOT NULL,
        member_id TEXT NOT NULL,
        display_name TEXT NOT NULL DEFAULT '',
        member_instance_id TEXT NOT NULL,
        host TEXT NOT NULL DEFAULT 'external',
        execution_mode TEXT NOT NULL DEFAULT 'manual',
        model_profile_ref TEXT NOT NULL DEFAULT '',
        role TEXT NOT NULL DEFAULT 'member',
        status TEXT NOT NULL DEFAULT 'active',
        last_read_seq INTEGER NOT NULL DEFAULT 0,
        join_order INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        PRIMARY KEY (room_id, member_id),
        FOREIGN KEY (room_id) REFERENCES rooms(room_id) ON DELETE CASCADE
      );

      CREATE TABLE IF NOT EXISTS room_turns (
        room_id TEXT NOT NULL,
        turn_id TEXT NOT NULL,
        generation INTEGER NOT NULL,
        member_id TEXT NOT NULL,
        member_instance_id TEXT NOT NULL,
        status TEXT NOT NULL,
        budget_state TEXT NOT NULL DEFAULT 'reserved',
        run_id TEXT,
        dispatch_mode TEXT NOT NULL DEFAULT 'auto',
        topic_version INTEGER NOT NULL DEFAULT 1,
        membership_revision INTEGER NOT NULL DEFAULT 1,
        context_epoch INTEGER NOT NULL DEFAULT 1,
        input_through_seq INTEGER NOT NULL DEFAULT 0,
        candidate_artifact_id TEXT,
        base_content_hash TEXT,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL,
        PRIMARY KEY (room_id, turn_id, generation),
        FOREIGN KEY (room_id) REFERENCES rooms(room_id) ON DELETE CASCADE
      );

      CREATE INDEX IF NOT EXISTS idx_room_turns_active
        ON room_turns (room_id, status);

      CREATE INDEX IF NOT EXISTS idx_room_turns_instance
        ON room_turns (member_instance_id, status);

      CREATE TABLE IF NOT EXISTS room_messages (
        room_id TEXT NOT NULL,
        room_seq INTEGER NOT NULL,
        turn_id TEXT,
        generation INTEGER,
        member_id TEXT NOT NULL,
        kind TEXT NOT NULL DEFAULT 'post',
        channel TEXT NOT NULL DEFAULT 'general',
        text TEXT NOT NULL,
        thinking TEXT,
        attachments_json TEXT NOT NULL DEFAULT '[]',
        mentions_json TEXT NOT NULL DEFAULT '[]',
        candidate_artifact_id TEXT,
        base_content_hash TEXT,
        source_artifact_hash TEXT,
        review_disposition TEXT,
        blocker_ops_json TEXT NOT NULL DEFAULT '[]',
        payload_hash TEXT NOT NULL,
        created_at TEXT NOT NULL,
        PRIMARY KEY (room_id, room_seq),
        FOREIGN KEY (room_id) REFERENCES rooms(room_id) ON DELETE CASCADE
      );

      CREATE TABLE IF NOT EXISTS room_checkpoints (
        room_id TEXT PRIMARY KEY REFERENCES rooms(room_id) ON DELETE CASCADE,
        through_seq INTEGER NOT NULL, interrupted_turn TEXT, saved_at TEXT NOT NULL
      );

      CREATE UNIQUE INDEX IF NOT EXISTS idx_room_messages_turn_dedup
        ON room_messages (room_id, turn_id, generation)
        WHERE turn_id IS NOT NULL;

      CREATE TABLE IF NOT EXISTS room_blockers (
        room_id TEXT NOT NULL,
        blocker_id TEXT NOT NULL,
        artifact_id TEXT,
        status TEXT NOT NULL DEFAULT 'open',
        raised_by TEXT NOT NULL,
        summary TEXT NOT NULL DEFAULT '',
        updated_at TEXT NOT NULL,
        PRIMARY KEY (room_id, blocker_id),
        FOREIGN KEY (room_id) REFERENCES rooms(room_id) ON DELETE CASCADE
      );

      CREATE TABLE IF NOT EXISTS room_control_audit (
        room_id TEXT NOT NULL,
        owner_request_id TEXT NOT NULL,
        action TEXT NOT NULL,
        result_json TEXT NOT NULL,
        created_at TEXT NOT NULL,
        PRIMARY KEY (room_id, owner_request_id),
        FOREIGN KEY (room_id) REFERENCES rooms(room_id) ON DELETE CASCADE
      );
    `);
    // 兼容旧库自动补列
    try { this.db.exec('ALTER TABLE rooms ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;'); } catch {}
    try { this.db.exec('ALTER TABLE rooms ADD COLUMN burst_limit INTEGER NOT NULL DEFAULT 4;'); } catch {}
    try { this.db.exec('ALTER TABLE rooms ADD COLUMN burst_used INTEGER NOT NULL DEFAULT 0;'); } catch {}
    try { this.db.exec("ALTER TABLE rooms ADD COLUMN model_tier TEXT NOT NULL DEFAULT 'cheap';"); } catch {}
    try { this.db.exec("ALTER TABLE room_members ADD COLUMN display_name TEXT NOT NULL DEFAULT '';"); } catch {}
    try { this.db.exec('ALTER TABLE room_messages ADD COLUMN thinking TEXT;'); } catch {}
    try { this.db.exec("ALTER TABLE room_messages ADD COLUMN attachments_json TEXT NOT NULL DEFAULT '[]';"); } catch {}
    try { this.db.exec("ALTER TABLE room_turns ADD COLUMN budget_state TEXT NOT NULL DEFAULT 'reserved';"); } catch {}
  }

  /**
   * 在单个 BEGIN IMMEDIATE 事务中执行回调，异常自动 ROLLBACK。
   */
  runInTransaction(fn) {
    this.db.exec('BEGIN IMMEDIATE;');
    try {
      const result = fn();
      this.db.exec('COMMIT;');
      return result;
    } catch (err) {
      try {
        this.db.exec('ROLLBACK;');
      } catch {
        // ignore rollback error
      }
      throw err;
    }
  }

  createRoom({
    roomId,
    title = '',
    owner = 'owner',
    memberLimit = 8,
    sharedTurnLimit = 8,
    burstLimit = 0,
    unlimitedConfirmed = false,
    schedulePolicy = 'round_robin',
    maxConsecutiveDirected = 1,
    reviewPolicy = {},
  }) {
    const policy = SCHEDULE_POLICIES.includes(schedulePolicy) ? schedulePolicy : 'round_robin';
    const isUnlimited = sharedTurnLimit === 'unlimited' || sharedTurnLimit === null;
    if (isUnlimited && !unlimitedConfirmed) {
      return {
        ok: false,
        code: 'UNLIMITED_REQUIRES_OWNER_CONFIRM',
        error: 'unlimited 预算模式需要已核实的主人二次确认',
      };
    }
    const turnLimit = isUnlimited
      ? null
      : Math.max(MIN_SHARED_TURN_LIMIT, Number(sharedTurnLimit) || 8);
    const safeBurstLimit = Number(burstLimit) > 0 ? Math.max(1, Number(burstLimit)) : 0;

    const ts = nowIso();
    return this.runInTransaction(() => {
      this.db
        .prepare(`
          INSERT INTO rooms (
            room_id, title, owner, room_state, room_revision, membership_revision,
            topic_version, context_epoch, member_limit, turn_limit,
            turns_consumed, turns_reserved, burst_limit, burst_used, unlimited_confirmed,
            schedule_policy, max_consecutive_directed, consecutive_directed_count,
            review_policy_json, last_seq, created_at, updated_at
          ) VALUES (?, ?, ?, 'active', 1, 1, 1, 1, ?, ?, 0, 0, ?, 0, ?, ?, ?, 0, ?, 0, ?, ?)
        `)
        .run(
          roomId,
          title,
          owner,
          Math.max(2, Number(memberLimit) || 8),
          turnLimit,
          safeBurstLimit,
          isUnlimited ? 1 : 0,
          policy,
          Math.max(1, Number(maxConsecutiveDirected) || 1),
          JSON.stringify(reviewPolicy || {}),
          ts,
          ts,
        );
      return { ok: true, room: this.getRoom(roomId) };
    });
  }

  getRoom(roomId) {
    const row = this.db.prepare('SELECT * FROM rooms WHERE room_id = ?').get(roomId);
    if (!row) return null;
    return {
      roomId: row.room_id,
      title: row.title,
      owner: row.owner,
      roomState: row.room_state,
      roomRevision: row.room_revision,
      membershipRevision: row.membership_revision,
      topicVersion: row.topic_version,
      contextEpoch: row.context_epoch,
      memberLimit: row.member_limit,
      turnLimit: row.turn_limit,
      unlimited: row.turn_limit === null,
      turnsConsumed: row.turns_consumed,
      turnsReserved: row.turns_reserved,
      burstLimit: Number(row.burst_limit) > 0 ? Number(row.burst_limit) : 0,
      burstUsed: Number(row.burst_used) || 0,
      modelTier: row.model_tier === 'work' ? 'work' : 'cheap',
      schedulePolicy: row.schedule_policy,
      maxConsecutiveDirected: row.max_consecutive_directed,
      consecutiveDirectedCount: row.consecutive_directed_count,
      nextSpeakerMemberId: row.next_speaker_member_id || null,
      roundRobinCursor: row.round_robin_cursor,
      reviewPolicy: safeJsonParse(row.review_policy_json, {}),
      activeCandidateArtifactId: row.active_candidate_artifact_id || null,
      activeBaseContentHash: row.active_base_content_hash || null,
      activeSourceArtifactHash: row.active_source_artifact_hash || null,
      lastSeq: row.last_seq,
      pinned: Boolean(row.pinned),
      pauseReason: row.pause_reason || null,
      createdAt: row.created_at,
      updatedAt: row.updated_at,
    };
  }

  listMembers(roomId, { includeRemoved = false } = {}) {
    const sql = includeRemoved
      ? 'SELECT * FROM room_members WHERE room_id = ? ORDER BY join_order ASC'
      : "SELECT * FROM room_members WHERE room_id = ? AND status != 'removed' ORDER BY join_order ASC";
    return this.db
      .prepare(sql)
      .all(roomId)
      .map((r) => ({
        roomId: r.room_id,
        memberId: r.member_id,
        displayName: (r.display_name && String(r.display_name).trim()) || r.member_id,
        memberInstanceId: r.member_instance_id,
        host: r.host,
        executionMode: r.execution_mode,
        modelProfileRef: r.model_profile_ref,
        role: r.role,
        status: r.status,
        lastReadSeq: r.last_read_seq,
        joinOrder: r.join_order,
        createdAt: r.created_at,
        updatedAt: r.updated_at,
      }));
  }

  addMember(roomId, {
    memberId,
    displayName = '',
    memberInstanceId,
    host = 'external',
    executionMode = 'manual',
    modelProfileRef = '',
    role = 'member',
  }) {
    const ts = nowIso();
    return this.runInTransaction(() => {
      const room = this.getRoom(roomId);
      if (!room) return { ok: false, code: 'ROOM_NOT_FOUND', error: `房间不存在: ${roomId}` };
      if (room.roomState === 'closed') {
        return { ok: false, code: 'ROOM_CLOSED', error: '房间已关闭' };
      }
      const existing = this.listMembers(roomId);
      if (existing.some((m) => m.memberId === memberId)) {
        return { ok: false, code: 'MEMBER_EXISTS', error: `成员已存在: ${memberId}` };
      }
      if (existing.length >= room.memberLimit) {
        return { ok: false, code: 'MEMBER_LIMIT_EXCEEDED', error: '房间人数已达上限' };
      }
      const maxOrder = this.db
        .prepare('SELECT COALESCE(MAX(join_order), 0) AS m FROM room_members WHERE room_id = ?')
        .get(roomId).m;

      const instanceId = memberInstanceId || `${host}:${memberId}`;
      const cleanDisplay = String(displayName || '').trim() || memberId;
      this.db
        .prepare(`
          INSERT INTO room_members (
            room_id, member_id, display_name, member_instance_id, host, execution_mode,
            model_profile_ref, role, status, last_read_seq, join_order, created_at, updated_at
          ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'active', ?, ?, ?, ?)
        `)
        .run(
          roomId,
          memberId,
          cleanDisplay,
          instanceId,
          host,
          executionMode,
          modelProfileRef,
          role,
          room.lastSeq,
          maxOrder + 1,
          ts,
          ts,
        );

      this.db
        .prepare(`
          UPDATE rooms
          SET membership_revision = membership_revision + 1,
              room_revision = room_revision + 1,
              updated_at = ?
          WHERE room_id = ?
        `)
        .run(ts, roomId);

      return {
        ok: true,
        room: this.getRoom(roomId),
        member: this.listMembers(roomId).find((m) => m.memberId === memberId),
      };
    });
  }

  /**
   * 仅记录点名意向并合并重复点名，不直接启动成员。
   */
  recordMentionIntent(roomId, targetMemberId) {
    if (!targetMemberId) return { ok: false, code: 'EMPTY_TARGET' };
    const ts = nowIso();
    return this.runInTransaction(() => {
      const room = this.getRoom(roomId);
      if (!room) return { ok: false, code: 'ROOM_NOT_FOUND' };
      const members = this.listMembers(roomId);
      const target = members.find((m) => m.memberId === targetMemberId && m.status === 'active');
      if (!target) return { ok: false, code: 'TARGET_NOT_ACTIVE' };
      this.db
        .prepare('UPDATE rooms SET next_speaker_member_id = ?, updated_at = ? WHERE room_id = ?')
        .run(targetMemberId, ts, roomId);
      return { ok: true, nextSpeakerMemberId: targetMemberId };
    });
  }

  getActiveTurn(roomId) {
    const row = this.db
      .prepare(`
        SELECT * FROM room_turns
        WHERE room_id = ? AND status IN ('pending_dispatch', 'delivered', 'model_started', 'stop_unconfirmed')
        ORDER BY created_at DESC LIMIT 1
      `)
      .get(roomId);
    return row ? this._mapTurn(row) : null;
  }

  _mapTurn(row) {
    return {
      roomId: row.room_id,
      turnId: row.turn_id,
      generation: row.generation,
      memberId: row.member_id,
      memberInstanceId: row.member_instance_id,
      status: row.status,
      runId: row.run_id || null,
      dispatchMode: row.dispatch_mode,
      topicVersion: row.topic_version,
      membershipRevision: row.membership_revision,
      contextEpoch: row.context_epoch,
      inputThroughSeq: row.input_through_seq,
      candidateArtifactId: row.candidate_artifact_id || null,
      baseContentHash: row.base_content_hash || null,
      createdAt: row.created_at,
      updatedAt: row.updated_at,
    };
  }

  /**
   * 1. 事务准入预留（单入口调度核心）：
   * 原子校验 roomState、单执行许可、跨房间实例占用、预算余额，写入 reservation + pending_dispatch。
   */
  reserveTurnTx(roomId, { preferredMemberId = null, allowDirectedQa = true } = {}) {
    const ts = nowIso();
    return this.runInTransaction(() => {
      const room = this.getRoom(roomId);
      if (!room) return { ok: false, code: 'ROOM_NOT_FOUND', error: `房间不存在: ${roomId}` };
      if (room.roomState !== 'active') {
        return {
          ok: false,
          code: 'ROOM_NOT_ACTIVE',
          roomState: room.roomState,
          pauseReason: room.pauseReason,
        };
      }

      // 校验单执行许可
      const activeTurn = this.getActiveTurn(roomId);
      if (activeTurn) {
        return { ok: false, code: 'ROOM_BUSY', activeTurn };
      }

      // 校验预算余额（unlimited 跳过比较）
      if (!room.unlimited && room.turnsConsumed + room.turnsReserved >= room.turnLimit) {
        const reviewSummary = this._computeReviewSummary(room);
        this.db
          .prepare(`
            UPDATE rooms
            SET room_state = 'paused',
                pause_reason = 'turn_limit_reached',
                room_revision = room_revision + 1,
                updated_at = ?
            WHERE room_id = ?
          `)
          .run(ts, roomId);
        return {
          ok: false,
          code: 'TURN_LIMIT_EXHAUSTED',
          budget: {
            turnLimit: room.turnLimit,
            turnsConsumed: room.turnsConsumed,
            turnsReserved: room.turnsReserved,
          },
          reviewSummary,
        };
      }

      // 校验单次回合上限（主人发一句后，AI 最多连续自动聊 burstLimit 轮，用满后等主人再发一句自动清零）
      if (room.burstLimit > 0 && room.burstUsed >= room.burstLimit) {
        return {
          ok: false,
          code: 'BURST_LIMIT_REACHED',
          error: `本轮单次回合已用满 (${room.burstUsed}/${room.burstLimit})，请主人发言后继续`,
          budget: {
            turnLimit: room.turnLimit,
            turnsConsumed: room.turnsConsumed,
            turnsReserved: room.turnsReserved,
            burstLimit: room.burstLimit,
            burstUsed: room.burstUsed,
          },
        };
      }

      const activeMembers = this.listMembers(roomId).filter((m) => m.status === 'active');
      if (activeMembers.length === 0) {
        return { ok: false, code: 'NO_ACTIVE_MEMBERS' };
      }

      // 选人逻辑：有明确 @点名（directedCandidateId）时优先插队（主人点名必插队，不再被 round_robin 吞掉）
      let chosen = null;
      let usedDirected = false;
      let nextCursor = room.roundRobinCursor;
      const directedCandidateId = preferredMemberId || room.nextSpeakerMemberId;

      if (
        allowDirectedQa &&
        directedCandidateId &&
        room.consecutiveDirectedCount < Math.max(1, room.maxConsecutiveDirected)
      ) {
        const cand = activeMembers.find((m) => m.memberId === directedCandidateId);
        if (cand) {
          chosen = cand;
          usedDirected = true;
        }
      }

      if (!chosen) {
        const idx = room.roundRobinCursor % activeMembers.length;
        chosen = activeMembers[idx];
        nextCursor = (idx + 1) % activeMembers.length;
      }

      // 跨房间实例占用检查
      const busyElsewhere = this.db
        .prepare(`
          SELECT room_id, turn_id FROM room_turns
          WHERE member_instance_id = ?
            AND status IN ('pending_dispatch', 'delivered', 'model_started', 'stop_unconfirmed')
          LIMIT 1
        `)
        .get(chosen.memberInstanceId);
      if (busyElsewhere) {
        return {
          ok: false,
          code: 'MEMBER_INSTANCE_BUSY',
          memberId: chosen.memberId,
          occupiedByRoomId: busyElsewhere.room_id,
        };
      }

      const turnId = `turn_${Date.now().toString(36)}_${crypto.randomBytes(3).toString('hex')}`;
      const generation = 1;

      this.db
        .prepare(`
          INSERT INTO room_turns (
            room_id, turn_id, generation, member_id, member_instance_id,
            status, dispatch_mode, topic_version, membership_revision,
            context_epoch, input_through_seq, candidate_artifact_id,
            base_content_hash, created_at, updated_at
          ) VALUES (?, ?, ?, ?, ?, 'pending_dispatch', ?, ?, ?, ?, ?, ?, ?, ?, ?)
        `)
        .run(
          roomId,
          turnId,
          generation,
          chosen.memberId,
          chosen.memberInstanceId,
          chosen.executionMode,
          room.topicVersion,
          room.membershipRevision,
          room.contextEpoch,
          room.lastSeq,
          room.activeCandidateArtifactId,
          room.activeBaseContentHash,
          ts,
          ts,
        );

      this.db
        .prepare(`
          UPDATE rooms
          SET turns_reserved = turns_reserved + 1,
              burst_used = burst_used + 1,
              next_speaker_member_id = NULL,
              consecutive_directed_count = ?,
              round_robin_cursor = ?,
              updated_at = ?
          WHERE room_id = ?
        `)
        .run(
          usedDirected ? room.consecutiveDirectedCount + 1 : 0,
          nextCursor,
          ts,
          roomId,
        );

      return {
        ok: true,
        permit: {
          roomId,
          turnId,
          generation,
          memberId: chosen.memberId,
          memberInstanceId: chosen.memberInstanceId,
          executionMode: chosen.executionMode,
          host: chosen.host,
          topicVersion: room.topicVersion,
          membershipRevision: room.membershipRevision,
          contextEpoch: room.contextEpoch,
          inputThroughSeq: room.lastSeq,
          candidateArtifactId: room.activeCandidateArtifactId,
          baseContentHash: room.activeBaseContentHash,
          usedDirected,
        },
        room: this.getRoom(roomId),
      };
    });
  }

  /**
   * 2. 提交后外呼结果回写（delivered / model_started / dispatch_failed_unstarted / dispatch_ambiguous_lost）
   */
  recordDispatchOutcomeTx(roomId, turnId, generation, { outcome, runId = null, reason = '' }) {
    const ts = nowIso();
    return this.runInTransaction(() => {
      const row = this.db
        .prepare('SELECT * FROM room_turns WHERE room_id = ? AND turn_id = ? AND generation = ?')
        .get(roomId, turnId, generation);
      if (!row) return { ok: false, code: 'TURN_NOT_FOUND' };

      // 正式答复已先于回执抵达：幂等返回，绝不再扣额
      if (row.status === 'settled') {
        return { ok: true, idempotent: true, status: 'settled', room: this.getRoom(roomId) };
      }
      if (row.status === 'released' || row.status === 'cancelled') {
        return { ok: true, idempotent: true, status: row.status, room: this.getRoom(roomId) };
      }

      if (outcome === 'delivered') {
        // 单调状态机守卫：禁止 model_started / stop_unconfirmed 回退为 delivered
        if (row.status !== 'pending_dispatch') {
          return { ok: true, idempotent: true, status: row.status, room: this.getRoom(roomId) };
        }
        this.db
          .prepare(`
            UPDATE room_turns SET status = 'delivered', run_id = COALESCE(?, run_id), updated_at = ?
            WHERE room_id = ? AND turn_id = ? AND generation = ?
          `)
          .run(runId, ts, roomId, turnId, generation);
        return { ok: true, status: 'delivered', room: this.getRoom(roomId) };
      }

      if (outcome === 'model_started') {
        if (row.status === 'model_started') {
          return { ok: true, idempotent: true, status: 'model_started', room: this.getRoom(roomId) };
        }
        const shouldConsume = row.budget_state === 'reserved';
        this.db
          .prepare(`
            UPDATE room_turns
            SET status = 'model_started',
                budget_state = CASE WHEN budget_state = 'reserved' THEN 'consumed' ELSE budget_state END,
                run_id = COALESCE(?, run_id),
                updated_at = ?
            WHERE room_id = ? AND turn_id = ? AND generation = ?
          `)
          .run(runId, ts, roomId, turnId, generation);
        if (shouldConsume) {
          this.db
            .prepare(`
              UPDATE rooms
              SET turns_reserved = MAX(0, turns_reserved - 1),
                  turns_consumed = turns_consumed + 1,
                  updated_at = ?
              WHERE room_id = ?
            `)
            .run(ts, roomId);
        }
        return { ok: true, status: 'model_started', room: this.getRoom(roomId) };
      }

      if (outcome === 'dispatch_failed_unstarted') {
        const shouldRelease = row.budget_state === 'reserved';
        if (row.status === 'pending_dispatch' || row.status === 'delivered') {
          this.db
            .prepare(`
              UPDATE room_turns
              SET status = 'released',
                  budget_state = CASE WHEN budget_state = 'reserved' THEN 'released' ELSE budget_state END,
                  updated_at = ?
              WHERE room_id = ? AND turn_id = ? AND generation = ?
            `)
            .run(ts, roomId, turnId, generation);
          if (shouldRelease) {
            this.db
              .prepare(`
                UPDATE rooms SET turns_reserved = MAX(0, turns_reserved - 1), updated_at = ?
                WHERE room_id = ?
              `)
              .run(ts, roomId);
          }
        }
        return { ok: true, status: 'released', room: this.getRoom(roomId) };
      }

      if (outcome === 'dispatch_ambiguous_lost') {
        this.db
          .prepare(`
            UPDATE room_turns SET status = 'stop_unconfirmed', run_id = COALESCE(?, run_id), updated_at = ?
            WHERE room_id = ? AND turn_id = ? AND generation = ?
          `)
          .run(runId, ts, roomId, turnId, generation);
        this.db
          .prepare(`
            UPDATE rooms
            SET room_state = 'paused',
                pause_reason = ?,
                room_revision = room_revision + 1,
                updated_at = ?
            WHERE room_id = ?
          `)
          .run(reason || 'dispatch_ambiguous_lost', ts, roomId);
        return { ok: true, status: 'stop_unconfirmed', room: this.getRoom(roomId) };
      }

      return { ok: false, code: 'UNKNOWN_OUTCOME', error: `未知回执类型: ${outcome}` };
    });
  }

  /**
   * 3. 幂等单次结算正式答复（或主人发帖）：
   * 按 (roomId, turnId, generation) 去重；同内容返回原收据，冲突内容拒绝。
   * 单事务提交：正文 + 投票 + blockerOps + 权威 roomSeq + 回合完结 + 预算结算。
   */
  settleTurnReplyTx(roomId, {
    turnId = null,
    generation = 1,
    memberId,
    text,
    thinking = null,
    attachments = [],
    kind = 'post',
    channel = 'general',
    mentions = [],
    candidateArtifactId = null,
    baseContentHash = null,
    sourceArtifactHash = null,
    reviewDisposition = null,
    blockerOps = [],
    isOwnerMessage = false,
    beforeCommitHook = null,
  }) {
    const ts = nowIso();
    const payloadHash = sha256(
      JSON.stringify({
        memberId,
        text: String(text ?? ''),
        kind,
        channel,
        candidateArtifactId,
        baseContentHash,
        reviewDisposition,
        blockerOps,
      }),
    );

    return this.runInTransaction(() => {
      const room = this.getRoom(roomId);
      if (!room) return { ok: false, code: 'ROOM_NOT_FOUND', error: `房间不存在: ${roomId}` };
      if (room.roomState === 'closed') {
        return { ok: false, code: 'ROOM_CLOSED', error: '房间已关闭，禁止提交新消息' };
      }
      if (isOwnerMessage && !room.unlimited && room.turnsConsumed + room.turnsReserved >= room.turnLimit) {
        return {
          ok: false,
          code: 'TURN_LIMIT_EXHAUSTED',
          error: `总回合上限已用满 (${room.turnsConsumed}/${room.turnLimit})，请先在「编辑」中增加总回合上限`,
        };
      }
      if (!isOwnerMessage && !turnId) {
        return { ok: false, code: 'TURN_ID_REQUIRED', error: '非主人正式发言必须携带有效 turnId' };
      }

      if (!isOwnerMessage && turnId) {
        // 幂等去重检查
        const existingMsg = this.db
          .prepare(`
            SELECT * FROM room_messages
            WHERE room_id = ? AND turn_id = ? AND generation = ?
          `)
          .get(roomId, turnId, generation);

        if (existingMsg) {
          if (existingMsg.payload_hash === payloadHash) {
            return {
              ok: true,
              idempotent: true,
              receipt: {
                roomId,
                roomSeq: existingMsg.room_seq,
                turnId,
                generation,
                memberId: existingMsg.member_id,
              },
              room: this.getRoom(roomId),
            };
          }
          return {
            ok: false,
            code: 'CONFLICTING_DUPLICATE_REPLY',
            error: `回合 ${turnId}#${generation} 已有不同内容的正式答复`,
          };
        }

        const turnRow = this.db
          .prepare('SELECT * FROM room_turns WHERE room_id = ? AND turn_id = ? AND generation = ?')
          .get(roomId, turnId, generation);
        if (!turnRow) {
          return { ok: false, code: 'TURN_NOT_FOUND', error: `未知回合: ${turnId}` };
        }
        if (turnRow.member_id !== memberId) {
          return { ok: false, code: 'SPEAKER_MISMATCH', error: '发言者与执行许可不匹配' };
        }
        if (!ACTIVE_TURN_STATUSES.has(turnRow.status)) {
          return {
            ok: false,
            code: 'TURN_NOT_ACTIVE',
            error: `回合状态不可提交正式答复: ${turnRow.status}`,
          };
        }

        // 若预算仍处于 reserved（包括正式答复先于 model_started 或 stop_unconfirmed 迟到结算），同一事务内完成 reserved -> consumed
        if (turnRow.budget_state === 'reserved') {
          this.db
            .prepare(`
              UPDATE rooms
              SET turns_reserved = MAX(0, turns_reserved - 1),
                  turns_consumed = turns_consumed + 1,
                  updated_at = ?
              WHERE room_id = ?
            `)
            .run(ts, roomId);
        }

        this.db
          .prepare(`
            UPDATE room_turns
            SET status = 'settled',
                budget_state = CASE WHEN budget_state = 'reserved' THEN 'consumed' ELSE budget_state END,
                updated_at = ?
            WHERE room_id = ? AND turn_id = ? AND generation = ?
          `)
          .run(ts, roomId, turnId, generation);
      }

      // 候选稿与换稿检测
      const nextArtifactId = candidateArtifactId || room.activeCandidateArtifactId;
      const nextBaseHash = baseContentHash || room.activeBaseContentHash;
      const nextSourceHash = sourceArtifactHash || room.activeSourceArtifactHash;

      // 分配权威 room_seq
      const roomSeq = room.lastSeq + 1;
      const cleanMentions = Array.isArray(mentions)
        ? [...new Set(mentions.map((m) => String(m).trim()).filter(Boolean))]
        : [];
      const cleanBlockerOps = Array.isArray(blockerOps) ? blockerOps : [];
      const cleanAttachments = Array.isArray(attachments) ? attachments : [];

      this.db
        .prepare(`
          INSERT INTO room_messages (
            room_id, room_seq, turn_id, generation, member_id, kind, channel,
            text, thinking, attachments_json, mentions_json, candidate_artifact_id, base_content_hash,
            source_artifact_hash, review_disposition, blocker_ops_json,
            payload_hash, created_at
          ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        `)
        .run(
          roomId,
          roomSeq,
          turnId,
          turnId ? generation : null,
          memberId,
          kind,
          channel,
          String(text ?? ''),
          thinking ? String(thinking) : null,
          JSON.stringify(cleanAttachments),
          JSON.stringify(cleanMentions),
          nextArtifactId,
          nextBaseHash,
          nextSourceHash,
          reviewDisposition,
          JSON.stringify(cleanBlockerOps),
          payloadHash,
          ts,
        );

      // 应用 blockerOps
      for (const op of cleanBlockerOps) {
        if (!op || !op.blockerId) continue;
        const status = op.op === 'resolve' ? 'resolved' : op.op === 'dismiss' ? 'dismissed' : 'open';
        this.db
          .prepare(`
            INSERT INTO room_blockers (room_id, blocker_id, artifact_id, status, raised_by, summary, updated_at)
            VALUES (?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(room_id, blocker_id) DO UPDATE SET
              status = excluded.status,
              summary = CASE WHEN excluded.summary != '' THEN excluded.summary ELSE room_blockers.summary END,
              updated_at = excluded.updated_at
          `)
          .run(roomId, String(op.blockerId), nextArtifactId, status, memberId, String(op.summary || ''), ts);
      }

      // 合并点名意向：支持 @memberId 或 @displayName（群昵称）精准映射
      let nextSpeaker = room.nextSpeakerMemberId;
      const activeMembers = this.listMembers(roomId).filter((m) => m.status === 'active');
      const resolveMentionTarget = (raw) => {
        const key = String(raw || '').trim();
        if (!key) return null;
        const byId = activeMembers.find((m) => m.memberId === key);
        if (byId) return byId.memberId;
        const byName = activeMembers.find((m) => m.displayName === key);
        return byName ? byName.memberId : null;
      };
      let firstMention = null;
      for (const raw of cleanMentions) {
        const resolved = resolveMentionTarget(raw);
        if (resolved && resolved !== memberId) {
          firstMention = resolved;
          break;
        }
      }
      if (!firstMention) {
        // 兼容中文 @群昵称（例如 "@蓝汐 你好"、"@哈基猫 看看"）
        const txt = String(text ?? '');
        for (const m of activeMembers) {
          if (m.memberId === memberId) continue;
          if (m.displayName && txt.includes(`@${m.displayName}`)) {
            firstMention = m.memberId;
            break;
          }
        }
      }
      if (firstMention) {
        nextSpeaker = firstMention;
      }

      this.db
        .prepare(`
          UPDATE rooms
          SET last_seq = ?,
              active_candidate_artifact_id = ?,
              active_base_content_hash = ?,
              active_source_artifact_hash = ?,
              next_speaker_member_id = ?,
              burst_used = CASE WHEN ? = 1 THEN 0 ELSE burst_used END,
              consecutive_directed_count = CASE WHEN ? = 1 THEN 0 ELSE consecutive_directed_count END,
              updated_at = ?
          WHERE room_id = ?
        `)
        .run(roomSeq, nextArtifactId, nextBaseHash, nextSourceHash, nextSpeaker, isOwnerMessage ? 1 : 0, isOwnerMessage ? 1 : 0, ts, roomId);

      // 测试/故障注入钩子：若抛出异常，整个事务自动 ROLLBACK，无任何可见消息
      if (typeof beforeCommitHook === 'function') {
        beforeCommitHook();
      }

      const updatedRoom = this.getRoom(roomId);
      const reviewSummary = this._computeReviewSummary(updatedRoom);

      return {
        ok: true,
        idempotent: false,
        receipt: { roomId, roomSeq, turnId, generation: turnId ? generation : null, memberId },
        message: {
          roomId,
          seq: roomSeq,
          turnId,
          generation: turnId ? generation : null,
          agent: memberId,
          kind,
          channel,
          text: String(text ?? ''),
          thinking: thinking ? String(thinking) : null,
          attachments: cleanAttachments,
          mentions: cleanMentions,
          candidateArtifactId: nextArtifactId,
          baseContentHash: nextBaseHash,
          reviewDisposition,
          blockerOps: cleanBlockerOps,
          ts,
        },
        room: updatedRoom,
        reviewSummary,
      };
    });
  }

  /**
   * 4. 崩溃恢复：启动先核对所有未结算预留、许可与 STOP_UNCONFIRMED，不盲目释放或标 stopped。
   */
  recoverOnStartupTx() {
    const ts = nowIso();
    return this.runInTransaction(() => {
      const openTurns = this.db
        .prepare(`
          SELECT * FROM room_turns
          WHERE status IN ('pending_dispatch', 'delivered', 'model_started', 'stop_unconfirmed')
        `)
        .all();

      const pausedRooms = [];
      for (const t of openTurns) {
        this.db
          .prepare(`
            UPDATE room_turns SET status = 'stop_unconfirmed', updated_at = ?
            WHERE room_id = ? AND turn_id = ? AND generation = ?
          `)
          .run(ts, t.room_id, t.turn_id, t.generation);

        this.db
          .prepare(`
            UPDATE rooms
            SET room_state = 'paused',
                pause_reason = COALESCE(pause_reason, 'crash_recovery_reconciliation'),
                room_revision = room_revision + 1,
                updated_at = ?
            WHERE room_id = ? AND room_state = 'active'
          `)
          .run(ts, t.room_id);

        this.db.prepare(`INSERT OR REPLACE INTO room_checkpoints
          SELECT room_id,last_seq,?,? FROM rooms WHERE room_id=?`).run(t.turn_id,ts,t.room_id);
        pausedRooms.push({
          roomId: t.room_id,
          turnId: t.turn_id,
          generation: t.generation,
          memberId: t.member_id,
        });
      }
      return { ok: true, recoveredTurns: pausedRooms };
    });
  }

  /**
   * 主人控制入口（带 ownerRequestId 幂等与 expectedRoomRevision 乐观锁）。
   */
  applyRoomControlTx(roomId, {
    action,
    ownerVerified = false,
    ownerRequestId = null,
    expectedRoomRevision = null,
    params = {},
  }) {
    if (!ownerVerified) {
      return {
        ok: false,
        code: 'OWNER_VERIFICATION_REQUIRED',
        error: '主人控制操作必须来自已核实的主人身份',
      };
    }

    const ts = nowIso();
    return this.runInTransaction(() => {
      if (ownerRequestId) {
        const prev = this.db
          .prepare('SELECT result_json FROM room_control_audit WHERE room_id = ? AND owner_request_id = ?')
          .get(roomId, ownerRequestId);
        if (prev) {
          return { ...safeJsonParse(prev.result_json, { ok: true }), idempotent: true };
        }
      }

      const room = this.getRoom(roomId);
      if (!room) return { ok: false, code: 'ROOM_NOT_FOUND', error: `房间不存在: ${roomId}` };

      if (expectedRoomRevision !== null && expectedRoomRevision !== undefined) {
        if (Number(expectedRoomRevision) !== room.roomRevision) {
          return {
            ok: false,
            code: 'ROOM_REVISION_MISMATCH',
            expected: Number(expectedRoomRevision),
            actual: room.roomRevision,
          };
        }
      }

      let result = { ok: true, action };
      const cancelActive = () => {
        const activeRow = this.db
          .prepare(`
            SELECT * FROM room_turns
            WHERE room_id = ? AND status IN ('pending_dispatch', 'delivered', 'model_started', 'stop_unconfirmed')
            ORDER BY created_at DESC LIMIT 1
          `)
          .get(roomId);
        if (activeRow) {
          this.db
            .prepare(`
              UPDATE room_turns
              SET status = 'cancelled',
                  budget_state = CASE WHEN budget_state = 'reserved' THEN 'released' ELSE budget_state END,
                  updated_at = ?
              WHERE room_id = ? AND turn_id = ? AND generation = ?
            `)
            .run(ts, roomId, activeRow.turn_id, activeRow.generation);
          if (activeRow.budget_state === 'reserved') {
            this.db
              .prepare('UPDATE rooms SET turns_reserved = MAX(0, turns_reserved - 1), updated_at = ? WHERE room_id = ?')
              .run(ts, roomId);
          }
          result.cancelledTurnId = activeRow.turn_id;
        }
      };
      if (action === 'pause') {
        this.db
          .prepare(`
            UPDATE rooms SET room_state = 'paused', pause_reason = ?, room_revision = room_revision + 1, updated_at = ?
            WHERE room_id = ?
          `)
          .run(params.reason || 'owner_paused', ts, roomId);
      } else if (action === 'resume') {
        if (room.roomState === 'closed') {
          return { ok: false, code: 'ROOM_CLOSED', error: '已关闭房间禁止恢复' };
        }
        // Only explicit owner resume can fence a turn left behind by a crash.
        const old = this.getActiveTurn(roomId);
        if (old?.status === 'stop_unconfirmed' &&
            (this.db.prepare('SELECT interrupted_turn FROM room_checkpoints WHERE room_id=?').get(roomId)?.interrupted_turn === old.turnId || room.pauseReason === 'crash_recovery_reconciliation')) {
          cancelActive();
          this.db.prepare(`UPDATE rooms SET burst_used=MAX(0,burst_used-1),
            next_speaker_member_id=COALESCE(next_speaker_member_id,?) WHERE room_id=?`).run(old.memberId,roomId);
        }
        this.db
          .prepare(`
            UPDATE rooms SET room_state = 'active', pause_reason = NULL, room_revision = room_revision + 1, updated_at = ?
            WHERE room_id = ?
          `)
          .run(ts, roomId);
      } else if (action === 'close') {
        this.db
          .prepare(`
            UPDATE rooms SET room_state = 'closed', pause_reason = 'owner_closed', room_revision = room_revision + 1, updated_at = ?
            WHERE room_id = ?
          `)
          .run(ts, roomId);
      } else if (action === 'set_limit') {
        const isUnlimited = params.turnLimit === 'unlimited' || params.turnLimit === null;
        if (isUnlimited && !params.unlimitedConfirmed) {
          return { ok: false, code: 'UNLIMITED_REQUIRES_OWNER_CONFIRM' };
        }
        const nextLimit = isUnlimited ? null : Math.max(MIN_SHARED_TURN_LIMIT, Number(params.turnLimit) || 2);
        this.db
          .prepare(`
            UPDATE rooms SET turn_limit = ?, unlimited_confirmed = ?, room_revision = room_revision + 1, updated_at = ?
            WHERE room_id = ?
          `)
          .run(nextLimit, isUnlimited ? 1 : 0, ts, roomId);
      } else if (action === 'add_turns') {
        const delta = Math.max(1, Number(params.delta) || 1);
        this.db
          .prepare(`
            UPDATE rooms
            SET turn_limit = CASE WHEN turn_limit IS NULL THEN NULL ELSE turn_limit + ? END,
                room_revision = room_revision + 1,
                updated_at = ?
            WHERE room_id = ?
          `)
          .run(delta, ts, roomId);
      } else if (action === 'cancel_turn') {
        cancelActive();
        this.db
          .prepare('UPDATE rooms SET room_revision = room_revision + 1, updated_at = ? WHERE room_id = ?')
          .run(ts, roomId);
      } else if (action === 'set_review_policy') {
        this.db
          .prepare(`
            UPDATE rooms SET review_policy_json = ?, room_revision = room_revision + 1, updated_at = ?
            WHERE room_id = ?
          `)
          .run(JSON.stringify(params.reviewPolicy || {}), ts, roomId);
      } else {
        return { ok: false, code: 'UNSUPPORTED_ACTION', error: `不支持的控制操作: ${action}` };
      }

      if (action === 'pause' || action === 'close') {
        this.db.prepare(`INSERT INTO room_checkpoints(room_id,through_seq,saved_at)
          VALUES (?,?,?) ON CONFLICT(room_id) DO UPDATE SET through_seq=excluded.through_seq,
          saved_at=excluded.saved_at`).run(roomId,room.lastSeq,ts);
      }
      result.room = this.getRoom(roomId);
      if (ownerRequestId) {
        this.db
          .prepare(`
            INSERT INTO room_control_audit (room_id, owner_request_id, action, result_json, created_at)
            VALUES (?, ?, ?, ?, ?)
          `)
          .run(roomId, ownerRequestId, action, JSON.stringify(result), ts);
      }
      return result;
    });
  }

  readMessages(roomId, { sinceSeq = 0, channel = null, limit = 100 } = {}) {
    const lim = Math.max(1, Math.min(500, Number(limit) || 100));
    const rows = channel
      ? this.db
          .prepare(`
            SELECT * FROM room_messages
            WHERE room_id = ? AND room_seq > ? AND channel = ?
            ORDER BY room_seq ASC LIMIT ?
          `)
          .all(roomId, Number(sinceSeq) || 0, channel, lim)
      : this.db
          .prepare(`
            SELECT * FROM room_messages
            WHERE room_id = ? AND room_seq > ?
            ORDER BY room_seq ASC LIMIT ?
          `)
          .all(roomId, Number(sinceSeq) || 0, lim);

    return rows.map((r) => ({
      seq: r.room_seq,
      ts: r.created_at,
      agent: r.member_id,
      kind: r.kind,
      channel: r.channel,
      text: r.text,
      thinking: r.thinking || null,
      attachments: safeJsonParse(r.attachments_json, []),
      mentions: safeJsonParse(r.mentions_json, []),
      turnId: r.turn_id || null,
      generation: r.generation ?? null,
      candidateArtifactId: r.candidate_artifact_id || null,
      baseContentHash: r.base_content_hash || null,
      sourceArtifactHash: r.source_artifact_hash || null,
      reviewDisposition: r.review_disposition || null,
      blockerOps: safeJsonParse(r.blocker_ops_json, []),
    }));
  }

  /**
   * 核算当前候选稿的评审状态（换稿重审、离线不自动缩小必审名单、按 blockerId 跟踪）。
   */
  evaluateReviewStatus(roomId) {
    const room = this.getRoom(roomId);
    if (!room) return null;
    return this._computeReviewSummary(room);
  }

  _computeReviewSummary(room) {
    const policy = room.reviewPolicy || {};
    const requiredReviewers = Array.isArray(policy.requiredReviewers) ? policy.requiredReviewers : [];
    const artifactId = room.activeCandidateArtifactId;
    const baseHash = room.activeBaseContentHash;

    const approvedBy = new Set();
    const changesRequestedBy = new Set();
    if (artifactId && baseHash) {
      const rows = this.db
        .prepare(`
          SELECT member_id, review_disposition FROM room_messages
          WHERE room_id = ? AND candidate_artifact_id = ? AND base_content_hash = ?
            AND review_disposition IS NOT NULL
          ORDER BY room_seq ASC
        `)
        .all(room.roomId, artifactId, baseHash);
      for (const r of rows) {
        if (r.review_disposition === 'approve') {
          approvedBy.add(r.member_id);
          changesRequestedBy.delete(r.member_id);
        } else if (r.review_disposition === 'request_changes') {
          changesRequestedBy.add(r.member_id);
          approvedBy.delete(r.member_id);
        }
      }
    }

    const missingReviewers = requiredReviewers.filter(
      (id) => !approvedBy.has(id) && !changesRequestedBy.has(id),
    );
    const openBlockers = this.db
      .prepare("SELECT blocker_id, summary, raised_by FROM room_blockers WHERE room_id = ? AND status = 'open'")
      .all(room.roomId);

    const readyForOwnerReview =
      Boolean(artifactId && baseHash) &&
      missingReviewers.length === 0 &&
      changesRequestedBy.size === 0 &&
      openBlockers.length === 0;

    return {
      candidateArtifactId: artifactId,
      baseContentHash: baseHash,
      requiredReviewers,
      approvedBy: [...approvedBy],
      changesRequestedBy: [...changesRequestedBy],
      missingReviewers,
      openBlockers,
      readyForOwnerReview,
    };
  }

  /**
   * 可选、可重建的脱敏 board.jsonl 导出。
   * 导出失败绝不影响事务库，且可随时从事务库全量重建。
   */
  updateRoomSettings(roomId, { title = null, turnLimit = undefined, burstLimit = undefined, modelTier = undefined } = {}) {
    const ts = nowIso();
    return this.runInTransaction(() => {
      const room = this.getRoom(roomId);
      if (!room) return { ok: false, code: 'ROOM_NOT_FOUND', error: `房间不存在: ${roomId}` };
      const nextTitle = title !== null && String(title).trim() ? String(title).trim().slice(0, 80) : room.title;
      let nextTurnLimit = room.turnLimit;
      if (turnLimit !== undefined && turnLimit !== null && turnLimit !== '') {
        nextTurnLimit = Math.max(MIN_SHARED_TURN_LIMIT, Number(turnLimit) || room.turnLimit || 8);
      }
      let nextBurstLimit = room.burstLimit;
      if (burstLimit !== undefined && burstLimit !== null && burstLimit !== '') {
        nextBurstLimit = Math.max(1, Number(burstLimit) || room.burstLimit || 4);
      }
      const nextModelTier = modelTier === 'work' ? 'work' : (modelTier === 'cheap' ? 'cheap' : room.modelTier);
      // 如果原房间因总回合耗尽暂停，加额后自动恢复 active
      const shouldUnpause =
        room.roomState === 'paused' &&
        room.pauseReason === 'turn_limit_reached' &&
        (nextTurnLimit === null || room.turnsConsumed + room.turnsReserved < nextTurnLimit);
      this.db
        .prepare(`
          UPDATE rooms
          SET title = ?,
              turn_limit = ?,
              burst_limit = ?,
              model_tier = ?,
              room_state = CASE WHEN ? = 1 THEN 'active' ELSE room_state END,
              pause_reason = CASE WHEN ? = 1 THEN NULL ELSE pause_reason END,
              room_revision = room_revision + 1,
              updated_at = ?
          WHERE room_id = ?
        `)
        .run(nextTitle, nextTurnLimit, nextBurstLimit, nextModelTier, shouldUnpause ? 1 : 0, shouldUnpause ? 1 : 0, ts, roomId);
      return { ok: true, room: this.getRoom(roomId) };
    });
  }

  renameMember(roomId, memberId, displayName) {
    const clean = String(displayName || '').trim().slice(0, 32);
    if (!clean) return { ok: false, code: 'EMPTY_NAME', error: '成员名称不能为空' };
    const ts = nowIso();
    return this.runInTransaction(() => {
      const existing = this.db
        .prepare('SELECT 1 FROM room_members WHERE room_id = ? AND member_id = ?')
        .get(roomId, memberId);
      if (!existing) return { ok: false, code: 'MEMBER_NOT_FOUND', error: `成员不存在: ${memberId}` };
      this.db
        .prepare('UPDATE room_members SET display_name = ?, updated_at = ? WHERE room_id = ? AND member_id = ?')
        .run(clean, ts, roomId, memberId);
      return { ok: true, memberId, displayName: clean };
    });
  }

  togglePinRoom(roomId) {
    const ts = nowIso();
    return this.runInTransaction(() => {
      const room = this.getRoom(roomId);
      if (!room) return { ok: false, code: 'ROOM_NOT_FOUND', error: `房间不存在: ${roomId}` };
      const nextPinned = room.pinned ? 0 : 1;
      this.db
        .prepare('UPDATE rooms SET pinned = ?, updated_at = ? WHERE room_id = ?')
        .run(nextPinned, ts, roomId);
      return { ok: true, pinned: Boolean(nextPinned), room: this.getRoom(roomId) };
    });
  }

  deleteRoom(roomId) {
    return this.runInTransaction(() => {
      const room = this.getRoom(roomId);
      if (!room) return { ok: false, code: 'ROOM_NOT_FOUND', error: `房间不存在: ${roomId}` };
      this.db.prepare('DELETE FROM rooms WHERE room_id = ?').run(roomId);
      return { ok: true, deletedRoomId: roomId };
    });
  }

  exportBoardJsonl(roomId, targetPath, { writeFileFn = null } = {}) {
    const rows = this.db
      .prepare('SELECT * FROM room_messages WHERE room_id = ? ORDER BY room_seq ASC')
      .all(roomId);
    const messages = rows.map((r) => ({
      seq: r.room_seq,
      ts: r.created_at,
      agent: r.member_id,
      kind: r.kind,
      channel: r.channel,
      text: r.text,
      thinking: r.thinking || null,
      attachments: safeJsonParse(r.attachments_json, []),
      mentions: safeJsonParse(r.mentions_json, []),
      turnId: r.turn_id || null,
      generation: r.generation ?? null,
      candidateArtifactId: r.candidate_artifact_id || null,
      baseContentHash: r.base_content_hash || null,
      sourceArtifactHash: r.source_artifact_hash || null,
      reviewDisposition: r.review_disposition || null,
      blockerOps: safeJsonParse(r.blocker_ops_json, []),
    }));
    const lines = messages.map((m) => JSON.stringify(m)).join('\n') + (messages.length ? '\n' : '');
    const writer = writeFileFn || ((p, content) => {
      fs.mkdirSync(path.dirname(p), { recursive: true });
      fs.writeFileSync(p, content, 'utf8');
    });
    writer(targetPath, lines);
    return { ok: true, count: messages.length, path: targetPath };
  }
}
