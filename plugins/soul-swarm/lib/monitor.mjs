// monitor.mjs —— 7 类 attention 异常派生监视器 + 工程师行为监督闭环 + Swarm v2 静默破僵看门狗（@coordinator [stall]）。
import crypto from 'node:crypto';
import {
  DEFAULT_SUPERVISION_CONFIG,
  inspectEngineerTrace,
  buildSupervisionPrompt,
} from './behavior-watchdog.mjs';

export const ATTENTION_KINDS = Object.freeze([
  'stuck',
  'loop',
  'failure',
  'quota',
  'decision',
  'review',
  'fyi',
]);

function normalizeTextForLoop(text) {
  return String(text || '')
    .toLowerCase()
    .replace(/\s+/g, ' ')
    .replace(/[0-9]{4,}/g, '#')
    .trim()
    .slice(0, 240);
}

function ensureSupervisionState(member, nowMs) {
  if (!member.meta || typeof member.meta !== 'object') member.meta = {};
  const sup = member.meta.supervision;
  if (!sup || typeof sup !== 'object') return null;
  if (!sup.state || typeof sup.state !== 'object') {
    sup.state = {
      paused: false,
      sinceSeq: 0,
      lastReportAtMs: Date.parse(member.createdAt || '') || nowMs,
      lastNudgeAtMs: 0,
      lastNudgeSeq: 0,
      lastNudgeSteps: 0,
      nudgeCount: 0,
      escalated: false,
      lastCheckedAt: null,
      lastVerdict: null,
      history: [],
    };
  }
  return sup;
}

export class SwarmMonitor {
  constructor({
    swarmId,
    roster,
    board,
    plan = null,
    coordinatorName = 'coordinator',
    stallWatchdog = false,
    probeHostStatus = null,
    readHostTrace = null,
    injectNudge = null,
    breakTurn = null,
    onAttention = null,
    onSupervisionAction = null,
    onMemberWaiting = null,
    onStall = null,
    stuckMs = 5 * 60 * 1000,
    stallMs = null,
    loopRepeatThreshold = 3,
    clock = () => Date.now(),
  }) {
    this.swarmId = swarmId;
    this.roster = roster;
    this.board = board;
    this.plan = plan;
    this.coordinatorName = String(coordinatorName || 'coordinator').trim() || 'coordinator';
    this.stallWatchdog = Boolean(stallWatchdog);
    this.probeHostStatus = probeHostStatus;
    this.readHostTrace = readHostTrace;
    this.injectNudge = injectNudge;
    this.breakTurn = breakTurn;
    this.onAttention = onAttention;
    this.onSupervisionAction = onSupervisionAction;
    this.onMemberWaiting = onMemberWaiting;
    this.onStall = onStall;
    this.stuckMs = Math.max(1000, Number(stuckMs) || 5 * 60 * 1000);
    this.stallMs = Math.max(1000, Number(stallMs || stuckMs) || this.stuckMs);
    this.loopRepeatThreshold = Math.max(2, Number(loopRepeatThreshold) || 3);
    this.clock = clock;

    /** @type {Array<object>} */
    this.attentions = [];
    /** @type {Map<string, object>} dedupKey -> attention */
    this._activeByDedup = new Map();
    this._lastStallBoardSeq = -1;
    this._lastStallAlertAtMs = 0;
  }

