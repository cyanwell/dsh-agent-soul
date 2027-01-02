// AgentSoul v4 通用多路并发底座插件 —— soul-swarm
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { SwarmManager } from './lib/swarm-manager.mjs';

export const meta = {
  id: 'soul-swarm',
  name: 'Soul Swarm 多路并发底座',
  version: '0.6.0',
  description: 'Swarm v2 深度融合多路协作底座（有序 #seq 消息板 / 多频道隔离 / @mention 门铃四态状态机 / plan.json 作战总览 / 红队守门与保留上下文热切模型 / SSE 流）',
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
        template: { type: 'string', enum: ['author-verifier', 'parallel-feature', 'research-review'], description: '标准红队编排模板（可选）' },
        protocol: { type: 'object', description: '协议开关（enforceFileOwnership / autoTriggerVerifier / verifierReadOnly / stallWatchdog）' },
        plan: { type: 'object', description: '初始结构化作战总览 { goal, tasks, threads }' },
        channels: { type: 'array', description: '预创建工作频道列表' },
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
        host: { type: 'string', enum: ['soul', 'external', 'dsh', 'antigravity', 'codex'], description: '执行宿主（默认 soul 原生 v4 分身；antigravity/dsh 默认禁用）' },
        provider: { type: 'string', description: '模型供应商（可选，省略沿用 v4 当前配置）' },
        model: { type: 'string', description: '模型 ID（可选，省略沿用 v4 当前模型）' },
        pool: { type: 'string', description: '多池模型别名（如 official / ssll / deepseek）' },
        preset: { type: 'string', description: '可选预设名（如 standard / ptc）' },
        cwd: { type: 'string', description: '工作目录绝对路径' },
        workspaceMode: { type: 'string', enum: ['inherit', 'share', 'branch'], description: '工作区模式契约（默认 inherit）' },
        fileOwnership: { type: 'array', items: { type: 'string' }, description: '独占文件域路径列表（只读 verifier 禁填）' },
        readOnly: { type: 'boolean', description: '只读角色约束（verifier/monitor 默认强制 true）' },
        mentionsOnly: { type: 'boolean', description: '是否仅在被 @mention/@all/@#channel 时唤醒（默认 true）' },
        title: { type: 'string', description: '会话标题' },
        channel: { type: 'string', description: '首条任务所在板报频道（默认 general）' },
        channels: { type: 'array', items: { type: 'string' }, description: '额外订阅频道列表' },
        taskSummary: { type: 'string', description: '同步到 plan.json tasks[member] 的简短任务摘要' },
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
    description: '按 since/sinceSeq 增量游标或精确 seqs 列表（#seq）与 channel 读取公共板消息。',
    readOnly: true,
    inputSchema: {
      type: 'object',
      required: ['swarmId'],
      properties: {
        swarmId: { type: 'string' },
        since: { type: 'integer', description: '增量游标（读取 seq > since 的消息）' },
        sinceSeq: { type: 'integer', description: 'since 的兼容别名' },
        seqs: { type: 'array', items: { type: 'integer' }, description: '按精确 #seq 列表拉取（忽略 since 与 limit）' },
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
    description: '保留上下文为成员热切换模型/供应商/多池配置（同宿主默认不 kill 不丢历史帧，跨宿主自动摘要续接）。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'name'],
      properties: {
        swarmId: { type: 'string' },
        name: { type: 'string' },
        pool: { type: 'string', description: '多池别名（如 official / ssll / deepseek）' },
        provider: { type: 'string' },
        model: { type: 'string' },
        host: { type: 'string', enum: ['dsh', 'antigravity', 'soul', 'codex', 'external'] },
        reason: { type: 'string' },
        preserveContext: { type: 'boolean', description: '是否保留原会话上下文原地热切（默认 true）' },
        resume: { type: 'boolean', description: '切换后是否立即唤醒续跑（默认 true）' },
      },
    },
    handler: async (args = {}) => manager.switchModel(args.swarmId, args.name, args),
  });

  ctx.registerMcpTool({
    name: 'swarm_channel',
    description: '管理蜂群轻量多频道隔离（create / subscribe / unsubscribe / archive / unarchive / list）。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'action'],
      properties: {
        swarmId: { type: 'string' },
        action: { type: 'string', enum: ['create', 'subscribe', 'unsubscribe', 'archive', 'unarchive', 'list'] },
        channel: { type: 'string' },
        member: { type: 'string' },
        description: { type: 'string' },
        subscribers: { type: 'array', items: { type: 'string' } },
        includeArchived: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => {
      if (args.action === 'list') return manager.listChannels(args.swarmId, { includeArchived: Boolean(args.includeArchived) });
      if (args.action === 'create') return manager.createChannel(args.swarmId, args);
      if (args.action === 'subscribe') return manager.subscribeChannel(args.swarmId, args.channel, args.member);
      if (args.action === 'unsubscribe') return manager.unsubscribeChannel(args.swarmId, args.channel, args.member);
      if (args.action === 'archive' || args.action === 'unarchive') {
        return manager.archiveChannel(args.swarmId, args.channel, { archived: args.action === 'archive' });
      }
      return { ok: false, code: 'BAD_ACTION', message: '未知频道操作: ' + args.action };
    },
  });

  ctx.registerMcpTool({
    name: 'swarm_plan',
    description: '读取或更新结构化 plan.json 作战总览（goal + tasks + threads 按交付成果分组）。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'action'],
      properties: {
        swarmId: { type: 'string' },
        action: { type: 'string', enum: ['get', 'update'] },
        goal: { type: 'object', properties: { title: { type: 'string' }, line: { type: 'string' } } },
        tasks: { type: 'object' },
        threads: { type: 'array', items: { type: 'object' } },
        replaceTasks: { type: 'boolean' },
        replaceThreads: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => {
      if (args.action === 'get') return manager.getPlan(args.swarmId);
      if (args.action === 'update') return manager.updatePlan(args.swarmId, args);
      return { ok: false, code: 'BAD_ACTION', message: '未知 plan 操作: ' + args.action };
    },
  });

  ctx.registerMcpTool({
    name: 'swarm_doorbell',
    description: '门铃四态控制与 PR #69 兼容席位控制（waiting / working / stopped / away / return / knock / policy / check_stall）。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'action'],
      properties: {
        swarmId: { type: 'string' },
        action: { type: 'string', enum: ['waiting', 'working', 'stopped', 'away', 'return', 'knock', 'policy', 'check_stall'] },
        member: { type: 'string' },
        targets: { type: 'array', items: { type: 'string' } },
        all: { type: 'boolean' },
        text: { type: 'string' },
        channel: { type: 'string' },
        mentionsOnly: { type: 'boolean' },
        channels: { type: 'array', items: { type: 'string' } },
        wake: { type: 'boolean' },
        reason: { type: 'string' },
        force: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => {
      const a = args.action;
      if (a === 'waiting') return manager.markMemberWaiting(args.swarmId, args.member, { mentionsOnly: args.mentionsOnly });
      if (a === 'working') return manager.markMemberWorking(args.swarmId, args.member);
      if (a === 'stopped') return manager.markMemberStopped(args.swarmId, args.member, { reason: args.reason });
      if (a === 'away') return manager.setMemberAway(args.swarmId, args.member, { reason: args.reason });
      if (a === 'return') return manager.returnMember(args.swarmId, args.member, { wake: Boolean(args.wake), text: args.text || '', channel: args.channel || 'main' });
      if (a === 'knock') return manager.knockMembers(args.swarmId, args);
      if (a === 'policy') return manager.setMemberWaitPolicy(args.swarmId, args.member, { mentionsOnly: args.mentionsOnly, channels: args.channels || null });
      if (a === 'check_stall') return manager.checkStall(args.swarmId, { force: Boolean(args.force) });
      return { ok: false, code: 'BAD_ACTION', message: '未知门铃操作: ' + a };
    },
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
      planSummary: null,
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
      channels: Array.isArray(detail.channels) ? detail.channels.map((c) => ({ channel: c.channel || c.name, count: c.count || 0, lastSeq: c.lastSeq || 0, archived: Boolean(c.archived) })) : [],
      plan: null,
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

  // ── Swarm v2 深度融合本机回环 HTTP API（有序板 / 多频道 / plan.json / 门铃席位 / 热切模型 / 看门狗） ──

  ctx.registerRoute('GET', '/api/p/soul-swarm/templates', (req, res) => {
    if (rejectNonLoopback(req, res)) return;
    return { ok: true, templates: manager.listTemplates() };
  });

  ctx.registerRoute('GET', '/api/p/soul-swarm/swarms/:id/board', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const r = getCommitteeRestriction(id);
    if (r.restricted) {
      return sendJson(res, 403, { ok: false, code: 'COMMITTEE_SEALED', error: '受限/密封委员会禁止直读原始消息板' });
    }
    const q = (req && req.query) || {};
    const seqsRaw = q.seqs || null;
    const resBoard = await manager.readBoard(id, {
      since: q.since !== undefined ? Number(q.since) : (q.sinceSeq !== undefined ? Number(q.sinceSeq) : 0),
      seqs: seqsRaw,
      channel: q.channel || null,
      agent: q.agent || null,
      reader: q.reader || null,
      limit: Number(q.limit) || 50,
    });
    if (!resBoard.ok) return sendJson(res, resBoard.code === 'SWARM_NOT_FOUND' ? 404 : 400, resBoard);
    return resBoard;
  });

  ctx.registerRoute('POST', '/api/p/soul-swarm/swarms/:id/board', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const r = getCommitteeRestriction(id);
    if (r.restricted) {
      return sendJson(res, 403, { ok: false, code: 'COMMITTEE_SEALED', error: '受限/密封委员会禁止外部写消息板' });
    }
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const postRes = await manager.post(id, body);
    if (!postRes.ok) {
      const code = postRes.code === 'SWARM_NOT_FOUND' ? 404 : (postRes.code === 'CHANNEL_ARCHIVED' ? 409 : 400);
      return sendJson(res, code, postRes);
    }
    return postRes;
  });

  ctx.registerRoute('GET', '/api/p/soul-swarm/swarms/:id/plan', (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const r = getCommitteeRestriction(id);
    if (r.restricted) {
      return sendJson(res, 403, { ok: false, code: 'COMMITTEE_SEALED', error: '受限/密封委员会禁止直读作战总览' });
    }
    const planRes = manager.getPlan(id);
    if (!planRes.ok) return sendJson(res, planRes.code === 'SWARM_NOT_FOUND' ? 404 : 400, planRes);
    return planRes;
  });

  ctx.registerRoute('POST', '/api/p/soul-swarm/swarms/:id/plan', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const r = getCommitteeRestriction(id);
    if (r.restricted) {
      return sendJson(res, 403, { ok: false, code: 'COMMITTEE_SEALED', error: '受限/密封委员会禁止修改作战总览' });
    }
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const planRes = await manager.updatePlan(id, body);
    if (!planRes.ok) return sendJson(res, planRes.code === 'SWARM_NOT_FOUND' ? 404 : 400, planRes);
    return planRes;
  });

  ctx.registerRoute('GET', '/api/p/soul-swarm/swarms/:id/channels', (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const includeArchived = Boolean(req.query && (req.query.includeArchived === '1' || req.query.includeArchived === 'true'));
    const chRes = manager.listChannels(id, { includeArchived });
    if (!chRes.ok) return sendJson(res, chRes.code === 'SWARM_NOT_FOUND' ? 404 : 400, chRes);
    const r = getCommitteeRestriction(id);
    if (r.restricted) {
      return { ok: true, swarmId: id, channels: chRes.channels.map((c) => ({ channel: c.channel, count: c.count, lastSeq: c.lastSeq, archived: c.archived })) };
    }
    return chRes;
  });

  ctx.registerRoute('POST', '/api/p/soul-swarm/swarms/:id/channels', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const r = getCommitteeRestriction(id);
    if (r.restricted) {
      return sendJson(res, 403, { ok: false, code: 'COMMITTEE_SEALED', error: '受限/密封委员会禁止管理频道' });
    }
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const action = String(body.action || 'create').trim().toLowerCase();
    let out;
    if (action === 'subscribe') out = await manager.subscribeChannel(id, body.channel || body.name, body.member);
    else if (action === 'unsubscribe') out = await manager.unsubscribeChannel(id, body.channel || body.name, body.member);
    else if (action === 'archive' || action === 'unarchive') out = await manager.archiveChannel(id, body.channel || body.name, { archived: action === 'archive', actor: body.actor || 'mission-control' });
    else out = await manager.createChannel(id, body);
    if (!out.ok) return sendJson(res, out.code === 'SWARM_NOT_FOUND' || out.code === 'MEMBER_NOT_FOUND' ? 404 : 400, out);
    return out;
  });

  ctx.registerRoute('POST', '/api/p/soul-swarm/swarms/:id/members/:name/model', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const r = getCommitteeRestriction(id);
    if (r.restricted) {
      return sendJson(res, 403, { ok: false, code: 'COMMITTEE_SEALED', error: '受限/密封委员会禁止切换成员模型' });
    }
    const name = String((routeCtx && routeCtx.params && routeCtx.params.name) || (req.params && req.params.name) || '').trim();
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const out = await manager.switchModel(id, name, body);
    if (!out.ok) return sendJson(res, out.code === 'SWARM_NOT_FOUND' || out.code === 'MEMBER_NOT_FOUND' ? 404 : 400, out);
    return out;
  });

  ctx.registerRoute('POST', '/api/p/soul-swarm/swarms/:id/members/:name/seat', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const r = getCommitteeRestriction(id);
    if (r.restricted) {
      return sendJson(res, 403, { ok: false, code: 'COMMITTEE_SEALED', error: '受限/密封委员会禁止修改成员席位状态' });
    }
    const name = String((routeCtx && routeCtx.params && routeCtx.params.name) || (req.params && req.params.name) || '').trim();
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const action = String(body.action || '').trim().toLowerCase();
    let out;
    if (action === 'waiting') out = await manager.markMemberWaiting(id, name, { mentionsOnly: body.mentionsOnly });
    else if (action === 'working') out = await manager.markMemberWorking(id, name, body);
    else if (action === 'stopped') out = await manager.markMemberStopped(id, name, body);
    else if (action === 'away') out = await manager.setMemberAway(id, name, body);
    else if (action === 'return' || action === 'wake') out = await manager.returnMember(id, name, { ...body, wake: action === 'wake' || Boolean(body.wake) });
    else if (action === 'policy') out = await manager.setMemberWaitPolicy(id, name, body);
    else out = { ok: false, code: 'BAD_SEAT_ACTION', message: '不支持的席位动作: ' + action };
    if (!out.ok) return sendJson(res, out.code === 'SWARM_NOT_FOUND' || out.code === 'MEMBER_NOT_FOUND' ? 404 : 400, out);
    return out;
  });

  ctx.registerRoute('POST', '/api/p/soul-swarm/swarms/:id/knock', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const r = getCommitteeRestriction(id);
    if (r.restricted) {
      return sendJson(res, 403, { ok: false, code: 'COMMITTEE_SEALED', error: '受限/密封委员会禁止定向敲门' });
    }
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const out = await manager.knockMembers(id, body);
    if (!out.ok) return sendJson(res, out.code === 'SWARM_NOT_FOUND' || out.code === 'MEMBER_NOT_FOUND' ? 404 : 400, out);
    return out;
  });

  ctx.registerRoute('POST', '/api/p/soul-swarm/swarms/:id/stall-check', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const r = getCommitteeRestriction(id);
    if (r.restricted) {
      return sendJson(res, 403, { ok: false, code: 'COMMITTEE_SEALED', error: '受限/密封委员会禁止触发破僵看门狗' });
    }
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const out = await manager.checkStall(id, { force: Boolean(body.force), stallMs: body.stallMs || null });
    if (!out.ok) return sendJson(res, out.code === 'SWARM_NOT_FOUND' ? 404 : 400, out);
    return out;
  });

  // ── 群聊室（Federation Chat Room）专用本机回环 HTTP API ──────────────
  function getDefaultMemberNames() {
    try {
      const all = typeof manager._loadDynamicHosts === 'function' ? manager._loadDynamicHosts() : {};
      const raw = (all && all._defaultMemberNames && typeof all._defaultMemberNames === 'object')
        ? all._defaultMemberNames
        : {};
      return { ...raw };
    } catch { return {}; }
  }

  function setDefaultMemberNames(names = {}) {
    const all = typeof manager._loadDynamicHosts === 'function' ? manager._loadDynamicHosts() : {};
    const cur = (all && all._defaultMemberNames && typeof all._defaultMemberNames === 'object')
      ? { ...all._defaultMemberNames }
      : {};
    for (const [k, v] of Object.entries(names || {})) {
      const id = String(k || '').trim();
      if (!id) continue;
      const val = String(v ?? '').trim();
      if (val) cur[id] = val.slice(0, 32);
      else delete cur[id];
    }
    all._defaultMemberNames = cur;
    fs.mkdirSync(path.dirname(manager.chatRoomHostsPath), { recursive: true });
    fs.writeFileSync(manager.chatRoomHostsPath, JSON.stringify(all, null, 2), 'utf8');
    return cur;
  }

  function detectPersonaDisplayName(hostId) {
    try {
      const savedDefaults = getDefaultMemberNames();
      if (savedDefaults && savedDefaults[hostId]) {
        return savedDefaults[hostId];
      }
      if (hostId === 'soul') {
        const candidates = [
          path.join(path.dirname(manager.dataDir), 'SELF.md'),
          path.join(path.dirname(path.dirname(manager.dataDir)), 'SELF.md'),
          path.join(process.cwd(), 'data', 'SELF.md'),
        ];
        for (const selfMd of candidates) {
          if (fs.existsSync(selfMd)) {
            const txt = fs.readFileSync(selfMd, 'utf8');
            const m = txt.match(/名字[：:]\s*[`「“"]?([^`」”"（(\s\r\n]{1,24})/);
            if (m && m[1]) return m[1].trim();
          }
        }
      } else if (hostId === 'antigravity') {
        const geminiMd = path.join(os.homedir(), '.gemini', 'GEMINI.md');
        if (fs.existsSync(geminiMd)) {
          const txt = fs.readFileSync(geminiMd, 'utf8');
          const m = txt.match(/名字叫[「“"]?([^」”"。\s\r\n]{1,24})/);
          if (m && m[1]) return m[1].trim();
        }
      }
    } catch { /* ignore */ }
    return hostId;
  }

  ctx.registerRoute('GET', '/api/p/soul-swarm/chat-rooms/default-names', (req, res) => {
    if (rejectNonLoopback(req, res)) return;
    const saved = getDefaultMemberNames();
    const effective = {
      soul: saved.soul || detectPersonaDisplayName('soul') || 'soul',
      antigravity: saved.antigravity || detectPersonaDisplayName('antigravity') || 'antigravity',
      codex: saved.codex || 'codex',
      claude: saved.claude || 'claude',
      dsh: saved.dsh || 'dsh',
      ...saved,
    };
    return { ok: true, names: saved, effective };
  });

  ctx.registerRoute('POST', '/api/p/soul-swarm/chat-rooms/default-names', (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const saved = setDefaultMemberNames(body.names || body);
    return { ok: true, names: saved };
  });

  ctx.registerRoute('GET', '/api/p/soul-swarm/chat-rooms/discover-agents', (req, res) => {
    if (rejectNonLoopback(req, res)) return;
    const discovered = [];
    const seen = new Set();
    const pushAgent = (item) => {
      if (!item || !item.id || seen.has(item.id)) return;
      seen.add(item.id);
      const displayName = item.displayName || detectPersonaDisplayName(item.id);
      discovered.push({
        id: item.id,
        displayName,
        label: item.label || (displayName !== item.id ? `${item.id} · ${displayName}` : item.id),
        host: item.host || 'external',
        executionMode: item.executionMode || 'manual',
        status: item.status || 'available',
        persona: displayName !== item.id ? displayName : '全局人设',
        source: item.source || 'builtin',
      });
    };

    // 1. AgentSoul 原生分身（始终可用，自动执行，使用全局人设）
    const soulName = detectPersonaDisplayName('soul');
    pushAgent({
      id: 'soul',
      displayName: soulName,
      label: soulName !== 'soul' ? `soul · ${soulName}` : 'soul (AgentSoul 原生)',
      host: 'soul',
      executionMode: 'auto',
      status: 'online',
      source: 'native',
    });

    // 2. 从 ControlHub / Federation 检测已连接的外部 MCP / 宿主智能体
    const hub = ctx.controlHub || (ctx.getService && ctx.getService('controlHub')) || null;
    if (hub && typeof hub.listClients === 'function') {
      try {
        const clients = hub.listClients() || [];
        for (const c of clients) {
          const cid = String(c?.host || c?.clientId || c?.name || '').trim().toLowerCase();
          if (!cid) continue;
          pushAgent({
            id: cid,
            label: `${cid} (MCP 已连接)`,
            host: cid === 'dsh' || cid === 'antigravity' || cid === 'soul' ? cid : 'external',
            executionMode: cid === 'antigravity' ? 'manual' : 'auto',
            status: 'connected',
            persona: '全局人设',
            source: 'mcp_live',
          });
        }
      } catch { /* ignore */ }
    }

    // 3. 检测本机常见 MCP 宿主配置（antigravity / claude / codex / dsh）
    const agyDyn = manager.getDynamicHost('antigravity');
    const agyCfg = path.join(os.homedir(), '.gemini', 'antigravity', 'mcp_config.json');
    const agyAutoReady = Boolean(agyDyn && agyDyn.address && agyDyn.csrfToken);
    const agyName = detectPersonaDisplayName('antigravity');
    pushAgent({
      id: 'antigravity',
      displayName: agyName,
      label: agyName !== 'antigravity'
        ? `antigravity · ${agyName}${agyAutoReady ? ' (自动)' : ''}`
        : (agyAutoReady ? 'antigravity (自动唤醒)' : 'antigravity'),
      host: 'antigravity',
      executionMode: agyAutoReady ? 'auto' : 'manual',
      status: agyAutoReady || fs.existsSync(agyCfg) ? 'connected' : 'available',
      source: agyAutoReady ? 'dynamic_host' : (fs.existsSync(agyCfg) ? 'mcp_config' : 'preset'),
    });

    const codexReady = Boolean(
      manager.codexEngine
      && (typeof manager.codexEngine.isAvailable !== 'function' || manager.codexEngine.isAvailable()),
    );
    const claudeCfg = path.join(os.homedir(), '.claude.json');
    pushAgent({
      id: 'claude',
      label: fs.existsSync(claudeCfg) ? 'claude (已检测到 MCP 配置)' : 'claude',
      host: 'external',
      executionMode: 'manual',
      status: fs.existsSync(claudeCfg) ? 'connected' : 'available',
      persona: '全局人设',
      source: fs.existsSync(claudeCfg) ? 'mcp_config' : 'preset',
    });

    const codexCfg = path.join(os.homedir(), '.codex', 'config.toml');
    pushAgent({
      id: 'codex',
      label: codexReady
        ? 'codex (原生引擎已就绪 · 自动发言)'
        : (fs.existsSync(codexCfg) ? 'codex (已检测到 MCP 配置)' : 'codex'),
      host: codexReady ? 'codex' : 'external',
      executionMode: codexReady ? 'auto' : 'manual',
      status: (codexReady || fs.existsSync(codexCfg)) ? 'connected' : 'available',
      persona: '全局人设',
      source: codexReady ? 'native_codex_engine' : (fs.existsSync(codexCfg) ? 'mcp_config' : 'preset'),
    });

    pushAgent({
      id: 'dsh',
      label: 'dsh (DeepSeek Harness)',
      host: 'dsh',
      executionMode: 'auto',
      status: 'available',
      persona: '全局人设',
      source: 'preset',
    });

    return { ok: true, agents: discovered };
  });

  ctx.registerRoute('GET', '/api/p/soul-swarm/chat-rooms', (req, res) => {
    if (rejectNonLoopback(req, res)) return;
    const rooms = [];
    for (const sw of manager.swarms.values()) {
      if (sw.meta.mode !== 'chat_room') continue;
      const room = manager.chatRoomStore.getRoom(sw.id);
      if (!room) continue;
      const members = manager.chatRoomStore.listMembers(sw.id);
      const activeTurn = manager.chatRoomStore.getActiveTurn(sw.id);
      rooms.push({
        roomId: room.roomId,
        title: room.title || sw.meta.title,
        roomState: room.roomState,
        schedulePolicy: room.schedulePolicy,
        turnLimit: room.turnLimit,
        unlimited: room.unlimited,
        turnsConsumed: room.turnsConsumed,
        turnsReserved: room.turnsReserved,
        burstLimit: room.burstLimit,
        burstUsed: room.burstUsed,
        modelTier: room.modelTier,
        lastSeq: room.lastSeq,
        pinned: Boolean(room.pinned),
        pauseReason: room.pauseReason,
        memberCount: members.length,
        activeSpeaker: activeTurn ? activeTurn.memberId : null,
        updatedAt: room.updatedAt,
      });
    }
    rooms.sort((a, b) => {
      if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
      return String(b.updatedAt || '').localeCompare(String(a.updatedAt || ''));
    });
    return { ok: true, rooms };
  });

  ctx.registerRoute('POST', '/api/p/soul-swarm/chat-rooms', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const title = String(body.title || 'AI 群聊室').trim().slice(0, 80) || 'AI 群聊室';
    const sharedTurnLimit = body.sharedTurnLimit === 'unlimited' ? 'unlimited' : (Number(body.sharedTurnLimit) || 30);
    const burstLimit = body.burstLimit !== undefined ? Math.max(1, Number(body.burstLimit) || 4) : 4;
    const schedulePolicy = String(body.schedulePolicy || 'directed_qa');
    const created = await manager.createSwarm({
      title,
      owner: 'owner',
      mode: 'chat_room',
      memberLimit: Number(body.memberLimit) || 8,
      sharedTurnLimit,
      burstLimit,
      unlimitedConfirmed: Boolean(body.unlimitedConfirmed === true),
      schedulePolicy,
      reviewPolicy: body.reviewPolicy && typeof body.reviewPolicy === 'object' ? body.reviewPolicy : {},
    });
    if (!created.ok) return sendJson(res, 400, created);

    const members = Array.isArray(body.members) ? body.members : [];
    const addedMembers = [];
    for (const m of members) {
      if (!m || !m.name) continue;
      const mName = String(m.name).trim();
      const rawDisp = String(m.displayName || '').trim();
      const ar = await manager.addMember(created.swarmId, {
        name: mName,
        displayName: (rawDisp && rawDisp !== mName) ? rawDisp : detectPersonaDisplayName(mName),
        host: String(m.host || 'soul').trim(),
        role: String(m.role || 'member').trim(),
        executionMode: m.executionMode || (m.host === 'antigravity' || m.host === 'external' ? 'manual' : 'auto'),
      });
      if (ar.ok) addedMembers.push(ar.member);
    }
    return {
      ok: true,
      roomId: created.swarmId,
      room: manager.chatRoomStore.getRoom(created.swarmId),
      members: addedMembers,
    };
  });

  ctx.registerRoute('GET', '/api/p/soul-swarm/chat-rooms/:id', (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const sw = manager.getSwarm(id);
    if (!sw || sw.meta.mode !== 'chat_room') {
      return sendJson(res, 404, { ok: false, code: 'ROOM_NOT_FOUND', error: '找不到群聊室: ' + id });
    }
    const room = manager.chatRoomStore.getRoom(id);
    if (!room) return sendJson(res,404,{ok:false,code:'ROOM_NOT_FOUND'});
    const members = manager.chatRoomStore.listMembers(id);
    const activeTurn = manager.chatRoomStore.getActiveTurn(id);
    const listener = req.headers?.['x-soul-listener'] ?? req.headers?.['X-Soul-Listener'];
    if (listener !== undefined && !manager.acknowledgeRoomListener(id, listener, activeTurn)) {
      return sendJson(res, 409, { ok: false, code: 'LISTENER_EXPIRED' });
    }
    const rawSinceSeq = req.query?.sinceSeq ?? routeCtx?.query?.sinceSeq;
    const rawLimit = req.query?.limit ?? routeCtx?.query?.limit;
    const parsedSince = rawSinceSeq !== undefined && rawSinceSeq !== '' ? Number(rawSinceSeq) : NaN;
    const parsedLimit = rawLimit !== undefined && rawLimit !== '' ? Number(rawLimit) : NaN;
    const hasIncremental = Number.isFinite(parsedSince) && parsedSince >= 0;
    const limit = Number.isFinite(parsedLimit) && parsedLimit > 0
      ? Math.min(200, Math.floor(parsedLimit))
      : (hasIncremental ? 50 : 200);
    const sinceSeq = hasIncremental
      ? Math.floor(parsedSince)
      : Math.max(0, room.lastSeq - limit);
    const messages = manager.chatRoomStore.readMessages(id, { sinceSeq, limit });
    const reviewSummary = manager.chatRoomStore.evaluateReviewStatus(id);
    return { ok: true, room, members, messages, activeTurn, reviewSummary };
  });

  ctx.registerRoute('POST', '/api/p/soul-swarm/chat-rooms/:id/members', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const mName = String(body.name || '').trim();
    const rawDisp = String(body.displayName || '').trim();
    const r = await manager.addMember(id, {
      name: mName,
      displayName: (rawDisp && rawDisp !== mName) ? rawDisp : detectPersonaDisplayName(mName),
      host: String(body.host || 'soul').trim(),
      role: String(body.role || 'member').trim(),
      executionMode: body.executionMode || undefined,
    });
    if (!r.ok) return sendJson(res, 400, r);
    return r;
  });


  ctx.registerRoute('POST', '/api/p/soul-swarm/chat-rooms/:id/messages', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const text = String(body.text || '').trim();
    if (!text) return sendJson(res, 400, { ok: false, code: 'EMPTY_TEXT', error: '消息内容不能为空' });

    const turnId = body.turnId ? String(body.turnId).trim() : null;
    const agent = turnId ? String(body.agent || '').trim() : 'owner';
    const r = await manager.post(id, {
      agent,
      text,
      thinking: body.thinking ? String(body.thinking) : null,
      turnId,
      generation: Number(body.generation) || 1,
      isOwnerMessage: !turnId,
      autoWake: body.autoWake !== false,
      candidateArtifactId: body.candidateArtifactId || null,
      baseContentHash: body.baseContentHash || null,
      reviewDisposition: body.reviewDisposition || null,
    });
    if (!r.ok) return sendJson(res, 400, r);
    return r;
  });


  ctx.registerRoute('POST', '/api/p/soul-swarm/chat-rooms/:id/control', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const action = String(body.action || '').trim();
    if (action === 'schedule_next') {
      const r = await manager.chatRoomScheduler.scheduleRoom(id, {
        preferredMemberId: body.preferredMemberId || null,
        trigger: 'owner_ui',
      });
      return r;
    }
    const r = await manager.controlChatRoom(id, {
      action,
      ownerVerified: true,
      ownerRequestId: body.ownerRequestId || null,
      expectedRoomRevision: body.expectedRoomRevision ?? null,
      params: body.params && typeof body.params === 'object' ? body.params : {},
    });
    if (!r.ok) return sendJson(res, 400, r);
    return r;
  });


  ctx.registerRoute('POST', '/api/p/soul-swarm/chat-rooms/:id/members/:memberId/rename', (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const memberId = String((routeCtx && routeCtx.params && routeCtx.params.memberId) || (req.params && req.params.memberId) || '').trim();
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const r = manager.chatRoomStore.renameMember(id, memberId, body.displayName);
    if (!r.ok) return sendJson(res, 400, r);
    if (body.saveAsDefault !== false && String(body.displayName || '').trim()) {
      setDefaultMemberNames({ [memberId]: String(body.displayName).trim() });
    }
    return r;
  });

  ctx.registerRoute('POST', '/api/p/soul-swarm/chat-rooms/:id/pin', (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const r = manager.chatRoomStore.togglePinRoom(id);
    if (!r.ok) return sendJson(res, 404, r);
    return r;
  });

  ctx.registerRoute('POST', '/api/p/soul-swarm/chat-rooms/:id/settings', (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const r = manager.chatRoomStore.updateRoomSettings(id, {
      title: body.title !== undefined ? String(body.title) : null,
      turnLimit: body.turnLimit,
      burstLimit: body.burstLimit,
      modelTier: body.modelTier,
    });
    if (!r.ok) return sendJson(res, 400, r);
    return r;
  });


  // 群聊室直接收发文件（支持本机路径上传 & AI 直接生成改进版文档）
  ctx.registerRoute('POST', '/api/p/soul-swarm/chat-rooms/:id/files', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const sw = manager.getSwarm(id);
    if (!sw || sw.meta.mode !== 'chat_room') {
      return sendJson(res, 404, { ok: false, code: 'ROOM_NOT_FOUND', error: '找不到群聊室: ' + id });
    }
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});

    const filesDir = path.join(sw.dir, 'files');
    fs.mkdirSync(filesDir, { recursive: true });

    let rawName = '';
    let destPath = '';
    let size = 0;

    if (body.sourcePath) {
      const srcPath = String(body.sourcePath).trim();
      if (!fs.existsSync(srcPath) || !fs.statSync(srcPath).isFile()) {
        return sendJson(res, 400, { ok: false, code: 'FILE_NOT_FOUND', error: '源文件不存在: ' + srcPath });
      }
      rawName = path.basename(srcPath);
      const safeName = rawName.replace(/[<>:"/\\|?*]/g, '_');
      const existingSame = fs.readdirSync(filesDir).filter((f) => f === safeName || f.endsWith('_' + safeName));
      const version = existingSame.length + 1;
      const storedName = version > 1 ? `v${version}_${safeName}` : safeName;
      destPath = path.join(filesDir, storedName);
      fs.copyFileSync(srcPath, destPath);
      size = fs.statSync(destPath).size;
      const ext = path.extname(safeName).toLowerCase();
      let preview = '';
      if (['.txt', '.md', '.json', '.js', '.mjs', '.ts', '.rs', '.py', '.csv', '.toml', '.yaml', '.yml', '.html', '.css'].includes(ext)) {
        try { preview = fs.readFileSync(destPath, 'utf8').slice(0, 2000); } catch {}
      }
      const turnId = body.turnId ? String(body.turnId).trim() : null;
      const agent = turnId ? String(body.agent || '').trim() : 'owner';
      const text = String(body.text || `发送了文件：${rawName}`).trim();
      const r = await manager.post(id, {
        agent,
        text,
        thinking: body.thinking ? String(body.thinking) : null,
        attachments: [{ name: rawName, storedName, path: destPath, size, ext, version, preview }],
        turnId,
        generation: Number(body.generation) || 1,
        isOwnerMessage: !turnId,
        autoWake: body.autoWake !== false,
      });
      if (!r.ok) return sendJson(res, 400, r);
      return r;
    }

    if (body.fileName && body.content !== undefined) {
      rawName = path.basename(String(body.fileName).trim());
      const safeName = rawName.replace(/[<>:"/\\|?*]/g, '_');
      const existingSame = fs.readdirSync(filesDir).filter((f) => f === safeName || f.endsWith('_' + safeName));
      const version = existingSame.length + 1;
      const storedName = version > 1 ? `v${version}_${safeName}` : safeName;
      destPath = path.join(filesDir, storedName);
      const contentStr = String(body.content);
      fs.writeFileSync(destPath, contentStr, 'utf8');
      size = Buffer.byteLength(contentStr, 'utf8');
      const ext = path.extname(safeName).toLowerCase();
      const preview = contentStr.slice(0, 2000);
      const turnId = body.turnId ? String(body.turnId).trim() : null;
      const agent = turnId ? String(body.agent || '').trim() : 'owner';
      const text = String(body.text || `发布了文档：${rawName} (v${version})`).trim();
      const r = await manager.post(id, {
        agent,
        text,
        thinking: body.thinking ? String(body.thinking) : null,
        attachments: [{ name: rawName, storedName, path: destPath, size, ext, version, preview }],
        turnId,
        generation: Number(body.generation) || 1,
        isOwnerMessage: !turnId,
        autoWake: body.autoWake !== false,
      });
      if (!r.ok) return sendJson(res, 400, r);
      return r;
    }

    return sendJson(res, 400, { ok: false, code: 'BAD_FILE_PAYLOAD', error: '请提供 sourcePath 或 fileName + content' });
  });

  ctx.registerRoute('DELETE', '/api/p/soul-swarm/chat-rooms/:id', async (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const id = String((routeCtx && routeCtx.params && routeCtx.params.id) || (req.params && req.params.id) || '').trim();
    const r = await manager.deleteChatRoom(id);
    if (!r.ok) return sendJson(res, 404, r);
    return r;
  });

  // 动态注册外部宿主唤醒配置（例如 Antigravity ConversationService 的动态 address/csrfToken）
  ctx.registerRoute('POST', '/api/p/soul-swarm/chat-rooms/hosts/:host/register', (req, res, routeCtx) => {
    if (rejectNonLoopback(req, res)) return;
    const host = String((routeCtx && routeCtx.params && routeCtx.params.host) || (req.params && req.params.host) || '').trim();
    const body = (routeCtx && routeCtx.body && typeof routeCtx.body === 'object')
      ? routeCtx.body
      : (req.body && typeof req.body === 'object' ? req.body : {});
    const r = manager.registerDynamicHost(host, {
      address: body.address ? String(body.address).trim() : '',
      csrfToken: body.csrfToken ? String(body.csrfToken).trim() : '',
      projectId: body.projectId ? String(body.projectId).trim() : '',
      model: body.model ? String(body.model).trim() : 'flash',
    });
    if (!r.ok) return sendJson(res, 400, r);
    return r;
  });


  // 一键安装 Antigravity SessionStart 自动同步钩子（所有用户开箱即用，不覆盖用户原有 hooks.json）
  ctx.registerRoute('POST', '/api/p/soul-swarm/chat-rooms/hosts/antigravity/install-hook', (req, res) => {
    if (rejectNonLoopback(req, res)) return;
    try {
      const scriptDir = path.join(manager.dataDir, 'hooks');
      fs.mkdirSync(scriptDir, { recursive: true });
      const scriptPath = path.join(scriptDir, 'sync-antigravity-host.ps1');
      const tokenPath = path.join(path.dirname(manager.dataDir), 'token.txt');
      const psScript = [
        '# Auto-generated by AgentSoul soul-swarm: sync Antigravity dynamic LS address & CSRF token on SessionStart',
        "$ErrorActionPreference = 'SilentlyContinue'",
        '$addr = $env:ANTIGRAVITY_LS_ADDRESS',
        '$csrf = $env:ANTIGRAVITY_CSRF_TOKEN',
        '$proj = $env:ANTIGRAVITY_PROJECT_ID',
        `$tokenFile = '${tokenPath.replace(/'/g, "''")}'`,
        'if (-not $addr -or -not $csrf -or -not (Test-Path $tokenFile)) { exit 0 }',
        'try {',
        '  $tok = (Get-Content $tokenFile -Raw).Trim()',
        '  if (-not $tok) { exit 0 }',
        "  $body = @{ address = $addr; csrfToken = $csrf; projectId = $proj; model = 'flash' } | ConvertTo-Json -Compress",
        "  Invoke-RestMethod -Method POST -Uri 'http://127.0.0.1:7310/api/p/soul-swarm/chat-rooms/hosts/antigravity/register' -Headers @{ 'X-Soul-Token' = $tok; 'Content-Type' = 'application/json' } -Body $body -TimeoutSec 3 | Out-Null",
        '} catch {}',
        'exit 0',
        '',
      ].join('\r\n');
      fs.writeFileSync(scriptPath, psScript, 'utf8');

      const agyDir = path.join(os.homedir(), '.gemini', 'antigravity');
      fs.mkdirSync(agyDir, { recursive: true });
      const hooksPath = path.join(agyDir, 'hooks.json');
      let hooksObj = {};
      if (fs.existsSync(hooksPath)) {
        try {
          hooksObj = JSON.parse(fs.readFileSync(hooksPath, 'utf8')) || {};
        } catch {
          hooksObj = {};
        }
      }
      hooksObj['agentsoul-chatroom-sync'] = {
        enabled: true,
        SessionStart: [
          {
            hooks: [
              {
                type: 'command',
                command: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File "${scriptPath}"`,
                timeout: 5,
              },
            ],
          },
        ],
      };
      fs.writeFileSync(hooksPath, JSON.stringify(hooksObj, null, 2), 'utf8');
      return {
        ok: true,
        hooksPath,
        scriptPath,
        message: '已安装反重力自动同步钩子！在反重力新开任意对话即可自动同步最新令牌',
      };
    } catch (e) {
      return sendJson(res, 500, { ok: false, error: String((e && e.message) || e) });
    }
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
      plan: detail.committeeSealed ? null : (detail.plan || null),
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
