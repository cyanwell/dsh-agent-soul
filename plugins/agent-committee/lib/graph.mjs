// graph.mjs —— /committees/:id/graph 只读图数据构建（一次请求拿到整张监控图）。
//
// 输出结构（committeeId='latest' 时自动解析最近一个委员会）：
//   { ok, rev, etag, generatedAt, schemaVersion,
//     stateMachine: { states, allowedTransitions, currentPhase, phaseHistory },
//     committee, deliberation, discussion, finalAnalysis, acceptance,
//     sessions, sessionPlacements, dag, forensic, board, attentions, hosts }
//
// 安全约束（C2/C3/C6）：
//   - 只输出服务端白名单投影，绝不透传 committee:* 原始 payload / secret / actorToken / rationalePath；
//   - 密封阶段（DELIBERATING/DISCUSSING/FINAL_VOTING/ACCEPTANCE）票据与身份一律剥离；
//   - 每个会话都带服务端权威 placement，映射不到就显式 unmapped，绝不猜测；
//   - 仅回环请求可读，ETag 命中返回 304。
//
// 零外部依赖：Node 内置 crypto + 本插件 lib 内部模块。

import crypto from 'node:crypto';
import {
  COMMITTEE_STATES,
  getAllowedTransitions,
} from './state-machine.mjs';
import {
  lockScopesOf,
  lockLeasedAt,
  lockIsWildcard,
  lockOwnerOf,
  nodeScopesConflict,
  summarizeDag,
} from './dag.mjs';
import {
  redactCommitteeForGraph,
  isLoopbackRequest,
} from './redact.mjs';

export const GRAPH_SCHEMA_VERSION = 1;
/** 写域锁超过该时长仍未释放，视为 stale（孤儿锁，供看板提示）。 */
export const STALE_LOCK_MS = 30 * 60 * 1000;

function nowIso() {
  return new Date().toISOString();
}

/** DAG 拓扑分波：按 dependsOn 最长链分层，供看板画并行波次。 */
export function computeDagWaves(dag) {
  if (!dag || !Array.isArray(dag.nodes) || dag.nodes.length === 0) return [];
  const byId = new Map(dag.nodes.map((n) => [n.id, n]));
  const levels = new Map();
  const visiting = new Set();
  const levelOf = (id) => {
    if (levels.has(id)) return levels.get(id);
    if (visiting.has(id)) return 0; // 环（理论上已被 Kahn 环检拦住）
    visiting.add(id);
    const node = byId.get(id);
    let max = 0;
    for (const dep of (node?.dependsOn || [])) {
      max = Math.max(max, levelOf(dep) + 1);
    }
    visiting.delete(id);
    levels.set(id, max);
    return max;
  };
  for (const n of dag.nodes) levelOf(n.id);
  const depth = Math.max(0, ...levels.values());
  const waves = [];
  for (let i = 0; i <= depth; i++) {
    waves.push({
      wave: i,
      nodes: dag.nodes.filter((n) => levels.get(n.id) === i).map((n) => n.id),
    });
  }
  return waves;
}

function projectNode(n) {
  return {
    id: n.id,
    title: n.title,
    status: n.status,
    ownerMember: n.ownerMember,
    dependsOn: Array.isArray(n.dependsOn) ? n.dependsOn.slice() : [],
    readOnly: Boolean(n.readOnly),
    writeScope: Array.isArray(n.writeScope) ? n.writeScope.slice() : [],
    attempts: n.attempts || 0,
    reworkCount: n.reworkCount || 0,
    assignedEngineer: n.assignedEngineer || null,
    updatedAt: n.updatedAt || null,
    report: n.report ? {
      status: n.report.status || null,
      summary: String(n.report.summary || '').slice(0, 400),
      artifacts: Array.isArray(n.report.artifacts) ? n.report.artifacts.slice(0, 20) : [],
      verified: Array.isArray(n.report.verified) ? n.report.verified.slice(0, 12) : [],
      handoffConclusion: n.report.handoff?.conclusion ? String(n.report.handoff.conclusion).slice(0, 400) : null,
      at: n.report.at || null,
    } : null,
  };
}

