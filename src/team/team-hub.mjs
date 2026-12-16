// src/team/team-hub.mjs —— 原生一等「智能体团队内核」（Swarm × Committee 深度统一编排门面）
//
// 核心设计原则：
//   1. 一等原生能力 & 发行包依赖闭合：src/ 绝不静态 import 外部 plugins/ 文件（保证单包自包含不崩）；
//   2. 单实例零冲突：优先复用 pluginHost 已激活的 'swarm' 与 'committee' 服务（与 /api/p/soul-swarm/*、
//      /api/p/agent-committee/* 共享同一底层内存状态），仅在未激活时按需动态加载并共享数据目录；
//   3. 严守委员会密封与去匿名化红线（H3 / C1-C3）：
//      - 在 sealed || !identityRevealed 阶段（DELIBERATING / DISCUSSING / FINAL_VOTING / ACCEPTANCE /
//        TALLYING / AWAITING_USER / ESCALATED）绝不调用 sw.getSwarmDetail 覆盖脱敏结果；
//      - 对 Committee 详情、SSE 实时流、overview 以及关联的 Swarm 详情/列表/流全部强制白名单脱敏投影，
//        零泄露 memberId、rev-*-r1、sessionId、actorToken、secret、票面与原始板报/日志/告警。

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { getDeepSeekPricingStatus } from './codex-cost-radar.mjs';

export const TEAM_KINDS = Object.freeze(['swarm', 'committee', 'codex']);
const SEALED_PHASES = new Set(['DELIBERATING', 'DISCUSSING', 'FINAL_VOTING', 'ACCEPTANCE']);
const IDENTITY_REVEAL_PHASES = new Set(['OPEN', 'DECIDED', 'DAG_READY', 'EXECUTING', 'AUDITING', 'DONE', 'CLOSED']);
const SSE_WHITELIST_KEYS = Object.freeze([
  'ok',
  'committeeId',
  'rev',
  'phase',
  'round',
  'discussionRound',
  'submittedCount',
  'totalMembers',
  'pendingMembers',
  'sealed',
  'updatedAt',
  'generatedAt',
]);

const HERE_DIR = path.dirname(fileURLToPath(import.meta.url));

function resolveOptionalPluginModule(...relSegments) {
  const candidates = [
    path.resolve(HERE_DIR, '..', '..', 'plugins', ...relSegments),
    // 兼容安装布局 app/<version>/src/team/ -> <installRoot>/plugins/...
    path.resolve(HERE_DIR, '..', '..', '..', '..', 'plugins', ...relSegments),
  ];
  for (const abs of candidates) {
    if (fs.existsSync(abs)) return abs;
  }
  return null;
}

function isSealedPhase(phase) {
  return SEALED_PHASES.has(String(phase || '').trim());
}

function isIdentityRevealed(phase) {
  return IDENTITY_REVEAL_PHASES.has(String(phase || '').trim());
}

function projectStreamSnapshot(raw, { anonymizeMembers = false } = {}) {
  if (!raw || typeof raw !== 'object') return null;
  const out = {};
  for (const key of SSE_WHITELIST_KEYS) {
    if (!Object.prototype.hasOwnProperty.call(raw, key)) continue;
    const v = raw[key];
    if (key === 'pendingMembers') {
      const arr = Array.isArray(v) ? v.slice(0, 64) : [];
      if (anonymizeMembers) {
        out.pendingCount = arr.length;
        out.pendingMembers = [];
      } else {
        out[key] = arr.map((x) => String(x));
      }
    } else if (key === 'submittedCount' || key === 'totalMembers' || key === 'round' || key === 'discussionRound') {
      out[key] = Number.isFinite(Number(v)) ? Number(v) : null;
    } else if (key === 'ok' || key === 'sealed') {
      out[key] = Boolean(v);
    } else {
      out[key] = v === null || v === undefined ? null : String(v);
    }
  }
  return out;
}

function anonymizePhaseSlice(slice) {
  if (!slice || typeof slice !== 'object') return slice;
  const out = { ...slice };
  if (Array.isArray(out.submittedMembers)) {
    out.submittedCount = out.submittedMembers.length;
    out.submittedMembers = [];
  }
  if (Array.isArray(out.pendingMembers)) {
    out.pendingCount = out.pendingMembers.length;
    out.pendingMembers = [];
  }
  // DECIDED 前（sealed || !identityRevealed）严格剥离一切带真实 memberId 的逐委员票面与历史轮次明细
  if (Object.prototype.hasOwnProperty.call(out, 'reports')) out.reports = {};
  if (Object.prototype.hasOwnProperty.call(out, 'finalReports')) out.finalReports = {};
  if (Object.prototype.hasOwnProperty.call(out, 'anchorReports')) out.anchorReports = null;
  if (Array.isArray(out.roundsHistory)) {
    out.roundsHistoryCount = out.roundsHistory.length;
    out.roundsHistory = [];
  }
  if (Object.prototype.hasOwnProperty.call(out, 'userNote')) out.userNote = null;
  return out;
}

function nowIso() {
  return new Date().toISOString();
}

function safeElapsedMs(createdAt, endAt = null, now = Date.now()) {
  const s = Date.parse(String(createdAt || ''));
  if (!Number.isFinite(s)) return 0;
  const e = endAt ? (Date.parse(String(endAt)) || now) : now;
  return Math.max(0, e - s);
}

function normalizeCommitteeStatus(phase) {
  const p = String(phase || 'OPEN').toUpperCase();
  if (p === 'CLOSED') return 'closed';
  if (p === 'DONE') return 'done';
  if (p === 'ESCALATED') return 'escalated';
  if (p === 'EXECUTING') return 'executing';
  if (p === 'AUDITING') return 'auditing';
  if (p === 'DELIBERATING' || p === 'DISCUSSING' || p === 'FINAL_VOTING' || p === 'TALLYING' || p === 'AWAITING_USER') {
    return 'deliberating';
  }
  if (p === 'ACCEPTANCE') return 'acceptance';
  return 'active';
}

function isCommitteeActivePhase(phase) {
  const p = String(phase || '').toUpperCase();
  return p !== 'CLOSED' && p !== 'DONE';
}

function extractAttentionEvent(raw) {
  if (!raw || typeof raw !== 'object') return { swarmId: null, attention: null };
  if (raw.attention && typeof raw.attention === 'object') {
    return {
      swarmId: raw.swarmId || raw.attention.swarmId || null,
      attention: raw.attention,
    };
  }
  return {
    swarmId: raw.swarmId || null,
    attention: raw,
  };
}

function projectRestrictedWorkers(workers, sealed) {
  return (Array.isArray(workers) ? workers : []).map((w, idx) => ({
    key: (w && w.key) ? String(w.key) : `session-${idx + 1}`,
    ...(w && w.alias ? { alias: String(w.alias) } : {}),
    role: (w && w.role) || null,
    tier: (w && Number.isInteger(w.tier)) ? w.tier : null,
    status: (w && w.status) || null,
    killed: Boolean(w && w.killed),
    elapsedMs: (w && Number(w.elapsedMs)) || 0,
    sealed: Boolean(sealed),
  }));
}

function projectCommitteeSessionsFromStatus(statusView) {
  const sessions = Array.isArray(statusView?.swarm?.sessions) ? statusView.swarm.sessions : [];
  return sessions.map((s, idx) => ({
    key: s.key || `session-${idx + 1}`,
    alias: s.alias || null,
    role: s.role || null,
    tier: Number.isInteger(s.tier) ? s.tier : null,
    status: s.status || null,
    source: s.source || 'roster',
    phase: s.phase || null,
    round: s.round ?? null,
    sealed: Boolean(statusView.sealed),
  }));
}