  raise({ kind, agent, parent = null, summary, detail = null, dedupKey = null, severity = null }) {
    const k = ATTENTION_KINDS.includes(kind) ? kind : 'fyi';
    const ag = String(agent || 'swarm').trim();
    const key = dedupKey || (k + ':' + ag + ':' + String(summary || '').slice(0, 80));

    const existing = this._activeByDedup.get(key);
    if (existing && !existing.acked) {
      existing.occurrences += 1;
      existing.lastSeenAt = new Date(this.clock()).toISOString();
      if (detail) existing.detail = detail;
      return { created: false, attention: existing };
    }

    const sev = severity || (
      k === 'failure' || k === 'quota' || k === 'decision' ? 'high'
        : k === 'stuck' || k === 'loop' || k === 'review' ? 'medium'
          : 'low'
    );
    const nowIso = new Date(this.clock()).toISOString();
    const att = {
      id: 'att_' + this.clock().toString(36) + '_' + crypto.randomBytes(3).toString('hex'),
      swarmId: this.swarmId,
      kind: k,
      severity: sev,
      agent: ag,
      parent: parent || (this.roster.get(ag)?.parent ?? null),
      summary: String(summary || k).slice(0, 300),
      detail: detail || null,
      dedupKey: key,
      occurrences: 1,
      createdAt: nowIso,
      lastSeenAt: nowIso,
      acked: false,
      ackedAt: null,
      ackedBy: null,
    };

    this.attentions.push(att);
    if (this.attentions.length > 500) {
      this.attentions = this.attentions.slice(-500);
    }
    this._activeByDedup.set(key, att);

    if (typeof this.onAttention === 'function') {
      try { this.onAttention(att); } catch {}
    }
    return { created: true, attention: att };
  }

  ack(attentionId, ackedBy = 'chair') {
    const id = String(attentionId || '').trim();
    const hit = this.attentions.find((a) => a.id === id);
    if (!hit) return null;
    hit.acked = true;
    hit.ackedAt = new Date(this.clock()).toISOString();
    hit.ackedBy = String(ackedBy || 'chair');
    if (this._activeByDedup.get(hit.dedupKey) === hit) {
      this._activeByDedup.delete(hit.dedupKey);
    }
    return hit;
  }

  list({ includeAcked = false, kind = null, parent = null } = {}) {
    return this.attentions.filter((a) => {
      if (!includeAcked && a.acked) return false;
      if (kind && a.kind !== kind) return false;
      if (parent !== null && parent !== undefined && a.parent !== parent) return false;
      return true;
    });
  }