/** DAG 服务端拓扑投影：nodes + waves + activeLocks（leasedAt/stale/isWildcard）+ waiting_lock。 */
export function buildDagView(dag) {
  if (!dag || !Array.isArray(dag.nodes)) return null;
  const now = Date.now();
  const activeLocks = Object.entries(dag.activeLocks || {}).map(([nodeId, entry]) => {
    const leasedAtMs = lockLeasedAt(entry);
    return {
      nodeId,
      scopes: lockScopesOf(entry),
      ownerMember: lockOwnerOf(entry),
      leasedAt: leasedAtMs ? new Date(leasedAtMs).toISOString() : null,
      ageMs: leasedAtMs ? Math.max(0, now - leasedAtMs) : null,
      stale: leasedAtMs ? (now - leasedAtMs) > STALE_LOCK_MS : true,
      isWildcard: lockIsWildcard(entry),
    };
  });

  const waitingLock = dag.nodes
    .filter((n) => n.status === 'waiting_lock')
    .map((n) => {
      const blockedBy = Object.entries(dag.activeLocks || {})
        .filter(([holderId, entry]) => holderId !== n.id && nodeScopesConflict(n.writeScope, lockScopesOf(entry)).conflict)
        .map(([holderId]) => holderId);
      return {
        nodeId: n.id,
        ownerMember: n.ownerMember,
        writeScope: Array.isArray(n.writeScope) ? n.writeScope.slice() : [],
        blockedBy,
        since: n.updatedAt || null,
      };
    });

  return {
    dagId: dag.dagId || null,
    committeeId: dag.committeeId || null,
    summary: summarizeDag(dag),
    topoOrder: Array.isArray(dag.topoOrder) ? dag.topoOrder.slice() : [],
    waves: computeDagWaves(dag),
    nodes: dag.nodes.map(projectNode),
    activeLocks,
    waitingLock,
    writeScopeWarnings: Array.isArray(dag.writeScopeWarnings) ? dag.writeScopeWarnings.slice() : [],
    createdAt: dag.createdAt || null,
    updatedAt: dag.updatedAt || null,
  };
}

/**
 * 服务端权威会话放置：优先 roster.meta（分发时写入的 nodeId/phase/round）→ DAG assignedEngineer
 * → memberRuntime 反查（review/exec 会话）→ 书记；全都对不上显式 unmapped。
 */
function buildSessionProjection(committeeRaw, swarmStatus, revealed) {
  const c = committeeRaw || {};
  const aliasFor = (memberId) => (c.aliasMap || {})[memberId] || null;
  const runtimeMap = new Map();
  for (const [memberId, rt] of Object.entries(c.memberRuntime || {})) {
    if (rt && rt.reviewSwarmName) runtimeMap.set(rt.reviewSwarmName, { memberId, kind: 'review' });
    if (rt && rt.execSwarmName) runtimeMap.set(rt.execSwarmName, { memberId, kind: 'exec' });
  }
  const engineerNodeByName = new Map();
  for (const n of (c.dag?.nodes || [])) {
    if (n.assignedEngineer) engineerNodeByName.set(n.assignedEngineer, n.id);
  }

  const placementFor = (name, meta, role) => {
    const m = meta && typeof meta === 'object' ? meta : {};
    const dagNodeId = m.nodeId || m.dagNodeId || engineerNodeByName.get(name) || null;
    if (dagNodeId) {
      return {
        mainNode: dagNodeId,
        round: Number.isInteger(m.round) ? m.round : null,
        dagNodeId,
        reason: m.nodeId || m.dagNodeId ? 'roster.meta.nodeId' : 'dag.assignedEngineer',
      };
    }
    const runtime = runtimeMap.get(name);
    if (runtime) {
      const phase = m.phase || (runtime.kind === 'review'
        ? (c.phase === 'ACCEPTANCE' ? 'ACCEPTANCE' : (c.phase === 'FINAL_VOTING' ? 'FINAL_VOTING' : (c.phase === 'DISCUSSING' ? 'DISCUSSING' : 'DELIBERATING')))
        : c.phase);
      return {
        mainNode: 'phase:' + String(phase || c.phase || 'UNKNOWN'),
        round: Number.isInteger(m.round) ? m.round : (runtime.kind === 'review' ? (c.deliberation?.round ?? null) : null),
        dagNodeId: null,
        reason: 'memberRuntime.' + runtime.kind,
      };
    }
    if (name && c.chair && name === c.chair.id) {
      return { mainNode: 'committee:chair', round: null, dagNodeId: null, reason: 'chair' };
    }
    if (m.role === 'auditor' || role === 'auditor') {
      return {
        mainNode: 'phase:AUDITING',
        round: Number.isInteger(m.auditRound) ? m.auditRound : (Number.isInteger(m.round) ? m.round : null),
        dagNodeId: null,
        reason: 'roster.meta.auditor',
      };
    }
    if (m.phase && COMMITTEE_STATES.includes(String(m.phase))) {
      return {
        mainNode: 'phase:' + String(m.phase),
        round: Number.isInteger(m.round) ? m.round : null,
        dagNodeId: null,
        reason: 'roster.meta.phase',
      };
    }
    return { mainNode: null, round: null, dagNodeId: null, reason: 'unmapped' };
  };

  const roster = Array.isArray(swarmStatus?.roster) ? swarmStatus.roster : [];
  const queued = Array.isArray(swarmStatus?.queuedMembers) ? swarmStatus.queuedMembers : [];
  const seen = new Set();
  const list = [];
  const placements = {};

  const push = (raw, source) => {
    const name = String(raw.name || '');
    if (!name || seen.has(source + ':' + name)) return;
    seen.add(source + ':' + name);
    const meta = raw.meta && typeof raw.meta === 'object' ? raw.meta : {};
    const alias = meta.memberId ? aliasFor(meta.memberId) : null;
    const key = revealed ? name : (alias || `session-${name.slice(-8)}`);
    const placement = placementFor(name, meta, raw.role);
    const item = {
      key,
      alias,
      role: raw.role || null,
      tier: Number.isInteger(raw.tier) ? raw.tier : null,
      status: source === 'queue' ? 'queued' : (raw.status || null),
      source,
      phase: meta.phase || null,
      round: Number.isInteger(meta.round) ? meta.round : null,
      budget: raw.budget && typeof raw.budget === 'object'
        ? { usedTurns: Number(raw.budget.usedTurns) || 0, maxTurns: Number(raw.budget.maxTurns) || 0 }
        : null,
      placement,
    };
    if (revealed) {
      item.name = name;
      item.host = raw.host || null;
      item.model = raw.model || null;
      item.sessionId = raw.sessionId || null;
      item.parent = raw.parent || null;
      item.killed = Boolean(raw.killed);
      if (meta.expertId) item.expertId = meta.expertId;
      if (meta.expertName) item.expertName = meta.expertName;
    }
    list.push(item);
    placements[key] = placement;
  };

  for (const m of roster) push(m, 'roster');
  for (const m of queued) push(m, 'queue');
  return { list, placements };
}

