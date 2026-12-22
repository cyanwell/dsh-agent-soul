// redact.mjs —— 只读视图统一脱敏层（密封判定 / 票面剥离 / 匿名身份裁剪 / 回环闸门）。
//
// 设计原则（对应委员会硬约束 C1/C2/C3/C6）：
//   1. 未封轮阶段（DELIBERATING / DISCUSSING / FINAL_VOTING / ACCEPTANCE）任何只读投影
//      只允许白名单字段 sealed/round/submittedMembers/pendingMembers，绝不透传票面与发言；
//   2. DECIDED 之前（含 TALLYING / AWAITING_USER / ESCALATED）隐藏 aliasMap、剥离
//      claims.authorMemberId、剥离已封轮 discussion.rounds[].entries[].memberId，并按 alias
//      字典序重排、以 round.sealedAt 覆写 entry.at，切断「谁先交 / 谁后交」的时间侧信道；
//   3. 任何投影都绝不输出 secret / actorToken / rationalePath / memberRuntime 等内部凭据；
//   4. /graph 与 /stream 只允许回环访问（含 ::ffff:127.0.0.1 这类映射形式）。
//
// 零外部依赖：仅使用 Node 内置对象与本模块自身的纯函数。

/** 未封轮阶段：票面/发言必须密封，只回白名单计数。 */
export const SEALED_PHASES = Object.freeze([
  'DELIBERATING',
  'DISCUSSING',
  'FINAL_VOTING',
  'ACCEPTANCE',
]);

/** 决策后阶段：aliasMap / memberId 才允许公开（ESCALATED 可能发生在决策前，故不在白名单）。 */
export const IDENTITY_REVEAL_PHASES = Object.freeze([
  'OPEN',
  'DECIDED',
  'DAG_READY',
  'EXECUTING',
  'AUDITING',
  'DONE',
  'CLOSED',
]);

/** 事件总线这些类型的载荷在未封轮阶段不得携带票面/立场明文。 */
export const SEALED_EVENT_TYPES = Object.freeze([
  'deliberation.report',
  'final.report',
  'acceptance.report',
  'discussion.entry',
]);

/** 无论何种视图都绝不外泄的字段名。 */
const NEVER_EXPORT_KEYS = new Set([
  'secret',
  'actorToken',
  'actor_token',
  'rationalePath',
  'reportBodyPath',
  'forensicPath',
  'memberRuntime',
  'requireActorToken',
]);

/** 事件载荷里需要剥离的票面/发言字段。 */
const SEALED_PAYLOAD_KEYS = new Set([
  'vote',
  'stance',
  'opinion',
  'delta',
  'conditions',
  'rationale',
  'findings',
  'reportBody',
  'reportBodyPreview',
  'artifacts',
  'proposedResolution',
  'openQuestions',
]);

export function isSealedPhase(phase) {
  return SEALED_PHASES.includes(String(phase || '').trim());
}

export function isIdentityRevealed(phase) {
  return IDENTITY_REVEAL_PHASES.includes(String(phase || '').trim());
}

/**
 * 回环地址判定：接受 127.0.0.0/8、::1 与 IPv4-mapped（::ffff:127.x.x.x / ::ffff:7f00:1）。
 */
export function isLoopbackAddress(address) {
  const raw = String(address || '').trim().toLowerCase();
  if (!raw) return false;
  if (raw === '::1' || raw === 'localhost') return true;
  if (raw === '::ffff:7f00:1') return true;
  if (raw.startsWith('::ffff:')) {
    const v4 = raw.slice('::ffff:'.length);
    return isLoopbackAddress(v4);
  }
  if (raw.startsWith('127.')) return true;
  return false;
}

/** 请求是否来自本机回环（/graph、/stream 强制闸门）。 */
export function isLoopbackRequest(req) {
  try {
    const socket = req && (req.socket || req.connection);
    const addr = socket && (socket.remoteAddress || socket.localAddress);
    return isLoopbackAddress(addr);
  } catch {
    return false;
  }
}

/**
 * 剥离事件载荷中的票面/立场明文（只针对四类密封事件；其他事件原样返回）。
 * 附带 sealedFieldsStripped 标记，便于审计确认「该事件已脱敏」。
 */
export function stripSealedFields(type, payload) {
  const t = String(type || '').trim();
  if (!SEALED_EVENT_TYPES.includes(t)) return payload;
  const src = payload && typeof payload === 'object' ? payload : {};
  const out = {};
  for (const [k, v] of Object.entries(src)) {
    if (SEALED_PAYLOAD_KEYS.has(k)) continue;
    if (NEVER_EXPORT_KEYS.has(k)) continue;
    out[k] = v;
  }
  out.sealedFieldsStripped = true;
  return out;
}

