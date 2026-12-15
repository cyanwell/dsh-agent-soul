// AgentSoul v4 通用多路并发底座插件 —— soul-swarm
import fs from 'node:fs';
import path from 'node:path';
import { SwarmManager } from './lib/swarm-manager.mjs';

export const meta = {
  id: 'soul-swarm',
  name: 'Soul Swarm 多路并发底座',
  version: '0.5.1',
  description: '通用多路会话并发底座与 Mission Control 实时指挥台（默认原生 v4 soul 分身 / board.jsonl / roster / scheduler / monitor / SSE 流）',
  license: 'MIT',
};

const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1']);

function isLoopbackReq(req) {
  const addr = String((req && req.socket && req.socket.remoteAddress) || '').trim();
  return LOOPBACK_ADDRS.has(addr);
}

function sendJson(res, statusCode, payload) {
  if (!res || res.writableEnded || res.headersSent) return payload;
  const body = JSON.stringify(payload);
  res.writeHead(statusCode, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  res.end(body);
  return undefined;
}

export async function activate(ctx) {
  const isReadonly = Boolean(ctx.readonly || (ctx.meta && ctx.meta.readonly) || process.env.AGENT_SOUL_READONLY === '1');
  const dataDir = ctx.pluginDataDir || path.join(ctx.dataDir || process.cwd(), 'plugins', 'soul-swarm', 'data');
  const controlHub = ctx.control || (typeof ctx.getService === 'function' ? ctx.getService('control') : null) || globalThis.__controlHub || null;
  const harnessRuntime = typeof ctx.getService === 'function' ? ctx.getService('harnessRuntime') : null;
  const store = typeof ctx.getService === 'function' ? ctx.getService('store') : null;

  const sharedManager = typeof ctx.getService === 'function' ? ctx.getService('__nativeSwarmManager') : null;
  const ownsManager = !sharedManager;
  const manager = sharedManager || new SwarmManager({
    dataDir,
    controlHub,
    harnessRuntime,
    store,
    emitEvent: (ev, payload) => {
      try { ctx.emit(ev, payload)?.catch?.(() => {}); } catch {}
    },
    log: (m, lvl) => ctx.log(m, lvl || 'info'),
    monitorIntervalMs: isReadonly ? 0 : 15000,
  });

  if (!manager._initialized) {
    if (!isReadonly || fs.existsSync(path.join(dataDir, 'swarms-index.json'))) {
      await manager.init();
    } else {
      manager._initialized = true;
    }
  }
  ctx.registerService('swarm', manager);

  // ── 11 个通用 MCP 工具（含 chat_room 专用控制工具 swarm_room_control） ──
  ctx.registerMcpTool({
    name: 'swarm_create',
    description: '创建一个新的多路并发协作板或多人顺序群聊室（mode="chat_room" 启用单一事务账本与单入口调度）。',
    inputSchema: {
      type: 'object',
      properties: {
        title: { type: 'string', description: '协作板/群聊室标题' },
        owner: { type: 'string', description: '发起/协调者名称（可选）' },
        mode: { type: 'string', enum: ['swarm', 'chat_room'], description: '模式：swarm（默认）或 chat_room（顺序群聊室）' },
        memberLimit: { type: 'integer', description: 'chat_room 最大成员数（默认 8）' },
        sharedTurnLimit: { description: 'chat_room 共享回合上限（整数 >= 2，或 "unlimited"）' },
        schedulePolicy: { type: 'string', enum: ['round_robin', 'directed_qa', 'free_chat'], description: 'chat_room 调度策略' },
        reviewPolicy: { type: 'object', description: 'chat_room 多人评审策略（如 requiredReviewers）' },
        maxConcurrentAgents: { type: 'integer', description: '最大同时 working 成员数（默认 6，硬上限 12）' },
        maxNestingDepth: { type: 'integer', description: '最大层级深度（默认 3）' },
        maxTurnsPerAgent: { type: 'integer', description: '单成员最大唤醒轮次（默认 20）' },
        maxTokensPerAgent: { type: 'integer', description: '单成员最大 token 预算（默认 400000）' },
      },
    },
    handler: async (args = {}, callCtx = null) => {
      const ownerVerified = Boolean(callCtx && callCtx.isOwner === true);
      const wantsUnlimited = args.sharedTurnLimit === 'unlimited' || args.sharedTurnLimit === null;
      return manager.createSwarm({
        ...args,
        unlimitedConfirmed: Boolean(ownerVerified && wantsUnlimited && args.unlimitedConfirmed === true),
      });
    },
  });

  ctx.registerMcpTool({
    name: 'swarm_add',
    description: '向协作板拉起一名分身成员并投递首条任务。当前默认且仅启用 AgentSoul v4 原生分身（host="soul"），默认禁用 antigravity/dsh 外部拉起以规避反代风险；超限返回类型化错误。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'name'],
      properties: {
        swarmId: { type: 'string' },
        name: { type: 'string', description: '成员花名册标识（a-zA-Z0-9_-）' },
        role: { type: 'string', description: '角色名（如 chair / member / engineer / worker）' },
        tier: { type: 'integer', description: '层级（1~3）' },
        parent: { type: 'string', description: '上级成员名' },
        host: { type: 'string', enum: ['soul', 'external', 'dsh', 'antigravity'], description: '执行宿主（默认 soul 原生 v4 分身；antigravity/dsh 默认禁用）' },
        provider: { type: 'string', description: '模型供应商（可选，省略沿用 v4 当前配置）' },
        model: { type: 'string', description: '模型 ID（可选，省略沿用 v4 当前模型）' },
        preset: { type: 'string', description: '可选预设名（如 standard / ptc）' },
        cwd: { type: 'string', description: '工作目录绝对路径' },
        title: { type: 'string', description: '会话标题' },
        channel: { type: 'string', description: '首条任务所在板报频道（默认 general）' },
        brief: { type: 'string', description: '任务简报/指令' },
        queueIfFull: { type: 'boolean', description: '并发槽满时是否排队等待（默认 false，直接报 MAX_CONCURRENT_EXCEEDED）' },
      },
    },
    handler: async (args = {}) => manager.addMember(args.swarmId, args),
  });

  ctx.registerMcpTool({
    name: 'swarm_status',
    description: '查看全部协作板列表，或查看指定 swarmId 的花名册、活跃告警（attention）、频道与最新板报。',
    readOnly: true,
    inputSchema: {
      type: 'object',
      properties: {
        swarmId: { type: 'string', description: '省略时返回所有协作板摘要与宿主在线状态' },
        includeKilled: { type: 'boolean' },
        includeAcked: { type: 'boolean' },
        recentBoard: { type: 'integer' },
      },
    },
    handler: async (args = {}) => {
      if (!args.swarmId) {
        return { ok: true, hosts: manager.adapterCapabilities(), swarms: manager.listSwarms() };
      }
      return manager.getStatus(args.swarmId, args);
    },
  });

  ctx.registerMcpTool({
    name: 'swarm_post',
    description: '向协作板指定 channel 发帖；正文中的 @name 或 mentions 会自动唤醒处于 waiting 的目标成员。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'agent', 'text'],
      properties: {
        swarmId: { type: 'string' },
        agent: { type: 'string', description: '发言成员名' },
        text: { type: 'string', description: '发言内容（支持 @name 门铃）' },
        channel: { type: 'string', description: '频道名（默认 general）' },
        mentions: { type: 'array', items: { type: 'string' } },
        kind: { type: 'string', enum: ['post', 'directive', 'report', 'alert', 'system'] },
        autoWake: { type: 'boolean', description: '是否自动唤醒被 @ 的 waiting 成员（默认 true）' },
      },
    },
    handler: async (args = {}, callCtx = null) => {
      const ownerVerified = Boolean(callCtx && callCtx.isOwner === true);
      return manager.post(args.swarmId, {
        ...args,
        isOwnerMessage: Boolean(ownerVerified && !args.turnId),
      });
    },
  });

  ctx.registerMcpTool({
    name: 'swarm_read',
    description: '按 sinceSeq 与 channel 增量读取公共板消息。',
    readOnly: true,
    inputSchema: {
      type: 'object',
      required: ['swarmId'],
      properties: {
        swarmId: { type: 'string' },
        sinceSeq: { type: 'integer' },
        channel: { type: 'string' },
        agent: { type: 'string' },
        reader: { type: 'string', description: '若填写读者成员名，将自动推进其 lastReadSeq' },
        limit: { type: 'integer' },
      },
    },
    handler: async (args = {}) => manager.readBoard(args.swarmId, args),
  });

  ctx.registerMcpTool({
    name: 'swarm_steer',
    description: '向运行中的成员中途插话纠偏（DSH / Soul 原生支持，Antigravity 返回 CAPABILITY_UNSUPPORTED）。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'name', 'text'],
      properties: {
        swarmId: { type: 'string' },
        name: { type: 'string' },
        text: { type: 'string' },
      },
    },
    handler: async (args = {}) => manager.steerMember(args.swarmId, args.name, args.text),
  });

  ctx.registerMcpTool({
    name: 'swarm_model',
    description: '为成员切换模型/供应商（或宿主）并带公共板上下文续跑（用于配额耗尽或升级模型）。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'name', 'model'],
      properties: {
        swarmId: { type: 'string' },
        name: { type: 'string' },
        provider: { type: 'string' },
        model: { type: 'string' },
        host: { type: 'string', enum: ['dsh', 'antigravity', 'soul'] },
        reason: { type: 'string' },
      },
    },
    handler: async (args = {}) => manager.switchModel(args.swarmId, args.name, args),
  });

  ctx.registerMcpTool({
    name: 'swarm_kill',
    description: '终止并释放成员会话句柄（默认级联回收其下属子成员）。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'name'],
      properties: {
        swarmId: { type: 'string' },
        name: { type: 'string' },
        reason: { type: 'string' },
        archive: { type: 'boolean' },
        cascade: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => manager.killMember(args.swarmId, args.name, args),
  });

  ctx.registerMcpTool({
    name: 'swarm_attention_ack',
    description: '确认/消警一条 monitor 派生的 attention 告警。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'attentionId'],
      properties: {
        swarmId: { type: 'string' },
        attentionId: { type: 'string' },
        ackedBy: { type: 'string' },
      },
    },
    handler: async (args = {}) => manager.ackAttention(args.swarmId, args.attentionId, args.ackedBy),
  });

  ctx.registerMcpTool({
    name: 'swarm_supervise',
    description: '对指定成员会话立即执行行为监督体检（换气循环检测 + 无意义重复测试检测 + 步数节奏审查 + 静默空闲检查），异常时自动注入停工汇报提示。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'name'],
      properties: {
        swarmId: { type: 'string' },
        name: { type: 'string', description: '被监督成员名' },
        force: { type: 'boolean', description: 'true 时无视冷却与阈值，强制注入一次停工汇报提醒' },
        injectNow: { type: 'boolean', description: 'false 时仅返回诊断指标不注入提示（默认 true）' },
        customPrompt: { type: 'string', description: '可选自定义督办提示词' },
      },
    },
    handler: async (args = {}) => manager.superviseMember(args.swarmId, args.name, args),
  });

  ctx.registerMcpTool({
    name: 'swarm_room_control',
    description: 'chat_room 群聊室主人控制工具（暂停/恢复/关闭/调整回合上限/取消当前回合/加人/设置评审策略），校验 ownerRequestId 与 expectedRoomRevision。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'action'],
      properties: {
        swarmId: { type: 'string' },
        action: {
          type: 'string',
          enum: ['set_limit', 'add_turns', 'pause', 'resume', 'cancel_turn', 'close', 'add_member', 'set_review_policy'],
        },
        ownerRequestId: { type: 'string', description: '幂等请求 ID' },
        expectedRoomRevision: { type: 'integer', description: '乐观锁房间版本号' },
        params: { type: 'object', description: '操作参数' },
      },
    },
    handler: async (args = {}, callCtx = null) => {
      // 主人身份必须来自调用上下文核实，单独传布尔字段不构成授权
      const ownerVerified = Boolean(callCtx && callCtx.isOwner === true);
      return manager.controlChatRoom(args.swarmId, {
        action: args.action,
        ownerVerified,
        ownerRequestId: args.ownerRequestId || null,
        expectedRoomRevision: args.expectedRoomRevision ?? null,
        params: args.params || {},
      });
    },
  });

  // ── Mission Control HTTP 路由与 SSE 实时事件流（仅限本机回环受信任访问） ──────────
  const activeSseCleanups = new Set();
  const sseIpCounts = new Map();
  const MAX_SSE_GLOBAL = 24;
  const MAX_SSE_PER_IP = 8;
  const SEALED_PHASES = new Set(['DELIBERATING', 'DISCUSSING', 'FINAL_VOTING', 'ACCEPTANCE']);
  const IDENTITY_REVEAL_PHASES = new Set(['OPEN', 'DECIDED', 'DAG_READY', 'EXECUTING', 'AUDITING', 'DONE', 'CLOSED']);

  const clientIpOf = (req) => String((req && req.socket && req.socket.remoteAddress) || 'unknown').trim() || 'unknown';

  /**
   * 判定指定 Swarm 是否归属某个仍处于未封轮或未揭示身份（DECIDED 之前）的 Committee。
   * 铁律（H3 / C1-C3）：若 Swarm 元数据标记了 committeeId 但委员会服务尚未就绪，采用 fail-closed 按受限脱敏。
   */
  const getCommitteeRestriction = (swarmId) => {
    const sw = manager.getSwarm(swarmId);
    const extraCid = sw && sw.meta && sw.meta.extra && sw.meta.extra.committeeId
      ? String(sw.meta.extra.committeeId)
      : null;
    const cm = typeof ctx.getService === 'function' ? ctx.getService('committee') : null;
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
      return { linked: false, restricted: false, sealed: false, identityRevealed: true, committeeId: null, phase: null, aliasMap: {} };
    }
    if (!committee) {
      return { linked: true, restricted: true, sealed: true, identityRevealed: false, committeeId: extraCid, phase: 'SEALED', aliasMap: {} };
    }
    const phase = String(committee.phase || 'OPEN');
    const sealed = SEALED_PHASES.has(phase);
    const identityRevealed = IDENTITY_REVEAL_PHASES.has(phase);
    return {
      linked: true,
      restricted: sealed || !identityRevealed,
      sealed,
      identityRevealed,
      committeeId: committee.committeeId,
      phase,
      aliasMap: committee.aliasMap || {},
    };
  };

  const redactWorkersForCommittee = (workers, restriction) => (Array.isArray(workers) ? workers : []).map((w, idx) => ({
    key: `session-${idx + 1}`,
    role: w.role || null,
    tier: w.tier ?? null,
    status: w.status || null,
    killed: Boolean(w.killed),
    elapsedMs: w.elapsedMs || 0,
    sealed: restriction.sealed,
  }));

  const redactSwarmSummaryIfRestricted = (summary) => {
    const r = getCommitteeRestriction(summary.id);
    if (!r.restricted) return summary;
    return {
      ...summary,
      owner: null,
      committeeId: r.committeeId,
      committeeSealed: true,
      sealed: r.sealed,
      identityRevealed: r.identityRevealed,
      phase: r.phase,
      workers: redactWorkersForCommittee(summary.workers, r),
    };
  };

  const redactSwarmDetailIfRestricted = (detail, swarmId) => {
    const r = getCommitteeRestriction(swarmId);
    if (!r.restricted) return detail;
    const safeWorkers = redactWorkersForCommittee(detail.workers, r);
    const safeBoard = (Array.isArray(detail.board || detail.recentBoard) ? (detail.board || detail.recentBoard) : []).map((e) => ({
      seq: e.seq ?? null,
      channel: e.channel || null,
      kind: e.kind || null,
      time: e.time || e.at || null,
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
      committeeId: r.committeeId,
      committeeSealed: true,
      sealed: r.sealed,
      identityRevealed: r.identityRevealed,
      phase: r.phase,
      swarm: detail.swarm ? {
        id: detail.swarm.id,
        title: detail.swarm.title,
        status: detail.swarm.status,
        createdAt: detail.swarm.createdAt,
        updatedAt: detail.swarm.updatedAt,
      } : null,
      hosts: detail.hosts || null,
      counts: detail.counts || null,
      elapsedMs: detail.elapsedMs || 0,
      workers: safeWorkers,
      roster: safeWorkers,
      queuedMembers: Array.isArray(detail.queuedMembers)
        ? detail.queuedMembers.map((q, idx) => ({ key: `queued-${idx + 1}`, role: q.role || null, tier: q.tier ?? null, status: 'queued', sealed: true }))
        : [],
      board: safeBoard,
      recentBoard: safeBoard,
      attentions: safeAttentions,
      channels: Array.isArray(detail.channels) ? detail.channels : [],
    };
  };

  const rejectNonLoopback = (req, res) => {
    if (isLoopbackReq(req)) return false;
    sendJson(res, 403, {
      ok: false,
      code: 'LOOPBACK_ONLY',
      error: 'soul-swarm 指挥台 API 仅允许受信任本机回环访问（127.0.0.1 / ::1）',
    });
    return true;
  };

  ctx.registerRoute('GET', '/api/p/soul-swarm/overview', (req, res) => {
    if (rejectNonLoopback(req, res)) return;
    return {
      ok: true,
      plugin: meta,
      hosts: manager.adapterCapabilities(),
      swarms: manager.listSwarms(),
    };
  });

  // 1. 列出所有活跃 / 历史 Swarm 及其 Workers 状态、角色、模型、耗时、最近输出摘要（受限委员会自动脱敏）
  ctx.registerRoute('GET', '/api/p/soul-swarm/swarms', (req, res) => {
    if (rejectNonLoopback(req, res)) return;
    const statusFilter = String((req.query && req.query.status) || '').trim().toLowerCase();
    let swarms = manager.listSwarmsDetailed().map(redactSwarmSummaryIfRestricted);
    if (statusFilter) {
      swarms = swarms.filter((s) => String(s.status || '').toLowerCase() === statusFilter);
    }
    return {
      ok: true,
      plugin: meta,
      hosts: manager.adapterCapabilities(),
      total: swarms.length,
      swarms,
    };
  });

  // 2. 指定 Swarm 完整详情：消息板、每个 Worker 的状态与最近日志行（受限委员会严格白名单脱敏）
  ctx.registerRoute('GET', '/api/p/soul-swarm/swarms/:id', (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const rawBoardLimit = Number(req.query && (req.query.boardLimit || req.query.recentBoard));
    const recentBoard = Number.isFinite(rawBoardLimit) && rawBoardLimit > 0 ? Math.min(200, Math.floor(rawBoardLimit)) : 50;
    const rawLogLimit = Number(req.query && req.query.logLimit);
    const logLimit = Number.isFinite(rawLogLimit) && rawLogLimit > 0 ? Math.min(100, Math.floor(rawLogLimit)) : 20;
    const includeKilled = !(req.query && req.query.includeKilled === '0');
    const includeAcked = Boolean(req.query && req.query.includeAcked === '1');

    const detail = manager.getSwarmDetail(id, { includeKilled, includeAcked, recentBoard, logLimit });
    if (!detail.ok) {
      return sendJson(res, detail.code === 'SWARM_NOT_FOUND' ? 404 : 400, detail);
    }
    return redactSwarmDetailIfRestricted(detail, id);
  });

  // 3. 向指定 Worker 或群发纠偏指令，写入消息板并实时 steer / 唤醒目标 Worker
  ctx.registerRoute('POST', '/api/p/soul-swarm/swarms/:id/steer', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const body = (req && req.body && typeof req.body === 'object' && !Array.isArray(req.body)) ? req.body : {};
    const target = body.target || body.worker || body.name || null;
    const broadcast = Boolean(body.broadcast === true || target === 'all' || target === '*');
    const text = String(body.text ?? body.message ?? '').trim();
    if (!text) {
      return sendJson(res, 400, { ok: false, code: 'EMPTY_TEXT', error: '纠偏指令 text 不能为空' });
    }
    const r = await manager.steerControl(id, {
      target,
      broadcast,
      text,
      channel: body.channel || 'general',
      sender: body.sender || 'mission-control',
      wake: body.wake !== false,
    });
    if (!r.ok) {
      const code = r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND'
        ? 404
        : (r.code === 'MEMBER_KILLED' ? 409 : 400);
      return sendJson(res, code, r);
    }
    return r;
  });

  // 4. 安全终止指定 Worker 或整个 Swarm，并记录审计事件
  ctx.registerRoute('POST', '/api/p/soul-swarm/swarms/:id/kill', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const body = (req && req.body && typeof req.body === 'object' && !Array.isArray(req.body)) ? req.body : {};
    const target = String(body.target || body.worker || body.name || '').trim();
    const killWholeSwarm = Boolean(body.all === true || body.scope === 'swarm' || !target || target === 'all' || target === '*');
    const reason = String(body.reason || (killWholeSwarm ? 'swarm terminated via mission-control' : 'worker killed via mission-control')).trim().slice(0, 200);
    const actor = String(body.actor || 'mission-control').trim().slice(0, 64) || 'mission-control';

    const r = killWholeSwarm
      ? await manager.killSwarm(id, { reason, archive: Boolean(body.archive), actor })
      : await manager.killMember(id, target, {
          reason,
          archive: Boolean(body.archive),
          cascade: body.cascade !== false,
          actor,
        });
    if (!r.ok) {
      const code = r.code === 'SWARM_NOT_FOUND' || r.code === 'MEMBER_NOT_FOUND' ? 404 : 400;
      return sendJson(res, code, r);
    }
    return r;
  });

  // 5. SSE 实时推送分身状态变化与新帖子 / 告警 / 日志流（含并发上限、断连清理与受限委员会白名单脉冲）
  ctx.registerRoute('GET', '/api/p/soul-swarm/swarms/:id/stream', (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const rawDetail = manager.getSwarmDetail(id, { includeKilled: true, includeAcked: false, recentBoard: 30, logLimit: 15 });
    if (!rawDetail.ok) {
      return sendJson(res, 404, rawDetail);
    }
    const ip = clientIpOf(req);
    if (activeSseCleanups.size >= MAX_SSE_GLOBAL || (sseIpCounts.get(ip) || 0) >= MAX_SSE_PER_IP) {
      if (!res.headersSent && !res.writableEnded) {
        const body = JSON.stringify({
          ok: false,
          code: 'TOO_MANY_CONNECTIONS',
          error: 'SSE 实时流并发连接数已达上限',
        });
        res.writeHead(429, {
          'Content-Type': 'application/json; charset=utf-8',
          'Content-Length': Buffer.byteLength(body),
          'Cache-Control': 'no-store',
          'Retry-After': '5',
        });
        res.end(body);
      }
      return;
    }
    if (req.destroyed || res.destroyed || res.writableEnded) return;

    const detail = redactSwarmDetailIfRestricted(rawDetail, id);
    res.writeHead(200, {
      'Content-Type': 'text/event-stream; charset=utf-8',
      'Cache-Control': 'no-cache, no-transform',
      Connection: 'keep-alive',
      'X-Accel-Buffering': 'no',
    });

    let closed = false;
    const writeEvent = (eventName, data) => {
      if (closed || res.writableEnded || res.destroyed) {
        cleanup();
        return;
      }
      try {
        const payload = { kind: eventName, type: eventName, swarmId: id, ...data };
        res.write(`event: ${eventName}\ndata: ${JSON.stringify(payload)}\n\n`);
      } catch {
        cleanup();
      }
    };

    const emitRestrictedPulse = (r) => {
      const st = manager.getStatus(id, { includeKilled: false, includeAcked: false, recentBoard: 0 });
      writeEvent('snapshot', {
        committeeId: r.committeeId,
        committeeSealed: true,
        sealed: r.sealed,
        identityRevealed: r.identityRevealed,
        phase: r.phase,
        counts: (st && st.ok) ? st.counts : null,
      });
    };

    const offBoard = manager.onBoardPost(({ swarmId, entry }) => {
      if (swarmId !== id) return;
      const r = getCommitteeRestriction(id);
      if (r.restricted) { emitRestrictedPulse(r); return; }
      writeEvent('board_post', { entry });
    });
    const offStatus = manager.onStatusChange((ev) => {
      if (!ev || ev.swarmId !== id) return;
      const r = getCommitteeRestriction(id);
      if (r.restricted) { emitRestrictedPulse(r); return; }
      writeEvent(ev.type || 'status', ev);
    });
    const offAttention = manager.onAttention((att) => {
      if (!att || att.swarmId !== id) return;
      const r = getCommitteeRestriction(id);
      if (r.restricted) { emitRestrictedPulse(r); return; }
      writeEvent('attention', { attention: att });
    });
    const offSupervision = manager.onSupervisionAction((ev) => {
      if (!ev || ev.swarmId !== id) return;
      const r = getCommitteeRestriction(id);
      if (r.restricted) { emitRestrictedPulse(r); return; }
      writeEvent('supervision', { supervision: ev });
    });

    const heartbeat = setInterval(() => {
      if (closed || res.writableEnded || res.destroyed) {
        cleanup();
        return;
      }
      try { res.write(': ping\n\n'); } catch { cleanup(); }
    }, 15000);
    heartbeat.unref?.();

    const cleanup = () => {
      if (closed) return;
      closed = true;
      clearInterval(heartbeat);
      try { offBoard(); } catch {}
      try { offStatus(); } catch {}
      try { offAttention(); } catch {}
      try { offSupervision(); } catch {}
      activeSseCleanups.delete(cleanup);
      const nextCnt = (sseIpCounts.get(ip) || 0) - 1;
      if (nextCnt <= 0) sseIpCounts.delete(ip);
      else sseIpCounts.set(ip, nextCnt);
      try { if (!res.writableEnded) res.end(); } catch {}
    };

    activeSseCleanups.add(cleanup);
    sseIpCounts.set(ip, (sseIpCounts.get(ip) || 0) + 1);
    req.on('close', cleanup);
    res.on('close', cleanup);
    res.on('error', cleanup);

    // 首帧推送完整快照（受限委员会已走严格白名单投影）
    writeEvent('snapshot', {
      ...(detail.committeeSealed ? { committeeId: detail.committeeId, committeeSealed: true, sealed: detail.sealed, identityRevealed: detail.identityRevealed, phase: detail.phase } : {}),
      swarm: detail.swarm,
      counts: detail.counts,
      workers: detail.workers,
      board: detail.board,
      attentions: detail.attentions,
    });
  });

  ctx.onDispose(async () => {
    for (const cleanup of [...activeSseCleanups]) {
      try { cleanup(); } catch {}
    }
    activeSseCleanups.clear();
    sseIpCounts.clear();
    if (ownsManager) await manager.dispose();
  });

  ctx.log('soul-swarm v0.5.0 已激活（已注册 swarm 服务、10 个 MCP 工具、Mission Control 指挥路由与 SSE 实时流）');
}