function projectForensic(committeeRaw) {
  const f = committeeRaw?.audit?.forensic;
  if (!f) return null;
  return {
    passed: Boolean(f.passed),
    checkedAt: f.checkedAt || null,
    gitAvailable: Boolean(f.gitAvailable),
    baseCommit: f.baseCommit || null,
    changedFiles: Array.isArray(f.changedFiles) ? f.changedFiles.slice(0, 50) : [],
    scopeViolations: Array.isArray(f.scopeViolations) ? f.scopeViolations.slice(0, 20) : [],
    cheatSignals: Array.isArray(f.cheatSignals) ? f.cheatSignals.slice(0, 20) : [],
    commandResults: Array.isArray(f.commandResults)
      ? f.commandResults.map((r) => ({ command: r.command, ok: r.ok, exitCode: r.exitCode, durationMs: r.durationMs }))
      : [],
    deterministicTestFailure: Boolean(f.deterministicTestFailure),
  };
}

function stableForHash(value) {
  return JSON.stringify(value);
}

/**
 * 构建整张委员会图快照。
 * @param {{ orchestrator: object, swarm?: object, committeeId?: string }} opts
 */
export function buildCommitteeGraphSnapshot({ orchestrator, committeeId = 'latest' } = {}) {
  if (!orchestrator || typeof orchestrator.getCommitteeSnapshotRaw !== 'function') {
    return { ok: false, code: 'ORCHESTRATOR_UNAVAILABLE', message: '编排器不支持 getCommitteeSnapshotRaw' };
  }
  const resolvedId = String(committeeId || 'latest').trim() || 'latest';
  const raw = orchestrator.getCommitteeSnapshotRaw(resolvedId === 'latest' ? null : resolvedId);
  if (!raw || !raw.ok) {
    return {
      ok: false,
      code: (raw && raw.code) || 'COMMITTEE_NOT_FOUND',
      message: (raw && raw.message) || '找不到委员会',
    };
  }
  const c = raw.committee;
  const swarmStatus = raw.swarmStatus || null;
  const committeeView = redactCommitteeForGraph(c, swarmStatus);
  const revealed = Boolean(committeeView.identityRevealed);
  const sessions = buildSessionProjection(c, swarmStatus, revealed);

  const generatedAt = nowIso();
  const body = {
    ok: true,
    schemaVersion: GRAPH_SCHEMA_VERSION,
    rev: [
      c.updatedAt || '',
      String(raw.sourceSeq || 0),
      String(swarmStatus?.counts?.boardSeq || 0),
      String(swarmStatus?.counts?.queued || 0),
      String(sessions.list.length),
    ].join('|'),
    generatedAt,
    stateMachine: {
      states: COMMITTEE_STATES.slice(),
      allowedTransitions: getAllowedTransitions(),
      currentPhase: c.phase,
      phaseHistory: committeeView.phaseHistory,
    },
    committee: committeeView,
    deliberation: committeeView.deliberation,
    discussion: committeeView.discussion,
    finalAnalysis: committeeView.finalAnalysis,
    acceptance: committeeView.acceptance,
    sessions: sessions.list,
    sessionPlacements: sessions.placements,
    dag: buildDagView(c.dag),
    forensic: projectForensic(c),
    board: committeeView.swarm?.board || [],
    attentions: committeeView.swarm?.attentions || [],
    hosts: committeeView.swarm?.hosts || null,
  };

  const dagForHash = body.dag
    ? { ...body.dag, activeLocks: (body.dag.activeLocks || []).map(({ ageMs: _age, ...rest }) => rest) }
    : null;
  const hashInput = { ...body, dag: dagForHash, generatedAt: undefined, etag: undefined };
  const etag = 'W/"' + crypto.createHash('sha256').update(stableForHash(hashInput)).digest('base64url').slice(0, 24) + '"';
  return { ...body, etag };
}

