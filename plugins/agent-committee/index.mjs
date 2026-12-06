// AgentSoul v4 智能体委员会 v0.4 外部插件入口（双模盲审/有限讨论 + 0-Token取证与证据审计 + DAG 三级编排）
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { CommitteeOrchestrator } from './lib/orchestrator.mjs';
import { isSealedPhase, isIdentityRevealed, isLoopbackRequest } from './lib/redact.mjs';
import { createGraphRouteHandler } from './lib/graph.mjs';
import { createSseHub, createSseRouteHandler } from './lib/sse.mjs';
import { createUiRouteHandler } from './lib/ui-routes.mjs';

const PLUGIN_DIR = path.dirname(fileURLToPath(import.meta.url));

/** UI 静态资产白名单（只读、无 token、路径规范化后按名字放行）。 */
const ALLOWED_UI_ASSETS = Object.freeze([
  'committee.html',
  'index.html',
  'app.js',
  'app.mjs',
  'main.js',
  'styles.css',
  'app.css',
  'sse-client.mjs',
  'state-machine-svg.mjs',
  'sessions-view.mjs',
  'dag-view.mjs',
  'panels-view.mjs',
  'shared/api.js',
  'shared/ui.js',
  'assets/logo.svg',
]);

export const meta = {
  id: 'agent-committee',
  name: '智能体委员会 v0.4（双模审议 + AI 专家评审 + 证据审计 + DAG）',
  version: '0.4.2',
  description: '建在 soul-swarm 通用并发底座上的智能体委员会插件，支持 blind_only / blind_then_debate / debate_then_vote 双模审议、AI 专家档案与 SKILL.md 预加载、结构化 findings 与长报告侧车、Commit-Reveal 密封匿名讨论、0-Token 程序取证门与零上下文分级审计、DAG 写域锁及三级权责编排。',
  license: 'MIT',
  ui: {
    nativePanel: 'committee',
    webUrl: '/api/p/agent-committee/ui',
    navLabel: '委员会',
  },
};

function loadCommitteePluginConfig(dataDir) {
  try {
    const file = path.join(dataDir, 'config.json');
    if (!fs.existsSync(file)) return {};
    const raw = JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
    return raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {};
  } catch {
    return {};
  }
}