/** 去掉任一对象上禁止外泄的字段（浅层，用于报告/成员/审计等投影）。 */
function dropPrivateFields(obj) {
  if (!obj || typeof obj !== 'object') return obj;
  const out = {};
  for (const [k, v] of Object.entries(obj)) {
    if (NEVER_EXPORT_KEYS.has(k)) continue;
    out[k] = v;
  }
  return out;
}

function aliasOf(committee, memberId) {
  const map = committee.aliasMap || {};
  return map[memberId] || '匿名委员';
}

/** 以 alias 字典序排序（匿名卡顺序不得反映真实提交次序）。 */
function sortEntriesByAlias(entries) {
  return entries
    .slice()
    .sort((a, b) => {
      const ka = String(a.alias || '匿名委员');
      const kb = String(b.alias || '匿名委员');
      if (ka === kb) return 0;
      return ka < kb ? -1 : 1;
    });
}

/** 已封轮讨论轮次投影：剥 memberId、按 alias 重排、at 覆写为 sealedAt，DECIDED 前剥离 boardSeq 切断提交序侧信道。 */
export function redactDiscussionRounds(committee) {
  const rounds = committee?.discussion?.rounds;
  if (!Array.isArray(rounds)) return [];
  const revealed = isIdentityRevealed(committee?.phase);
  return rounds.map((r) => {
    const sealedAt = r.sealedAt || r.at || committee?.updatedAt || null;
    const entries = Array.isArray(r.entries) ? r.entries : [];
    const projected = sortEntriesByAlias(entries.map((e) => ({
      alias: e.alias || aliasOf(committee, e.memberId),
      stance: e.stance ?? null,
      targetRefs: Array.isArray(e.targetRefs) ? e.targetRefs : [],
      delta: String(e.delta || ''),
      noShow: Boolean(e.noShow),
      boardSeq: revealed ? (e.boardSeq ?? null) : null,
      at: sealedAt,
    })));
    return {
      round: r.round,
      sealedAt,
      noShowMembersCount: Array.isArray(r.noShowMembers) ? r.noShowMembers.length : 0,
      earlyStopReason: r.earlyStop?.reason || null,
      claimDiff: r.claimDiff ? { addedCount: r.claimDiff.addedCount || 0, statusChangedCount: r.claimDiff.statusChangedCount || 0 } : null,
      entries: projected,
    };
  });
}

/** Claim 注册表投影：剥离 authorMemberId（保留 authorAlias）。 */
export function redactClaims(committee) {
  const claims = committee?.discussion?.claims;
  if (!Array.isArray(claims)) return [];
  return claims.map((c) => {
    const out = dropPrivateFields(c);
    delete out.authorMemberId;
    return out;
  });
}

/** 票面报告投影：保留票型（仅 DECIDED 后公开）但剥离 rationalePath 等私有字段。 */
export function redactReports(reports) {
  if (!reports || typeof reports !== 'object') return {};
  const out = {};
  for (const [memberId, rep] of Object.entries(reports)) {
    if (!rep || typeof rep !== 'object') continue;
    out[memberId] = dropPrivateFields({ ...rep });
  }
  return out;
}

/** 终投分析投影：DECIDED 之前剥离 memberId（保留 alias），防止去匿名化。 */
export function redactFinalAnalysis(finalAnalysis, { revealed = false } = {}) {
  if (!finalAnalysis || typeof finalAnalysis !== 'object') return null;
  const out = dropPrivateFields({ ...finalAnalysis });
  if (revealed) return out;
  const stripList = (list) => (Array.isArray(list)
    ? list.map((item) => {
      if (!item || typeof item !== 'object') return item;
      const copy = dropPrivateFields({ ...item });
      delete copy.memberId;
      return copy;
    })
    : list);
  if (out.voteDeltas) out.voteDeltas = stripList(out.voteDeltas);
  if (out.sycophancyWarnings) out.sycophancyWarnings = stripList(out.sycophancyWarnings);
  if (out.vanishedAnchorMinority) out.vanishedAnchorMinority = stripList(out.vanishedAnchorMinority);
  if (out.dissent) out.dissent = stripList(out.dissent);
  return out;
}

/** 未封轮白名单切片：仅 sealed / round / submittedMembers / pendingMembers。 */
export function buildSealedSlice({ phase, round = null, submittedMembers = [], allMemberIds = [] } = {}) {
  const submitted = Array.isArray(submittedMembers) ? submittedMembers.slice() : [];
  const pending = (Array.isArray(allMemberIds) ? allMemberIds : []).filter((id) => !submitted.includes(id));
  return { sealed: true, phase: String(phase || ''), round, submittedMembers: submitted, pendingMembers: pending };
}