function extractRecentLogs(workers, board, limit = 30) {
  const lim = Math.max(1, Math.min(120, Number(limit) || 30));
  const merged = [];
  for (const b of (Array.isArray(board) ? board : [])) {
    merged.push({
      at: b.time || b.at || null,
      source: 'board',
      kind: b.kind || 'post',
      seq: b.seq ?? null,
      channel: b.channel || 'general',
      agent: b.agent || 'system',
      text: String(b.text || '').slice(0, 400),
    });
  }
  for (const w of (Array.isArray(workers) ? workers : [])) {
    for (const l of (Array.isArray(w.recentLogs) ? w.recentLogs : [])) {
      if (l.source === 'board') continue;
      merged.push({ ...l, workerName: w.name });
    }
  }
  merged.sort((a, b) => String(a.at || '').localeCompare(String(b.at || '')));
  return merged.slice(-lim);
}

/**
 * 创建原生一等智能体团队内核（统一融合 soul-swarm 与 agent-committee）。
 */
export function createTeamHub(deps = {}) {
  const {
    dataDir = null,
    pluginHost = null,
    controlHub = null,
    harnessRuntime = null,
    store = null,
    bus = null,
    swarmManager = null,
    committeeOrchestrator = null,
    codexEngine = null,
    autoInitNative = true,
    readonly = false,
    log = () => {},
  } = deps;

  let ownedSwarm = null;
  let ownedCommittee = null;
  let initPromise = null;
  const localListeners = new Set();

  function getCodexEngine() {
    return codexEngine || null;
  }

  function resolvePluginService(name) {
    if (!pluginHost || typeof pluginHost.getService !== 'function') return null;
    try { return pluginHost.getService(name) || null; } catch { return null; }
  }

  function getSwarm() {
    if (swarmManager) return swarmManager;
    const fromPlugin = resolvePluginService('swarm');
    if (fromPlugin) return fromPlugin;
    return ownedSwarm;
  }

  function getCommittee() {
    if (committeeOrchestrator) return committeeOrchestrator;
    const fromPlugin = resolvePluginService('committee');
    if (fromPlugin) return fromPlugin;
    return ownedCommittee;
  }

  function emitLocal(event) {
    const payload = { at: nowIso(), ...event };
    for (const fn of localListeners) {
      try { fn(payload); } catch {}
    }
  }

  async function ensureReady() {
    const curSw = getSwarm();
    const curCm = getCommittee();
    if (curSw && curCm) {
      if (!curSw._initialized && curSw !== resolvePluginService('swarm') && typeof curSw.init === 'function') {
        await curSw.init();
      }
      if (!curCm._loaded && typeof curCm.init === 'function') {
        await curCm.init();
      }
      return { swarm: curSw, committee: curCm };
    }
    if (!autoInitNative || !dataDir) {
      return { swarm: curSw, committee: curCm };
    }
    if (!initPromise) {
      initPromise = (async () => {
        if (!getSwarm() && !readonly) {
          const swModPath = resolveOptionalPluginModule('soul-swarm', 'lib', 'swarm-manager.mjs');
          if (swModPath) {
            const { SwarmManager } = await import(pathToFileURL(swModPath).href);
            const swDir = path.join(dataDir, 'plugins', 'soul-swarm', 'data');
            const sw = new SwarmManager({
              dataDir: swDir,
              controlHub: controlHub || globalThis.__controlHub || null,
              harnessRuntime: harnessRuntime || null,
              store: store || null,
              emitEvent: (ev, payload) => {
                if (bus && typeof bus.emit === 'function') {
                  try { bus.emit(ev, payload)?.catch?.(() => {}); } catch {}
                }
              },
              log: (m, lvl) => { try { log('[team/swarm] ' + m, lvl); } catch {} },
              monitorIntervalMs: 15000,
            });
            await sw.init();
            ownedSwarm = sw;
          }
        }
        if (!getCommittee() && !readonly) {
          const cmModPath = resolveOptionalPluginModule('agent-committee', 'lib', 'orchestrator.mjs');
          if (cmModPath) {
            const { CommitteeOrchestrator } = await import(pathToFileURL(cmModPath).href);
            const cmDir = path.join(dataDir, 'plugins', 'agent-committee', 'data');
            const cm = new CommitteeOrchestrator({
              dataDir: cmDir,
              getSwarm: () => getSwarm(),
              emitEvent: (ev, payload) => {
                if (bus && typeof bus.emit === 'function') {
                  try { bus.emit(ev, payload)?.catch?.(() => {}); } catch {}
                }
              },
              log: (m, lvl) => { try { log('[team/committee] ' + m, lvl); } catch {} },
              requireActorToken: true,
            });
            await cm.init();
            ownedCommittee = cm;
          }
        }
      })().catch((e) => {
        initPromise = null;
        try { log('[team] 原生团队初始化失败：' + String((e && e.message) || e), 'warn'); } catch {}
      });
    }
    await initPromise;
    return { swarm: getSwarm(), committee: getCommittee() };
  }

  function buildCommitteeToSwarmMap(cm) {
    const bySwarmId = new Map();
    if (!cm || !cm.state || !cm.state.committees) return bySwarmId;
    for (const c of Object.values(cm.state.committees)) {
      if (c && c.swarmId && c.committeeId) {
        bySwarmId.set(c.swarmId, c);
      }
    }
    return bySwarmId;
  }

  /**
   * 统一判定指定 Swarm 是否受委员会 C1/C2/C3 密封或去匿名化约束（fail-closed）。
   */
  function getCommitteeRestrictionForSwarm(cm, sw, swarmId) {
    const swInst = sw && typeof sw.getSwarm === 'function' ? sw.getSwarm(swarmId) : null;
    const extraCid = swInst && swInst.meta && swInst.meta.extra && swInst.meta.extra.committeeId
      ? String(swInst.meta.extra.committeeId)
      : null;
    let committee = null;
    if (cm && cm.state && cm.state.committees) {
      if (extraCid && cm.state.committees[extraCid]) {
        committee = cm.state.committees[extraCid];
      } else {
        for (const c of Object.values(cm.state.committees)) {
          if (c && c.swarmId === swarmId) {
            committee = c;
            break;
          }
        }
      }
    }
    if (!committee && !extraCid) {
      return { linked: false, restricted: false, sealed: false, identityRevealed: true, committeeId: null, phase: null };
    }
    if (!committee) {
      return { linked: true, restricted: true, sealed: true, identityRevealed: false, committeeId: extraCid, phase: 'SEALED' };
    }
    const phase = String(committee.phase || 'OPEN');
    const sealed = isSealedPhase(phase);
    const identityRevealed = isIdentityRevealed(phase);
    return {
      linked: true,
      restricted: sealed || !identityRevealed,
      sealed,
      identityRevealed,
      committeeId: committee.committeeId,
      phase,
    };
  }

  function buildSwarmInstanceItem(s, restriction = null) {
    const restricted = Boolean(restriction && restriction.restricted);
    const membersCount = Number(s.membersCount) || 0;
    const workingCount = Number(s.workingCount) || 0;
    const waitingCount = Number(s.waitingCount) || 0;
    const queuedCount = Number(s.queuedCount) || 0;
    const openAttentions = Number(s.openAttentions) || 0;
    return {
      kind: 'swarm',
      id: s.id,
      title: s.title || s.id,
      status: s.status || 'active',
      phase: restriction ? restriction.phase : null,
      sealed: Boolean(restriction && restriction.sealed),
      identityRevealed: restriction ? Boolean(restriction.identityRevealed) : true,
      ...(restricted ? { committeeSealed: true } : {}),
      owner: restricted ? null : (s.owner || null),
      membersCount,
      totalMembersCount: Number(s.totalMembersCount ?? membersCount) || membersCount,
      workingCount,
      waitingCount,
      queuedCount,
      openAttentions,
      boardSeq: Number(s.boardSeq) || 0,
      swarmId: s.id,
      linkedCommitteeId: (restriction && restriction.committeeId) || null,
      dagSummary: null,
      elapsedMs: Number(s.elapsedMs) || safeElapsedMs(s.createdAt, s.terminatedAt),
      createdAt: s.createdAt || null,
      updatedAt: s.updatedAt || s.createdAt || null,
      workers: restricted
        ? projectRestrictedWorkers(s.workers, restriction.sealed)
        : (Array.isArray(s.workers) ? s.workers : []),
    };
  }

  function buildCommitteeInstanceItem(c, sw) {
    const now = Date.now();
    const sealed = isSealedPhase(c.phase);
    const identityRevealed = isIdentityRevealed(c.phase);
    let swStatus = null;
    if (sw && c.swarmId && typeof sw.getStatus === 'function') {
      try {
        const st = sw.getStatus(c.swarmId, { includeKilled: false, includeAcked: false, recentBoard: 0 });
        if (st && st.ok) swStatus = st;
      } catch {}
    }
    const activeSwMembers = swStatus?.counts?.activeMembers ?? 0;
    const workingCount = swStatus?.counts?.working ?? 0;
    const queuedCount = swStatus?.counts?.queued ?? 0;
    const openAttentions = swStatus?.counts?.openAttentions ?? 0;
    const membersCount = Math.max(Number(c.memberCount) || 0, activeSwMembers);
    const endAt = c.phase === 'CLOSED' ? (c.updatedAt || null) : null;

    return {
      kind: 'committee',
      id: c.committeeId,
      title: c.topic || c.committeeId,
      status: normalizeCommitteeStatus(c.phase),
      phase: c.phase || 'OPEN',
      sealed,
      identityRevealed,
      deliberationMode: c.deliberationMode || 'blind_only',
      acceptanceProfile: c.acceptanceProfile || 'standard',
      chair: c.chair ? { id: c.chair.id, host: c.chair.host, model: c.chair.model || null } : null,
      membersCount,
      workingCount,
      waitingCount: Math.max(0, activeSwMembers - workingCount),
      queuedCount,
      openAttentions,
      unreadChairNotices: Number(c.unreadChairNotices) || 0,
      swarmId: c.swarmId || null,
      linkedCommitteeId: null,
      dagSummary: c.dag || null,
      deliberationRound: Number(c.deliberationRound) || 0,
      discussionRound: Number(c.discussionRound) || 0,
      deliberationOutcome: sealed ? null : (c.deliberationOutcome || null),
      auditVerdict: sealed ? null : (c.auditVerdict || null),
      elapsedMs: safeElapsedMs(c.createdAt, endAt, now),
      createdAt: c.createdAt || null,
      updatedAt: c.updatedAt || c.createdAt || null,
    };
  }

  function buildCodexInstanceItem(a) {
    const running = a.status === 'running';
    return {
      kind: 'codex',
      id: a.id,
      title: a.name || a.id,
      status: a.status || 'done',
      phase: a.phase || null,
      activeMembers: running ? 1 : 0,
      totalMembers: 1,
      membersCount: 1,
      workingCount: running ? 1 : 0,
      waitingCount: 0,
      queuedCount: 0,
      openAttentions: a.stallWarning ? 1 : 0,
      elapsedMs: Number(a.durationMs) || 0,
      createdAt: a.startedAt ? new Date(a.startedAt).toISOString() : null,
      updatedAt: (a.finishedAt || a.startedAt) ? new Date(a.finishedAt || a.startedAt).toISOString() : null,
      meta: {
        provider: a.provider,
        rolePreset: a.rolePreset || null,
        model: a.model || 'config-default',
        phase: a.phase || null,
        costCny: Number(a.costCny) || 0,
        savedCny: Number(a.savedCny) || 0,
      },
    };
  }

  function buildDefaultCodexPool() {
    const pricing = getDeepSeekPricingStatus();
    return {
      available: false,
      codexBinaryFound: false,
      routingMode: 'smart',
      autoThresholdPct: 98,
      providers: {
        official: { ready: false, coolingDown: false, runs: 0, active: 0, costCny: 0, savedCny: 0 },
        ssll: { ready: false, runs: 0, active: 0, costCny: 0, savedCny: 0 },
        deepseek: { ready: false, runs: 0, active: 0, costCny: 0, savedCny: 0 },
      },
      officialQuota: {
        used5hPct: null,
        used7dPct: null,
        cooldownUntil: null,
      },
      deepseekPricing: {
        tier: pricing.tier,
        multiplier: pricing.multiplier,
        label: pricing.label,
        nextSwitchText: pricing.nextSwitchText,
      },
      totals: {
        totalAgents: 0,
        runningAgents: 0,
        totalTokens: 0,
        totalCostCny: 0,
        totalSavedCny: 0,
      },
    };
  }

  async function listInstances({ kind = null, status = null, includeLinkedSwarms = true } = {}) {
    await ensureReady();
    const sw = getSwarm();
    const cm = getCommittee();
    const cx = getCodexEngine();
    const normKind = kind ? String(kind).trim().toLowerCase() : null;
    const normStatus = status ? String(status).trim().toLowerCase() : null;

    const out = [];

    if ((!normKind || normKind === 'committee') && cm && typeof cm.overview === 'function') {
      const ov = cm.overview();
      const list = Array.isArray(ov && ov.committees) ? ov.committees : [];
      for (const c of list) {
        out.push(buildCommitteeInstanceItem(c, sw));
      }
    }

    if ((!normKind || normKind === 'swarm') && sw) {
      const list = typeof sw.listSwarmsDetailed === 'function'
        ? sw.listSwarmsDetailed()
        : (typeof sw.listSwarms === 'function' ? sw.listSwarms() : []);
      for (const s of list) {
        const restriction = getCommitteeRestrictionForSwarm(cm, sw, s.id);
        if (!includeLinkedSwarms && restriction.linked) continue;
        out.push(buildSwarmInstanceItem(s, restriction));
      }
    }

    if ((!normKind || normKind === 'codex') && cx && typeof cx.listAgents === 'function') {
      for (const a of cx.listAgents()) {
        out.push(buildCodexInstanceItem(a));
      }
    }

    const filtered = normStatus
      ? out.filter((item) => {
        const st = String(item.status || '').toLowerCase();
        const ph = String(item.phase || '').toLowerCase();
        if (normStatus === 'active') {
          if (item.kind === 'swarm') return st === 'active';
          if (item.kind === 'codex') return st === 'running';
          return isCommitteeActivePhase(item.phase);
        }
        return st === normStatus || ph === normStatus;
      })
      : out;

    filtered.sort((a, b) => String(b.updatedAt || b.createdAt || '').localeCompare(String(a.updatedAt || a.createdAt || '')));
    return {
      ok: true,
      count: filtered.length,
      instances: filtered,
    };
  }

  async function overview() {
    await ensureReady();
    const sw = getSwarm();
    const cm = getCommittee();
    const cx = getCodexEngine();

    const hosts = sw && typeof sw.adapterCapabilities === 'function'
      ? sw.adapterCapabilities()
      : null;

    const swarmsRaw = sw
      ? (typeof sw.listSwarmsDetailed === 'function' ? sw.listSwarmsDetailed() : sw.listSwarms())
      : [];
    const committeesRaw = cm && typeof cm.overview === 'function'
      ? ((cm.overview() || {}).committees || [])
      : [];

    const swarmItems = swarmsRaw.map((s) => buildSwarmInstanceItem(s, getCommitteeRestrictionForSwarm(cm, sw, s.id)));
    const committeeItems = committeesRaw.map((c) => buildCommitteeInstanceItem(c, sw));

    let onlineMembers = 0;
    let workingMembers = 0;
    let waitingMembers = 0;
    let queuedMembers = 0;
    const openAttentionsList = [];

    for (const s of swarmsRaw) {
      onlineMembers += Number(s.membersCount) || 0;
      workingMembers += Number(s.workingCount) || 0;
      waitingMembers += Number(s.waitingCount) || 0;
      queuedMembers += Number(s.queuedCount) || 0;

      if (sw && typeof sw.getStatus === 'function') {
        try {
          const st = sw.getStatus(s.id, { includeKilled: false, includeAcked: false, recentBoard: 0 });
          const restriction = getCommitteeRestrictionForSwarm(cm, sw, s.id);
          if (st && st.ok && Array.isArray(st.attentions)) {
            for (const att of st.attentions) {
              if (restriction.restricted) {
                openAttentionsList.push({
                  id: att.id,
                  kind: 'committee',
                  instanceId: restriction.committeeId || s.id,
                  swarmId: s.id,
                  attentionKind: att.kind || 'fyi',
                  severity: att.severity || 'info',
                  count: Number(att.occurrences ?? att.count) || 1,
                  at: att.lastSeenAt || att.createdAt || null,
                  sealed: true,
                });
              } else {
                openAttentionsList.push({
                  id: att.id,
                  kind: restriction.linked ? 'committee' : 'swarm',
                  instanceId: restriction.committeeId || s.id,
                  swarmId: s.id,
                  attentionKind: att.kind || 'fyi',
                  severity: att.severity || 'info',
                  agent: att.agent || null,
                  parent: att.parent || null,
                  summary: String(att.summary || '').slice(0, 280),
                  count: Number(att.occurrences ?? att.count) || 1,
                  at: att.lastSeenAt || att.createdAt || null,
                });
              }
            }
          }
        } catch {}
      }
    }

    const activeDagWaves = [];
    let dagNodesTotal = 0;
    let dagNodesRunning = 0;
    let dagNodesVerified = 0;

    for (const c of committeesRaw) {
      if (!c.dag) continue;
      const counts = c.dag.counts || {};
      const total = Number(c.dag.total) || 0;
      const running = Number(counts.running) || 0;
      const ready = Number(counts.ready) || 0;
      const verified = Number(counts.verified) || 0;
      const submitted = Number(counts.submitted) || 0;
      const blocked = Number(counts.blocked) || 0;

      dagNodesTotal += total;
      dagNodesRunning += running;
      dagNodesVerified += verified;

      if (isCommitteeActivePhase(c.phase) && total > 0) {
        let activeNodes = [];
        try {
          const st = cm.getStatus(c.committeeId, { redactSealed: true });
          if (st && st.ok && st.dag && Array.isArray(st.dag.nodes)) {
            activeNodes = st.dag.nodes
              .filter((n) => ['ready', 'running', 'submitted', 'blocked'].includes(n.status))
              .slice(0, 12)
              .map((n) => ({
                id: n.id,
                title: n.title || n.id,
                status: n.status,
                owner: n.owner || null,
                assignedEngineer: n.assignedEngineer || null,
                supervisionState: n.supervisionState || null,
              }));
          }
        } catch {}
        activeDagWaves.push({
          committeeId: c.committeeId,
          swarmId: c.swarmId || null,
          title: c.topic || c.committeeId,
          phase: c.phase,
          total,
          running,
          ready,
          submitted,
          verified,
          blocked,
          allVerified: Boolean(c.dag.allVerified),
          activeNodes,
        });
      }
    }

    openAttentionsList.sort((a, b) => String(b.at || '').localeCompare(String(a.at || '')));

    const activeSwarmCount = swarmItems.filter((s) => s.status === 'active').length;
    const activeCommitteeCount = committeeItems.filter((c) => isCommitteeActivePhase(c.phase)).length;
    const codexPool = cx && typeof cx.getPoolStatus === 'function'
      ? cx.getPoolStatus()
      : buildDefaultCodexPool();
    const codexAgents = cx && typeof cx.listAgents === 'function' ? cx.listAgents() : [];
    const codexItems = codexAgents.map(buildCodexInstanceItem);
    const codexTotal = Number(codexPool.totals?.totalAgents) || codexItems.length;
    const codexRunning = Number(codexPool.totals?.runningAgents) || codexItems.filter((x) => x.status === 'running').length;
    const codexSavedCny = Number(codexPool.totals?.totalSavedCny) || 0;
    const codexReady = Boolean(cx && (typeof cx.isAvailable === 'function' ? cx.isAvailable() : true));

    const instances = [...committeeItems, ...swarmItems, ...codexItems].sort((a, b) =>
      String(b.updatedAt || b.createdAt || '').localeCompare(String(a.updatedAt || a.createdAt || ''))
    );

    return {
      ok: true,
      generatedAt: nowIso(),
      engines: {
        swarmReady: Boolean(sw),
        committeeReady: Boolean(cm),
        codexReady,
        sharedWithPluginHost: {
          swarm: Boolean(sw && resolvePluginService('swarm') === sw),
          committee: Boolean(cm && resolvePluginService('committee') === cm),
        },
      },
      hosts,
      codexPool,
      summary: {
        totalInstances: instances.length,
        activeInstances: activeSwarmCount + activeCommitteeCount + codexRunning,
        swarmCount: swarmItems.length,
        activeSwarmCount,
        committeeCount: committeeItems.length,
        activeCommitteeCount,
        codexTotal,
        codexRunning,
        codexSavedCny,
        onlineMembers,
        workingMembers,
        waitingMembers,
        queuedMembers,
        openAttentions: openAttentionsList.length,
        activeDagWaves: activeDagWaves.length,
        dagNodesTotal,
        dagNodesRunning,
        dagNodesVerified,
      },
      activeDagWaves,
      openAttentions: openAttentionsList.slice(0, 50),
      instances,
    };
  }

  async function getInstanceDetail(kind, id, opts = {}) {
    await ensureReady();
    const normKind = String(kind || '').trim().toLowerCase();
    const normId = String(id || '').trim();
    if (!TEAM_KINDS.includes(normKind)) {
      return { ok: false, status: 400, code: 'INVALID_KIND', message: 'kind 必须为 swarm、committee 或 codex' };
    }
    if (!normId) {
      return { ok: false, status: 400, code: 'BAD_ID', message: '缺少团队实例 id' };
    }

    const includeKilled = opts.includeKilled !== false;
    const includeAcked = Boolean(opts.includeAcked);
    const recentBoard = Math.max(1, Math.min(200, Number(opts.recentBoard) || 50));
    const logLimit = Math.max(1, Math.min(100, Number(opts.logLimit) || 25));

    const sw = getSwarm();
    const cm = getCommittee();
    const cx = getCodexEngine();

    if (normKind === 'codex') {
      if (!cx) return { ok: false, status: 503, code: 'CODEX_UNAVAILABLE', message: 'Codex 引擎尚未就绪' };
      const agent = cx.getAgent(normId);
      if (!agent) {
        return { ok: false, status: 404, code: 'CODEX_AGENT_NOT_FOUND', message: '找不到指定的 Codex 专家实例' };
      }
      return {
        ok: true,
        kind: 'codex',
        id: agent.id,
        title: agent.name,
        status: agent.status,
        phase: agent.phase,
        elapsedMs: agent.durationMs,
        createdAt: agent.startedAt ? new Date(agent.startedAt).toISOString() : null,
        updatedAt: (agent.finishedAt || agent.startedAt) ? new Date(agent.finishedAt || agent.startedAt).toISOString() : null,
        agent,
        instance: agent,
        meta: {
          provider: agent.provider,
          rolePreset: agent.rolePreset,
          model: agent.model,
          phase: agent.phase,
          costCny: agent.costCny,
          savedCny: agent.savedCny,
        },
      };
    }

    if (normKind === 'swarm') {
      if (!sw) return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: 'Swarm 引擎尚未就绪' };
      let detail = null;
      if (typeof sw.getSwarmDetail === 'function') {
        detail = sw.getSwarmDetail(normId, { includeKilled, includeAcked, recentBoard, logLimit });
      } else if (typeof sw.getStatus === 'function') {
        // 兼容旧版 soul-swarm 插件（无 getSwarmDetail）：安全退回 getStatus 并构造 workers/board 视图
        const base = sw.getStatus(normId, { includeKilled, includeAcked, recentBoard });
        if (base && base.ok) {
          const rosterList = Array.isArray(base.roster) ? base.roster : [];
          const boardList = Array.isArray(base.recentBoard) ? base.recentBoard : [];
          detail = {
            ...base,
            elapsedMs: safeElapsedMs(base.swarm?.createdAt, base.swarm?.terminatedAt),
            board: boardList,
            workers: rosterList.map((m) => ({
              ...m,
              logs: boardList.filter((e) => e && e.agent === m.name).slice(-logLimit),
            })),
          };
        } else {
          detail = base;
        }
      }
      if (!detail || !detail.ok) {
        return {
          ok: false,
          status: detail && detail.code === 'SWARM_NOT_FOUND' ? 404 : 400,
          code: (detail && detail.code) || 'SWARM_NOT_FOUND',
          message: (detail && detail.message) || '找不到指定的 Swarm 实例',
        };
      }
      const restriction = getCommitteeRestrictionForSwarm(cm, sw, normId);

      // H3 硬红线：若该 Swarm 关联了一个仍处于未封轮或未揭示身份状态的委员会，强制返回白名单脱敏视图！
      if (restriction.restricted) {
        const safeWorkers = projectRestrictedWorkers(detail.workers, restriction.sealed);
        const safeBoard = (Array.isArray(detail.board || detail.recentBoard) ? (detail.board || detail.recentBoard) : []).map((e) => ({
          seq: e.seq ?? null,
          time: e.time || e.at || null,
          channel: e.channel || null,
          kind: e.kind || null,
          sealed: true,
        }));
        const safeAttentions = (Array.isArray(detail.attentions) ? detail.attentions : []).map((a) => ({
          id: a.id,
          kind: a.kind || null,
          at: a.createdAt || a.lastSeenAt || null,
          acked: Boolean(a.acked),
          sealed: true,
        }));
        return {
          ok: true,
          kind: 'swarm',
          id: normId,
          title: detail.swarm?.title || normId,
          status: detail.swarm?.status || 'active',
          phase: restriction.phase,
          sealed: restriction.sealed,
          identityRevealed: restriction.identityRevealed,
          committeeSealed: true,
          swarmId: normId,
          linkedCommitteeId: restriction.committeeId,
          elapsedMs: detail.elapsedMs || 0,
          createdAt: detail.swarm?.createdAt || null,
          updatedAt: detail.swarm?.updatedAt || detail.swarm?.createdAt || null,
          counts: detail.counts || null,
          hosts: detail.hosts || null,
          workers: safeWorkers,
          roster: safeWorkers,
          queuedMembers: Array.isArray(detail.queuedMembers)
            ? detail.queuedMembers.map((q, idx) => ({ key: `queued-${idx + 1}`, role: q.role || null, tier: q.tier ?? null, status: 'queued', sealed: true }))
            : [],
          dag: null,
          board: safeBoard,
          messages: safeBoard,
          attentions: safeAttentions,
          channels: detail.channels || [],
          recentLogs: [],
          instance: detail.swarm ? {
            id: detail.swarm.id,
            title: detail.swarm.title,
            status: detail.swarm.status,
            createdAt: detail.swarm.createdAt,
            updatedAt: detail.swarm.updatedAt,
          } : null,
        };
      }

      const board = Array.isArray(detail.board) ? detail.board : (detail.recentBoard || []);
      const workers = Array.isArray(detail.workers) ? detail.workers : [];
      const recentLogs = extractRecentLogs(workers, board, logLimit * 2);

      return {
        ok: true,
        kind: 'swarm',
        id: normId,
        title: detail.swarm?.title || normId,
        status: detail.swarm?.status || 'active',
        phase: restriction.phase,
        sealed: false,
        identityRevealed: true,
        swarmId: normId,
        linkedCommitteeId: restriction.committeeId,
        elapsedMs: detail.elapsedMs || 0,
        createdAt: detail.swarm?.createdAt || null,
        updatedAt: detail.swarm?.updatedAt || detail.swarm?.createdAt || null,
        counts: detail.counts || null,
        hosts: detail.hosts || null,
        workers,
        roster: detail.roster || [],
        queuedMembers: detail.queuedMembers || [],
        dag: null,
        board,
        messages: board,
        attentions: detail.attentions || [],
        channels: detail.channels || [],
        recentLogs,
        instance: detail.swarm || null,
      };
    }

    // kind === 'committee'
    if (!cm) return { ok: false, status: 503, code: 'COMMITTEE_UNAVAILABLE', message: 'Committee 引擎尚未就绪' };
    const statusView = cm.getStatus(normId, { redactSealed: true });
    if (!statusView || !statusView.ok) {
      return {
        ok: false,
        status: statusView && statusView.code === 'COMMITTEE_NOT_FOUND' ? 404 : 400,
        code: (statusView && statusView.code) || 'COMMITTEE_NOT_FOUND',
        message: (statusView && statusView.message) || '找不到指定的 Committee 实例',
      };
    }

    const sealed = Boolean(statusView.sealed);
    const identityRevealed = Boolean(statusView.identityRevealed);
    const restricted = sealed || !identityRevealed;
    const endAt = statusView.phase === 'CLOSED' ? (statusView.updatedAt || null) : null;

    // H3 硬红线：在 sealed || !identityRevealed 期间严禁调 sw.getSwarmDetail，严格仅从 redact.mjs 的白名单投影 statusView.swarm 映射！
    let workersView = [];
    let rosterView = [];
    let boardView = [];
    let attentionsView = [];
    let recentLogsView = [];
    let countsView = (statusView.swarm && statusView.swarm.counts) || {
      activeMembers: (statusView.members || []).length,
      working: 0,
      queued: 0,
      boardSeq: 0,
      openAttentions: 0,
    };
    let hostsView = (statusView.swarm && statusView.swarm.hosts) || null;

    if (restricted) {
      const safeSessions = projectCommitteeSessionsFromStatus(statusView);
      workersView = safeSessions;
      rosterView = safeSessions;
      // H3 硬红线：只要 sealed || !identityRevealed，board 与 attentions 均强制剥离 text / summary / agent，防止 @rev-<memberId> 或封轮公示泄露真实身份
      boardView = (Array.isArray(statusView.swarm?.board) ? statusView.swarm.board : []).map((e) => ({
        seq: e.seq ?? null,
        channel: e.channel || null,
        kind: e.kind || null,
        at: e.at || e.time || null,
        sealed: true,
      }));
      attentionsView = (Array.isArray(statusView.swarm?.attentions) ? statusView.swarm.attentions : []).map((a) => ({
        id: a.id,
        kind: a.kind || null,
        at: a.at || a.createdAt || null,
        acked: Boolean(a.acked),
        sealed: true,
      }));
      recentLogsView = [];
    } else {
      let swDetail = null;
      if (sw && statusView.swarmId && typeof sw.getSwarmDetail === 'function') {
        try {
          const sd = sw.getSwarmDetail(statusView.swarmId, { includeKilled, includeAcked, recentBoard, logLimit });
          if (sd && sd.ok) swDetail = sd;
        } catch {}
      }
      boardView = (swDetail && (swDetail.board || swDetail.recentBoard)) || (statusView.swarm && statusView.swarm.recentBoard) || [];
      workersView = (swDetail && swDetail.workers) || [];
      rosterView = (swDetail && swDetail.roster) || (statusView.swarm && statusView.swarm.roster) || [];
      attentionsView = (swDetail && swDetail.attentions) || (statusView.swarm && statusView.swarm.attentions) || [];
      recentLogsView = extractRecentLogs(workersView, boardView, logLimit * 2);
      if (swDetail && swDetail.counts) countsView = swDetail.counts;
      if (swDetail && swDetail.hosts) hostsView = swDetail.hosts;
    }

    return {
      ok: true,
      kind: 'committee',
      id: statusView.committeeId,
      title: statusView.topic || statusView.committeeId,
      status: normalizeCommitteeStatus(statusView.phase),
      phase: statusView.phase,
      sealed,
      identityRevealed,
      deliberationMode: statusView.deliberationMode || 'blind_only',
      acceptanceProfile: statusView.acceptanceProfile || 'standard',
      swarmId: statusView.swarmId || null,
      elapsedMs: safeElapsedMs(statusView.createdAt, endAt),
      createdAt: statusView.createdAt || null,
      updatedAt: statusView.updatedAt || statusView.createdAt || null,
      chair: statusView.chair || null,
      counts: countsView,
      hosts: hostsView,
      workers: workersView,
      roster: rosterView,
      members: statusView.members || [],
      dag: statusView.dag || null,
      board: boardView,
      messages: boardView,
      attentions: attentionsView,
      recentLogs: recentLogsView,
      deliberation: restricted ? anonymizePhaseSlice(statusView.deliberation) : (statusView.deliberation || null),
      discussion: restricted ? anonymizePhaseSlice(statusView.discussion) : (statusView.discussion || null),
      acceptance: restricted ? anonymizePhaseSlice(statusView.acceptance) : (statusView.acceptance || null),
      audit: statusView.audit || null,
      finalAnalysis: statusView.finalAnalysis || null,
      phaseHistory: statusView.phaseHistory || [],
      chairInbox: identityRevealed ? (statusView.chairInbox || []) : [],
      instance: {
        committeeId: statusView.committeeId,
        swarmId: statusView.swarmId,
        topic: statusView.topic,
        question: statusView.question,
        phase: statusView.phase,
        sealed,
        identityRevealed,
        deliberationMode: statusView.deliberationMode,
        acceptanceProfile: statusView.acceptanceProfile,
      },
    };
  }

  async function steerInstance(kind, id, body = {}) {
    if (readonly) {
      return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止发送团队纠偏指令' };
    }
    await ensureReady();
    const normKind = String(kind || '').trim().toLowerCase();
    const normId = String(id || '').trim();
    if (!TEAM_KINDS.includes(normKind)) {
      return { ok: false, status: 400, code: 'INVALID_KIND', message: 'kind 必须为 swarm、committee 或 codex' };
    }
    const text = String(body.text ?? body.message ?? '').trim().slice(0, 4000);
    if (!text) {
      return { ok: false, status: 400, code: 'EMPTY_TEXT', message: '纠偏指令 text 不能为空' };
    }

    const sw = getSwarm();
    const cm = getCommittee();
    const cx = getCodexEngine();

    if (normKind === 'codex') {
      if (!cx) return { ok: false, status: 503, code: 'CODEX_UNAVAILABLE', message: 'Codex 引擎尚未就绪' };
      try {
        const agent = cx.steerAgent(normId, text);
        emitLocal({ type: 'steer', kind: 'codex', id: normId, text, agent });
        return { ok: true, kind: 'codex', id: agent.id, agent };
      } catch (e) {
        return {
          ok: false,
          status: e?.status || 400,
          code: e?.code || 'CODEX_STEER_FAILED',
          message: String(e?.message || e),
        };
      }
    }

    if (normKind === 'swarm') {
      if (!sw) return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: 'Swarm 引擎尚未就绪' };
      const r = await sw.steerControl(normId, {
        target: body.target || body.worker || body.member || null,
        broadcast: Boolean(body.broadcast),
        text,
        channel: body.channel || 'general',
        sender: body.sender || body.actor || 'team-mission-control',
        wake: body.wake !== false && body.autoWake !== false,
      });
      if (!r.ok) {
        const status = r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400;
        return { ...r, status };
      }
      emitLocal({ type: 'steer', kind: 'swarm', id: normId, target: body.target || null, mode: r.mode, entry: r.entry });
      return { ...r, kind: 'swarm', id: normId };
    }

    if (!cm) return { ok: false, status: 503, code: 'COMMITTEE_UNAVAILABLE', message: 'Committee 引擎尚未就绪' };
    const snap = typeof cm.getCommitteeSnapshotRaw === 'function' ? cm.getCommitteeSnapshotRaw(normId) : null;
    if (!snap || !snap.ok || !snap.committee) {
      return { ok: false, status: 404, code: 'COMMITTEE_NOT_FOUND', message: '找不到指定的 Committee 实例' };
    }
    const c = snap.committee;
    if (c.phase === 'CLOSED') {
      return { ok: false, status: 409, code: 'COMMITTEE_CLOSED', message: '委员会已结案关闭，无法再纠偏' };
    }

    if (body.nodeId && c.phase === 'EXECUTING' && typeof cm.engineerControl === 'function') {
      const engRes = await cm.engineerControl({
        committeeId: c.committeeId,
        memberId: body.memberId || c.chair?.id || 'chair',
        nodeId: String(body.nodeId).trim(),
        action: 'steer',
        text,
      });
      if (engRes && engRes.ok) {
        emitLocal({ type: 'steer', kind: 'committee', id: c.committeeId, nodeId: body.nodeId, text });
        return { ...engRes, kind: 'committee', id: c.committeeId, swarmId: c.swarmId };
      }
      return { ...(engRes || { ok: false, code: 'STEER_FAILED' }), status: 400 };
    }

    if (!sw || !c.swarmId) {
      return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: '委员会底层 Swarm 服务不可用' };
    }

    let resolvedTarget = body.target || body.worker || body.member || null;
    if (resolvedTarget && c.memberRuntime && c.memberRuntime[resolvedTarget]) {
      const rt = c.memberRuntime[resolvedTarget];
      const swInst = sw.getSwarm(c.swarmId);
      const cand = rt.execSwarmName || rt.reviewSwarmName;
      if (cand && swInst && swInst.roster.get(cand) && !swInst.roster.get(cand).killed) {
        resolvedTarget = cand;
      }
    }

    const r = await sw.steerControl(c.swarmId, {
      target: resolvedTarget,
      broadcast: Boolean(body.broadcast) || !resolvedTarget,
      text,
      channel: body.channel || 'escalation',
      sender: body.sender || body.actor || 'team-mission-control',
      wake: body.wake !== false && body.autoWake !== false,
    });
    if (!r.ok) {
      const status = r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400;
      return { ...r, status };
    }

    if (typeof cm._recordEvent === 'function') {
      try {
        await cm._recordEvent('team.steer', {
          committeeId: c.committeeId,
          swarmId: c.swarmId,
          mode: r.mode,
          targets: r.targets,
          sender: body.sender || body.actor || 'team-mission-control',
        }, `cm:steer:${c.committeeId}:${Date.now()}`);
      } catch {}
    }
    emitLocal({
      type: 'steer',
      kind: 'committee',
      id: c.committeeId,
      swarmId: c.swarmId,
      mode: r.mode,
      targets: r.targets,
      entry: r.entry,
    });
    return { ...r, kind: 'committee', id: c.committeeId, committeeId: c.committeeId, swarmId: c.swarmId };
  }

  async function killInstance(kind, id, body = {}) {
    if (readonly) {
      return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止终止团队或成员' };
    }
    await ensureReady();
    const normKind = String(kind || '').trim().toLowerCase();
    const normId = String(id || '').trim();
    if (!TEAM_KINDS.includes(normKind)) {
      return { ok: false, status: 400, code: 'INVALID_KIND', message: 'kind 必须为 swarm、committee 或 codex' };
    }

    const targetRaw = String(body.target || body.worker || body.member || '').trim();
    const scopeRaw = String(body.scope || '').trim().toLowerCase();
    const killWhole = Boolean(body.all)
      || scopeRaw === 'swarm'
      || scopeRaw === 'committee'
      || scopeRaw === 'team'
      || !targetRaw
      || targetRaw === '*'
      || targetRaw === 'all';
    const reason = String(body.reason || 'terminated by team-mission-control').trim().slice(0, 200);
    const archive = Boolean(body.archive);
    const cascade = body.cascade !== false;
    const actor = String(body.actor || body.sender || 'team-mission-control').trim().slice(0, 64);

    const sw = getSwarm();
    const cm = getCommittee();
    const cx = getCodexEngine();

    if (normKind === 'codex') {
      if (!cx) return { ok: false, status: 503, code: 'CODEX_UNAVAILABLE', message: 'Codex 引擎尚未就绪' };
      try {
        const agent = cx.stopAgent(normId, { remove: Boolean(body.remove) });
        emitLocal({ type: 'kill', kind: 'codex', id: normId, reason, agent });
        return { ok: true, kind: 'codex', id: agent.id, status: agent.status, agent, reason };
      } catch (e) {
        return {
          ok: false,
          status: e?.status || 400,
          code: e?.code || 'CODEX_STOP_FAILED',
          message: String(e?.message || e),
        };
      }
    }

    if (normKind === 'swarm') {
      if (!sw) return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: 'Swarm 引擎尚未就绪' };
      const r = killWhole
        ? await sw.killSwarm(normId, { reason, archive, actor })
        : await sw.killMember(normId, targetRaw, { reason, archive, cascade, actor });
      if (!r.ok) {
        const status = r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400;
        return { ...r, status };
      }
      emitLocal({ type: 'kill', kind: 'swarm', id: normId, scope: r.scope, killed: r.killed, reason });
      return { ...r, kind: 'swarm', id: normId };
    }

    if (!cm) return { ok: false, status: 503, code: 'COMMITTEE_UNAVAILABLE', message: 'Committee 引擎尚未就绪' };
    const snap = typeof cm.getCommitteeSnapshotRaw === 'function' ? cm.getCommitteeSnapshotRaw(normId) : null;
    if (!snap || !snap.ok || !snap.committee) {
      return { ok: false, status: 404, code: 'COMMITTEE_NOT_FOUND', message: '找不到指定的 Committee 实例' };
    }
    const c = snap.committee;

    if (!killWhole) {
      if (!sw || !c.swarmId) {
        return { ok: false, status: 503, code: 'SWARM_UNAVAILABLE', message: '委员会底层 Swarm 服务不可用' };
      }
      let resolvedTarget = targetRaw;
      if (c.memberRuntime && c.memberRuntime[targetRaw]) {
        const rt = c.memberRuntime[targetRaw];
        const swInst = sw.getSwarm(c.swarmId);
        const cand = rt.execSwarmName || rt.reviewSwarmName;
        if (cand && swInst && swInst.roster.get(cand) && !swInst.roster.get(cand).killed) {
          resolvedTarget = cand;
        }
      }
      const r = await sw.killMember(c.swarmId, resolvedTarget, { reason, archive, cascade, actor });
      if (!r.ok) {
        const status = r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400;
        return { ...r, status };
      }
      if (typeof cm._recordEvent === 'function') {
        try {
          await cm._recordEvent('team.kill_member', {
            committeeId: c.committeeId,
            swarmId: c.swarmId,
            target: resolvedTarget,
            killed: r.killed,
            reason,
            actor,
          }, `cm:killm:${c.committeeId}:${Date.now()}`);
        } catch {}
      }
      emitLocal({ type: 'kill', kind: 'committee', id: c.committeeId, scope: 'worker', killed: r.killed, reason });
      return { ...r, kind: 'committee', id: c.committeeId, committeeId: c.committeeId, swarmId: c.swarmId };
    }

    const dissRes = await cm.dissolve({ committeeId: c.committeeId, reason, archive });
    if (!dissRes || !dissRes.ok) {
      return { ...(dissRes || { ok: false, code: 'DISSOLVE_FAILED' }), status: 400 };
    }
    let swarmKillRes = null;
    if (sw && c.swarmId && sw.getSwarm(c.swarmId)) {
      try {
        swarmKillRes = await sw.killSwarm(c.swarmId, { reason: `[committee dissolve] ${reason}`, archive, actor });
      } catch {}
    }
    const auditRecord = {
      event: 'audit_kill',
      scope: 'committee',
      committeeId: c.committeeId,
      swarmId: c.swarmId,
      actor,
      reason,
      killed: (swarmKillRes && swarmKillRes.killed) || [],
      at: nowIso(),
    };
    emitLocal({ type: 'kill', kind: 'committee', id: c.committeeId, scope: 'committee', phase: dissRes.phase, audit: auditRecord });
    return {
      ok: true,
      kind: 'committee',
      id: c.committeeId,
      committeeId: c.committeeId,
      swarmId: c.swarmId,
      scope: 'committee',
      phase: dissRes.phase,
      status: 'closed',
      killed: auditRecord.killed,
      audit: auditRecord,
      reason,
    };
  }

  async function subscribeStream(kind, id, onEvent) {
    await ensureReady();
    const normKind = String(kind || '').trim().toLowerCase();
    const normId = String(id || '').trim();
    if (!TEAM_KINDS.includes(normKind)) {
      return { ok: false, status: 400, code: 'INVALID_KIND', message: 'kind 必须为 swarm、committee 或 codex' };
    }
    const detail = await getInstanceDetail(normKind, normId, { includeKilled: true, recentBoard: 30, logLimit: 15 });
    if (!detail.ok) return detail;

    const sw = getSwarm();
    const cm = getCommittee();
    const cx = getCodexEngine();
    const cleanups = [];

    if (normKind === 'codex' && cx) {
      const onState = (agent) => {
        if (agent && agent.id === normId) {
          onEvent('state', { kind: 'codex', id: normId, agent });
        }
      };
      const onOutput = (ev) => {
        if (ev && ev.agentId === normId) {
          onEvent('output', { kind: 'codex', id: normId, seq: ev.seq, data: ev.data });
        }
      };
      const onRemoved = (ev) => {
        if (ev && ev.agentId === normId) {
          onEvent('removed', { kind: 'codex', id: normId });
        }
      };
      cx.on('state', onState);
      cx.on('output', onOutput);
      cx.on('removed', onRemoved);
      cleanups.push(() => {
        cx.off('state', onState);
        cx.off('output', onOutput);
        cx.off('removed', onRemoved);
      });
    }

    // Committee 受限状态首帧严格投影为白名单字段（SSE_WHITELIST_KEYS 且匿名化 pendingMembers），零泄露票面与成员身份
    let initialSnapshot = detail;
    if (normKind === 'committee' && cm && (detail.sealed || !detail.identityRevealed)) {
      const safeSnap = projectStreamSnapshot(cm.getStreamSnapshot(normId), { anonymizeMembers: true });
      if (safeSnap) {
        initialSnapshot = { kind: 'committee', id: normId, ...safeSnap };
      }
    }

    if (normKind === 'swarm' && sw) {
      const emitRestrictedSwarmPulse = (r) => {
        const st = typeof sw.getStatus === 'function'
          ? sw.getStatus(normId, { includeKilled: false, includeAcked: false, recentBoard: 0 })
          : null;
        onEvent('snapshot', {
          kind: 'swarm',
          id: normId,
          swarmId: normId,
          committeeId: r.committeeId,
          committeeSealed: true,
          sealed: r.sealed,
          identityRevealed: r.identityRevealed,
          phase: r.phase,
          counts: (st && st.ok) ? st.counts : null,
        });
      };

      if (typeof sw.onBoardPost === 'function') {
        cleanups.push(sw.onBoardPost(({ swarmId: sid, entry }) => {
          if (sid !== normId) return;
          const r = getCommitteeRestrictionForSwarm(cm, sw, normId);
          if (r.restricted) { emitRestrictedSwarmPulse(r); return; }
          onEvent('board_post', { kind: 'swarm', id: normId, swarmId: normId, entry });
        }));
      }
      if (typeof sw.onAttention === 'function') {
        cleanups.push(sw.onAttention((raw) => {
          const { swarmId: sid, attention } = extractAttentionEvent(raw);
          if (!attention || sid !== normId) return;
          const r = getCommitteeRestrictionForSwarm(cm, sw, normId);
          if (r.restricted) { emitRestrictedSwarmPulse(r); return; }
          onEvent('attention', { kind: 'swarm', id: normId, swarmId: normId, attention });
        }));
      }
      if (typeof sw.onStatusChange === 'function') {
        cleanups.push(sw.onStatusChange((ev) => {
          if (!ev || ev.swarmId !== normId) return;
          const r = getCommitteeRestrictionForSwarm(cm, sw, normId);
          if (r.restricted) { emitRestrictedSwarmPulse(r); return; }
          onEvent(ev.type || 'status', { kind: 'swarm', id: normId, ...ev });
        }));
      }
    }

    if (normKind === 'committee' && cm) {
      const targetSwarmId = detail.swarmId;
      const currentCommitteeRestriction = () => {
        try {
          const rawSnap = cm.getStreamSnapshot(normId);
          if (!rawSnap) return { restricted: true, safeSnap: null };
          const restricted = Boolean(rawSnap.sealed) || !isIdentityRevealed(rawSnap.phase);
          return { restricted, safeSnap: projectStreamSnapshot(rawSnap, { anonymizeMembers: restricted }) };
        } catch {
          return { restricted: true, safeSnap: null };
        }
      };

      const emitCommitteeWhitelist = (eventName) => {
        const { safeSnap } = currentCommitteeRestriction();
        if (safeSnap) {
          onEvent(eventName, { kind: 'committee', id: normId, ...safeSnap });
        }
      };

      if (bus && typeof bus.on === 'function') {
        try {
          const off = bus.on('committee:*', (rawEv) => {
            const evType = String((rawEv && rawEv.type) || '');
            const payload = (rawEv && rawEv.payload && typeof rawEv.payload === 'object') ? rawEv.payload : rawEv;
            if (!payload || payload.committeeId !== normId) return;
            const { restricted, safeSnap } = currentCommitteeRestriction();
            if (!safeSnap) return;
            if (restricted) {
              onEvent('snapshot', { kind: 'committee', id: normId, ...safeSnap });
              return;
            }
            const name = evType.includes('dag') ? 'dag_update' : (evType.includes('phase') || evType.includes('dissolved') ? 'phase_change' : 'team_status');
            onEvent(name, { kind: 'committee', id: normId, ...safeSnap, eventType: evType });
          });
          if (typeof off === 'function') cleanups.push(off);
        } catch {}
      }

      if (sw && targetSwarmId) {
        if (typeof sw.onBoardPost === 'function') {
          cleanups.push(sw.onBoardPost(({ swarmId: sid, entry }) => {
            if (sid !== targetSwarmId) return;
            const { restricted } = currentCommitteeRestriction();
            if (restricted) {
              emitCommitteeWhitelist('snapshot');
              return;
            }
            onEvent('board_post', { kind: 'committee', id: normId, swarmId: targetSwarmId, entry });
          }));
        }
        if (typeof sw.onStatusChange === 'function') {
          cleanups.push(sw.onStatusChange((ev) => {
            if (!ev || ev.swarmId !== targetSwarmId) return;
            const { restricted } = currentCommitteeRestriction();
            if (restricted) {
              emitCommitteeWhitelist('snapshot');
              return;
            }
            onEvent(ev.type || 'worker_status', {
              kind: 'committee',
              id: normId,
              swarmId: targetSwarmId,
              workerName: ev.workerName || null,
              status: ev.status || null,
              reason: ev.reason || null,
              sealed: false,
            });
          }));
        }
        if (typeof sw.onAttention === 'function') {
          cleanups.push(sw.onAttention((raw) => {
            const { swarmId: sid, attention } = extractAttentionEvent(raw);
            if (!attention || sid !== targetSwarmId) return;
            const { restricted } = currentCommitteeRestriction();
            if (restricted) {
              emitCommitteeWhitelist('snapshot');
              return;
            }
            onEvent('attention', { kind: 'committee', id: normId, swarmId: targetSwarmId, attention });
          }));
        }
      }
    }

    const onLocal = (ev) => {
      if (!ev || ev.kind !== normKind || ev.id !== normId) return;
      if (normKind === 'committee' && cm) {
        const rawSnap = cm.getStreamSnapshot(normId);
        const restricted = !rawSnap || Boolean(rawSnap.sealed) || !isIdentityRevealed(rawSnap.phase);
        if (restricted) {
          const safeSnap = projectStreamSnapshot(rawSnap, { anonymizeMembers: true });
          if (safeSnap) onEvent('snapshot', { kind: 'committee', id: normId, ...safeSnap });
          return;
        }
      }
      if (normKind === 'swarm' && sw) {
        const r = getCommitteeRestrictionForSwarm(cm, sw, normId);
        if (r.restricted) {
          onEvent('snapshot', {
            kind: 'swarm',
            id: normId,
            swarmId: normId,
            committeeId: r.committeeId,
            committeeSealed: true,
            sealed: r.sealed,
            identityRevealed: r.identityRevealed,
            phase: r.phase,
          });
          return;
        }
      }
      onEvent(ev.type || 'team_event', ev);
    };
    localListeners.add(onLocal);
    cleanups.push(() => localListeners.delete(onLocal));

    return {
      ok: true,
      snapshot: initialSnapshot,
      unsubscribe() {
        for (const fn of cleanups.splice(0)) {
          try { fn(); } catch {}
        }
      },
    };
  }

  async function dispose() {
    localListeners.clear();
    if (codexEngine && typeof codexEngine.dispose === 'function') {
      try { codexEngine.dispose(); } catch {}
    }
    if (ownedCommittee && typeof ownedCommittee.dispose === 'function') {
      try { ownedCommittee.dispose(); } catch {}
      ownedCommittee = null;
    }
    if (ownedSwarm && typeof ownedSwarm.dispose === 'function') {
      try { await ownedSwarm.dispose(); } catch {}
      ownedSwarm = null;
    }
  }

  return {
    ensureReady,
    getSwarm,
    getCommittee,
    getCodexEngine,
    get codexEngine() {
      return getCodexEngine();
    },
    overview,
    listInstances,
    getInstanceDetail,
    steerInstance,
    killInstance,
    subscribeStream,
    dispose,
  };
}