export async function activate(ctx) {
  const dataDir = ctx.pluginDataDir || path.join(ctx.dataDir || process.cwd(), 'plugins', 'agent-committee', 'data');
  const pluginCfg = loadCommitteePluginConfig(dataDir);

  const orchestrator = new CommitteeOrchestrator({
    dataDir,
    userLabel: pluginCfg.userLabel,
    defaultEngineerSpec: pluginCfg.defaultEngineerSpec,
    defaultAuditorSpec: pluginCfg.defaultAuditorSpec,
    skillRoots: pluginCfg.skillRoots,
    configExperts: pluginCfg.experts,
    skillInlineMode: pluginCfg.skillInlineMode,
    // 延迟按需解析 soul-swarm 服务，彻底消除插件加载字母序耦合
    getSwarm: () => (typeof ctx.getService === 'function' ? ctx.getService('swarm') : null),
    emitEvent: (ev, payload) => {
      try { ctx.emit(ev, payload)?.catch?.(() => {}); } catch {}
    },
    log: (m, lvl) => ctx.log(m, lvl || 'info'),
    // 生产环境强制校验跨宿主 actorToken（DSH scoped tools 由服务端闭包受信任放行，外部/Antigravity 必须凭任务包内签名凭证提交）
    requireActorToken: true,
  });

  await orchestrator.init();
  ctx.registerService('committee', orchestrator);

  // ── Tier 1 书记主控工具（13 个）─────────────────────────────────
  ctx.registerMcpTool({
    name: 'committee_experts',
    description: '列出当前可用的 AI 专家档案（内置 5 类异种评审专家 + <dataDir>/experts/*.json 自定义档案）以及本机可自动发现的 SKILL.md 领域技能清单，方便书记按“异构模型 × 异种专家技能”精准点将。',
    readOnly: true,
    inputSchema: {
      type: 'object',
      properties: {
        cwd: { type: 'string', description: '可选：工作区绝对路径，用于同时扫描项目内 .agents/skills/' },
        includeSkills: { type: 'boolean', description: '是否同时扫描本地 SKILL.md 清单（默认 true）' },
      },
    },
    handler: async (args = {}) => orchestrator.listExperts({
      cwd: args.cwd || null,
      includeSkills: args.includeSkills !== false,
      includePaths: true,
    }),
  });

  ctx.registerMcpTool({
    name: 'committee_read_reports',
    description: '受控读取已封轮的委员评审报告、结构化 findings 与完整 reportBody Markdown。4 个密封阶段无条件拒绝（REPORT_SEALED）；DECIDED 之前按 alias 匿名化呈现；DECIDED 之后附带实名与专家归属（永不泄露本机私有文件路径）。',
    readOnly: true,
    inputSchema: {
      type: 'object',
      required: ['committeeId'],
      properties: {
        committeeId: { type: 'string' },
        roundKind: { type: 'string', enum: ['latest', 'anchor', 'final', 'acceptance'], description: '默认 latest' },
        memberId: { type: 'string', description: '可选：按委员 ID（DECIDED 后）或匿名代号（如「委员 A」）筛选单份报告' },
        includeBody: { type: 'boolean', description: '是否附带完整 reportBody 正文（默认 true）' },
      },
    },
    handler: async (args = {}) => orchestrator.readReports({
      committeeId: args.committeeId,
      roundKind: args.roundKind || 'latest',
      memberId: args.memberId || null,
      includeBody: args.includeBody !== false,
      requireRevealed: false,
    }),
  });

  ctx.registerMcpTool({
    name: 'committee_convene',
    description: '召集智能体委员会立项并异步派发首轮盲审或盲立论（支持 blind_only / blind_then_debate / debate_then_vote、AI 专家档案点将 expert、SKILL.md 自动校验与方法论预加载、acceptanceProfile 验收档位及跨宿主混编）。',
    inputSchema: {
      type: 'object',
      required: ['topic', 'question', 'members'],
      properties: {
        topic: { type: 'string', description: '议题标题' },
        context: { type: 'string', description: '背景材料与约束' },
        question: { type: 'string', description: '待决策的核心问题' },
        replan_if: { type: 'array', items: { type: 'string' }, description: '触发重审/停机的信号列表' },
        cwd: { type: 'string', description: '本次任务目标项目工作区绝对路径（不硬编码默认目录）' },
        deliberationMode: {
          type: 'string',
          enum: ['blind_only', 'blind_then_debate', 'debate_then_vote'],
          description: '审议模式：默认 blind_only；blind_then_debate 先锚定盲审，有分歧再有限讨论后终投；debate_then_vote 先盲立论后交叉质询再终投',
        },
        maxDiscussionRounds: {
          type: 'integer',
          description: '最大有限讨论轮数（硬上限 3；默认 one-shot/2 人为 1 轮，3+ 持久宿主为 2 轮）',
        },
        acceptanceProfile: {
          type: 'string',
          enum: ['quick-fix', 'standard', 'architecture'],
          description: '验收档位：quick-fix（0 LLM 纯程序取证直达 DONE）/ standard（取证+1零上下文审计 CONFIRMED 去重直达 DONE）/ architecture（证据包送全员 ACCEPTANCE）',
        },
        skills: {
          type: 'array',
          items: { type: 'string' },
          description: '委员会全局领域技能列表（支持 SKILL.md 路径或本地技能名自动发现）',
        },
        skillMode: {
          type: 'string',
          enum: ['summary', 'full', 'path_only'],
          description: 'SKILL.md 方法论装载模式：默认 summary（预加载核心摘录+路径）；full 尽量完整预加载；path_only 仅校验与提示路径',
        },
        strictSkills: {
          type: 'boolean',
          description: 'true 时若任意指定技能路径/名称未找到或被安全策略拦截，则拒绝召集并返回 SKILL_NOT_FOUND（默认 false，改为返回 skillWarnings）',
        },
        verifyCommands: {
          type: 'array',
          items: { type: 'string' },
          description: '0-token 程序取证门自动执行的验证命令列表（如 node --test）',
        },
        discussionGate: {
          type: 'object',
          description: '可选分歧门控覆写选项（explicitOpen / explicitSkip / chairReason / conflictConditions / autoSkipOnCompatibleLimited）',
        },
        chair: {
          type: 'object',
          description: '第一级书记配置（如 { id: "chair", host: "external", model: "gemini4-neon" } 或 host: "dsh"）',
          properties: {
            id: { type: 'string' },
            host: { type: 'string', enum: ['external', 'antigravity', 'dsh', 'soul'] },
            sessionId: { type: 'string' },
            model: { type: 'string' },
          },
        },
        members: {
          type: 'array',
          description: '至少 2 位委员的配置列表，每位可按 expert 挂载 AI 专家档案并单独指定 host / reviewHost / execHost / provider / model / role / focus / methodology / checklist / skills',
          items: {
            type: 'object',
            required: ['id'],
            properties: {
              id: { type: 'string' },
              expert: { type: 'string', description: '可选：挂载 AI 专家档案 ID（如 arch-reviewer / security-auditor / engineering-pragmatist / spec-critic / ux-reviewer 或自定义档案）' },
              host: { type: 'string', enum: ['dsh', 'antigravity', 'soul', 'external'] },
              reviewHost: { type: 'string', enum: ['dsh', 'antigravity', 'soul', 'external'] },
              execHost: { type: 'string', enum: ['dsh', 'antigravity', 'soul', 'external'] },
              provider: { type: 'string' },
              model: { type: 'string' },
              reviewProvider: { type: 'string' },
              reviewModel: { type: 'string' },
              execProvider: { type: 'string' },
              execModel: { type: 'string' },
              preset: { type: 'string' },
              role: { type: 'string' },
              focus: { type: 'string' },
              methodology: { type: 'string', description: '可选：覆写或补充该委员的审查方法论（<=1200 字）' },
              checklist: { type: 'array', items: { type: 'string' }, description: '可选：覆写或补充该委员的必查盲区清单（最多 10 条）' },
              reportGuidance: { type: 'string', description: '可选：覆写或补充该委员的专家输出格式侧重（<=400 字）' },
              skills: { type: 'array', items: { type: 'string' }, description: '该委员专属 SKILL.md 路径或技能名（与 expert.skills 及全局 skills 取并集）' },
              skillMode: { type: 'string', enum: ['summary', 'full', 'path_only'] },
            },
          },
        },
        defaultEngineerSpec: {
          type: 'object',
          description: '第三级执行工程师默认宿主/模型/预设（可在 <pluginDataDir>/config.json 覆写，默认 dsh + standard）',
        },
        defaultAuditorSpec: {
          type: 'object',
          description: '零上下文独立审计员默认宿主/模型/预设',
        },
        maxConcurrentAgents: { type: 'integer' },
        vetoAuthorized: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => orchestrator.convene(args),
  });

  ctx.registerMcpTool({
    name: 'committee_status',
    description: '一屏查看全部委员会摘要，或查看指定 committeeId 的状态机阶段、密封进度/投票结果、有限讨论 Claim 注册表、取证审计报告、DAG 拓扑与写域锁、花名册和未消警告警。',
    readOnly: true,
    inputSchema: {
      type: 'object',
      properties: {
        committeeId: { type: 'string', description: '省略时返回所有委员会概览' },
        revealSealed: { type: 'boolean', description: '（受控）仅决策后且经 actorToken 校验才可能放开；未封轮阶段无条件脱敏' },
        actorToken: { type: 'string', description: '查询者身份凭证；未封轮阶段即使携带也强制脱敏' },
      },
    },
    handler: async (args = {}) => {
      if (!args.committeeId) return orchestrator.overview();
      // 阶段感知脱敏（C1）：未封轮阶段无条件 redactSealed=true；revealSealed
      // 仅当已 DECIDED/CLOSED、且携带 actorToken 时才可能生效，任意调用者无法绕过密封。
      const probe = orchestrator.getCommitteeSnapshotRaw(args.committeeId);
      const phase = probe && probe.ok ? probe.committee.phase : '';
      const revealAllowed = !isSealedPhase(phase)
        && isIdentityRevealed(phase)
        && Boolean(args.revealSealed)
        && Boolean(args.actorToken);
      return orchestrator.getStatus(args.committeeId, { redactSealed: !revealAllowed });
    },
  });

  ctx.registerMcpTool({
    name: 'committee_chair_vote',
    description: '书记行使平票裁决票、采纳条件进入下一轮复核（action="next_round"）或显式覆写开启有限讨论（action="start_discussion"，必填 chairReason 留痕）。',
    inputSchema: {
      type: 'object',
      required: ['committeeId'],
      properties: {
        committeeId: { type: 'string' },
        action: { type: 'string', enum: ['tie_break', 'next_round', 'start_discussion'], description: '默认 tie_break' },
        chairVote: { type: 'string', enum: ['approve', 'reject', 'abstain'] },
        chairReason: { type: 'string', description: 'action="start_discussion" 时必填的显式覆写理由' },
        maxDiscussionRounds: { type: 'integer' },
        acceptConditions: { type: 'boolean' },
        adoptedConditions: { type: 'array', items: { type: 'string' } },
        veto: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => orchestrator.chairVote(args),
  });

  ctx.registerMcpTool({
    name: 'committee_seal_round',
    description: '书记或超时看门狗强行封轮（DELIBERATING / DISCUSSING / FINAL_VOTING / ACCEPTANCE）：缺席委员严格记为 no_show（绝不计为 concur/concede），人数不足时自动短路或转 ESCALATED。',
    inputSchema: {
      type: 'object',
      required: ['committeeId'],
      properties: {
        committeeId: { type: 'string' },
        reason: { type: 'string', description: '封轮原因（如 timeout / chair_forced）' },
      },
    },
    handler: async (args = {}) => orchestrator.sealRound(args),
  });

  ctx.registerMcpTool({
    name: 'committee_user_decide',
    description: '录入用户的最终拍板决定：approve 批准进入 DAG 规划/恢复执行/确认交付、reject 否决结案、defer 暂缓。',
    inputSchema: {
      type: 'object',
      required: ['committeeId', 'decision'],
      properties: {
        committeeId: { type: 'string' },
        decision: { type: 'string', enum: ['approve', 'reject', 'defer'] },
        note: { type: 'string' },
      },
    },
    handler: async (args = {}) => orchestrator.userDecide(args),
  });

  ctx.registerMcpTool({
    name: 'committee_plan_dag',
    description: '提交任务 DAG（自动 Kahn 环检、依赖校验、路径穿越校验、责任委员校验与并行 writeScope 写域冲突预检）。',
    inputSchema: {
      type: 'object',
      required: ['committeeId', 'nodes'],
      properties: {
        committeeId: { type: 'string' },
        dagId: { type: 'string' },
        cwd: { type: 'string', description: '可选：补充或覆盖本次委员会默认工作区绝对路径' },
        verifyCommands: { type: 'array', items: { type: 'string' }, description: '可选：覆盖 0-token 程序取证门验证命令' },
        nodes: {
          type: 'array',
          items: {
            type: 'object',
            required: ['id', 'title', 'ownerMember'],
            properties: {
              id: { type: 'string' },
              title: { type: 'string' },
              description: { type: 'string' },
              ownerMember: { type: 'string', description: '负责督办该节点的第二级委员 id' },
              dependsOn: { type: 'array', items: { type: 'string' } },
              readOnly: { type: 'boolean' },
              writeScope: { type: 'array', items: { type: 'string' }, description: '允许修改的路径/目录前缀（严禁 .. 穿越）' },
              skills: { type: 'array', items: { type: 'string' }, description: '该节点专属 SKILL.md 领域技能路径' },
              cwd: { type: 'string', description: '可选：该节点专属工作区绝对路径' },
              acceptanceCriteria: { type: 'array', items: { type: 'string' } },
              replanIf: { type: 'array', items: { type: 'string' } },
              maxRetries: { type: 'integer' },
              engineerSpec: { type: 'object' },
            },
          },
        },
      },
    },
    handler: async (args = {}) => orchestrator.planDag(args),
  });

  ctx.registerMcpTool({
    name: 'committee_start_dag',
    description: '启动三级并行执行：自动采集并钉住 git baseline.json，激活各位责任委员（Tier 2）领走各自 DAG 分支并督办执行工程师（Tier 3）。',
    inputSchema: {
      type: 'object',
      required: ['committeeId'],
      properties: {
        committeeId: { type: 'string' },
        refreshBaseline: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => orchestrator.startDag(args),
  });

  ctx.registerMcpTool({
    name: 'committee_audit',
    description: 'DAG 节点完工后执行 0-Token 程序取证门（真 git diff 写域校验 + 测试作弊/断言削弱扫描 + verifyCommands 实跑），并按 acceptanceProfile（quick-fix / standard / architecture）分级去重派发零上下文独立审计员。',
    inputSchema: {
      type: 'object',
      required: ['committeeId'],
      properties: {
        committeeId: { type: 'string' },
        acceptanceProfile: { type: 'string', enum: ['quick-fix', 'standard', 'architecture'] },
        verifyCommands: { type: 'array', items: { type: 'string' } },
        allowedWriteScopes: { type: 'array', items: { type: 'string' } },
        skipAuditorOnForensicFail: { type: 'boolean' },
        maxAuditRetries: { type: 'integer' },
        auditorSpec: { type: 'object' },
        host: { type: 'string', enum: ['dsh', 'antigravity', 'soul'] },
        provider: { type: 'string' },
        model: { type: 'string' },
        skills: { type: 'array', items: { type: 'string' } },
        force: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => orchestrator.startAudit(args),
  });

  ctx.registerMcpTool({
    name: 'committee_rollback',
    description: '在 EXECUTING / AUDITING / ESCALATED / ACCEPTANCE 阶段将 DAG 受控写域文件一键安全回退到 startDag 钉住的 baseCommit。',
    inputSchema: {
      type: 'object',
      required: ['committeeId'],
      properties: {
        committeeId: { type: 'string' },
        baseCommit: { type: 'string', description: '可选，默认使用 baseline.baseCommit' },
        writeScopes: { type: 'array', items: { type: 'string' }, description: '可选，默认使用 DAG 写域并集' },
        reason: { type: 'string' },
      },
    },
    handler: async (args = {}) => orchestrator.rollback(args),
  });

  ctx.registerMcpTool({
    name: 'committee_accept',
    description: '发起最终一轮全体委员集体验收（若已跑过 committee_audit，自动携带程序取证与独立审计证据包）。',
    inputSchema: {
      type: 'object',
      required: ['committeeId'],
      properties: {
        committeeId: { type: 'string' },
        verificationNotes: { type: 'string' },
        force: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => orchestrator.startAcceptance(args),
  });

  ctx.registerMcpTool({
    name: 'committee_dissolve',
    description: '结案解散委员会，释放全部下属委员、审计员与执行工程师会话句柄。',
    inputSchema: {
      type: 'object',
      required: ['committeeId'],
      properties: {
        committeeId: { type: 'string' },
        reason: { type: 'string' },
        archive: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => orchestrator.dissolve(args),
  });

  // ── Tier 2 委员工具（6 个）─────────────────────────────────────
  ctx.registerMcpTool({
    name: 'committee_report',
    description: '委员提交独立盲审、终投（FINAL_VOTING）或最终集体验收意见与四选一投票（固定治理信封 + 可选专家深度载荷 findings / reportBody / artifacts；Commit-Reveal 封轮前密封；支持 rationale 个人防失忆留档与终投改判 changeReason/targetRefs）。',
    inputSchema: {
      type: 'object',
      required: ['committeeId', 'memberId', 'opinion', 'vote'],
      properties: {
        committeeId: { type: 'string' },
        memberId: { type: 'string' },
        actorToken: { type: 'string', description: '任务包颁发的身份与阶段签名凭证（跨宿主必填）' },
        opinion: { type: 'string', description: '治理信封核心判断浓缩（<=200~400 字）' },
        vote: { type: 'string', enum: ['approve', 'limited', 'reject', 'abstain'] },
        conditions: { type: 'array', items: { type: 'string' } },
        confidence: { type: 'string', enum: ['high', 'medium', 'low'] },
        blockers: { type: 'array', items: { type: 'string' } },
        replan: { type: 'boolean' },
        findings: {
          type: 'array',
          description: '可选结构化专家发现列表（最多 24 条；critical/high 会自动进入讨论 Claim 注册表，critical 会触发分歧门控）',
          items: {
            type: 'object',
            properties: {
              id: { type: 'string' },
              severity: { type: 'string', enum: ['critical', 'high', 'medium', 'low', 'info'] },
              category: { type: 'string' },
              title: { type: 'string' },
              location: { type: 'string' },
              detail: { type: 'string' },
              evidence: { type: 'string' },
              suggestion: { type: 'string' },
            },
          },
        },
        reportBody: { type: 'string', description: '可选完整专家评审报告 Markdown（最高 24000 字，自动落盘侧车目录并在封轮后呈报书记与用户）' },
        artifacts: { type: 'array', items: { type: 'string' }, description: '可选专家产出或核验的关键文件路径列表（最多 12 条）' },
        rationale: { type: 'string', description: '可选 <=3000 字个人完整推演留档（仅本人跨轮回放）' },
        changeReason: { type: 'string', description: '终投票型较锚定轮变化时填写的事实依据' },
        targetRefs: { type: 'array', items: { type: 'string' }, description: '终投改判引用的 claimId 或 #seq' },
      },
    },
    handler: async (args = {}) => orchestrator.submitReport(args),
  });

  ctx.registerMcpTool({
    name: 'committee_discuss',
    description: '委员在 DISCUSSING 阶段提交本轮结构化匿名讨论发言（Commit-Reveal 封轮前密封；强制校验 stance、targetRefs、delta <=600 字与 Claim 更新）。',
    inputSchema: {
      type: 'object',
      required: ['committeeId', 'memberId', 'stance', 'delta'],
      properties: {
        committeeId: { type: 'string' },
        memberId: { type: 'string' },
        discussionRound: { type: 'integer', description: '当前讨论轮次号（用于防过时迟到提交）' },
        actorToken: { type: 'string', description: '任务包颁发的身份与阶段签名凭证' },
        stance: { type: 'string', enum: ['propose', 'concur', 'challenge', 'refine', 'concede'] },
        targetRefs: { type: 'array', items: { type: 'string' }, description: '引用的 claimId（如 C1）或板序号（如 #12）' },
        delta: { type: 'string', description: '本轮新增论点/证据/反证（严格 <=600 字）' },
        proposedResolution: { type: 'string', description: '可选收敛提案（<=300 字）' },
        openQuestions: { type: 'array', items: { type: 'string' }, description: '最多 2 个待澄清问题' },
        claimUpdates: {
          type: 'array',
          items: {
            type: 'object',
            properties: {
              claimId: { type: 'string' },
              status: { type: 'string', enum: ['open', 'accepted', 'rejected', 'merged'] },
              note: { type: 'string' },
            },
          },
        },
        newClaims: { type: 'array', items: { type: 'string' } },
      },
    },
    handler: async (args = {}) => orchestrator.submitDiscussion(args),
  });

  ctx.registerMcpTool({
    name: 'dag_dispatch_node',
    description: '责任委员（或书记）为处于 ready 的 DAG 节点申请 writeScope 写域锁、生成私有 DISPATCH.md 并注入上游产物，拉起第三级执行工程师。',
    inputSchema: {
      type: 'object',
      required: ['committeeId', 'nodeId'],
      properties: {
        committeeId: { type: 'string' },
        memberId: { type: 'string', description: '调用者委员 ID（校验归属权）' },
        nodeId: { type: 'string' },
        host: { type: 'string', enum: ['dsh', 'antigravity', 'soul'] },
        provider: { type: 'string' },
        model: { type: 'string' },
        preset: { type: 'string' },
        cwd: { type: 'string', description: '可选：覆盖本次工程师会话的工作区绝对路径' },
        extraInstructions: { type: 'string' },
        queueIfFull: { type: 'boolean' },
      },
    },
    handler: async (args = {}) => orchestrator.dispatchNode(args),
  });

  ctx.registerMcpTool({
    name: 'dag_review_node',
    description: '责任委员对工程师提交的节点结果做局部验收（verified 释放锁解锁下游 / rework 内部返工 / escalate 释放锁唤醒无关等待节点并升级书记）。',
    inputSchema: {
      type: 'object',
      required: ['committeeId', 'nodeId', 'decision'],
      properties: {
        committeeId: { type: 'string' },
        memberId: { type: 'string' },
        nodeId: { type: 'string' },
        decision: { type: 'string', enum: ['verified', 'rework', 'escalate'] },
        notes: { type: 'string' },
      },
    },
    handler: async (args = {}) => orchestrator.reviewNode(args),
  });

  ctx.registerMcpTool({
    name: 'dag_engineer_control',
    description: '责任委员（或书记）控制名下执行工程师：steer 插话 / cancel 取消并释放写域锁重排 / switch_model 换模型并自动重绑角色工具续跑。',
    inputSchema: {
      type: 'object',
      required: ['committeeId', 'nodeId', 'action'],
      properties: {
        committeeId: { type: 'string' },
        memberId: { type: 'string' },
        nodeId: { type: 'string' },
        action: { type: 'string', enum: ['steer', 'cancel', 'switch_model'] },
        text: { type: 'string' },
        provider: { type: 'string' },
        model: { type: 'string' },
        reason: { type: 'string' },
      },
    },
    handler: async (args = {}) => orchestrator.engineerControl(args),
  });

  ctx.registerMcpTool({
    name: 'dag_supervise_node',
    description: '对指定 DAG 节点的执行工程师立即进行行为监督体检（换气循环 / 无意义重复测试 / 迭代步数超期 / 静默停工未汇报），发现异常即注入停工汇报提示；传 force=true 可强制催报。',
    inputSchema: {
      type: 'object',
      required: ['committeeId', 'nodeId'],
      properties: {
        committeeId: { type: 'string' },
        memberId: { type: 'string', description: '调用者委员 ID（校验归属权）' },
        nodeId: { type: 'string' },
        force: { type: 'boolean', description: 'true 时无视冷却与阈值强制注入汇报提示' },
        injectNow: { type: 'boolean', description: 'false 时仅体检返回诊断指标不注入（默认 true）' },
        customPrompt: { type: 'string', description: '可选自定义停工汇报提示词' },
      },
    },
    handler: async (args = {}) => orchestrator.superviseNode(args),
  });

  // ── 独立零上下文审计员工具（1 个）───────────────────────────────
  ctx.registerMcpTool({
    name: 'committee_audit_report',
    description: '零上下文独立审计员提交审计结论（CONFIRMED / SUSPECT / REJECTED）、证据发现与可复现命令，自动按验收档位路由至 DONE / ACCEPTANCE / 定向返工 / ESCALATED。',
    inputSchema: {
      type: 'object',
      required: ['committeeId', 'verdict', 'summary'],
      properties: {
        committeeId: { type: 'string' },
        auditorName: { type: 'string' },
        actorToken: { type: 'string', description: '审计任务包颁发的身份签名凭证' },
        verdict: { type: 'string', enum: ['CONFIRMED', 'SUSPECT', 'REJECTED'] },
        summary: { type: 'string' },
        findings: { type: 'array', items: { type: 'string' } },
        reproCommands: { type: 'array', items: { type: 'string' } },
        deterministicTestFailure: { type: 'boolean', description: '仅当存在可确定性复现的测试/命令失败时置为 true' },
      },
    },
    handler: async (args = {}) => orchestrator.submitAuditReport(args),
  });

  // ── Tier 3 执行工程师工具（1 个）────────────────────────────────
  ctx.registerMcpTool({
    name: 'dag_task_report',
    description: '第三级执行工程师提交单个 DAG 节点的完成报告（submitted）或阻塞报告（blocked），支持内嵌五段式 handoff 自动落盘插件私有目录并唤醒责任委员。',
    inputSchema: {
      type: 'object',
      required: ['committeeId', 'nodeId', 'status', 'summary'],
      properties: {
        committeeId: { type: 'string' },
        nodeId: { type: 'string' },
        engineerName: { type: 'string' },
        status: { type: 'string', enum: ['submitted', 'blocked'] },
        summary: { type: 'string' },
        artifacts: { type: 'array', items: { type: 'string' } },
        verified: { type: 'array', items: { type: 'string' } },
        blockers: { type: 'array', items: { type: 'string' } },
        handoff: {
          type: 'object',
          description: '可选五段结构化交接（自动渲染落盘 runs/<cmId>/agents/<eng>/handoff.md，绝不污染业务工作区）',
          properties: {
            observation: { type: 'string' },
            logicChain: { type: 'string' },
            caveats: { type: 'string' },
            conclusion: { type: 'string' },
            verificationMethod: { type: 'string' },
          },
        },
      },
    },
    handler: async (args = {}) => orchestrator.submitTaskReport(args),
  });

  // ── 只读看板 HTTP 路由（回环闸门 + 未封轮与决策前强制脱敏）───────
  const denyIfNotLoopback = (req, res) => {
    if (isLoopbackRequest(req)) return false;
    if (res && !res.headersSent && !res.writableEnded) {
      const body = JSON.stringify({
        ok: false,
        code: 'LOOPBACK_ONLY',
        message: '委员会只读接口仅允许本机回环访问（LAN 配对场景请经鉴权通道）',
      });
      res.writeHead(403, {
        'Content-Type': 'application/json; charset=utf-8',
        'Content-Length': Buffer.byteLength(body),
        'Cache-Control': 'no-store',
        'X-Content-Type-Options': 'nosniff',
      });
      res.end(body);
    }
    return true;
  };
  ctx.registerRoute('GET', '/api/p/agent-committee/overview', (req, res) => {
    if (denyIfNotLoopback(req, res)) return;
    return orchestrator.overview();
  });
  ctx.registerRoute('GET', '/api/p/agent-committee/experts', (req, res) => {
    if (denyIfNotLoopback(req, res)) return;
    return orchestrator.listExperts({ includeSkills: true, includePaths: false });
  });
  // 后门已永久移除（C1）：GET 面永远 redactSealed:true + 回环闸门，绝不泄漏 rationalePath/reportBodyPath/forensicPath 或 DECIDED 前票面。
  ctx.registerRoute('GET', '/api/p/agent-committee/committees/:id', (req, res, info) => {
    if (denyIfNotLoopback(req, res)) return;
    const id = (info && info.params && info.params.id) || (req && req.params && req.params.id);
    return orchestrator.getStatus(id, { redactSealed: true });
  });
  ctx.registerRoute('GET', '/api/p/agent-committee/committees/:id/reports/:memberId', async (req, res, info) => {
    if (denyIfNotLoopback(req, res)) return;
    const id = (info && info.params && info.params.id) || (req && req.params && req.params.id);
    const memberId = (info && info.params && info.params.memberId) || (req && req.params && req.params.memberId);
    const query = (info && info.query) || (req && req.query) || {};
    const result = await orchestrator.readReports({
      committeeId: id,
      memberId,
      roundKind: query.roundKind || 'latest',
      includeBody: true,
      requireRevealed: true,
    });
    if (!result.ok) {
      const status = Number(result.status) || 400;
      const body = JSON.stringify(result);
      if (res && !res.headersSent && !res.writableEnded) {
        res.writeHead(status, {
          'Content-Type': 'application/json; charset=utf-8',
          'Content-Length': Buffer.byteLength(body),
          'Cache-Control': 'no-store',
          'X-Content-Type-Options': 'nosniff',
        });
        res.end(body);
      }
      return;
    }
    return result;
  });

  // 监控图数据：latest 解析 / ETag 304 / 回环闸门均由 handler 内部处理。
  ctx.registerRoute('GET', '/api/p/agent-committee/committees/:id/graph', createGraphRouteHandler({ orchestrator }));

  // SSE：全插件单一订阅（committee:* + swarm:* 映射至归属委员会），200ms 合并后只扇出白名单快照。
  const sseHub = createSseHub({ snapshotFor: (cid) => orchestrator.getStreamSnapshot(cid) });
  ctx.on('committee:*', (ev) => sseHub.onEvent(ev));
  ctx.on('swarm:*', (ev) => {
    const swId = ev && ev.payload && ev.payload.swarmId;
    if (!swId) return;
    const hit = orchestrator.overview().committees.find((c) => c.swarmId === swId);
    if (hit) sseHub.onEvent({ type: 'committee:swarm-pulse', payload: { committeeId: hit.committeeId } });
  });
  ctx.registerRoute('GET', '/api/p/agent-committee/stream', createSseRouteHandler({ hub: sseHub }));

  // 静态资产白名单：必须用前缀形式（宿主对 :file 传 params.file，与 handler 读取口径不一致）。
  const uiRouteHandler = createUiRouteHandler({
    rootDir: path.join(PLUGIN_DIR, 'ui'),
    allowedNames: ALLOWED_UI_ASSETS,
    defaultAsset: '',
  });
  const uiPageHandler = createUiRouteHandler({
    rootDir: path.join(PLUGIN_DIR, 'ui'),
    allowedNames: ALLOWED_UI_ASSETS,
    defaultAsset: 'committee.html',
  });
  ctx.registerRoute('GET', '/api/p/agent-committee/assets/*', uiRouteHandler);
  ctx.registerRoute('GET', '/api/p/agent-committee/ui', uiPageHandler);
  ctx.registerRoute('GET', '/committee', uiPageHandler);

  ctx.onDispose(() => {
    sseHub.dispose();
    orchestrator.dispose();
  });

  ctx.log('agent-committee v0.4.2 已激活（已注册 21 个 MCP 工具与只读看板/专家报告路由）');
}