  /**
   * 静默破僵看门狗（Stall Monitor）：
   * 1) 若存在处于 working 超过 stallMs 无任何进展的成员，或
   * 2) 全部非协调者成员均已休眠/停止、但 plan 仍有未完成任务且板报静默超过 stallMs，
   * 自动向 coordinator 发出 `@coordinator [stall]` 破僵信号（带去重防刷屏）。
   */
  async checkStall({ force = false, stallMs = null } = {}) {
    const now = this.clock();
    const thresholdMs = Math.max(1000, Number(stallMs) || this.stallMs);
    const activeMembers = this.roster.list({ includeKilled: false }).filter((m) => !m.away && !m.meta?.roundtableAway);
    if (activeMembers.length === 0) {
      return { stalled: false, reason: 'no_active_members' };
    }

    const latestEntry = this.board.entries.length ? this.board.entries[this.board.entries.length - 1] : null;
    const latestBoardMs = latestEntry ? (Date.parse(latestEntry.time || '') || 0) : 0;
    const earliestMemberMs = activeMembers.reduce((min, m) => {
      const t = Date.parse(m.lastActivityAt || m.createdAt || '') || now;
      return Math.min(min, t);
    }, now);
    const refBoardMs = latestBoardMs || earliestMemberMs;
    const boardSilentMs = Math.max(0, now - refBoardMs);

    const stalledWorking = [];
    for (const m of activeMembers) {
      if (m.status !== 'working') continue;
      const lastMs = Date.parse(m.lastActivityAt || m.createdAt || '') || now;
      const idleMs = Math.max(0, now - lastMs);
      if (idleMs >= thresholdMs) {
        stalledWorking.push({ name: m.name, role: m.role, status: m.status, idleMs });
      }
    }

    const workingCount = activeMembers.filter((m) => m.status === 'working' || m.status === 'spawning').length;
    const hasUnfinishedPlan = Boolean(this.plan && typeof this.plan.hasUnfinishedWork === 'function' && this.plan.hasUnfinishedWork());
    const allIdleWithWork = workingCount === 0 && hasUnfinishedPlan && boardSilentMs >= thresholdMs;

    if (!force && stalledWorking.length === 0 && !allIdleWithWork) {
      return {
        stalled: false,
        boardSilentMs,
        workingCount,
        hasUnfinishedPlan,
      };
    }

    // 同一 boardSeq 窗口内去重，避免每次 tick 刷屏
    const curSeq = this.board.seq;
    if (!force && this._lastStallBoardSeq === curSeq && (now - this._lastStallAlertAtMs) < thresholdMs) {
      return {
        stalled: true,
        deduped: true,
        boardSilentMs,
        stalledMembers: stalledWorking,
      };
    }

    this._lastStallBoardSeq = curSeq;
    this._lastStallAlertAtMs = now;

    const reason = stalledWorking.length > 0
      ? `成员 ${stalledWorking.map((s) => '@' + s.name).join(', ')} 处于 working 静默超时 (${Math.round(stalledWorking[0].idleMs / 1000)}s >= ${Math.round(thresholdMs / 1000)}s)`
      : `全员休眠但作战总览仍有未完成任务，消息板已静默 ${Math.round(boardSilentMs / 1000)}s`;

    const coordinator = this.coordinatorName || 'coordinator';
    const text = `@${coordinator} [stall] 蜂群静默超时破僵告警：${reason}。请检查成员状态并定向唤醒、纠偏或热切模型。`;

    const raised = this.raise({
      kind: 'stuck',
      agent: stalledWorking[0]?.name || coordinator,
      parent: coordinator,
      summary: `[stall] ${reason}`,
      detail: {
        stallSignal: true,
        coordinator,
        boardSilentMs,
        boardSeq: curSeq,
        stalledMembers: stalledWorking,
        allIdleWithWork,
      },
      dedupKey: `stall:${this.swarmId}:${curSeq}`,
      severity: 'high',
    });

    let emitted = null;
    if (typeof this.onStall === 'function') {
      try {
        emitted = await this.onStall({
          swarmId: this.swarmId,
          coordinator,
          reason,
          text,
          boardSilentMs,
          boardSeq: curSeq,
          stalledMembers: stalledWorking,
          allIdleWithWork,
          attention: raised.attention,
        });
      } catch {}
    }
    // 更新去重水位至 onStall 自身发帖后的最新 board.seq，防止看门狗因自身发帖而二次误触发
    this._lastStallBoardSeq = this.board.seq;
    this._lastStallAlertAtMs = this.clock();

    return {
      stalled: true,
      deduped: false,
      coordinator,
      reason,
      text,
      boardSilentMs,
      stalledMembers: stalledWorking,
      allIdleWithWork,
      attention: raised.attention,
      emitted,
    };
  }

