// src/tools/team-tools.mjs —— AgentSoul 主对话原生「专家团队」工具集（零第三方依赖）
//
// 暴露 7 个原生工具给主对话 AI，使「对话」主界面可直接召唤、编排、追问与巡检
// CLI 侧（Codex GPT/DeepSeek）与 Soul 本体侧（共享 ECHO 记忆与书房）双引擎专家团队：
//   - team_dual_spawn      (exec) 一键双引擎并发拉起 CLI + Soul 两批专家进入联合作战群
//   - team_codex_spawn     (exec) 拉起 1 名 Codex CLI 专家
//   - team_soul_spawn      (exec) 拉起 1 名 AgentSoul 本体会话专家
//   - team_codex_council   (exec) 发起红蓝对抗议会
//   - team_codex_pipeline  (exec) 发起串联自动接力流水线
//   - team_steer           (exec) 向指定 Codex CLI 专家或联合作战群发送多轮追问/广播
//   - team_status          (read) 纯只读查看团队总览、三池配额或指定专家/群聊最新回复

export const TEAM_WRITE_TOOL_NAMES = Object.freeze([
  'team_dual_spawn',
  'team_codex_spawn',
  'team_soul_spawn',
  'team_codex_council',
  'team_codex_pipeline',
  'team_steer',
]);

export const TEAM_TOOL_NAMES = Object.freeze([
  ...TEAM_WRITE_TOOL_NAMES,
  'team_status',
]);

