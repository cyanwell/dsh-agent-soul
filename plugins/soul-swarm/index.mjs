// AgentSoul v4 通用多路并发底座插件 —— soul-swarm
import path from 'node:path';
import { SwarmManager } from './lib/swarm-manager.mjs';

export const meta = {
  id: 'soul-swarm',
  name: 'Soul Swarm 多路并发底座',
  version: '0.4.1',
  description: '通用多路会话并发底座（board.jsonl / roster / scheduler / monitor / 跨宿主适配器）',
  license: 'MIT',
};

export async function activate(ctx) {
  const dataDir = ctx.pluginDataDir || path.join(ctx.dataDir || process.cwd(), 'plugins', 'soul-swarm', 'data');
  const controlHub = ctx.control || (typeof ctx.getService === 'function' ? ctx.getService('control') : null) || globalThis.__controlHub || null;
  const harnessRuntime = typeof ctx.getService === 'function' ? ctx.getService('harnessRuntime') : null;
  const store = typeof ctx.getService === 'function' ? ctx.getService('store') : null;

  const manager = new SwarmManager({
    dataDir,
    controlHub,
    harnessRuntime,
    store,
    emitEvent: (ev, payload) => {
      try { ctx.emit(ev, payload)?.catch?.(() => {}); } catch {}
    },
    log: (m, lvl) => ctx.log(m, lvl || 'info'),
    monitorIntervalMs: 15000,
  });

  await manager.init();
  ctx.registerService('swarm', manager);

  // ── 9 个通用 MCP 工具 ──────────────────────────────────────────
  ctx.registerMcpTool({
    name: 'swarm_create',
    description: '创建一个新的多路并发协作板（board.jsonl + roster + 调度限流 + 监视器）。',
    inputSchema: {
      type: 'object',
      properties: {
        title: { type: 'string', description: '协作板标题' },
        owner: { type: 'string', description: '发起/协调者名称（可选）' },
        maxConcurrentAgents: { type: 'integer', description: '最大同时 working 成员数（默认 6，硬上限 12）' },
        maxNestingDepth: { type: 'integer', description: '最大层级深度（默认 3）' },
        maxTurnsPerAgent: { type: 'integer', description: '单成员最大唤醒轮次（默认 20）' },
        maxTokensPerAgent: { type: 'integer', description: '单成员最大 token 预算（默认 400000）' },
      },
    },
    handler: async (args = {}) => manager.createSwarm(args),
  });

  ctx.registerMcpTool({
    name: 'swarm_add',
    description: '按指定宿主（dsh / antigravity / soul / external）和模型向协作板拉起一名成员并投递首条任务。超限返回类型化错误。',
    inputSchema: {
      type: 'object',
      required: ['swarmId', 'name'],
      properties: {
        swarmId: { type: 'string' },
        name: { type: 'string', description: '成员花名册标识（a-zA-Z0-9_-）' },
        role: { type: 'string', description: '角色名（如 chair / member / engineer / worker）' },
        tier: { type: 'integer', description: '层级（1~3）' },
        parent: { type: 'string', description: '上级成员名' },
        host: { type: 'string', enum: ['dsh', 'antigravity', 'soul', 'external'], description: '执行宿主（默认 dsh）' },
        provider: { type: 'string', description: '模型供应商（DSH 侧如 deepseek-official / openai / anthropic 等）' },
        model: { type: 'string', description: '模型 ID（Antigravity 如 pro / flash，DSH 如 deepseek-v4.1-flash）' },
        preset: { type: 'string', description: 'DSH 预设名（如 standard / ptc）' },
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
    handler: async (args = {}) => manager.post(args.swarmId, args),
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

  // ── 只读看板 HTTP 路由 ─────────────────────────────────────────
  ctx.registerRoute('GET', '/api/p/soul-swarm/overview', () => ({
    ok: true,
    plugin: meta,
    hosts: manager.adapterCapabilities(),
    swarms: manager.listSwarms(),
  }));

  ctx.registerRoute('GET', '/api/p/soul-swarm/swarms/:id', ({ params }) => {
    return manager.getStatus(params.id, { includeKilled: true, includeAcked: false, recentBoard: 30 });
  });

  ctx.onDispose(async () => {
    await manager.dispose();
  });

  ctx.log('soul-swarm v0.4.0 已激活（已注册 swarm 服务、10 个 MCP 工具与只读看板路由）');
}