  /**
   * 针对单个受监督成员（如三级执行工程师）执行行为轨迹体检与渐进提示注入。
   * 返回 { checked, triggered, action: 'none'|'cooldown'|'nudged'|'escalated'|'unsupported', verdict, injection }。
   */
  async superviseMember(member, { hostStatus = null, force = false, injectNow = true, customPrompt = '' } = {}) {
    const now = this.clock();
    const sup = ensureSupervisionState(member, now);
    if (!sup || sup.enabled === false) {
      return { checked: false, reason: 'supervision_disabled' };
    }
    if (sup.state.paused && !force) {
      return { checked: false, reason: 'supervision_paused' };
    }
    if (member.killed || member.host === 'external') {
      return { checked: false, reason: 'member_not_supervisable' };
    }

    const cfg = { ...DEFAULT_SUPERVISION_CONFIG, ...(sup.config || {}) };
    const st = sup.state;

    // 1. 拉取宿主最新会话轨迹
    let trace = { ok: true, events: [] };
    if (typeof this.readHostTrace === 'function' && member.sessionId) {
      try {
        trace = await this.readHostTrace(member, cfg.tailFrames);
      } catch (e) {
        trace = { ok: false, events: [], error: String((e && e.message) || e) };
      }
    }

    const effectiveHostStatus = hostStatus || (member.status === 'working' ? 'running' : 'idle');
    const lastActivityAtMs = Date.parse(member.lastActivityAt || member.createdAt || '') || now;

    // 2. 执行五维纯函数行为诊断
    const verdict = inspectEngineerTrace({
      events: Array.isArray(trace.events) ? trace.events : [],
      hostStatus: effectiveHostStatus,
      sinceSeq: st.sinceSeq || 0,
      lastReportAtMs: st.lastReportAtMs || lastActivityAtMs,
      lastActivityAtMs,
      nowMs: now,
      config: cfg,
    });

    // 若轨迹里已出现新汇报工具调用，自动推进水位并清零提醒计数
    if (verdict.metrics.lastReportSeq > (st.sinceSeq || 0)) {
      st.sinceSeq = verdict.metrics.lastReportSeq;
      st.lastReportAtMs = now;
      st.nudgeCount = 0;
      st.escalated = false;
    }

    st.lastCheckedAt = new Date(now).toISOString();
    st.lastVerdict = {
      triggered: verdict.triggered,
      primaryKind: verdict.primary ? verdict.primary.kind : null,
      primarySummary: verdict.primary ? verdict.primary.summary : null,
      signalCount: verdict.signals.length,
      metrics: verdict.metrics,
    };

    if (!verdict.triggered && !force) {
      await this.roster.update(member.name, { meta: { supervision: sup }, keepActivityTime: true });
      return { checked: true, triggered: false, action: 'none', verdict };
    }

    const primary = verdict.primary || {
      kind: 'manual_check',
      severity: 'medium',
      summary: '上级手动发起监督检查点，要求立即停下当前操作并汇报进展',
    };
    const isCriticalImmediate = primary.kind === 'output_cycle' || primary.kind === 'silent_idle';

    // 3. 防刷屏冷却判定（除非 force 或极端死循环/静默停工且已过最短冷却）
    if (!force && st.lastNudgeAtMs > 0) {
      const sinceLastNudgeMs = now - st.lastNudgeAtMs;
      const newStepsSinceNudge = Math.max(0, verdict.metrics.stepsSinceReport - (st.lastNudgeSteps || 0));
      const minWait = isCriticalImmediate ? Math.min(cfg.cooldownMs, 20000) : cfg.cooldownMs;
      if (sinceLastNudgeMs < minWait && (newStepsSinceNudge < cfg.cooldownMinSteps || sinceLastNudgeMs < 15000)) {
        await this.roster.update(member.name, { meta: { supervision: sup }, keepActivityTime: true });
        return { checked: true, triggered: true, action: 'cooldown', verdict };
      }
    }

    // 4. 若已达到最大自动提醒次数且仍未汇报 → 第 2 级升级：中断失控回合 + 上报责任委员
    if (!force && st.nudgeCount >= cfg.maxNudges) {
      if (st.escalated) {
        await this.roster.update(member.name, { meta: { supervision: sup }, keepActivityTime: true });
        return { checked: true, triggered: true, action: 'already_escalated', verdict };
      }
      st.escalated = true;
      let broken = null;
      if (cfg.autoBreakOnMaxNudges && typeof this.breakTurn === 'function') {
        try {
          broken = await this.breakTurn(member, `supervision escalated: ${primary.kind}`);
        } catch (e) {
          broken = { ok: false, error: String((e && e.message) || e) };
        }
      }
      let finalInject = null;
      if (injectNow && typeof this.injectNudge === 'function') {
        const prompt = customPrompt || buildSupervisionPrompt({
          memberName: member.name,
          nodeId: sup.nodeId || null,
          ownerMember: sup.ownerMember || member.parent || null,
          reportTool: sup.reportTool || 'dag_task_report',
          signals: verdict.signals.length ? verdict.signals : [primary],
          nudgeCount: st.nudgeCount + 1,
          maxNudges: cfg.maxNudges,
        });
        try {
          finalInject = await this.injectNudge(member, prompt, 'followup');
        } catch (e) {
          finalInject = { ok: false, error: String((e && e.message) || e) };
        }
      }

      const attKind = (primary.kind === 'cadence_overdue' || primary.kind === 'silent_idle') ? 'stuck' : 'loop';
      const raised = this.raise({
        kind: attKind,
        agent: member.name,
        parent: sup.ownerMember || member.parent || null,
        summary: `监督升级：${member.name} 已连续提醒 ${st.nudgeCount} 次仍未汇报（${primary.summary}），请责任委员介入`,
        detail: { nodeId: sup.nodeId || null, verdict: st.lastVerdict, broken, finalInject },
        dedupKey: `sup:esc:${member.name}:${st.sinceSeq}`,
        severity: 'high',
      });

      st.history.push({
        at: new Date(now).toISOString(),
        action: 'escalated',
        kind: primary.kind,
        summary: primary.summary,
        nudgeCount: st.nudgeCount,
        broken: Boolean(broken && broken.ok),
      });
      if (st.history.length > 30) st.history.shift();
      await this.roster.update(member.name, { meta: { supervision: sup }, keepActivityTime: true });

      const ev = {
        swarmId: this.swarmId,
        memberName: member.name,
        nodeId: sup.nodeId || null,
        ownerMember: sup.ownerMember || member.parent || null,
        action: 'escalated',
        primary,
        signals: verdict.signals,
        nudgeCount: st.nudgeCount,
        attention: raised.attention,
      };
      if (typeof this.onSupervisionAction === 'function') {
        try { await this.onSupervisionAction(ev); } catch {}
      }
      return { checked: true, triggered: true, action: 'escalated', verdict, broken, injection: finalInject, attention: raised.attention };
    }

    // 5. 第 1 级渐进干预：实时注入停工汇报提示（running 优先 steer 插话，idle 走 followup 唤醒）
    if (!injectNow) {
      await this.roster.update(member.name, { meta: { supervision: sup }, keepActivityTime: true });
      return { checked: true, triggered: true, action: 'observed_only', verdict };
    }

    const nextNudge = st.nudgeCount + 1;
    const prompt = customPrompt || buildSupervisionPrompt({
      memberName: member.name,
      nodeId: sup.nodeId || null,
      ownerMember: sup.ownerMember || member.parent || null,
      reportTool: sup.reportTool || 'dag_task_report',
      signals: verdict.signals.length ? verdict.signals : [primary],
      nudgeCount: nextNudge,
      maxNudges: cfg.maxNudges,
    });

    const isHostIdle = effectiveHostStatus === 'idle' || effectiveHostStatus === 'RUN_STATE_IDLE';
    const preferredMode = isHostIdle ? 'followup' : 'steer';
    let injection = { ok: false, code: 'NO_INJECTOR' };
    if (typeof this.injectNudge === 'function') {
      try {
        injection = await this.injectNudge(member, prompt, preferredMode);
        if (!injection.ok && !injection.unsupported && preferredMode === 'steer') {
          injection = await this.injectNudge(member, prompt, 'followup');
        }
      } catch (e) {
        injection = { ok: false, error: String((e && e.message) || e) };
      }
    }

    st.nudgeCount = nextNudge;
    st.lastNudgeAtMs = now;
    st.lastNudgeSeq = verdict.metrics.latestSeq;
    st.lastNudgeSteps = verdict.metrics.stepsSinceReport;
    st.history.push({
      at: new Date(now).toISOString(),
      action: injection.ok ? 'nudged' : (injection.unsupported ? 'unsupported' : 'nudge_failed'),
      mode: injection.mode || preferredMode,
      kind: primary.kind,
      summary: primary.summary,
      nudgeCount: st.nudgeCount,
      delivered: Boolean(injection.ok),
    });
    if (st.history.length > 30) st.history.shift();
    await this.roster.update(member.name, {
      ...(injection.ok && isHostIdle ? { status: 'working' } : {}),
      meta: { supervision: sup },
      keepActivityTime: !injection.ok,
    });

    const attKind = (primary.kind === 'cadence_overdue' || primary.kind === 'silent_idle') ? 'stuck' : 'loop';
    const raised = this.raise({
      kind: attKind,
      agent: member.name,
      parent: sup.ownerMember || member.parent || null,
      summary: injection.ok
        ? `已向 ${member.name} 注入停工汇报提示 (${st.nudgeCount}/${cfg.maxNudges})：${primary.summary}`
        : `监测到 ${member.name} 异常但宿主不支持注入提示：${primary.summary}`,
      detail: { nodeId: sup.nodeId || null, verdict: st.lastVerdict, injection },
      dedupKey: `sup:nudge:${member.name}:${st.nudgeCount}:${primary.kind}`,
      severity: injection.ok ? 'medium' : 'high',
    });

    const action = injection.ok ? 'nudged' : (injection.unsupported ? 'unsupported' : 'nudge_failed');
    const ev = {
      swarmId: this.swarmId,
      memberName: member.name,
      nodeId: sup.nodeId || null,
      ownerMember: sup.ownerMember || member.parent || null,
      action,
      primary,
      signals: verdict.signals,
      nudgeCount: st.nudgeCount,
      injection,
      attention: raised.attention,
    };
    if (typeof this.onSupervisionAction === 'function') {
      try { await this.onSupervisionAction(ev); } catch {}
    }

    return { checked: true, triggered: true, action, verdict, injection, attention: raised.attention };
  }