export function registerTeamTools(
  registry,
  {
    teamHub = null,
    codexEngine = null,
    config = null,
    readonly = () => false,
    log = () => {},
  } = {}
) {
  if (!registry || typeof registry.register !== 'function') {
    throw new Error('registerTeamTools 需要合法的 ToolRegistry 实例');
  }

  const resolveCodex = () => {
    if (codexEngine) return codexEngine;
    if (teamHub && typeof teamHub.getCodexEngine === 'function') return teamHub.getCodexEngine();
    return (teamHub && teamHub.codexEngine) || null;
  };

  const checkReadonly = (ctx) => {
    const roGlobal = typeof readonly === 'function' ? Boolean(readonly()) : Boolean(readonly);
    const roCtx = Boolean(ctx && ctx.readonly);
    if (roGlobal || roCtx) {
      return {
        ok: false,
        code: 'SOUL_READONLY',
        error: '只读模式或受限会话上下文下禁止执行团队写操作',
      };
    }
    return null;
  };

  const resolveCwd = (args, ctx) => {
    const raw = (args && (args.cwd || args.workspace))
      || (ctx && (ctx.workspace || ctx.cwd))
      || (config && (config.workspace || config.cwd))
      || process.cwd();
    return String(raw);
  };

  const safeErr = (err) => {
    const cx = resolveCodex();
    const raw = String((err && err.message) || err || '工具执行失败');
    return cx && typeof cx._redact === 'function' ? cx._redact(raw).slice(0, 400) : raw.slice(0, 400);
  };

  // 1. team_dual_spawn
  registry.register({
    name: 'team_dual_spawn',
    effect: 'exec',
    concurrentSafe: false,
    replaySafe: false,
    description:
      '一键同时并发拉起 CLI 侧（Codex GPT/DeepSeek）与 Soul 本体侧（共享 ECHO 记忆与书房）两批专家进入同一个联合作战群。',
    parameters: {
      type: 'object',
      properties: {
        title: { type: 'string', description: '联合作战群标题（可选，未填时按目标自动生成）' },
        goal: { type: 'string', description: '团队联合作战的核心任务目标（与 prompt 二选一必填）' },
        prompt: { type: 'string', description: '任务指令（goal 的别名）' },
        cwd: { type: 'string', description: '工作区目录（默认当前工作区）' },
        swarmId: { type: 'string', description: '可选：加入已有联合作战群 ID；不传则自动建新群' },
        provider: {
          type: 'string',
          enum: ['auto', 'official', 'ssll', 'deepseek'],
          description: 'CLI 侧默认路由池（默认 auto 智能三池路由）',
        },
        cliCount: { type: 'integer', description: 'CLI 侧自动编排专家数量（0..4，默认 1）' },
        soulCount: { type: 'integer', description: 'Soul 本体侧自动编排专家数量（0..4，默认 1）' },
        cliExperts: {
          type: 'array',
          description: '可选：显式指定 CLI 侧专家列表（传此项时优先于 cliCount）',
          items: { type: 'object' },
        },
        soulExperts: {
          type: 'array',
          description: '可选：显式指定 Soul 本体侧专家列表（传此项时优先于 soulCount）',
          items: { type: 'object' },
        },
      },
    },
    digest: {
      kind: 'json',
      targetArgs: ['title', 'goal', 'swarmId'],
      foldPolicy: 'turn-end',
    },
    handler: async (args = {}, ctx = {}) => {
      const blocked = checkReadonly(ctx);
      if (blocked) return blocked;
      if (!teamHub || typeof teamHub.spawnDualBatchTeam !== 'function') {
        return { ok: false, code: 'TEAM_HUB_UNAVAILABLE', error: '团队内核尚未就绪' };
      }
      try {
        return await teamHub.spawnDualBatchTeam({
          ...args,
          cwd: resolveCwd(args, ctx),
        });
      } catch (err) {
        return { ok: false, code: err?.code || 'DUAL_SPAWN_FAILED', error: safeErr(err) };
      }
    },
  });

  // 2. team_codex_spawn
  registry.register({
    name: 'team_codex_spawn',
    effect: 'exec',
    concurrentSafe: false,
    replaySafe: false,
    description:
      '拉起 1 名 Codex CLI 专家（支持官方 GPT / SSLL-GPT / SSLL-DeepSeek 三池智能路由与 5 大角色预设）。',
    parameters: {
      type: 'object',
      properties: {
        name: { type: 'string', description: '专家名称（可选）' },
        rolePreset: {
          type: 'string',
          enum: ['architect', 'coder', 'worker', 'auditor', 'researcher'],
          description: '角色预设（architect/coder/worker/auditor/researcher）',
        },
        provider: {
          type: 'string',
          enum: ['auto', 'official', 'ssll', 'deepseek'],
          description: '路由池（默认 auto）',
        },
        model: { type: 'string', description: '可选模型覆盖' },
        cwd: { type: 'string', description: '工作区目录（默认当前工作区）' },
        prompt: { type: 'string', description: '任务指令（必填）' },
        permissionPreset: {
          type: 'string',
          enum: ['workspace', 'full', 'ask', 'readonly'],
          description: '权限预设（可选）',
        },
        reasoningEffort: { type: 'string', description: '推理深度档位（可选）' },
      },
      required: ['prompt'],
    },
    digest: {
      kind: 'json',
      targetArgs: ['name', 'rolePreset', 'provider'],
      foldPolicy: 'turn-end',
    },
    handler: async (args = {}, ctx = {}) => {
      const blocked = checkReadonly(ctx);
      if (blocked) return blocked;
      const cx = resolveCodex();
      if (!cx || typeof cx.spawnAgent !== 'function') {
        return { ok: false, code: 'CODEX_UNAVAILABLE', error: 'Codex CLI 引擎尚未就绪' };
      }
      const prompt = String(args.prompt || '').trim();
      if (!prompt) return { ok: false, code: 'EMPTY_PROMPT', error: 'prompt 不能为空' };
      try {
        const agent = cx.spawnAgent({
          name: args.name,
          rolePreset: args.rolePreset,
          provider: args.provider || 'auto',
          model: args.model,
          cwd: resolveCwd(args, ctx),
          prompt,
          permissionPreset: args.permissionPreset,
          reasoningEffort: args.reasoningEffort,
        });
        return { ok: true, agent };
      } catch (err) {
        return { ok: false, code: err?.code || 'CODEX_SPAWN_FAILED', error: safeErr(err) };
      }
    },
  });

  // 3. team_soul_spawn
  registry.register({
    name: 'team_soul_spawn',
    effect: 'exec',
    concurrentSafe: false,
    replaySafe: false,
    description:
      '拉起 1 名 AgentSoul 原生本体会话专家（共享 ECHO 图记忆、人格、技能与书房，可自动新建群聊或加入指定 swarmId）。',
    parameters: {
      type: 'object',
      properties: {
        swarmId: { type: 'string', description: '可选：加入已有群聊 ID；不传则自动建新群' },
        title: { type: 'string', description: '新建群聊标题（可选）' },
        memberName: { type: 'string', description: '成员标识（英文/数字/-/_，可选，自动防重名）' },
        role: { type: 'string', description: '专家角色（如 architect / coder / auditor / researcher 或中文角色名）' },
        prompt: { type: 'string', description: '任务指令（必填）' },
        model: { type: 'string', description: '可选模型覆盖' },
        workspace: { type: 'string', description: '工作区目录（可选）' },
      },
      required: ['prompt'],
    },
    digest: {
      kind: 'json',
      targetArgs: ['swarmId', 'memberName', 'role'],
      foldPolicy: 'turn-end',
    },
    handler: async (args = {}, ctx = {}) => {
      const blocked = checkReadonly(ctx);
      if (blocked) return blocked;
      if (!teamHub || typeof teamHub.spawnSoulTeamMember !== 'function') {
        return { ok: false, code: 'TEAM_HUB_UNAVAILABLE', error: '团队内核尚未就绪' };
      }
      try {
        return await teamHub.spawnSoulTeamMember({
          ...args,
          workspace: args.workspace || args.cwd || resolveCwd(args, ctx),
        });
      } catch (err) {
        return { ok: false, code: err?.code || 'SOUL_SPAWN_FAILED', error: safeErr(err) };
      }
    },
  });

  // 4. team_codex_council
  registry.register({
    name: 'team_codex_council',
    effect: 'exec',
    concurrentSafe: false,
    replaySafe: false,
    description: '一键召开红蓝对抗议会（蓝方架构总师 + 红方只读QA审计 + 可选情报员并发独立评审）。',
    parameters: {
      type: 'object',
      properties: {
        topic: { type: 'string', description: '议会议题（必填）' },
        cwd: { type: 'string', description: '工作区目录（默认当前工作区）' },
        includeResearcher: { type: 'boolean', description: '是否附带极速情报员（默认 true）' },
        architectEffort: { type: 'string', description: '蓝方架构思考档位（默认 xhigh）' },
        auditorEffort: { type: 'string', description: '红方审计思考档位（默认 high）' },
      },
      required: ['topic'],
    },
    digest: {
      kind: 'json',
      targetArgs: ['topic'],
      foldPolicy: 'turn-end',
    },
    handler: async (args = {}, ctx = {}) => {
      const blocked = checkReadonly(ctx);
      if (blocked) return blocked;
      const cx = resolveCodex();
      const councilFn = cx && typeof cx.startCouncil === 'function'
        ? cx.startCouncil.bind(cx)
        : (cx && typeof cx.spawnCouncil === 'function' ? cx.spawnCouncil.bind(cx) : null);
      if (!councilFn) {
        return { ok: false, code: 'CODEX_UNAVAILABLE', error: 'Codex 引擎尚未就绪或不支持红蓝议会' };
      }
      try {
        const res = councilFn({
          topic: args.topic,
          cwd: resolveCwd(args, ctx),
          includeResearcher: args.includeResearcher !== false,
          architectEffort: args.architectEffort,
          auditorEffort: args.auditorEffort,
        });
        return { ok: true, ...res };
      } catch (err) {
        return { ok: false, code: err?.code || 'COUNCIL_FAILED', error: safeErr(err) };
      }
    },
  });

  // 5. team_codex_pipeline
  registry.register({
    name: 'team_codex_pipeline',
    effect: 'exec',
    concurrentSafe: false,
    replaySafe: false,
    description:
      '发起串联自动接力流水线（支持预设 build_audit_fix / research_build_verify 或自定义多阶段 stages）。',
    parameters: {
      type: 'object',
      properties: {
        name: { type: 'string', description: '流水线名称（可选）' },
        preset: {
          type: 'string',
          enum: ['build_audit_fix', 'research_build_verify'],
          description: '流水线预设（与 stages 二选一）',
        },
        goal: { type: 'string', description: '流水线总目标（使用预设时必填）' },
        cwd: { type: 'string', description: '工作区目录（默认当前工作区）' },
        stages: {
          type: 'array',
          description: '自定义阶段数组（每项含 title / rolePreset / provider / prompt）',
          items: { type: 'object' },
        },
      },
    },
    digest: {
      kind: 'json',
      targetArgs: ['name', 'preset', 'goal'],
      foldPolicy: 'turn-end',
    },
    handler: async (args = {}, ctx = {}) => {
      const blocked = checkReadonly(ctx);
      if (blocked) return blocked;
      const cx = resolveCodex();
      if (!cx || typeof cx.startPipeline !== 'function') {
        return { ok: false, code: 'CODEX_UNAVAILABLE', error: 'Codex 引擎尚未就绪' };
      }
      try {
        const pipeline = cx.startPipeline({
          name: args.name,
          preset: args.preset,
          goal: args.goal,
          taskPrompt: args.taskPrompt,
          stages: args.stages,
          cwd: resolveCwd(args, ctx),
        });
        return { ok: true, pipeline };
      } catch (err) {
        return { ok: false, code: err?.code || 'PIPELINE_FAILED', error: safeErr(err) };
      }
    },
  });

  // 6. team_steer
  registry.register({
    name: 'team_steer',
    effect: 'exec',
    concurrentSafe: false,
    replaySafe: false,
    description:
      '向指定 Codex CLI 专家（agentId）或联合作战群（swarmId，支持 target 指定 Soul 成员、targetCodexId 指定关联 CLI 专家、或 broadcast 双边全员广播）发送多轮追问指令。',
    parameters: {
      type: 'object',
      properties: {
        agentId: { type: 'string', description: '直接追问指定 Codex CLI 专家 ID' },
        swarmId: { type: 'string', description: '向指定群聊 ID 发追问/纠偏' },
        target: { type: 'string', description: '群内目标 Soul 成员名（与 swarmId 搭配）' },
        targetCodexId: { type: 'string', description: '群内定向追问某位关联 CLI 专家 ID（与 swarmId 搭配）' },
        broadcast: { type: 'boolean', description: '是否向群内所有 Soul 分身与关联 CLI 专家双边广播' },
        message: { type: 'string', description: '追问/纠偏正文（与 text 二选一必填）' },
        text: { type: 'string', description: '追问/纠偏正文（message 的别名）' },
      },
    },
    digest: {
      kind: 'json',
      targetArgs: ['agentId', 'swarmId', 'target', 'targetCodexId', 'broadcast'],
      foldPolicy: 'turn-end',
    },
    handler: async (args = {}, ctx = {}) => {
      const blocked = checkReadonly(ctx);
      if (blocked) return blocked;
      const msg = String(args.message ?? args.text ?? '').trim();
      if (!msg) return { ok: false, code: 'EMPTY_MESSAGE', error: '追问内容 message / text 不能为空' };

      const agentId = args.agentId ? String(args.agentId).trim() : '';
      const swarmId = args.swarmId ? String(args.swarmId).trim() : '';

      if (agentId) {
        if (teamHub && typeof teamHub.steerInstance === 'function') {
          return await teamHub.steerInstance('codex', agentId, { text: msg });
        }
        const cx = resolveCodex();
        if (!cx || typeof cx.steerAgent !== 'function') {
          return { ok: false, code: 'CODEX_UNAVAILABLE', error: 'Codex 引擎尚未就绪' };
        }
        try {
          const agent = cx.steerAgent(agentId, msg);
          return { ok: true, kind: 'codex', id: agent.id, agent };
        } catch (err) {
          return { ok: false, code: err?.code || 'CODEX_STEER_FAILED', error: safeErr(err) };
        }
      }

      if (swarmId) {
        if (!teamHub || typeof teamHub.steerInstance !== 'function') {
          return { ok: false, code: 'TEAM_HUB_UNAVAILABLE', error: '团队内核尚未就绪' };
        }
        return await teamHub.steerInstance('swarm', swarmId, {
          text: msg,
          target: args.target || null,
          targetCodexId: args.targetCodexId || null,
          broadcast: Boolean(args.broadcast),
        });
      }

      return { ok: false, code: 'MISSING_TARGET', error: '必须指定 agentId 或 swarmId' };
    },
  });

  // 7. team_status（纯只读）
  registry.register({
    name: 'team_status',
    effect: 'read',
    concurrentSafe: true,
    replaySafe: true,
    description:
      '只读查看当前专家团队总览、三池配额状态，或按 agentId / swarmId 读取具体专家的多轮对话消息与群聊最新进展。',
    parameters: {
      type: 'object',
      properties: {
        agentId: { type: 'string', description: '可选：查看指定 Codex CLI 专家详情与 messages[] 多轮记录' },
        swarmId: { type: 'string', description: '可选：查看指定联合作战群详情（含 board、workers 与 linkedCodexAgents）' },
        recentBoard: { type: 'integer', description: '群板报返回条数（默认 30）' },
      },
    },
    digest: {
      kind: 'json',
      targetArgs: ['agentId', 'swarmId'],
      foldPolicy: 'turn-end',
      supersedeKey: (a) => `team_status:${(a && (a.agentId || a.swarmId)) || 'overview'}`,
    },
    handler: async (args = {}) => {
      const agentId = args.agentId ? String(args.agentId).trim() : '';
      const swarmId = args.swarmId ? String(args.swarmId).trim() : '';

      if (agentId) {
        if (teamHub && typeof teamHub.getInstanceDetail === 'function') {
          return await teamHub.getInstanceDetail('codex', agentId);
        }
        const cx = resolveCodex();
        if (!cx) return { ok: false, code: 'CODEX_UNAVAILABLE', error: 'Codex 引擎尚未就绪' };
        const agent = cx.getAgent(agentId);
        if (!agent) return { ok: false, code: 'CODEX_AGENT_NOT_FOUND', error: `未找到 Codex 专家: ${agentId}` };
        return { ok: true, kind: 'codex', id: agent.id, agent };
      }

      if (swarmId) {
        if (!teamHub || typeof teamHub.getInstanceDetail !== 'function') {
          return { ok: false, code: 'TEAM_HUB_UNAVAILABLE', error: '团队内核尚未就绪' };
        }
        return await teamHub.getInstanceDetail('swarm', swarmId, {
          recentBoard: Number(args.recentBoard) || 30,
        });
      }

      if (!teamHub || typeof teamHub.overview !== 'function') {
        const cx = resolveCodex();
        return {
          ok: true,
          codexPool: cx && typeof cx.getPoolStatus === 'function' ? cx.getPoolStatus() : null,
          agents: cx && typeof cx.listAgents === 'function' ? cx.listAgents() : [],
        };
      }
      return await teamHub.overview();
    },
  });

  try {
    log(`已注册 ${TEAM_TOOL_NAMES.length} 个原生专家团队工具 (${TEAM_TOOL_NAMES.join(', ')})`);
  } catch {}

  return { registered: [...TEAM_TOOL_NAMES] };
}
