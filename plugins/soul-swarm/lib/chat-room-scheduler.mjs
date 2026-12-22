/**
 * AgentSoul Chat Room — 单入口房间调度器
 *
 * 所有可能启动 AI 回合的入口（发帖点名、加人、人工催促、后台扫描、恢复）
 * 必须统一收口到 `scheduleRoom(roomId, opts)`，确保单执行许可与预算安全。
 */

export class ChatRoomScheduler {
  /**
   * @param {object} opts
   * @param {import('./chat-room-store.mjs').ChatRoomStore} opts.store
   * @param {Function} [opts.dispatchFn] async (permit, context) => { delivered, modelStarted, runId, ambiguousLost, error }
   * @param {Function} [opts.onEvent] (event) => void  // 仅在事务提交成功后触发 SSE
   */
  constructor({ store, dispatchFn = null, onEvent = null }) {
    this.store = store;
    this.dispatchFn = dispatchFn;
    this.onEvent = onEvent;
    this._roomLocks = new Map();
  }

  /**
   * 按 roomId 串行化调度请求，防止并发点名/后台扫描/催促撞车。
   */
  async _withRoomLock(roomId, fn) {
    const prev = this._roomLocks.get(roomId) || Promise.resolve();
    let release;
    const next = new Promise((resolve) => {
      release = resolve;
    });
    const chain = prev.then(() => next);
    this._roomLocks.set(roomId, chain);
    await prev;
    try {
      return await fn();
    } finally {
      release();
      if (this._roomLocks.get(roomId) === chain) {
        this._roomLocks.delete(roomId);
      }
    }
  }

  /**
   * 单入口调度：
   * 1. 在 SQLite 事务内准入预留（校验状态/空闲槽/跨房间占用/余额）
   * 2. 事务提交后再调用宿主适配器外呼
   * 3. 回写 delivered / model_started / failed / ambiguous_lost
   */
  async scheduleRoom(roomId, { preferredMemberId = null, trigger = 'manual', allowDirectedQa = true } = {}) {
    return this._withRoomLock(roomId, async () => {
      const reserved = this.store.reserveTurnTx(roomId, {
        preferredMemberId,
        allowDirectedQa,
      });

      if (!reserved.ok) {
        if (reserved.code === 'TURN_LIMIT_EXHAUSTED') {
          this._emit({
            type: 'chat_room.budget_exhausted',
            roomId,
            budget: reserved.budget,
            reviewSummary: reserved.reviewSummary,
          });
        }
        return { ok: false, dispatched: false, trigger, ...reserved };
      }

      const { permit } = reserved;
      this._emit({ type: 'chat_room.turn_reserved', roomId, permit, trigger });

      // manual 模式：不自动外呼宿主，等待人工/外部接力提交带 turnId 的正式答复
      if (permit.executionMode === 'manual' || !this.dispatchFn) {
        this.store.recordDispatchOutcomeTx(roomId, permit.turnId, permit.generation, {
          outcome: 'delivered',
          runId: `manual:${permit.turnId}`,
        });
        return {
          ok: true,
          dispatched: true,
          manual: true,
          permit,
          room: this.store.getRoom(roomId),
        };
      }

      // 事务已提交，再外呼宿主适配器
      try {
        const res = await this.dispatchFn(permit, { trigger, room: reserved.room });
        if (res && res.ambiguousLost) {
          const out = this.store.recordDispatchOutcomeTx(roomId, permit.turnId, permit.generation, {
            outcome: 'dispatch_ambiguous_lost',
            runId: res.runId || null,
            reason: res.error || 'dispatch_ambiguous_lost',
          });
          if (!out.idempotent) {
            this._emit({
              type: 'chat_room.paused_for_reconciliation',
              roomId,
              turnId: permit.turnId,
              reason: res.error || 'dispatch_ambiguous_lost',
            });
          }
          return { ok: false, dispatched: true, ambiguousLost: true, permit, room: out.room };
        }

        if (res && res.delivered === false && !res.modelStarted) {
          const out = this.store.recordDispatchOutcomeTx(roomId, permit.turnId, permit.generation, {
            outcome: 'dispatch_failed_unstarted',
            reason: res.error || 'dispatch_failed',
          });
          return {
            ok: false,
            dispatched: false,
            released: true,
            error: res.error || 'dispatch_failed',
            permit,
            room: out.room,
          };
        }

        if (res && res.delivered) {
          this.store.recordDispatchOutcomeTx(roomId, permit.turnId, permit.generation, {
            outcome: 'delivered',
            runId: res.runId || null,
          });
        }
        if (res && res.modelStarted) {
          this.store.recordDispatchOutcomeTx(roomId, permit.turnId, permit.generation, {
            outcome: 'model_started',
            runId: res.runId || null,
          });
        }

        return {
          ok: true,
          dispatched: true,
          permit,
          runId: res?.runId || null,
          room: this.store.getRoom(roomId),
        };
      } catch (err) {
        // 未能确认是否送达宿主：保守按 ambiguousLost 处理，保留预留并暂停，禁止盲重发
        const out = this.store.recordDispatchOutcomeTx(roomId, permit.turnId, permit.generation, {
          outcome: 'dispatch_ambiguous_lost',
          reason: err?.message || String(err),
        });
        if (!out.idempotent) {
          this._emit({
            type: 'chat_room.paused_for_reconciliation',
            roomId,
            turnId: permit.turnId,
            reason: err?.message || String(err),
          });
        }
        return {
          ok: false,
          dispatched: true,
          ambiguousLost: true,
          error: err?.message || String(err),
          permit,
          room: out.room,
        };
      }
    });
  }

  /**
   * 结算正式答复：事务提交成功后才推 SSE 与可选导出 board.jsonl。
   */
  settleReply(roomId, replyPayload, { boardExportPath = null, writeFileFn = null } = {}) {
    const res = this.store.settleTurnReplyTx(roomId, replyPayload);
    if (!res.ok) return res;

    if (!res.idempotent) {
      this._emit({
        type: 'chat_room.message_committed',
        roomId,
        message: res.message,
        reviewSummary: res.reviewSummary,
      });

      if (boardExportPath) {
        try {
          this.store.exportBoardJsonl(roomId, boardExportPath, { writeFileFn });
        } catch (exportErr) {
          // 导出失败绝不影响事务库已提交状态，也不重复扣费
          res.boardExportWarning = exportErr?.message || String(exportErr);
        }
      }
    }
    return res;
  }

  _emit(event) {
    if (typeof this.onEvent === 'function') {
      try {
        this.onEvent(event);
      } catch {
        // ignore listener error
      }
    }
  }
}