  /**
   * 重置或暂停某成员的行为监督窗口（例如工程师刚提交了 dag_task_report 或进入新一轮返工）。
   */
  async resetSupervision(member, { pause = false, latestSeq = null } = {}) {
    const now = this.clock();
    const sup = ensureSupervisionState(member, now);
    if (!sup) return false;
    sup.state.paused = Boolean(pause);
    sup.state.lastReportAtMs = now;
    sup.state.nudgeCount = 0;
    sup.state.lastNudgeAtMs = 0;
    sup.state.lastNudgeSteps = 0;
    sup.state.escalated = false;
    if (Number.isFinite(Number(latestSeq)) && Number(latestSeq) > (sup.state.sinceSeq || 0)) {
      sup.state.sinceSeq = Number(latestSeq);
    } else if (sup.state.lastVerdict?.metrics?.latestSeq) {
      sup.state.sinceSeq = Math.max(sup.state.sinceSeq || 0, sup.state.lastVerdict.metrics.latestSeq);
    }
    await this.roster.update(member.name, { meta: { supervision: sup }, keepActivityTime: true });
    return true;
  }

  /**
   * 单次巡检：检查所有未 kill 成员的活性、行为轨迹监督、卡死（stuck）、重复（loop）、报错（failure）、预算（quota）与蜂群静默破僵（stallWatchdog）。
   */
  async tick() {
    const now = this.clock();
    const raised = [];
    const members = this.roster.list({ includeKilled: false });

    for (const m of members) {
      // 1. 预算检查（quota）
      if (m.budget) {
        if (m.budget.usedTurns >= m.budget.maxTurns) {
          const r = this.raise({
            kind: 'quota',
            agent: m.name,
            summary: `成员 ${m.name} 达到最大轮次上限 (${m.budget.usedTurns}/${m.budget.maxTurns})`,
            detail: { budget: m.budget },
            dedupKey: `quota:turns:${m.name}:${m.budget.maxTurns}`,
          });
          if (r.created) raised.push(r.attention);
        }
        if (m.budget.usedTokens >= m.budget.maxTokens) {
          const r = this.raise({
            kind: 'quota',
            agent: m.name,
            summary: `成员 ${m.name} 达到 token 预算上限 (${m.budget.usedTokens}/${m.budget.maxTokens})`,
            detail: { budget: m.budget },
            dedupKey: `quota:tokens:${m.name}:${m.budget.maxTokens}`,
          });
          if (r.created) raised.push(r.attention);
        }
      }

      // 2. 宿主活性探测 + 行为轨迹监督
      let probedHostStatus = null;
      let supervisionHandledIdle = false;
      if (m.host !== 'external' && m.sessionId && typeof this.probeHostStatus === 'function') {
        try {
          const st = await this.probeHostStatus(m);
          if (st && st.ok) {
            probedHostStatus = st.status || null;
            if (st.lastError && st.lastError !== m.lastError) {
              await this.roster.update(m.name, { lastError: st.lastError, status: 'stopped' });
              const r = this.raise({
                kind: 'failure',
                agent: m.name,
                summary: `成员 ${m.name} 宿主报错: ${String(st.lastError).slice(0, 180)}`,
                detail: { host: m.host, sessionId: m.sessionId, error: st.lastError },
                dedupKey: `failure:${m.name}:${String(st.lastError).slice(0, 80)}`,
              });
              if (r.created) raised.push(r.attention);
            } else if (m.status === 'working' && st.live === false && st.status === 'offline') {
              await this.roster.update(m.name, { status: 'stopped' });
              const r = this.raise({
                kind: 'failure',
                agent: m.name,
                summary: `成员 ${m.name} 宿主会话已失联 (${m.host}/${m.sessionId})`,
                detail: { host: m.host, sessionId: m.sessionId },
                dedupKey: `offline:${m.name}:${m.sessionId}`,
              });
              if (r.created) raised.push(r.attention);
            } else {
              if (m.meta?.supervision?.enabled && !m.meta.supervision.state?.paused) {
                const supRes = await this.superviseMember(m, { hostStatus: st.status });
                if (supRes && supRes.attention) raised.push(supRes.attention);
                if (supRes && (supRes.action === 'nudged' || supRes.action === 'escalated') && (st.status === 'idle' || st.status === 'RUN_STATE_IDLE')) {
                  supervisionHandledIdle = true;
                }
              }
              if (!supervisionHandledIdle && m.status === 'working' && (st.status === 'idle' || st.status === 'RUN_STATE_IDLE')) {
                await this.roster.update(m.name, { status: 'waiting' });
                if (typeof this.onMemberWaiting === 'function') {
                  try { await this.onMemberWaiting(this.roster.get(m.name) || m); } catch {}
                }
              }
            }
          }
        } catch {
          // 探测失败不中断其他成员巡检
        }
      } else if (m.host !== 'external' && m.meta?.supervision?.enabled && !m.meta.supervision.state?.paused) {
        const supRes = await this.superviseMember(m, { hostStatus: probedHostStatus || (m.status === 'working' ? 'running' : 'idle') });
        if (supRes && supRes.attention) raised.push(supRes.attention);
      }

      // 3. 卡死检测（stuck）：仍处于 working 但超过 stuckMs 无任何板报或状态更新
      if (m.status === 'working') {
        const lastMs = Date.parse(m.lastActivityAt || m.createdAt || '') || now;
        const idleMs = now - lastMs;
        if (idleMs >= this.stuckMs) {
          const mins = Math.round(idleMs / 60000);
          const r = this.raise({
            kind: 'stuck',
            agent: m.name,
            summary: `成员 ${m.name} 处于 working 已停滞 ${mins} 分钟（阈值 ${Math.round(this.stuckMs / 60000)} 分钟）`,
            detail: { idleMs, host: m.host, sessionId: m.sessionId },
            dedupKey: `stuck:${m.name}:${Math.floor(lastMs / 1000)}`,
          });
          if (r.created) raised.push(r.attention);
        }
      }

      // 4. 公共板重复循环检测（loop）：同一成员连续 N 条板报高度重复
      const recent = this.board.recentByAgent(m.name, this.loopRepeatThreshold);
      if (recent.length >= this.loopRepeatThreshold) {
        const norms = recent.map((e) => normalizeTextForLoop(e.text));
        const first = norms[0];
        if (first && norms.every((n) => n === first)) {
          const r = this.raise({
            kind: 'loop',
            agent: m.name,
            summary: `成员 ${m.name} 连续 ${this.loopRepeatThreshold} 次在公共板重复发送相同内容`,
            detail: { seqs: recent.map((e) => e.seq), preview: first.slice(0, 120) },
            dedupKey: `loop:${m.name}:${recent[recent.length - 1].seq}`,
          });
          if (r.created) raised.push(r.attention);
        }
      }
    }

    // 5. 静默破僵看门狗（启用 stallWatchdog 或成员中存在 monitor 角色时自动触发 @coordinator [stall]）
    const hasMonitorMember = members.some((m) => String(m.role || '').toLowerCase() === 'monitor' && !m.away);
    if (this.stallWatchdog || hasMonitorMember) {
      const stallRes = await this.checkStall();
      if (stallRes && stallRes.stalled && !stallRes.deduped && stallRes.attention) {
        raised.push(stallRes.attention);
      }
    }

    return raised;
  }
}