/**
 * 只读看板投影（GET :id 与 /graph 共用）。
 * @param {object} committeeRaw 编排器内部委员会对象（只读，不许改）
 * @param {object|null} swarmStatus soul-swarm getStatus 结果
 */
export function redactCommitteeForGraph(committeeRaw, swarmStatus = null) {
  const c = committeeRaw || {};
  const phase = String(c.phase || 'OPEN');
  const sealed = isSealedPhase(phase);
  const revealed = isIdentityRevealed(phase);
  const allMemberIds = (c.members || []).map((m) => m.id);

  const views = buildPhaseViews(c, { sealed, revealed, allMemberIds });

  const committee = {
    committeeId: c.committeeId,
    swarmId: c.swarmId,
    phase,
    sealed,
    identityRevealed: revealed,
    topic: c.topic || '',
    question: c.question || '',
    context: sealed ? '' : String(c.context || ''),
    deliberationMode: c.deliberationMode || 'blind_only',
    acceptanceProfile: c.acceptanceProfile || 'standard',
    cwd: c.cwd || null,
    chair: c.chair ? { id: c.chair.id, host: c.chair.host, model: c.chair.model || null } : null,
    memberCount: allMemberIds.length,
    aliasMap: revealed ? { ...(c.aliasMap || {}) } : {},
    members: (c.members || []).map((m) => {
      if (revealed) {
        return {
          id: m.id,
          alias: aliasOf(c, m.id),
          role: m.role || null,
          expertId: m.expertId || null,
          expertName: m.expertName || null,
          host: m.host || null,
          model: m.model || null,
          reviewHost: m.reviewHost || null,
          reviewModel: m.reviewModel || null,
          execHost: m.execHost || null,
          execModel: m.execModel || null,
          skillsCount: Array.isArray(m.skills) ? m.skills.length : 0,
          resolvedSkillNames: Array.isArray(m.resolvedSkills) ? m.resolvedSkills.map((s) => s.name) : [],
        };
      }
      return { alias: aliasOf(c, m.id), role: m.role || null };
    }),
    deliberation: views.deliberation,
    discussion: views.discussion,
    acceptance: views.acceptance,
    finalAnalysis: views.finalAnalysis,
    audit: views.audit,
    dag: views.dag,
    phaseHistory: revealed
      ? (c.phaseHistory || []).slice(-20).map((h) => ({ from: h.from, to: h.to, reason: h.reason, at: h.at }))
      : (c.phaseHistory || []).slice(-20).map((h) => ({ to: h.to, at: h.at })),
    chairInbox: revealed ? (c.chairInbox || []).slice(-10).map((n) => ({ kind: n.kind, summary: n.summary, at: n.at, read: !!n.read })) : [],
    createdAt: c.createdAt || null,
    updatedAt: c.updatedAt || null,
    sourceSeq: null,
  };

  if (swarmStatus) {
    committee.swarm = projectSwarmView(swarmStatus, { sealed, revealed, committee: c });
  }

  return committee;
}