/** If-None-Match 匹配（支持多值、弱校验前缀 W/）。 */
export function etagMatches(ifNoneMatch, etag) {
  const header = String(ifNoneMatch || '').trim();
  if (!header || !etag) return false;
  if (header === '*' || etag === '*') return true;
  const strip = (v) => String(v || '').trim().replace(/^W\//, '');
  return header.split(',').map((x) => strip(x)).includes(strip(etag));
}

function sendJson(res, status, payload) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
  });
  res.end(body);
}

/**
 * GET /api/p/agent-committee/committees/:id/graph 处理器（回环闸门 + ETag/304）。
 * 宿主 plugin-host 会先 await handler(req,res,...)，本处理器自行 writeHead/write 后宿主不会重复写。
 */
export function createGraphRouteHandler({ orchestrator }) {
  return async function graphRouteHandler(req, res, ctxInfo = {}) {
    if (!isLoopbackRequest(req)) {
      sendJson(res, 403, {
        ok: false,
        code: 'LOOPBACK_ONLY',
        message: '/graph 仅允许本机回环访问（LAN 配对场景下请经 token 通道读取）',
      });
      return;
    }
    const params = ctxInfo.params || {};
    const committeeId = String(params.id || params.committeeId || 'latest').trim() || 'latest';
    let snapshot;
    try {
      snapshot = buildCommitteeGraphSnapshot({ orchestrator, committeeId });
    } catch (e) {
      sendJson(res, 500, { ok: false, code: 'GRAPH_BUILD_FAILED', message: String((e && e.message) || e) });
      return;
    }
    if (!snapshot.ok) {
      const status = snapshot.code === 'COMMITTEE_NOT_FOUND' ? 404 : 503;
      sendJson(res, status, { ok: false, code: snapshot.code, message: snapshot.message });
      return;
    }
    const ifNoneMatch = req && req.headers ? req.headers['if-none-match'] : null;
    if (etagMatches(ifNoneMatch, snapshot.etag)) {
      if (!res.headersSent && !res.writableEnded) {
        res.writeHead(304, {
          ETag: snapshot.etag,
          'Cache-Control': 'no-store',
          'X-Content-Type-Options': 'nosniff',
        });
        res.end();
      }
      return;
    }
    if (res.headersSent || res.writableEnded) return;
    const body = JSON.stringify(snapshot);
    res.writeHead(200, {
      'Content-Type': 'application/json; charset=utf-8',
      'Content-Length': Buffer.byteLength(body),
      ETag: snapshot.etag,
      'Cache-Control': 'no-store',
      'X-Content-Type-Options': 'nosniff',
    });
    res.end(body);
  };
}