function buildPhaseViews(c, { sealed, revealed, allMemberIds }) {
  const views = {
    deliberation: null,
    discussion: null,
    acceptance: null,
    finalAnalysis: null,
    audit: null,
    dag: null,
  };
  const phase = String(c.phase || '');
  const del = c.deliberation || {};

  // ── 审议视图 ────────────────────────────────────────────────
  if (c.deliberation && (phase === 'DELIBERATING' || phase === 'TALLYING' || phase === 'AWAITING_USER' || phase === 'FINAL_VOTING' || (revealed && phase !== 'OPEN'))) {
    if (sealed && (phase === 'DELIBERATING' || phase === 'FINAL_VOTING')) {
      const bucket = phase === 'FINAL_VOTING' ? (del.finalReports || {}) : (del.reports || {});
      views.deliberation = buildSealedSlice({
        phase,
        round: del.round ?? null,
        submittedMembers: Object.keys(bucket),
        allMemberIds,
      });
    } else if (!sealed) {
      // DECIDED 之前（TALLYING / AWAITING_USER）：只暴露聚合计票与提交数，不暴露逐委员票面明文与 memberId
      const rawReports = del.reports || {};
      const rawFinal = del.finalReports || {};
      views.deliberation = {
        sealed: false,
        phase,
        round: del.round ?? null,
        roundKind: del.roundKind || null,
        submittedCount: Object.keys(Object.keys(rawFinal).length > 0 ? rawFinal : rawReports).length,
        reports: revealed ? redactReports(rawReports) : {},
        finalReports: revealed ? redactReports(rawFinal) : {},
        anchorTally: del.anchorTally || null,
        tally: del.tally || null,
        chairVote: del.chairVote || 'abstain',
        veto: Boolean(del.veto),
        userDecision: del.userDecision || null,
        userNote: revealed ? (del.userNote || null) : null,
        adoptedConditions: del.adoptedConditions || [],
        roundsHistoryCount: Array.isArray(del.roundsHistory) ? del.roundsHistory.length : 0,
      };
    }
  }

  // ── 讨论视图 ────────────────────────────────────────────────
  if (c.discussion) {
    const disc = c.discussion;
    if (sealed) {
      const base = buildSealedSlice({
        phase,
        round: disc.activeRound || 0,
        submittedMembers: Object.keys(disc.currentEntries || {}),
        allMemberIds,
      });
      views.discussion = {
        ...base,
        maxRounds: disc.maxRounds || 0,
        rounds: redactDiscussionRounds(c),
        claims: redactClaims(c),
        earlyStopReason: disc.earlyStop?.reason || null,
        warningCount: Array.isArray(disc.warnings) ? disc.warnings.length : 0,
      };
    } else {
      views.discussion = {
        sealed: false,
        phase,
        activeRound: disc.activeRound || 0,
        maxRounds: disc.maxRounds || 0,
        rounds: redactDiscussionRounds(c),
        claims: revealed ? (disc.claims || []).map((x) => dropPrivateFields(x)) : redactClaims(c),
        earlyStop: disc.earlyStop || null,
        warnings: Array.isArray(disc.warnings) ? disc.warnings.slice(-5) : [],
        gate: disc.gate || null,
        staleArrivalsCount: Array.isArray(disc.staleArrivals) ? disc.staleArrivals.length : 0,
      };
    }
  }

  // ── 验收视图 ────────────────────────────────────────────────
  if (c.acceptance) {
    const acc = c.acceptance;
    if (sealed) {
      views.acceptance = buildSealedSlice({
        phase,
        round: acc.round ?? null,
        submittedMembers: Object.keys(acc.reports || {}),
        allMemberIds,
      });
    } else {
      views.acceptance = {
        sealed: false,
        phase,
        round: acc.round ?? null,
        reports: redactReports(acc.reports),
        adoptedConditions: acc.adoptedConditions || [],
      };
    }
  }

  if (c.finalAnalysis && !sealed) {
    views.finalAnalysis = redactFinalAnalysis(c.finalAnalysis, { revealed });
  }

  if (c.audit && !sealed) {
    views.audit = {
      round: c.audit.round ?? null,
      profile: c.audit.profile || null,
      reworkCount: c.audit.reworkCount || 0,
      maxAuditRetries: c.audit.maxAuditRetries ?? null,
      auditorName: revealed ? (c.audit.auditorName || null) : null,
      forensic: c.audit.forensic || null,
      report: c.audit.report ? dropPrivateFields({ ...c.audit.report }) : null,
      historyCount: Array.isArray(c.audit.history) ? c.audit.history.length : 0,
    };
  }

  if (c.dag && !sealed) {
    views.dagRaw = c.dag; // 由 graph.mjs 负责拓扑/锁投影，避免重复实现
  }

  return views;
}

/** swarm 片段投影（roster / board / attentions 一律走白名单）。 */
export function projectSwarmView(swarmStatus, { sealed, revealed, committee } = {}) {
  const c = committee || {};
  const roster = Array.isArray(swarmStatus.roster) ? swarmStatus.roster : [];
  const queued = Array.isArray(swarmStatus.queuedMembers) ? swarmStatus.queuedMembers : [];
  const aliasFor = (memberId) => (c.aliasMap || {})[memberId] || null;

  const sessions = [...roster.map((m) => ({ source: 'roster', m })), ...queued.map((m) => ({ source: 'queue', m }))].map(({ source, m }) => {
    const memberId = m.meta?.memberId || null;
    const alias = memberId ? aliasFor(memberId) : null;
    const base = {
      key: revealed ? m.name : (alias || `session-${String(m.name || '').slice(-6)}`),
      alias,
      role: m.role || null,
      tier: Number.isInteger(m.tier) ? m.tier : null,
      status: m.status || (source === 'queue' ? 'queued' : null),
      source,
      phase: m.meta?.phase || null,
      round: m.meta?.round ?? null,
    };
    if (revealed) {
      base.name = m.name;
      base.host = m.host || null;
      base.model = m.model || null;
      base.sessionId = m.sessionId || null;
      base.parent = m.parent || null;
      if (m.meta?.expertId) base.expertId = m.meta.expertId;
      if (m.meta?.expertName) base.expertName = m.meta.expertName;
    }
    return base;
  });

  const anonymizeBoardText = (rawText) => {
    let text = String(rawText || '').slice(0, 400);
    if (revealed || !text) return text;
    const members = Array.isArray(c.members) ? c.members : [];
    for (const m of members) {
      const id = String(m && m.id || '').trim();
      if (!id) continue;
      const escaped = id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const alias = aliasFor(id) || '匿名委员';
      text = text.replace(new RegExp(`@?(?:rev|fin|acc|disc|exec)-${escaped}(?:-[a-z0-9]+)?`, 'gi'), alias);
      text = text.replace(new RegExp(`(?<![a-zA-Z0-9_-])${escaped}(?![a-zA-Z0-9_-])`, 'g'), alias);
    }
    return text;
  };

  const board = (Array.isArray(swarmStatus.recentBoard) ? swarmStatus.recentBoard : []).map((e) => {
    const item = { seq: e.seq, channel: e.channel || null, kind: e.kind || null, at: e.at || e.createdAt || null };
    if (!sealed) {
      item.agent = revealed ? e.agent : (aliasFor(e.agent) || '匿名');
      item.text = anonymizeBoardText(e.text);
      item.mentionsCount = Array.isArray(e.mentions) ? e.mentions.length : 0;
    }
    return item;
  });

  const attentions = (Array.isArray(swarmStatus.attentions) ? swarmStatus.attentions : []).map((a) => {
    const item = { id: a.id, kind: a.kind || null, at: a.createdAt || a.at || null, acked: Boolean(a.acked) };
    if (!sealed) {
      item.summary = String(a.summary || '').slice(0, 280);
      item.agent = revealed ? a.agent : (aliasFor(a.agent) || '匿名');
    }
    return item;
  });

  return {
    counts: swarmStatus.counts || null,
    hosts: swarmStatus.hosts || null,
    sessions,
    board,
    attentions,
    channels: Array.isArray(swarmStatus.channels) ? swarmStatus.channels : undefined,
  };
}

/**
 * 统一的只读 getStatus 脱敏：
 *   - 永远剥离 rationalePath / forensicPath 等内部路径；
 *   - DECIDED 之前（含 TALLYING / AWAITING_USER / ESCALATED 以及 4 个密封阶段）在公开面
 *     剥离逐委员 reports / finalReports / acceptance.reports 原文与 finalAnalysis.memberId，
 *     仅保留聚合计票与匿名摘要。
 */
export function redactStatusView(statusView, committeeRaw, { redactSealed = false } = {}) {
  if (!statusView || typeof statusView !== 'object') return statusView;
  if (!redactSealed) return statusView;
  const c = committeeRaw || {};
  const phase = String(c.phase || statusView.phase || '');
  const revealed = isIdentityRevealed(phase);

  const out = { ...statusView };
  if (out.deliberation && typeof out.deliberation === 'object') {
    const del = { ...out.deliberation };
    if (revealed) {
      if (del.reports) del.reports = redactReports(del.reports);
      if (del.finalReports) del.finalReports = redactReports(del.finalReports);
      if (del.anchorReports) del.anchorReports = redactReports(del.anchorReports);
    } else {
      del.reports = {};
      if (Object.prototype.hasOwnProperty.call(del, 'finalReports')) del.finalReports = {};
      if (Object.prototype.hasOwnProperty.call(del, 'anchorReports')) del.anchorReports = {};
    }
    out.deliberation = del;
  }
  if (out.acceptance && typeof out.acceptance === 'object') {
    const acc = { ...out.acceptance };
    if (revealed) {
      if (acc.reports) acc.reports = redactReports(acc.reports);
    } else {
      acc.reports = {};
    }
    out.acceptance = acc;
  }
  if (out.finalAnalysis) {
    out.finalAnalysis = redactFinalAnalysis(out.finalAnalysis, { revealed });
  }
  if (out.audit && typeof out.audit === 'object') {
    const aud = dropPrivateFields({ ...out.audit });
    if (aud.report && typeof aud.report === 'object') aud.report = dropPrivateFields({ ...aud.report });
    out.audit = aud;
  }
  if (out.swarm && typeof out.swarm === 'object' && (!revealed || isSealedPhase(phase))) {
    // DECIDED 前（或未封轮态）GET :id 的 swarm 段同样走白名单脱敏投影，严禁泄漏 roster 真实身份与 board 正文
    out.swarm = projectSwarmView(out.swarm, { sealed: isSealedPhase(phase), revealed, committee: c });
  }
  return out;
}
