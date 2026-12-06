// orchestrator.mjs —— 智能体委员会 v0.4 三级编排引擎（双模盲审/有限讨论 + 程序取证与证据审计 + DAG 写域锁）。
// 建在 soul-swarm 通用并发底座之上，实现：状态机强约束 + 状态×角色权限矩阵 + Commit-Reveal 密封盲审 + 匿名有限讨论 + 零上下文取证审计。
import crypto from 'node:crypto';
import { computeTally, computeRoundSummary, recommendNext, normalizeVote } from './tally.mjs';
import { buildEnvelope } from './envelope.mjs';
import { createStore } from './store.mjs';
import { transitionCommittee, checkToolPermission } from './state-machine.mjs';
import {
  normalizeDeliberationMode,
  resolveDefaultMaxDiscussionRounds,
  generateCommitteeSecret,
  issueActorToken,
  verifyActorToken,
  buildAliasMap,
  evaluateDivergenceGate,
  initClaimRegistry,
  validateDiscussionSubmission,
  applyDiscussionRoundToClaims,
  evaluateDiscussionEarlyStop,
  buildDiscussionDigestForRecipient,
  computeFinalVoteAnalysis,
} from './deliberation.mjs';
import {
  stripSealedFields,
  isSealedPhase,
  isIdentityRevealed,
  redactClaims,
  redactDiscussionRounds,
  redactStatusView,
} from './redact.mjs';
import {
  captureBaseline,
  runForensicCheck,
  rollbackToBaseCommit,
  normalizeHandoff,
  renderHandoffMarkdown,
  renderDispatchMarkdown,
} from './forensics.mjs';
import {
  validateAndBuildDag,
  getDagNode,
  refreshDagReadiness,
  acquireWriteLock,
  releaseWriteLock,
  summarizeDag,
} from './dag.mjs';
import {
  resolveMembers,
  normalizeChairSpec,
  normalizeSkills,
  buildDecisionPacket,
  buildDiscussionPacket,
  buildMemberBranchPacket,
  buildEngineerNodePacket,
  buildAuditPacket,
  buildAcceptancePacket,
} from './packets.mjs';
import {
  loadExpertRegistry,
  resolveSkills,
  discoverLocalSkills,
  normalizeSkillInlineMode,
  normalizeFindings,
  summarizeFindings,
  normalizeReportArtifacts,
  projectExpertPublic,
} from './experts.mjs';

const DEFAULT_COALESCE_MS = 3000;
const MAX_COMMITTEES_RETAINED = 100;
const VALID_ACCEPTANCE_PROFILES = ['quick-fix', 'standard', 'architecture'];
const VALID_AUDIT_VERDICTS = ['CONFIRMED', 'SUSPECT', 'REJECTED'];

function makeId(prefix) {
  return prefix + '_' + Date.now().toString(36) + '_' + crypto.randomBytes(3).toString('hex');
}

function nowIso() {
  return new Date().toISOString();
}

function normalizeAcceptanceProfile(raw) {
  const s = String(raw || '').trim().toLowerCase();
  return VALID_ACCEPTANCE_PROFILES.includes(s) ? s : 'standard';
}

export class CommitteeOrchestrator {
  constructor({
    dataDir,
    getSwarm,
    emitEvent = null,
    log = () => {},
    coalesceMs = DEFAULT_COALESCE_MS,
    defaultCwd = null,
    requireActorToken = false,
    userLabel = '用户',
    defaultEngineerSpec = null,
    defaultAuditorSpec = null,
    skillRoots = [],
    configExperts = null,
    skillInlineMode = 'summary',
    includeDefaultSkillRoots = true,
  }) {
    this.dataDir = dataDir;
    this.store = createStore(dataDir);
    this.getSwarm = getSwarm;
    this.emitEvent = emitEvent;
    this.log = log;
    this.coalesceMs = Math.max(0, Number(coalesceMs) || 0);
    this.defaultCwd = defaultCwd;
    this.requireActorToken = Boolean(requireActorToken);
    this.userLabel = String(userLabel || '用户').trim() || '用户';
    this.defaultEngineerSpec = (defaultEngineerSpec && typeof defaultEngineerSpec === 'object')
      ? { ...defaultEngineerSpec }
      : { host: 'dsh', preset: 'standard' };
    this.defaultAuditorSpec = (defaultAuditorSpec && typeof defaultAuditorSpec === 'object')
      ? { ...defaultAuditorSpec }
      : { host: 'dsh', preset: 'standard' };
    this.skillRoots = Array.isArray(skillRoots) ? skillRoots.map((x) => String(x || '').trim()).filter(Boolean) : [];
    this.configExperts = configExperts || null;
    this.skillInlineMode = normalizeSkillInlineMode(skillInlineMode, 'summary');
    this.includeDefaultSkillRoots = includeDefaultSkillRoots !== false;

    this.state = {
      version: 4,
      order: [],
      committees: {},
    };
    /** @type {Map<string, { timer: any, events: Array<object> }>} committeeId -> chair wake buffer */
    this._chairWakeBuffers = new Map();
    this._loaded = false;
  }

  _requireSwarm() {
    const sw = typeof this.getSwarm === 'function' ? this.getSwarm() : this.getSwarm;
    if (!sw) {
      const err = new Error('底层 soul-swarm 服务尚未就绪');
      err.code = 'SWARM_UNAVAILABLE';
      throw err;
    }
    return sw;
  }

  async init() {
    if (this._loaded) return this;
    this._loaded = true;
    const saved = await this.store.loadState();
    if (saved && saved.committees && typeof saved.committees === 'object') {
      this.state.committees = { ...saved.committees };
      this.state.order = Array.isArray(saved.order) ? [...saved.order] : Object.keys(this.state.committees);
      for (const c of Object.values(this.state.committees)) {
        if (c && typeof c === 'object' && !c.secret) {
          c.secret = generateCommitteeSecret();
        }
      }
    }
    return this;
  }

  async _persist() {
    while (this.state.order.length > MAX_COMMITTEES_RETAINED) {
      const oldest = this.state.order.shift();
      if (oldest && this.state.committees[oldest]?.phase === 'CLOSED') {
        delete this.state.committees[oldest];
      }
    }
    await this.store.saveState(this.state);
  }

  async _recordEvent(type, payload, dedupKey) {
    try {
      // 统一脱敏：未封轮阶段的事件载荷绝不出网票面/立场明文（C2）
      const safePayload = stripSealedFields(type, payload);
      const env = buildEnvelope({ source: 'agent-committee', type, payload: safePayload, dedupKey });
      await this.store.appendEvent(env);
      if (typeof this.emitEvent === 'function') {
        try { this.emitEvent('committee:' + type, safePayload); } catch {}
      }
    } catch {}
  }

  _getCommittee(committeeId) {
    const id = String(committeeId || '').trim();
    if (!id) {
      const lastId = this.state.order[this.state.order.length - 1];
      return lastId ? this.state.committees[lastId] || null : null;
    }
    return this.state.committees[id] || null;
  }

  _ensureSecret(committee) {
    if (!committee.secret) committee.secret = generateCommitteeSecret();
    return committee.secret;
  }

  _issueActorToken(committee, { actorId, role, phase, round = 1 }) {
    return issueActorToken(this._ensureSecret(committee), {
      committeeId: committee.committeeId,
      actorId,
      role,
      phase,
      round,
    });
  }

  _checkActorToken(committee, args, { actorId, role, phase, round = 1 }) {
    const provided = args.actorToken || args.actor_token || '';
    const enforced = committee.requireActorToken !== undefined
      ? Boolean(committee.requireActorToken)
      : this.requireActorToken;
    if (provided) {
      const valid = verifyActorToken(this._ensureSecret(committee), provided, {
        committeeId: committee.committeeId,
        actorId,
        role,
        phase,
        round,
      });
      if (!valid) {
        return {
          ok: false,
          code: 'INVALID_ACTOR_TOKEN',
          message: `actorToken 校验失败（身份 ${actorId}/${role} 或阶段 ${phase}#R${round} 不匹配）`,
        };
      }
      return { ok: true };
    }
    if (enforced && !args._trustedScopedTool) {
      return {
        ok: false,
        code: 'ACTOR_TOKEN_REQUIRED',
        message: '缺少合法 actorToken（请从你的任务包中复制 actorToken 原样传入）',
      };
    }
    return { ok: true };
  }

  /**
   * 书记防轰炸聚合器：仅在关键里程碑触发，在 coalesceMs 窗口内合并多条告警，按书记宿主能力投递。
   */
  _notifyChair(committee, notice) {
    if (!Array.isArray(committee.chairInbox)) committee.chairInbox = [];
    const item = {
      id: makeId('notice'),
      kind: notice.kind,
      summary: String(notice.summary || '').slice(0, 500),
      detail: notice.detail || null,
      at: nowIso(),
      read: false,
    };
    committee.chairInbox.push(item);
    if (committee.chairInbox.length > 50) committee.chairInbox.shift();

    const flush = async (items) => {
      try {
        const swarm = this._requireSwarm();
        const text = [
          `@${committee.chair.id} [委员会关键简报 · ${committee.committeeId}]`,
          ...items.map((x) => `- (${x.kind}) ${x.summary}`),
        ].join('\n');
        await swarm.post(committee.swarmId, {
          agent: 'committee-sm',
          channel: 'escalation',
          mentions: [committee.chair.id],
          kind: items.some((x) => x.kind === 'ESCALATION') ? 'alert' : 'report',
          text,
          autoWake: committee.chair.host === 'dsh' || committee.chair.host === 'soul',
        });
        swarm.raiseAttention(committee.swarmId, {
          kind: items.some((x) => x.kind === 'ESCALATION') ? 'decision' : 'review',
          agent: committee.committeeId,
          parent: committee.chair.id,
          summary: items.map((x) => `[${x.kind}] ${x.summary}`).join(' ; ').slice(0, 280),
          detail: { committeeId: committee.committeeId, notices: items },
          dedupKey: `chair:${committee.committeeId}:${items[items.length - 1].id}`,
        });
      } catch (e) {
        this.log('notifyChair flush error: ' + String((e && e.message) || e), 'error');
      }
    };

    if (this.coalesceMs === 0) {
      void flush([item]);
      return;
    }
    let buf = this._chairWakeBuffers.get(committee.committeeId);
    if (!buf) {
      buf = { timer: null, events: [] };
      this._chairWakeBuffers.set(committee.committeeId, buf);
    }
    buf.events.push(item);
    if (!buf.timer) {
      buf.timer = setTimeout(() => {
        const batch = buf.events.splice(0);
        buf.timer = null;
        this._chairWakeBuffers.delete(committee.committeeId);
        if (batch.length) void flush(batch);
      }, this.coalesceMs);
      buf.timer.unref?.();
    }
  }

  /**
   * 构造给 DSH 委员绑定的角色隔离工具（绑定本委员会与本委员 ID，支持 switchModel 通过 toolFactory 自动重绑）。
   */
  _buildReviewMemberTools(committeeId, memberId, { includeDiscuss = false } = {}) {
    const tools = [
      {
        name: 'committee_report',
        invokerKey: `committee_report::${committeeId}::${memberId}`,
        description: '向智能体委员会状态机提交你的独立审议/终投/验收意见与投票。',
        parameters: {
          type: 'object',
          required: ['opinion', 'vote'],
          properties: {
            opinion: { type: 'string', description: '独立评审意见（<=200 字）' },
            vote: { type: 'string', enum: ['approve', 'limited', 'reject', 'abstain'] },
            conditions: { type: 'array', items: { type: 'string' }, description: 'limited 票必填的修正条件列表' },
            confidence: { type: 'string', enum: ['high', 'medium', 'low'] },
            blockers: { type: 'array', items: { type: 'string' } },
            replan: { type: 'boolean' },
            findings: {
              type: 'array',
              description: '可选结构化专家发现列表（critical/high 会自动登记进讨论 Claim 注册表）',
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
            reportBody: { type: 'string', description: '可选完整专家评审报告 Markdown（最高 24000 字，自动落盘并在封轮后呈报书记与用户）' },
            artifacts: { type: 'array', items: { type: 'string' }, description: '可选评审产物/分析文件路径列表' },
            rationale: { type: 'string', description: '可选 <=3000 字个人推演留档（防跨轮失忆，仅本人可见）' },
            changeReason: { type: 'string', description: '终投改判时必填的改判依据' },
            targetRefs: { type: 'array', items: { type: 'string' }, description: '终投改判时引用的 claimId 或 #seq' },
          },
        },
        handler: async (args) => this.submitReport({ ...args, committeeId, memberId, _trustedScopedTool: true }),
      },
    ];
    if (includeDiscuss) {
      tools.push({
        name: 'committee_discuss',
        invokerKey: `committee_discuss::${committeeId}::${memberId}`,
        description: '在 DISCUSSING 阶段提交本轮结构化匿名讨论发言（需带 stance、targetRefs 与 <=600 字 delta）。',
        parameters: {
          type: 'object',
          required: ['stance', 'delta'],
          properties: {
            discussionRound: { type: 'integer' },
            stance: { type: 'string', enum: ['propose', 'concur', 'challenge', 'refine', 'concede'] },
            targetRefs: { type: 'array', items: { type: 'string' } },
            delta: { type: 'string', description: '本轮新增论据/反证/修正（严格 <=600 字）' },
            proposedResolution: { type: 'string' },
            openQuestions: { type: 'array', items: { type: 'string' } },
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
        handler: async (args) => this.submitDiscussion({ ...args, committeeId, memberId, _trustedScopedTool: true }),
      });
    }
    return tools;
  }

  /**
   * 构造给二级督办委员绑定的角色隔离工具（只能操作自己名下的 DAG 节点与工程师）。
   */
  _buildExecMemberTools(committeeId, memberId) {
    return [
      {
        name: 'dag_dispatch_node',
        invokerKey: `dag_dispatch_node::${committeeId}::${memberId}`,
        description: '为你名下处于 ready 的 DAG 节点拉起第三级执行工程师。',
        parameters: {
          type: 'object',
          required: ['nodeId'],
          properties: {
            nodeId: { type: 'string' },
            host: { type: 'string', enum: ['dsh', 'antigravity', 'soul'] },
            provider: { type: 'string' },
            model: { type: 'string' },
            preset: { type: 'string' },
            extraInstructions: { type: 'string' },
          },
        },
        handler: async (args) => this.dispatchNode({ ...args, committeeId, memberId }),
      },
      {
        name: 'dag_review_node',
        invokerKey: `dag_review_node::${committeeId}::${memberId}`,
        description: '对执行工程师提交的节点结果做局部验收（verified 通过解锁下游 / rework 退回返工 / escalate 升级书记）。',
        parameters: {
          type: 'object',
          required: ['nodeId', 'decision'],
          properties: {
            nodeId: { type: 'string' },
            decision: { type: 'string', enum: ['verified', 'rework', 'escalate'] },
            notes: { type: 'string' },
          },
        },
        handler: async (args) => this.reviewNode({ ...args, committeeId, memberId }),
      },
      {
        name: 'dag_engineer_control',
        invokerKey: `dag_engineer_control::${committeeId}::${memberId}`,
        description: '对你名下运行中的执行工程师执行 steer 插话、cancel 中断或 switch_model 换模型。',
        parameters: {
          type: 'object',
          required: ['nodeId', 'action'],
          properties: {
            nodeId: { type: 'string' },
            action: { type: 'string', enum: ['steer', 'cancel', 'switch_model'] },
            text: { type: 'string' },
            provider: { type: 'string' },
            model: { type: 'string' },
            reason: { type: 'string' },
          },
        },
        handler: async (args) => this.engineerControl({ ...args, committeeId, memberId }),
      },
      {
        name: 'dag_supervise_node',
        invokerKey: `dag_supervise_node::${committeeId}::${memberId}`,
        description: '立即对你名下运行中的工程师会话执行行为轨迹监督体检（循环/重复测试/超步数不汇报/静默空闲）并可强制注入停工汇报提示。',
        parameters: {
          type: 'object',
          required: ['nodeId'],
          properties: {
            nodeId: { type: 'string' },
            force: { type: 'boolean' },
            injectNow: { type: 'boolean' },
            customPrompt: { type: 'string' },
          },
        },
        handler: async (args) => this.superviseNode({ ...args, committeeId, memberId }),
      },
    ];
  }

  /**
   * 构造给三级执行工程师绑定的极简角色隔离工具（只能提报自己节点的进度，含五段式 handoff）。
   */
  _buildEngineerTools(committeeId, nodeId, engineerName) {
    return [
      {
        name: 'dag_task_report',
        invokerKey: `dag_task_report::${committeeId}::${nodeId}::${engineerName}`,
        description: '向责任委员提交本任务节点的完成报告或阻塞说明（强烈建议填写五段式 handoff）。',
        parameters: {
          type: 'object',
          required: ['status', 'summary'],
          properties: {
            status: { type: 'string', enum: ['submitted', 'blocked'] },
            summary: { type: 'string' },
            artifacts: { type: 'array', items: { type: 'string' } },
            verified: { type: 'array', items: { type: 'string' } },
            blockers: { type: 'array', items: { type: 'string' } },
            handoff: {
              type: 'object',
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
        handler: async (args) => this.submitTaskReport({ ...args, committeeId, nodeId, engineerName }),
      },
    ];
  }

  /**
   * 构造给独立零上下文审计员绑定的角色隔离工具。
   */
  _buildAuditTools(committeeId, auditorName) {
    return [
      {
        name: 'committee_audit_report',
        invokerKey: `committee_audit_report::${committeeId}::${auditorName}`,
        description: '向委员会状态机提交零上下文独立审计结论（CONFIRMED / SUSPECT / REJECTED）与证据清单。',
        parameters: {
          type: 'object',
          required: ['verdict', 'summary'],
          properties: {
            verdict: { type: 'string', enum: ['CONFIRMED', 'SUSPECT', 'REJECTED'] },
            summary: { type: 'string' },
            findings: { type: 'array', items: { type: 'string' } },
            reproCommands: { type: 'array', items: { type: 'string' } },
            deterministicTestFailure: { type: 'boolean' },
          },
        },
        handler: async (args) => this.submitAuditReport({ ...args, committeeId, auditorName, _trustedScopedTool: true }),
      },
    ];
  }

  // ══════════════════════════════════════════════════════════════
  // 0. AI 专家档案与技能解析辅助
  // ══════════════════════════════════════════════════════════════
  _loadExperts() {
    return loadExpertRegistry({ dataDir: this.dataDir, configExperts: this.configExperts });
  }

  _resolveSkillSet(refs, { cwd = null, inlineMode = null } = {}) {
    return resolveSkills({
      refs: normalizeSkills(refs),
      cwd: cwd || this.defaultCwd || null,
      skillRoots: this.skillRoots,
      includeDefaultRoots: this.includeDefaultSkillRoots,
      inlineMode: normalizeSkillInlineMode(inlineMode || this.skillInlineMode, 'summary'),
    });
  }

  listExperts({ cwd = null, includeSkills = true, includePaths = false } = {}) {
    const registry = this._loadExperts();
    const experts = [...registry.values()].map((e) => (includePaths ? e : projectExpertPublic(e)));
    const result = {
      ok: true,
      totalExperts: experts.length,
      experts,
    };
    if (includeSkills) {
      const discovered = discoverLocalSkills({
        cwd: cwd || this.defaultCwd || null,
        skillRoots: this.skillRoots,
        includeDefaultRoots: this.includeDefaultSkillRoots,
      });
      result.totalSkills = discovered.skills.length;
      result.skills = discovered.skills.map((sk) => (includePaths
        ? sk
        : { skillId: sk.skillId, name: sk.name, description: sk.description, chars: sk.chars }));
      if (includePaths) result.skillRoots = discovered.roots;
    }
    return result;
  }

  // ══════════════════════════════════════════════════════════════
  // 1. 召集委员会（支持 blind_only / blind_then_debate / debate_then_vote + AI 专家）
  // ══════════════════════════════════════════════════════════════
  async convene(args = {}) {
    await this.init();
    const swarm = this._requireSwarm();

    const topic = String(args.topic || '').trim().slice(0, 240);
    const question = String(args.question || '').trim().slice(0, 1200);
    if (!topic || !question) {
      return { ok: false, code: 'BAD_ARGS', message: 'committee_convene 需要 topic 与 question' };
    }
    const expertRegistry = this._loadExperts();
    const resolved = resolveMembers(args.members, { expertRegistry });
    if (!resolved.ok) return resolved;

    const cwd = args.cwd ? String(args.cwd).trim() : this.defaultCwd;
    const globalSkills = normalizeSkills(args.skills);
    const skillMode = normalizeSkillInlineMode(args.skillMode || args.skill_mode || this.skillInlineMode, 'summary');
    const strictSkills = Boolean(args.strictSkills ?? args.strict_skills);
    const skillWarnings = [];
    const strictMissing = [];
    const strictRejected = [];

    for (const m of resolved.members) {
      const combinedRefs = normalizeSkills([...(m.skills || []), ...globalSkills]);
      if (!combinedRefs.length) {
        m.resolvedSkills = [];
        continue;
      }
      const res = this._resolveSkillSet(combinedRefs, { cwd, inlineMode: m.skillMode || skillMode });
      m.resolvedSkills = res.resolved.map((sk) => ({
        ref: sk.ref,
        name: sk.name,
        description: sk.description,
        sha256: sk.sha256,
        totalChars: sk.totalChars,
        inlinedChars: sk.inlinedChars,
        truncated: sk.truncated,
      }));
      for (const miss of res.missing) {
        strictMissing.push({ memberId: m.id, ...miss });
        skillWarnings.push(`委员 ${m.id} 的技能未找到 (${miss.reason}): ${miss.ref}`);
      }
      for (const rej of res.rejected) {
        strictRejected.push({ memberId: m.id, ...rej });
        skillWarnings.push(`委员 ${m.id} 的技能被安全策略拒绝 (${rej.reason}): ${rej.ref}`);
      }
    }

    if (strictSkills && (strictMissing.length > 0 || strictRejected.length > 0)) {
      return {
        ok: false,
        code: 'SKILL_NOT_FOUND',
        message: `strictSkills 校验未通过：${skillWarnings.join('；')}`,
        missing: strictMissing,
        rejected: strictRejected,
      };
    }

    const committeeId = makeId('cm');
    const chair = normalizeChairSpec(args.chair);
    const maxConcurrent = Number(args.maxConcurrentAgents) || 6;
    const deliberationMode = normalizeDeliberationMode(args.deliberationMode || args.deliberation_mode);
    const maxDiscussionRounds = resolveDefaultMaxDiscussionRounds({
      mode: deliberationMode,
      members: resolved.members,
      requested: args.maxDiscussionRounds ?? args.max_discussion_rounds ?? null,
    });
    const acceptanceProfile = normalizeAcceptanceProfile(args.acceptanceProfile || args.acceptance_profile);

    const swRes = await swarm.createSwarm({
      title: `[委员会] ${topic}`,
      owner: chair.id,
      maxConcurrentAgents: maxConcurrent,
      maxNestingDepth: 3,
      meta: { committeeId, deliberationMode, acceptanceProfile },
    });
    if (!swRes.ok) return swRes;

    await swarm.registerExternalMember(swRes.swarmId, {
      name: chair.id,
      role: 'chair',
      tier: 1,
      sessionId: chair.sessionId,
      model: chair.model,
      host: chair.host,
    });

    const secret = generateCommitteeSecret();
    const aliasMap = buildAliasMap(resolved.members.map((m) => m.id), committeeId, secret);
    const now = nowIso();
    const committee = {
      committeeId,
      swarmId: swRes.swarmId,
      secret,
      requireActorToken: args.requireActorToken !== undefined ? Boolean(args.requireActorToken) : undefined,
      phase: 'OPEN',
      phaseHistory: [{ from: null, to: 'OPEN', reason: 'convene', at: now }],
      topic,
      context: String(args.context || '').slice(0, 4000),
      question,
      replanIf: Array.isArray(args.replan_if || args.replanIf)
        ? (args.replan_if || args.replanIf).slice(0, 10).map((x) => String(x).trim()).filter(Boolean)
        : [],
      skills: globalSkills,
      skillMode,
      skillWarnings,
      verifyCommands: Array.isArray(args.verifyCommands || args.verify_commands)
        ? (args.verifyCommands || args.verify_commands).slice(0, 8).map((x) => String(x).trim()).filter(Boolean)
        : [],
      cwd: cwd || null,
      chair,
      deliberationMode,
      acceptanceProfile,
      discussionGateOptions: (args.discussionGate && typeof args.discussionGate === 'object') ? { ...args.discussionGate } : {},
      vetoAuthorized: Boolean(args.vetoAuthorized),
      acceptConditions: args.acceptConditions === undefined ? true : Boolean(args.acceptConditions),
      defaultEngineerSpec: (args.defaultEngineerSpec && typeof args.defaultEngineerSpec === 'object')
        ? { ...args.defaultEngineerSpec }
        : { ...this.defaultEngineerSpec },
      defaultAuditorSpec: (args.defaultAuditorSpec && typeof args.defaultAuditorSpec === 'object')
        ? { ...args.defaultAuditorSpec }
        : { ...this.defaultAuditorSpec },
      defaultSupervision: (args.supervision && typeof args.supervision === 'object')
        ? { ...args.supervision }
        : {},
      members: resolved.members,
      aliasMap,
      memberRuntime: {},
      deliberation: {
        round: 1,
        roundKind: 'anchor',
        reports: {},
        anchorReports: null,
        anchorTally: null,
        finalReports: {},
        roundsHistory: [],
        adoptedConditions: [],
        tally: null,
        chairVote: 'abstain',
        veto: false,
        userDecision: null,
        userNote: null,
      },
      discussion: {
        activeRound: 0,
        maxRounds: maxDiscussionRounds,
        currentEntries: {},
        rounds: [],
        claims: [],
        staleArrivals: [],
        earlyStop: null,
        warnings: [],
        gate: null,
      },
      finalAnalysis: null,
      conditions: [],
      baseline: null,
      dag: null,
      audit: null,
      rollbacks: [],
      acceptance: null,
      chairInbox: [],
      createdAt: now,
      updatedAt: now,
    };

    let dispatchResults;
    if (deliberationMode === 'debate_then_vote') {
      const tr = transitionCommittee(committee, 'DISCUSSING', 'start debate_then_vote round 1 blind proposal');
      if (!tr.ok) return tr;
      committee.discussion.activeRound = 1;
      committee.discussion.gate = { shouldDiscuss: true, reason: 'debate_then_vote_seed', triggers: ['debate_then_vote'], overriddenByChair: false };
      this.state.committees[committeeId] = committee;
      this.state.order.push(committeeId);
      await this._persist();
      dispatchResults = await this._dispatchDiscussionRound(committee, 1);
    } else {
      const tr = transitionCommittee(committee, 'DELIBERATING', `start round 1 blind review (${deliberationMode})`);
      if (!tr.ok) return tr;
      this.state.committees[committeeId] = committee;
      this.state.order.push(committeeId);
      await this._persist();
      dispatchResults = await this._dispatchReviewRound(committee, 'deliberation', 1, { roundKind: 'anchor' });
    }

    await this._persist();
    await this._recordEvent('convene', {
      committeeId,
      swarmId: swRes.swarmId,
      deliberationMode,
      maxDiscussionRounds,
      acceptanceProfile,
      memberCount: committee.members.length,
      chairHost: chair.host,
      chairModel: chair.model,
    }, 'cm:convene:' + committeeId);

    return {
      ok: true,
      committeeId,
      swarmId: swRes.swarmId,
      phase: committee.phase,
      deliberationMode,
      maxDiscussionRounds,
      acceptanceProfile,
      round: deliberationMode === 'debate_then_vote' ? 1 : committee.deliberation.round,
      chair,
      dispatched: dispatchResults,
      ...(skillWarnings.length ? { skillWarnings } : {}),
      expertsAttached: committee.members
        .filter((m) => m.expertId || (Array.isArray(m.resolvedSkills) && m.resolvedSkills.length))
        .map((m) => ({
          memberId: m.id,
          expertId: m.expertId || null,
          expertName: m.expertName || null,
          resolvedSkills: (m.resolvedSkills || []).map((s) => s.name),
        })),
      note: deliberationMode === 'debate_then_vote'
        ? 'debate_then_vote 首轮盲立论已发出，请使用 committee_status 查进度'
        : '异步盲审已发出（Commit-Reveal 密封保护），请使用 committee_status 查进度与计票结果',
    };
  }

  async _readMemberRationale(committee, memberId, round = 1) {
    const content = await this.store.readRunArtifact(committee.committeeId, `anchors/${memberId}-r${round}.md`);
    if (content) return content.slice(0, 3000);
    // 若委员未单独填写 rationale 但提交了 reportBody，则自动摘取前 3000 字作为本人防失忆锚定留档
    const reportFallback = await this.store.readRunArtifact(committee.committeeId, `reports/${memberId}-r${round}.md`);
    return reportFallback ? reportFallback.slice(0, 3000) : '';
  }

  async _dispatchReviewRound(committee, mode, round, {
    roundKind = 'anchor',
    verificationNotes = '',
    auditSummary = null,
  } = {}) {
    const swarm = this._requireSwarm();
    const isAccept = mode === 'acceptance';
    const isFinal = mode === 'final' || roundKind === 'final';
    const phaseForToken = isAccept ? 'ACCEPTANCE' : (isFinal ? 'FINAL_VOTING' : 'DELIBERATING');
    const lastConditions = isAccept
      ? (committee.acceptance?.adoptedConditions || [])
      : (committee.deliberation?.adoptedConditions || []);
    const includeDiscussTool = committee.deliberationMode !== 'blind_only';
    const results = [];

    for (const m of committee.members) {
      const targetHost = m.reviewHost || m.host || 'dsh';
      const targetProvider = m.reviewProvider || m.provider;
      const targetModel = m.reviewModel || m.model;
      const actorToken = this._issueActorToken(committee, {
        actorId: m.id,
        role: 'member',
        phase: phaseForToken,
        round,
      });

      let digestText = '';
      if (isFinal) {
        const selfRationale = await this._readMemberRationale(committee, m.id, 1);
        digestText = buildDiscussionDigestForRecipient({
          committeeId: committee.committeeId,
          round: `final-${round}`,
          recipientId: m.id,
          anchorReports: committee.deliberation.anchorReports || {},
          discussionRounds: committee.discussion?.rounds || [],
          claims: committee.discussion?.claims || [],
          aliasMap: committee.aliasMap || {},
          recipientRationale: selfRationale,
        });
      }

      const resolvedSkillPack = this._resolveSkillSet(
        [...(m.skills || []), ...(committee.skills || [])],
        { cwd: committee.cwd, inlineMode: m.skillMode || committee.skillMode },
      );

      const packet = isAccept
        ? buildAcceptancePacket({
          committee,
          member: m,
          round,
          lastConditions,
          verificationNotes,
          actorToken,
          auditSummary: auditSummary || committee.audit || null,
          skills: committee.skills,
          resolvedSkills: resolvedSkillPack.resolved,
          cwd: committee.cwd,
        })
        : buildDecisionPacket({
          committeeId: committee.committeeId,
          swarmId: committee.swarmId,
          member: m,
          round,
          roundKind: isFinal ? 'final' : 'anchor',
          topic: committee.topic,
          context: committee.context,
          question: committee.question,
          replanIf: committee.replanIf,
          lastConditions,
          actorToken,
          digestText,
          skills: committee.skills,
          resolvedSkills: resolvedSkillPack.resolved,
          cwd: committee.cwd,
        });

      const rt = committee.memberRuntime[m.id] || { reviewSwarmName: null, execSwarmName: null };
      committee.memberRuntime[m.id] = rt;

      // DSH/Soul 若已建过审议会话且仍活着，直接复用同一会话 followup（保前缀缓存！）
      const canReuse = (round > 1 || isFinal) && rt.reviewSwarmName && (targetHost === 'dsh' || targetHost === 'soul');
      if (canReuse) {
        const existing = swarm.getSwarm(committee.swarmId)?.roster.get(rt.reviewSwarmName);
        if (existing && !existing.killed) {
          // 复用会话时必须同步刷新 roster.meta.phase/round，避免看板停留在旧阶段（复用 Bug 修复）
          const w = await swarm.wakeMember(committee.swarmId, rt.reviewSwarmName, {
            extraText: packet,
            metaPatch: { committeeId: committee.committeeId, memberId: m.id, phase: phaseForToken, round },
          });
          results.push({ memberId: m.id, host: targetHost, reused: true, actorToken, ...w });
          continue;
        }
      }

      if (rt.reviewSwarmName && targetHost === 'antigravity') {
        try { await swarm.killMember(committee.swarmId, rt.reviewSwarmName, { reason: `${mode} R${round} refresh`, archive: true, cascade: false }); } catch {}
      }

      const prefix = isAccept ? 'acc' : (isFinal ? 'fin' : 'rev');
      const rosterName = `${prefix}-${m.id}-r${round}`;
      const toolFactory = targetHost === 'dsh'
        ? () => this._buildReviewMemberTools(committee.committeeId, m.id, { includeDiscuss: includeDiscussTool })
        : null;
      const addRes = await swarm.addMember(committee.swarmId, {
        name: rosterName,
        role: isAccept ? 'acceptance-member' : 'review-member',
        tier: 2,
        parent: committee.chair.id,
        host: targetHost,
        provider: targetProvider,
        model: targetModel,
        preset: targetHost === 'dsh' ? (m.preset || null) : null,
        cwd: committee.cwd,
        title: `[委员会${isAccept ? '验收' : (isFinal ? '终投' : '审议')}/${m.id}·R${round}] ${committee.topic}`,
        channel: isAccept ? 'acceptance' : 'deliberation',
        brief: `第 ${round} 轮独立${isAccept ? '验收' : (isFinal ? '终投' : '审议')}任务已发出（密封保护）`,
        prompt: packet,
        tools: toolFactory ? toolFactory() : null,
        toolFactory,
        queueIfFull: true,
        meta: {
          committeeId: committee.committeeId,
          memberId: m.id,
          phase: phaseForToken,
          round,
          ...(m.expertId ? { expertId: m.expertId, expertName: m.expertName || m.role } : {}),
        },
      });

      if (addRes.ok) rt.reviewSwarmName = rosterName;
      results.push({
        memberId: m.id,
        host: targetHost,
        model: targetModel,
        rosterName,
        actorToken,
        ok: addRes.ok,
        queued: Boolean(addRes.queued),
        code: addRes.code,
        message: addRes.message,
      });
    }
    return results;
  }

  async _dispatchDiscussionRound(committee, discussionRound) {
    const swarm = this._requireSwarm();
    const results = [];

    for (const m of committee.members) {
      const targetHost = m.reviewHost || m.host || 'dsh';
      const targetProvider = m.reviewProvider || m.provider;
      const targetModel = m.reviewModel || m.model;
      const actorToken = this._issueActorToken(committee, {
        actorId: m.id,
        role: 'member',
        phase: 'DISCUSSING',
        round: discussionRound,
      });

      const selfRationale = await this._readMemberRationale(committee, m.id, 1);
      const digestText = buildDiscussionDigestForRecipient({
        committeeId: committee.committeeId,
        round: discussionRound,
        recipientId: m.id,
        anchorReports: committee.deliberation.anchorReports || {},
        discussionRounds: committee.discussion.rounds || [],
        claims: committee.discussion.claims || [],
        aliasMap: committee.aliasMap || {},
        recipientRationale: selfRationale,
      });

      const resolvedSkillPack = this._resolveSkillSet(
        [...(m.skills || []), ...(committee.skills || [])],
        { cwd: committee.cwd, inlineMode: m.skillMode || committee.skillMode },
      );

      const packet = buildDiscussionPacket({
        committeeId: committee.committeeId,
        swarmId: committee.swarmId,
        member: m,
        discussionRound,
        maxDiscussionRounds: committee.discussion.maxRounds,
        deliberationMode: committee.deliberationMode,
        actorToken,
        digestText,
        topic: committee.topic,
        context: committee.context,
        question: committee.question,
        cwd: committee.cwd,
        skills: committee.skills,
        resolvedSkills: resolvedSkillPack.resolved,
      });

      const rt = committee.memberRuntime[m.id] || { reviewSwarmName: null, execSwarmName: null };
      committee.memberRuntime[m.id] = rt;

      // DSH/Soul 复用既有审议会话保持前缀缓存
      if (rt.reviewSwarmName && (targetHost === 'dsh' || targetHost === 'soul')) {
        const existing = swarm.getSwarm(committee.swarmId)?.roster.get(rt.reviewSwarmName);
        if (existing && !existing.killed) {
          const w = await swarm.wakeMember(committee.swarmId, rt.reviewSwarmName, {
            extraText: packet,
            metaPatch: { committeeId: committee.committeeId, memberId: m.id, phase: 'DISCUSSING', round: discussionRound },
          });
          results.push({ memberId: m.id, host: targetHost, reused: true, actorToken, ...w });
          continue;
        }
      }

      if (rt.reviewSwarmName && targetHost === 'antigravity') {
        try { await swarm.killMember(committee.swarmId, rt.reviewSwarmName, { reason: `discussion D${discussionRound} refresh`, archive: true, cascade: false }); } catch {}
      }

      const rosterName = `disc-${m.id}-d${discussionRound}`;
      const toolFactory = targetHost === 'dsh'
        ? () => this._buildReviewMemberTools(committee.committeeId, m.id, { includeDiscuss: true })
        : null;
      const addRes = await swarm.addMember(committee.swarmId, {
        name: rosterName,
        role: 'review-member',
        tier: 2,
        parent: committee.chair.id,
        host: targetHost,
        provider: targetProvider,
        model: targetModel,
        preset: targetHost === 'dsh' ? (m.preset || null) : null,
        cwd: committee.cwd,
        title: `[委员会讨论/${m.id}·D${discussionRound}] ${committee.topic}`,
        channel: 'discussion',
        brief: `第 ${discussionRound}/${committee.discussion.maxRounds} 轮匿名有限讨论已发出`,
        prompt: packet,
        tools: toolFactory ? toolFactory() : null,
        toolFactory,
        queueIfFull: true,
        meta: {
          committeeId: committee.committeeId,
          memberId: m.id,
          phase: 'DISCUSSING',
          round: discussionRound,
          ...(m.expertId ? { expertId: m.expertId, expertName: m.expertName || m.role } : {}),
        },
      });

      if (addRes.ok) rt.reviewSwarmName = rosterName;
      results.push({
        memberId: m.id,
        host: targetHost,
        model: targetModel,
        rosterName,
        actorToken,
        ok: addRes.ok,
        queued: Boolean(addRes.queued),
        code: addRes.code,
        message: addRes.message,
      });
    }
    return results;
  }

  // ══════════════════════════════════════════════════════════════
  // 2. 委员提交审议/终投/验收票（Commit-Reveal 封轮前绝不泄露）
  // ══════════════════════════════════════════════════════════════
  async submitReport(args = {}) {
    await this.init();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };

    const perm = checkToolPermission({ toolName: 'committee_report', role: 'member', phase: committee.phase });
    if (!perm.ok) return perm;

    const isAccept = committee.phase === 'ACCEPTANCE';
    const isFinal = committee.phase === 'FINAL_VOTING';

    const memberId = String(args.memberId || args.member_id || '').trim();
    const member = committee.members.find((m) => m.id === memberId);
    if (!member) {
      return { ok: false, code: 'UNKNOWN_MEMBER', message: `非本委员会合法委员: ${memberId}` };
    }

    const bucket = isAccept ? committee.acceptance : committee.deliberation;
    const round = bucket.round;

    const tokRes = this._checkActorToken(committee, args, {
      actorId: memberId,
      role: 'member',
      phase: committee.phase,
      round,
    });
    if (!tokRes.ok) return tokRes;

    const reportStore = isFinal ? (bucket.finalReports || (bucket.finalReports = {})) : bucket.reports;

    if (reportStore[memberId] && !args.overwrite) {
      return {
        ok: true,
        duplicate: true,
        committeeId: committee.committeeId,
        phase: committee.phase,
        round,
        submittedCount: Object.keys(reportStore).length,
        totalMembers: committee.members.length,
        existingVote: reportStore[memberId].vote,
        note: `委员 ${memberId} 在本轮已提交过投票，已幂等保留原票防止覆盖`,
      };
    }

    const vote = normalizeVote(args.vote);
    const conditions = Array.isArray(args.conditions)
      ? args.conditions.slice(0, 12).map((x) => String(x).trim().slice(0, 240)).filter(Boolean)
      : [];
    if (vote === 'limited' && conditions.length === 0) {
      return { ok: false, code: 'CONDITIONS_REQUIRED', message: 'limited（有限同意）票必须填写 conditions 修正清单' };
    }

    const rationale = args.rationale ? String(args.rationale).trim().slice(0, 3000) : '';
    let rationalePath = null;
    if (rationale) {
      try {
        const tag = isAccept ? `acc-r${round}` : (isFinal ? 'final' : `r${round}`);
        rationalePath = await this.store.writeRunArtifact(
          committee.committeeId,
          `anchors/${memberId}-${tag}.md`,
          rationale,
        );
      } catch {}
    }

    const findings = normalizeFindings(args.findings);
    const findingsSummary = summarizeFindings(findings);
    const artifacts = normalizeReportArtifacts(args.artifacts);
    const reportBody = (args.reportBody ?? args.report_body)
      ? String(args.reportBody ?? args.report_body).trim().slice(0, 24000)
      : '';
    let reportBodyPath = null;
    if (reportBody) {
      try {
        const tag = isAccept ? `acc-r${round}` : (isFinal ? 'final' : `r${round}`);
        reportBodyPath = await this.store.writeRunArtifact(
          committee.committeeId,
          `reports/${memberId}-${tag}.md`,
          reportBody,
        );
      } catch {}
    }

    const report = {
      memberId,
      round,
      roundKind: isAccept ? 'acceptance' : (isFinal ? 'final' : 'anchor'),
      expertId: member.expertId || null,
      expertName: member.expertName || null,
      vote,
      opinion: String(args.opinion || '').trim().slice(0, 400),
      confidence: ['high', 'medium', 'low'].includes(String(args.confidence || '').toLowerCase())
        ? String(args.confidence).toLowerCase()
        : 'medium',
      conditions,
      blockers: Array.isArray(args.blockers) ? args.blockers.slice(0, 8).map((x) => String(x).slice(0, 240)) : [],
      replan: Boolean(args.replan),
      findings,
      findingsSummary,
      artifacts,
      reportBodyPath,
      reportBodyChars: reportBody.length,
      reportBodyPreview: reportBody ? reportBody.slice(0, 600) : '',
      changeReason: args.changeReason ? String(args.changeReason).trim().slice(0, 400) : '',
      targetRefs: Array.isArray(args.targetRefs) ? args.targetRefs.slice(0, 12).map((x) => String(x).trim()).filter(Boolean) : [],
      rationalePath,
      at: nowIso(),
    };
    reportStore[memberId] = report;
    if (isFinal) {
      // 兼容旧读取路径：终投结果同时更新 bucket.reports（锚定原票完整保留在 bucket.anchorReports）
      bucket.reports[memberId] = report;
    }
    committee.updatedAt = nowIso();

    // 释放该委员并发槽；重要：Commit-Reveal 封轮前绝不把明文票型/意见写入公共板 board.jsonl！
    try {
      const swarm = this._requireSwarm();
      const rt = committee.memberRuntime[memberId];
      if (rt && rt.reviewSwarmName) {
        const targetHost = member.reviewHost || member.host || 'dsh';
        if (targetHost === 'antigravity') {
          await swarm.killMember(committee.swarmId, rt.reviewSwarmName, { reason: 'one-shot review submitted', archive: true, cascade: false });
        } else {
          await swarm.markMemberWaiting(committee.swarmId, rt.reviewSwarmName);
        }
      }
    } catch {}

    const submittedCount = Object.keys(reportStore).length;
    const allSubmitted = submittedCount >= committee.members.length;

    let tally = null;
    if (allSubmitted) {
      const finMode = isAccept ? 'acceptance' : (isFinal ? 'final' : 'deliberation');
      tally = await this._finalizeRound(committee, finMode);
    }

    await this._persist();
    await this._recordEvent(
      isAccept ? 'acceptance.report' : (isFinal ? 'final.report' : 'deliberation.report'),
      {
        committeeId: committee.committeeId,
        memberId,
        round,
        roundKind: report.roundKind,
        vote,
        submittedCount,
        totalMembers: committee.members.length,
      },
      `cm:rep:${committee.committeeId}:${report.roundKind}:r${round}:${memberId}`,
    );

    return {
      ok: true,
      committeeId: committee.committeeId,
      phase: committee.phase,
      round,
      roundKind: report.roundKind,
      submittedCount,
      totalMembers: committee.members.length,
      allSubmitted,
      sealed: !allSubmitted,
      tally,
    };
  }

  async _finalizeRound(committee, mode, { noShowMembers = [] } = {}) {
    const isAccept = mode === 'acceptance';
    const isFinal = mode === 'final';
    const bucket = isAccept ? committee.acceptance : committee.deliberation;
    const activeReports = isFinal ? (bucket.finalReports || {}) : (bucket.reports || {});
    const list = Object.values(activeReports);

    const tally = computeTally(list, {
      acceptConditions: committee.acceptConditions,
      chairVote: bucket.chairVote || 'abstain',
      vetoAuthorized: committee.vetoAuthorized,
      veto: Boolean(bucket.veto),
      userDecision: bucket.userDecision || '',
    });
    const roundSummary = computeRoundSummary(bucket.round, list, false);
    bucket.tally = tally;
    bucket.roundsHistory.push({
      round: bucket.round,
      roundKind: isAccept ? 'acceptance' : (isFinal ? 'final' : 'anchor'),
      summary: roundSummary,
      reports: { ...activeReports },
      noShowMembers: [...noShowMembers],
      at: nowIso(),
    });

    const newConditions = [];
    for (const r of list) {
      if (Array.isArray(r.conditions)) {
        for (const c of r.conditions) {
          if (c && !newConditions.includes(c)) newConditions.push(c);
        }
      }
    }
    bucket.adoptedConditions = [...new Set([...(bucket.adoptedConditions || []), ...newConditions])];
    if (!isAccept) committee.conditions = [...bucket.adoptedConditions];

    // Commit-Reveal：仅在封轮之后才向公共板公示本轮密封票汇总
    try {
      const swarm = this._requireSwarm();
      const aliasMap = committee.aliasMap || {};
      const lines = [
        `[${isAccept ? '验收' : (isFinal ? '终投' : '盲审')} R${bucket.round} 封轮公示] outcome=${tally.outcome} (赞成 ${tally.approve} / 有限 ${tally.limited} / 反对 ${tally.reject} / 弃权 ${tally.abstain})`,
        ...list.map((r) => `- ${isAccept ? r.memberId : (aliasMap[r.memberId] || '匿名委员')} [${r.vote}]: ${r.opinion}`),
        ...(noShowMembers.length ? [`- 缺席 (no_show): ${noShowMembers.length} 位`] : []),
      ];
      await swarm.post(committee.swarmId, {
        agent: 'committee-sm',
        channel: isAccept ? 'acceptance' : 'deliberation',
        kind: 'report',
        text: lines.join('\n'),
        autoWake: false,
      });
    } catch {}

    const next = recommendNext(tally.outcome, {
      awaitingUser: tally.awaiting_user,
      replanRequested: roundSummary.replanRequested,
    });

    if (isAccept) {
      if (tally.outcome === 'passed') {
        transitionCommittee(committee, 'DONE', `final acceptance passed (R${bucket.round})`);
      } else {
        transitionCommittee(committee, 'ESCALATED', `final acceptance outcome=${tally.outcome}`);
      }
      this._notifyChair(committee, {
        kind: 'ACCEPTANCE_READY',
        summary: `最终集体验收收口：outcome=${tally.outcome} (赞成 ${tally.approve} / 有限 ${tally.limited} / 反对 ${tally.reject})`,
        detail: { tally, conditions: bucket.adoptedConditions, noShowMembers },
      });
      return { tally, recommendNext: next };
    }

    if (isFinal) {
      const analysis = computeFinalVoteAnalysis({
        anchorReports: bucket.anchorReports || {},
        finalReports: activeReports,
        anchorTally: bucket.anchorTally || null,
        finalTally: tally,
        discussionRounds: committee.discussion?.rounds || [],
        aliasMap: committee.aliasMap || {},
      });
      committee.finalAnalysis = analysis;
      transitionCommittee(committee, 'TALLYING', `final vote tally complete (R${bucket.round})`);
      transitionCommittee(committee, 'AWAITING_USER', `final outcome=${tally.outcome}, next=${next}`);

      const sycFlag = analysis.hasSycophancyRisk
        ? ` | ⚠️ 风险提示: ${analysis.sycophancyWarnings.length} 条疑似从众警告, ${analysis.vanishedAnchorMinority.length} 条锚定少数派消失`
        : '';
      this._notifyChair(committee, {
        kind: 'TALLY_READY',
        summary: `终投已收口：outcome=${tally.outcome} (赞成 ${tally.approve} / 有限 ${tally.limited} / 反对 ${tally.reject} / 弃权 ${tally.abstain})${sycFlag}，建议下一步: ${next}`,
        detail: {
          anchorTally: bucket.anchorTally,
          finalTally: tally,
          finalAnalysis: analysis,
          conditions: bucket.adoptedConditions,
          recommendNext: next,
        },
      });
      return { tally, recommendNext: next, finalAnalysis: analysis };
    }

    // 锚定盲审封轮（DELIBERATING）
    bucket.anchorReports = { ...activeReports };
    bucket.anchorTally = tally;
    transitionCommittee(committee, 'TALLYING', `anchor round ${bucket.round} tally complete`);

    const gate = evaluateDivergenceGate({
      deliberationMode: committee.deliberationMode,
      anchorReports: bucket.anchorReports,
      tally,
      ...(committee.discussionGateOptions || {}),
    });
    committee.discussion.gate = gate;

    if (gate.shouldDiscuss && (committee.discussion?.maxRounds || 0) > 0) {
      committee.discussion.claims = initClaimRegistry(bucket.anchorReports, committee.aliasMap || {});
      committee.discussion.activeRound = 1;
      committee.discussion.currentEntries = {};
      transitionCommittee(committee, 'DISCUSSING', `divergence gate opened (${gate.triggers.join(',') || gate.reason})`);
      const dispatched = await this._dispatchDiscussionRound(committee, 1);
      await this._recordEvent('discussion.started', {
        committeeId: committee.committeeId,
        round: 1,
        gate,
        claimCount: committee.discussion.claims.length,
      }, `cm:disc-start:${committee.committeeId}:d1`);
      return { tally, recommendNext: 'discuss', gate, discussionDispatched: dispatched };
    }

    transitionCommittee(committee, 'AWAITING_USER', `outcome=${tally.outcome}, next=${next}, gate=${gate.reason}`);
    this._notifyChair(committee, {
      kind: 'TALLY_READY',
      summary: `第 ${bucket.round} 轮盲审已收口${gate.reason === 'consensus_short_circuit' ? '（共识短路跳过讨论）' : ''}：outcome=${tally.outcome} (赞成 ${tally.approve} / 有限 ${tally.limited} / 反对 ${tally.reject} / 弃权 ${tally.abstain})，建议下一步: ${next}`,
      detail: { tally, gate, conditions: bucket.adoptedConditions, recommendNext: next },
    });
    return { tally, recommendNext: next, gate };
  }

  // ══════════════════════════════════════════════════════════════
  // 2.5 委员有限讨论提交（DISCUSSING）与超时封轮（committee_seal_round）
  // ══════════════════════════════════════════════════════════════
  async submitDiscussion(args = {}) {
    await this.init();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };

    const perm = checkToolPermission({ toolName: 'committee_discuss', role: 'member', phase: committee.phase });
    if (!perm.ok) return perm;

    const memberId = String(args.memberId || args.member_id || '').trim();
    const member = committee.members.find((m) => m.id === memberId);
    if (!member) {
      return { ok: false, code: 'UNKNOWN_MEMBER', message: `非本委员会合法委员: ${memberId}` };
    }

    const activeRound = committee.discussion.activeRound || 1;
    const claimedRound = args.discussionRound !== undefined ? Number(args.discussionRound) : activeRound;
    if (Number.isFinite(claimedRound) && claimedRound < activeRound) {
      // 过时轮次迟到发言归档，绝不污染当前轮
      committee.discussion.staleArrivals.push({
        memberId,
        claimedRound,
        activeRound,
        stance: args.stance || null,
        delta: String(args.delta || '').slice(0, 200),
        at: nowIso(),
      });
      await this._persist();
      return {
        ok: false,
        code: 'STALE_DISCUSSION_ROUND',
        archived: true,
        activeRound,
        message: `第 ${claimedRound} 轮讨论已封轮（当前第 ${activeRound} 轮），迟到发言已归档丢弃`,
      };
    }

    const tokRes = this._checkActorToken(committee, args, {
      actorId: memberId,
      role: 'member',
      phase: 'DISCUSSING',
      round: activeRound,
    });
    if (!tokRes.ok) return tokRes;

    // 幂等防重复提交
    if (committee.discussion.currentEntries[memberId] && !args.overwrite) {
      return {
        ok: true,
        duplicate: true,
        committeeId: committee.committeeId,
        phase: committee.phase,
        discussionRound: activeRound,
        submittedCount: Object.keys(committee.discussion.currentEntries).length,
        totalMembers: committee.members.length,
        note: `委员 ${memberId} 在第 ${activeRound} 轮讨论已提交，幂等保留原发言`,
      };
    }

    const validated = validateDiscussionSubmission({
      deliberationMode: committee.deliberationMode,
      discussionRound: activeRound,
      payload: args,
      claims: committee.discussion.claims || [],
    });
    if (!validated.ok) return validated;

    const entry = {
      memberId,
      alias: committee.aliasMap?.[memberId] || '匿名委员',
      round: activeRound,
      ...validated.normalized,
      noShow: false,
      boardSeq: null,
      at: nowIso(),
    };
    committee.discussion.currentEntries[memberId] = entry;
    committee.updatedAt = nowIso();

    // 释放该委员并发槽；Commit-Reveal：封轮前绝不公开本轮发言到公共板！
    try {
      const swarm = this._requireSwarm();
      const rt = committee.memberRuntime[memberId];
      if (rt && rt.reviewSwarmName) {
        const targetHost = member.reviewHost || member.host || 'dsh';
        if (targetHost === 'antigravity') {
          await swarm.killMember(committee.swarmId, rt.reviewSwarmName, { reason: `one-shot discussion D${activeRound} submitted`, archive: true, cascade: false });
        } else {
          await swarm.markMemberWaiting(committee.swarmId, rt.reviewSwarmName);
        }
      }
    } catch {}

    const submittedCount = Object.keys(committee.discussion.currentEntries).length;
    const allSubmitted = submittedCount >= committee.members.length;
    let roundOutcome = null;
    if (allSubmitted) {
      roundOutcome = await this._finalizeDiscussionRound(committee);
    }

    await this._persist();
    await this._recordEvent('discussion.entry', {
      committeeId: committee.committeeId,
      memberId,
      round: activeRound,
      stance: entry.stance,
      submittedCount,
      totalMembers: committee.members.length,
    }, `cm:disc:${committee.committeeId}:d${activeRound}:${memberId}`);

    return {
      ok: true,
      committeeId: committee.committeeId,
      phase: committee.phase,
      discussionRound: activeRound,
      submittedCount,
      totalMembers: committee.members.length,
      allSubmitted,
      sealed: !allSubmitted,
      roundOutcome,
    };
  }

  async _finalizeDiscussionRound(committee, { noShowMembers = [] } = {}) {
    const disc = committee.discussion;
    const roundNum = disc.activeRound || 1;
    const entries = Object.values(disc.currentEntries || {});
    for (const missingId of noShowMembers) {
      if (!disc.currentEntries[missingId]) {
        entries.push({
          memberId: missingId,
          alias: committee.aliasMap?.[missingId] || '匿名委员',
          round: roundNum,
          stance: null,
          targetRefs: [],
          delta: '',
          noShow: true,
          boardSeq: null,
          at: nowIso(),
        });
      }
    }

    // 收集历史发言用于换气自相似告警与有向新词率
    const allPriorTextsByMember = {};
    for (const [mid, rep] of Object.entries(committee.deliberation.anchorReports || {})) {
      allPriorTextsByMember[mid] = [rep.opinion || ''].filter(Boolean);
    }
    for (const past of disc.rounds) {
      for (const e of (past.entries || [])) {
        if (!e || e.noShow) continue;
        if (!allPriorTextsByMember[e.memberId]) allPriorTextsByMember[e.memberId] = [];
        allPriorTextsByMember[e.memberId].push(e.delta);
      }
    }

    const claimDiff = applyDiscussionRoundToClaims(disc.claims, entries, committee.aliasMap || {}, roundNum);

    // 封轮公示：匿名写入公共板并记录每条的 boardSeq，供下一轮和终投引用 #seq
    try {
      const swarm = this._requireSwarm();
      for (const e of entries) {
        if (e.noShow) continue;
        const postRes = await swarm.post(committee.swarmId, {
          agent: 'committee-sm',
          channel: 'discussion',
          kind: 'report',
          text: `[D${roundNum} 封轮匿名卡 · ${e.alias}] stance=${e.stance} refs=${(e.targetRefs || []).join(',') || '无'}\n${e.delta}`,
          autoWake: false,
        });
        if (postRes && postRes.ok && postRes.entry) {
          e.boardSeq = postRes.entry.seq;
        }
      }
    } catch {}

    const prevRoundEntries = disc.rounds.length ? disc.rounds[disc.rounds.length - 1].entries : [];
    const earlyStop = evaluateDiscussionEarlyStop({
      discussionRound: roundNum,
      maxDiscussionRounds: disc.maxRounds,
      roundEntries: entries,
      prevRoundEntries,
      allPriorTextsByMember,
      claims: disc.claims,
      claimDiff,
      activeMemberIds: committee.members.map((m) => m.id),
    });

    disc.rounds.push({
      round: roundNum,
      entries,
      noShowMembers: [...noShowMembers],
      claimDiff,
      earlyStop,
      sealedAt: nowIso(),
    });
    disc.currentEntries = {};
    disc.earlyStop = earlyStop;
    if (Array.isArray(earlyStop.warnings) && earlyStop.warnings.length) {
      disc.warnings.push(...earlyStop.warnings.map((w) => ({ round: roundNum, message: w, at: nowIso() })));
    }

    if (earlyStop.shouldStop) {
      transitionCommittee(committee, 'FINAL_VOTING', `discussion sealed (${earlyStop.reason})`);
      committee.deliberation.roundKind = 'final';
      committee.deliberation.finalReports = {};
      const dispatched = await this._dispatchReviewRound(committee, 'final', committee.deliberation.round, { roundKind: 'final' });
      await this._recordEvent('discussion.ended', {
        committeeId: committee.committeeId,
        roundsCompleted: roundNum,
        reason: earlyStop.reason,
      }, `cm:disc-end:${committee.committeeId}:d${roundNum}`);
      return {
        sealedRound: roundNum,
        action: 'enter_final_voting',
        earlyStop,
        claimDiff,
        finalDispatched: dispatched,
      };
    }

    // 继续下一轮讨论
    const nextRound = roundNum + 1;
    disc.activeRound = nextRound;
    transitionCommittee(committee, 'DISCUSSING', `advance to discussion round ${nextRound}`);
    const dispatched = await this._dispatchDiscussionRound(committee, nextRound);
    return {
      sealedRound: roundNum,
      action: 'next_discussion_round',
      nextRound,
      earlyStop,
      claimDiff,
      discussionDispatched: dispatched,
    };
  }

  /**
   * 书记或超时看门狗强行封轮：缺席委员严格记为 no_show（绝不计为 concur/concede）。
   */
  async sealRound(args = {}) {
    await this.init();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };

    const perm = checkToolPermission({ toolName: 'committee_seal_round', role: 'chair', phase: committee.phase });
    if (!perm.ok) return perm;

    const reason = String(args.reason || 'timeout_or_chair_seal').slice(0, 200);
    const allIds = committee.members.map((m) => m.id);

    if (committee.phase === 'DISCUSSING') {
      const submittedIds = Object.keys(committee.discussion.currentEntries || {});
      const noShowMembers = allIds.filter((id) => !submittedIds.includes(id));
      const outcome = await this._finalizeDiscussionRound(committee, { noShowMembers });
      await this._persist();
      return {
        ok: true,
        committeeId: committee.committeeId,
        phase: committee.phase,
        reason,
        noShowMembers,
        outcome,
      };
    }

    const isAccept = committee.phase === 'ACCEPTANCE';
    const isFinal = committee.phase === 'FINAL_VOTING';
    const bucket = isAccept ? committee.acceptance : committee.deliberation;
    const reportStore = isFinal ? (bucket.finalReports || {}) : (bucket.reports || {});
    const submittedIds = Object.keys(reportStore);
    const noShowMembers = allIds.filter((id) => !submittedIds.includes(id));

    // 法定人数检查：投票轮有效票 < 1 时不可硬收口，必须转 ESCALATED
    if (submittedIds.length < 1) {
      transitionCommittee(committee, 'ESCALATED', `quorum shortfall on sealRound (${reason})`);
      this._notifyChair(committee, {
        kind: 'ESCALATION',
        summary: `封轮失败：${committee.phase} 阶段无任何有效投票（全员 no_show），已升级待人工裁决`,
        detail: { noShowMembers, reason },
      });
      await this._persist();
      return {
        ok: false,
        code: 'QUORUM_SHORTFALL',
        committeeId: committee.committeeId,
        phase: committee.phase,
        noShowMembers,
        message: '无有效投票，不满足法定人数，委员会已转入 ESCALATED',
      };
    }

    const mode = isAccept ? 'acceptance' : (isFinal ? 'final' : 'deliberation');
    const result = await this._finalizeRound(committee, mode, { noShowMembers });
    await this._persist();
    return {
      ok: true,
      committeeId: committee.committeeId,
      phase: committee.phase,
      reason,
      noShowMembers,
      result,
    };
  }

  // ══════════════════════════════════════════════════════════════
  // 3. 书记平票裁决 / 开启下一轮复核 / 显式开讨论 / 录入用户终审决策
  // ══════════════════════════════════════════════════════════════
  async chairVote(args = {}) {
    await this.init();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };

    const action = String(args.action || 'tie_break').trim();
    if (action === 'next_round') {
      if (!['AWAITING_USER', 'ESCALATED', 'DECIDED'].includes(committee.phase)) {
        return { ok: false, code: 'WRONG_PHASE', message: `当前阶段 (${committee.phase}) 不能开启下一轮复核` };
      }
      const extraConds = Array.isArray(args.adoptedConditions)
        ? args.adoptedConditions.map((x) => String(x).trim()).filter(Boolean)
        : [];
      const bucket = committee.deliberation;
      bucket.adoptedConditions = [...new Set([...(bucket.adoptedConditions || []), ...extraConds])];
      committee.conditions = [...bucket.adoptedConditions];
      bucket.round += 1;
      bucket.roundKind = 'anchor';
      bucket.reports = {};
      bucket.finalReports = {};
      bucket.tally = null;
      bucket.chairVote = 'abstain';

      const tr = transitionCommittee(committee, 'DELIBERATING', `chair initiated round ${bucket.round}`);
      if (!tr.ok) return tr;
      const dispatched = await this._dispatchReviewRound(committee, 'deliberation', bucket.round, { roundKind: 'anchor' });
      await this._persist();
      return { ok: true, committeeId: committee.committeeId, phase: committee.phase, round: bucket.round, dispatched };
    }

    if (action === 'start_discussion') {
      if (!['AWAITING_USER', 'ESCALATED'].includes(committee.phase)) {
        return { ok: false, code: 'WRONG_PHASE', message: `当前阶段 (${committee.phase}) 不能由书记显式开启有限讨论` };
      }
      const chairReason = String(args.chairReason || args.reason || '').trim();
      if (!chairReason) {
        return { ok: false, code: 'CHAIR_REASON_REQUIRED', message: '书记显式覆盖开启讨论必须填写 chairReason 以便留痕' };
      }
      const maxRounds = resolveDefaultMaxDiscussionRounds({
        mode: 'blind_then_debate',
        members: committee.members,
        requested: args.maxDiscussionRounds || committee.discussion.maxRounds || 1,
      });
      committee.discussion.maxRounds = Math.max(1, maxRounds);
      committee.discussion.activeRound = 1;
      committee.discussion.currentEntries = {};
      committee.discussion.claims = initClaimRegistry(
        committee.deliberation.anchorReports || committee.deliberation.reports || {},
        committee.aliasMap || {},
      );
      committee.discussion.gate = {
        shouldDiscuss: true,
        reason: 'chair_explicit_open',
        chairReason,
        triggers: ['chair_explicit_open'],
        overriddenByChair: true,
      };
      const tr = transitionCommittee(committee, 'DISCUSSING', `chair override start discussion: ${chairReason}`);
      if (!tr.ok) return tr;
      const dispatched = await this._dispatchDiscussionRound(committee, 1);
      await this._persist();
      return { ok: true, committeeId: committee.committeeId, phase: committee.phase, discussionRound: 1, gate: committee.discussion.gate, dispatched };
    }

    const bucket = committee.phase === 'ACCEPTANCE' ? committee.acceptance : committee.deliberation;
    if (args.chairVote) bucket.chairVote = String(args.chairVote);
    if (args.veto !== undefined) bucket.veto = Boolean(args.veto);
    if (args.acceptConditions !== undefined) committee.acceptConditions = Boolean(args.acceptConditions);

    const list = Object.values(bucket.reports || {});
    const tally = computeTally(list, {
      acceptConditions: committee.acceptConditions,
      chairVote: bucket.chairVote,
      vetoAuthorized: committee.vetoAuthorized,
      veto: Boolean(bucket.veto),
      userDecision: bucket.userDecision || '',
    });
    bucket.tally = tally;
    if (committee.phase === 'DELIBERATING' || committee.phase === 'FINAL_VOTING') {
      transitionCommittee(committee, 'TALLYING', 'chair forced tally');
      transitionCommittee(committee, 'AWAITING_USER', `forced outcome=${tally.outcome}`);
    }
    await this._persist();
    return { ok: true, committeeId: committee.committeeId, phase: committee.phase, tally };
  }

  async userDecide(args = {}) {
    await this.init();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };

    const decision = String(args.decision || '').trim().toLowerCase();
    if (!['approve', 'reject', 'defer'].includes(decision)) {
      return { ok: false, code: 'BAD_DECISION', message: 'decision 必须是 approve | reject | defer' };
    }
    if (!['AWAITING_USER', 'ESCALATED', 'DONE', 'DISCUSSING'].includes(committee.phase)) {
      return { ok: false, code: 'WRONG_PHASE', message: `当前阶段 (${committee.phase}) 不等待用户终审` };
    }

    const note = args.note ? String(args.note).trim().slice(0, 600) : '';
    committee.deliberation.userDecision = decision;
    committee.deliberation.userNote = note || null;

    if (committee.deliberation.tally) {
      committee.deliberation.tally = computeTally(Object.values(committee.deliberation.reports || {}), {
        acceptConditions: committee.acceptConditions,
        chairVote: committee.deliberation.chairVote,
        vetoAuthorized: committee.vetoAuthorized,
        veto: Boolean(committee.deliberation.veto),
        userDecision: decision,
      });
    }

    if (committee.phase === 'DONE') {
      if (decision === 'approve') {
        await this.dissolve({ committeeId: committee.committeeId, reason: 'user approved final delivery' });
      }
      return { ok: true, committeeId: committee.committeeId, phase: committee.phase, decision };
    }

    if (decision === 'approve') {
      const target = committee.phase === 'ESCALATED'
        ? (committee.dag ? 'EXECUTING' : 'DELIBERATING')
        : 'DECIDED';
      const tr = transitionCommittee(committee, target, 'user approved' + (note ? ': ' + note : ''));
      if (!tr.ok) return tr;
      if (target === 'EXECUTING' && committee.dag) {
        for (const n of committee.dag.nodes) {
          if (n.status === 'escalated') {
            n.status = 'ready';
            n.escalationReason = null;
          }
        }
        refreshDagReadiness(committee.dag);
      }
    } else if (decision === 'reject') {
      const tr = transitionCommittee(committee, 'CLOSED', 'user rejected' + (note ? ': ' + note : ''));
      if (!tr.ok) return tr;
      await this._cleanupSwarmMembers(committee, 'user rejected', false);
    }

    await this._persist();
    await this._recordEvent('user.decide', { committeeId: committee.committeeId, decision }, `cm:ud:${committee.committeeId}:${decision}:${Date.now()}`);
    return { ok: true, committeeId: committee.committeeId, phase: committee.phase, decision, tally: committee.deliberation.tally };
  }

  // ══════════════════════════════════════════════════════════════
  // 4. 任务 DAG 编排与三级并发启动（含 baseline.json 自动钉基线）
  // ══════════════════════════════════════════════════════════════
  async planDag(args = {}) {
    await this.init();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };

    const perm = checkToolPermission({ toolName: 'committee_plan_dag', role: 'chair', phase: committee.phase });
    if (!perm.ok) return perm;

    const validMemberIds = [...new Set([...committee.members.map((m) => m.id), committee.chair.id])];
    const built = validateAndBuildDag({
      dagId: args.dagId || null,
      committeeId: committee.committeeId,
      nodes: args.nodes,
      validMemberIds,
    });
    if (!built.ok) return built;

    if (args.cwd && String(args.cwd).trim()) {
      committee.cwd = String(args.cwd).trim();
    }
    if (Array.isArray(args.verifyCommands)) {
      committee.verifyCommands = args.verifyCommands.slice(0, 8).map((x) => String(x).trim()).filter(Boolean);
    }
    committee.dag = built.dag;
    if (committee.phase !== 'DAG_READY') {
      const tr = transitionCommittee(committee, 'DAG_READY', `dag planned (${built.dag.nodes.length} nodes)`);
      if (!tr.ok) return tr;
    }

    await this._persist();
    await this._recordEvent('dag.planned', {
      committeeId: committee.committeeId,
      dagId: built.dag.dagId,
      nodeCount: built.dag.nodes.length,
      warnings: built.dag.writeScopeWarnings.length,
    }, `dag:plan:${committee.committeeId}:${built.dag.dagId}`);

    return {
      ok: true,
      committeeId: committee.committeeId,
      phase: committee.phase,
      dag: summarizeDag(built.dag),
      topoOrder: built.dag.topoOrder,
      nodes: built.dag.nodes.map((n) => ({
        id: n.id,
        title: n.title,
        ownerMember: n.ownerMember,
        dependsOn: n.dependsOn,
        writeScope: n.writeScope,
        skills: n.skills || [],
        status: n.status,
      })),
    };
  }

  async startDag(args = {}) {
    await this.init();
    const swarm = this._requireSwarm();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };
    if (!committee.dag) return { ok: false, code: 'NO_DAG', message: '尚未规划任务 DAG，请先调用 committee_plan_dag' };

    if (committee.phase === 'DAG_READY' || committee.phase === 'ESCALATED') {
      const tr = transitionCommittee(committee, 'EXECUTING', 'start 3-tier DAG execution');
      if (!tr.ok) return tr;
    } else if (committee.phase !== 'EXECUTING') {
      return { ok: false, code: 'WRONG_PHASE', message: `当前阶段 (${committee.phase}) 无法启动 DAG 执行` };
    }

    // 采集并钉住执行前基线（baseCommit / 初始脏文件 / 测试断言基线），存入插件私有目录
    if (!committee.baseline || args.refreshBaseline) {
      try {
        const base = await captureBaseline(committee.cwd);
        committee.baseline = base;
        await this.store.writeRunArtifact(committee.committeeId, 'baseline.json', base);
      } catch (e) {
        this.log('captureBaseline warning: ' + String((e && e.message) || e), 'warn');
      }
    }

    refreshDagReadiness(committee.dag);

    const ownersInDag = [...new Set(committee.dag.nodes.map((n) => n.ownerMember))];
    const activatedMembers = [];

    for (const memberId of ownersInDag) {
      if (memberId === committee.chair.id) {
        activatedMembers.push({ memberId, rosterName: committee.chair.id, host: committee.chair.host, ok: true, selfOwnedByChair: true });
        continue;
      }
      const m = committee.members.find((x) => x.id === memberId);
      if (!m) continue;
      const ownedNodes = committee.dag.nodes.filter((n) => n.ownerMember === memberId);
      const branchSkills = this._resolveSkillSet(m.skills || [], { cwd: committee.cwd, inlineMode: m.skillMode || committee.skillMode });
      const packet = buildMemberBranchPacket({
        committee,
        member: m,
        nodes: ownedNodes,
        userLabel: this.userLabel,
        resolvedSkills: branchSkills.resolved,
      });
      const rt = committee.memberRuntime[memberId] || { reviewSwarmName: null, execSwarmName: null };
      committee.memberRuntime[memberId] = rt;

      const execHost = m.execHost || (m.host === 'antigravity' ? 'dsh' : m.host) || 'dsh';
      const execProvider = m.execProvider || m.provider || committee.defaultEngineerSpec?.provider;
      const execModel = m.execModel || m.model || committee.defaultEngineerSpec?.model;

      const rosterName = `exec-${memberId}`;
      const existing = swarm.getSwarm(committee.swarmId)?.roster.get(rosterName);
      if (existing && !existing.killed) {
        const w = await swarm.wakeMember(committee.swarmId, rosterName, {
          extraText: packet,
          metaPatch: { committeeId: committee.committeeId, memberId, tier: 2, phase: committee.phase },
        });
        activatedMembers.push({ memberId, rosterName, host: execHost, reused: true, ...w });
        continue;
      }

      const toolFactory = execHost === 'dsh'
        ? () => this._buildExecMemberTools(committee.committeeId, memberId)
        : null;
      const addRes = await swarm.addMember(committee.swarmId, {
        name: rosterName,
        role: 'exec-member',
        tier: 2,
        parent: committee.chair.id,
        host: execHost,
        provider: execProvider,
        model: execModel,
        preset: execHost === 'dsh' ? (m.preset || 'standard') : null,
        cwd: committee.cwd,
        title: `[委员会督办/${memberId}] ${committee.topic}`,
        channel: `branch:${memberId}`,
        brief: `认领 ${ownedNodes.length} 个 DAG 节点并督办执行工程师`,
        prompt: packet,
        tools: toolFactory ? toolFactory() : null,
        toolFactory,
        queueIfFull: true,
        meta: { committeeId: committee.committeeId, memberId, tier: 2 },
      });
      if (addRes.ok) rt.execSwarmName = rosterName;
      activatedMembers.push({
        memberId,
        rosterName,
        host: execHost,
        ok: addRes.ok,
        queued: Boolean(addRes.queued),
        code: addRes.code,
        message: addRes.message,
      });
    }

    await this._persist();
    await this._recordEvent('dag.started', {
      committeeId: committee.committeeId,
      dagId: committee.dag.dagId,
      baseCommit: committee.baseline?.baseCommit || null,
      activatedOwners: ownersInDag,
    }, `dag:start:${committee.committeeId}:${committee.dag.dagId}`);

    return {
      ok: true,
      committeeId: committee.committeeId,
      phase: committee.phase,
      baseCommit: committee.baseline?.baseCommit || null,
      dag: summarizeDag(committee.dag),
      activatedMembers,
    };
  }

  // ══════════════════════════════════════════════════════════════
  // 5. 二级委员派发三级执行工程师（写域锁 + 上游产物注入 + 私有 DISPATCH.md）
  // ══════════════════════════════════════════════════════════════
  async dispatchNode(args = {}) {
    await this.init();
    const swarm = this._requireSwarm();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };
    if (committee.phase !== 'EXECUTING') {
      return { ok: false, code: 'WRONG_PHASE', message: `当前阶段 (${committee.phase}) 禁止派发节点` };
    }
    if (!committee.dag) return { ok: false, code: 'NO_DAG', message: '委员会没有任务 DAG' };

    const node = getDagNode(committee.dag, args.nodeId);
    if (!node) return { ok: false, code: 'NODE_NOT_FOUND', message: '找不到 DAG 节点: ' + args.nodeId };

    const callerMemberId = args.memberId ? String(args.memberId).trim() : null;
    if (callerMemberId && callerMemberId !== committee.chair.id && callerMemberId !== node.ownerMember) {
      return {
        ok: false,
        code: 'FORBIDDEN_SCOPE',
        message: `越权操作：节点 ${node.id} 归属委员 ${node.ownerMember}，非 ${callerMemberId}`,
      };
    }

    refreshDagReadiness(committee.dag);
    if (node.status !== 'ready') {
      return {
        ok: false,
        code: 'NODE_NOT_READY',
        message: `节点 ${node.id} 当前状态为 ${node.status}，需处于 ready 才能派发`,
        status: node.status,
      };
    }

    const lockRes = acquireWriteLock(committee.dag, node);
    if (!lockRes.ok) {
      await this._persist();
      return lockRes;
    }

    node.attempts += 1;
    const engSpec = {
      ...(committee.defaultEngineerSpec || {}),
      ...(node.engineerSpec || {}),
      ...(args.host ? { host: args.host } : {}),
      ...(args.provider ? { provider: args.provider } : {}),
      ...(args.model ? { model: args.model } : {}),
      ...(args.preset ? { preset: args.preset } : {}),
    };
    const engHost = engSpec.host || 'dsh';
    const engineerName = `eng-${node.id}-a${node.attempts}`;
    const parentRosterName = committee.memberRuntime[node.ownerMember]?.execSwarmName || committee.chair.id;
    const resolvedCwd = (args.cwd ? String(args.cwd).trim() : null) || node.cwd || committee.cwd || null;
    const ownerObj = committee.members.find((m) => m.id === node.ownerMember);
    const mergedSkills = normalizeSkills([...(committee.skills || []), ...(ownerObj?.skills || []), ...(node.skills || [])]);

    // 自动收集前置已验收 dependsOn 节点的产物与 handoff 结论，精准喂给下游工程师
    const upstreamSummaries = (node.dependsOn || [])
      .map((depId) => getDagNode(committee.dag, depId))
      .filter(Boolean)
      .map((dep) => ({
        nodeId: dep.id,
        title: dep.title,
        artifacts: dep.artifacts || [],
        conclusion: dep.report?.handoff?.conclusion || '',
        summary: dep.report?.summary || '',
      }));

    // 程序生成只读 DISPATCH.md 落在插件私有目录 runs/<cmId>/agents/<eng>/DISPATCH.md（绝不污染业务 cwd）
    let dispatchPath = null;
    try {
      const dispatchMd = renderDispatchMarkdown({
        committeeId: committee.committeeId,
        swarmId: committee.swarmId,
        node,
        engineerName,
        cwd: resolvedCwd,
        upstreamSummaries,
        skills: mergedSkills,
        reworkNotes: args.extraInstructions || node.reviewNotes || '',
      });
      dispatchPath = await this.store.writeRunArtifact(
        committee.committeeId,
        `agents/${engineerName}/DISPATCH.md`,
        dispatchMd,
      );
    } catch {}

    const engSkillPack = this._resolveSkillSet(mergedSkills, { cwd: resolvedCwd, inlineMode: committee.skillMode });
    const packet = buildEngineerNodePacket({
      committee,
      node,
      engineerName,
      reworkNotes: args.extraInstructions || node.reviewNotes || '',
      dispatchPath,
      upstreamSummaries,
      skills: mergedSkills,
      resolvedSkills: engSkillPack.resolved,
      cwd: resolvedCwd,
    });

    const supervisionConfig = {
      ...(committee.defaultSupervision || {}),
      ...(node.supervision || {}),
      ...(args.supervision && typeof args.supervision === 'object' ? args.supervision : {}),
    };
    const supervisionEnabled = supervisionConfig.enabled !== false;

    const toolFactory = engHost === 'dsh'
      ? () => this._buildEngineerTools(committee.committeeId, node.id, engineerName)
      : null;
    const addRes = await swarm.addMember(committee.swarmId, {
      name: engineerName,
      role: 'engineer',
      tier: 3,
      parent: parentRosterName,
      host: engHost,
      provider: engSpec.provider || null,
      model: engSpec.model || null,
      preset: engHost === 'dsh' ? (engSpec.preset || 'standard') : null,
      cwd: resolvedCwd,
      title: `[工程师/${node.id}] ${node.title}`,
      channel: `dag:${node.id}`,
      brief: `执行节点 ${node.id}: ${node.title}`,
      prompt: packet,
      tools: toolFactory ? toolFactory() : null,
      toolFactory,
      queueIfFull: Boolean(args.queueIfFull),
      meta: {
        committeeId: committee.committeeId,
        nodeId: node.id,
        ownerMember: node.ownerMember,
        supervision: {
          enabled: supervisionEnabled,
          nodeId: node.id,
          ownerMember: node.ownerMember,
          reportTool: 'dag_task_report',
          config: supervisionConfig,
        },
      },
    });

    if (!addRes.ok) {
      releaseWriteLock(committee.dag, node.id);
      node.status = 'ready';
      await this._persist();
      return addRes;
    }

    node.status = 'running';
    node.assignedEngineer = engineerName;
    node.engineerSessionId = addRes.member?.sessionId || null;
    node.dispatchPath = dispatchPath;
    node.updatedAt = nowIso();
    await this._persist();

    await this._recordEvent('dag.node.dispatched', {
      committeeId: committee.committeeId,
      nodeId: node.id,
      engineerName,
      host: engHost,
      writeScope: node.writeScope,
      upstreamCount: upstreamSummaries.length,
    }, `dag:disp:${committee.committeeId}:${node.id}:a${node.attempts}`);

    return {
      ok: true,
      committeeId: committee.committeeId,
      nodeId: node.id,
      status: node.status,
      engineerName,
      dispatchPath,
      upstreamSummaries,
      queued: Boolean(addRes.queued),
      heldLocks: lockRes.scopes || [],
    };
  }

  // ══════════════════════════════════════════════════════════════
  // 6. 三级执行工程师提交报告（含五段式 handoff 落盘插件私有目录）
  // ══════════════════════════════════════════════════════════════
  async submitTaskReport(args = {}) {
    await this.init();
    const swarm = this._requireSwarm();
    const committee = this._getCommittee(args.committeeId);
    if (!committee || !committee.dag) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会或 DAG' };

    const node = getDagNode(committee.dag, args.nodeId);
    if (!node) return { ok: false, code: 'NODE_NOT_FOUND', message: '找不到节点: ' + args.nodeId };

    const repStatus = String(args.status || 'submitted').trim().toLowerCase() === 'blocked' ? 'blocked' : 'submitted';
    const handoff = normalizeHandoff(args.handoff);
    const engineerName = String(args.engineerName || node.assignedEngineer || 'engineer');
    const report = {
      status: repStatus,
      engineerName,
      summary: String(args.summary || '').trim().slice(0, 1000),
      artifacts: Array.isArray(args.artifacts) ? args.artifacts.slice(0, 20).map((x) => String(x).slice(0, 300)) : [],
      verified: Array.isArray(args.verified) ? args.verified.slice(0, 12).map((x) => String(x).slice(0, 300)) : [],
      blockers: Array.isArray(args.blockers) ? args.blockers.slice(0, 12).map((x) => String(x).slice(0, 300)) : [],
      handoff,
      at: nowIso(),
    };

    // 将五段式 handoff 渲染落盘到插件私有 runs/ 目录（绝不写业务 cwd）
    let handoffPath = null;
    try {
      const md = renderHandoffMarkdown({
        committeeId: committee.committeeId,
        nodeId: node.id,
        engineerName,
        attempt: node.attempts || 1,
        status: repStatus,
        summary: report.summary,
        artifacts: report.artifacts,
        verified: report.verified,
        blockers: report.blockers,
        handoff,
      });
      handoffPath = await this.store.writeRunArtifact(
        committee.committeeId,
        `agents/${engineerName}/handoff-a${node.attempts || 1}.md`,
        md,
      );
    } catch {}

    node.report = report;
    node.artifacts = report.artifacts;
    node.handoffPath = handoffPath;
    node.status = repStatus;
    node.updatedAt = nowIso();

    if (node.assignedEngineer) {
      try { await swarm.resetMemberSupervision(committee.swarmId, node.assignedEngineer, { pause: true }); } catch {}
      try { await swarm.markMemberWaiting(committee.swarmId, node.assignedEngineer); } catch {}
    }

    const ownerRoster = committee.memberRuntime[node.ownerMember]?.execSwarmName;
    let ownerWake = null;
    if (ownerRoster) {
      const text = [
        `@${ownerRoster} 节点 [${node.id}] 工程师 @${report.engineerName} 提交报告 (${repStatus})：`,
        `摘要: ${report.summary}`,
        report.handoff?.conclusion ? `结论: ${report.handoff.conclusion}` : '',
        report.handoff?.caveats ? `遗留风险: ${report.handoff.caveats}` : '',
        report.artifacts.length ? `产物: ${report.artifacts.join(', ')}` : '',
        report.blockers.length ? `阻塞项: ${report.blockers.join(' ; ')}` : '',
        handoffPath ? `Handoff 存档: ${handoffPath}` : '',
        `请核验后调用 dag_review_node({ committeeId: "${committee.committeeId}", nodeId: "${node.id}", decision: "verified"|"rework"|"escalate", notes })。`,
      ].filter(Boolean).join('\n');
      ownerWake = await swarm.post(committee.swarmId, {
        agent: report.engineerName,
        channel: `dag:${node.id}`,
        mentions: [ownerRoster],
        kind: 'report',
        text,
        autoWake: true,
      });
    }

    await this._persist();
    await this._recordEvent('dag.node.reported', {
      committeeId: committee.committeeId,
      nodeId: node.id,
      status: repStatus,
      artifactCount: report.artifacts.length,
      hasHandoff: Boolean(handoff),
    }, `dag:rep:${committee.committeeId}:${node.id}:${Date.now()}`);

    return {
      ok: true,
      committeeId: committee.committeeId,
      nodeId: node.id,
      status: node.status,
      handoffPath,
      ownerNotified: Boolean(ownerRoster),
      woke: ownerWake?.woke || [],
    };
  }

  // ══════════════════════════════════════════════════════════════
  // 7. 二级委员局部验收（通过解锁下游 / 局部返工 / 重大升级书记）
  // ══════════════════════════════════════════════════════════════
  async reviewNode(args = {}) {
    await this.init();
    const swarm = this._requireSwarm();
    const committee = this._getCommittee(args.committeeId);
    if (!committee || !committee.dag) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会或 DAG' };

    const node = getDagNode(committee.dag, args.nodeId);
    if (!node) return { ok: false, code: 'NODE_NOT_FOUND', message: '找不到节点: ' + args.nodeId };

    const callerMemberId = args.memberId ? String(args.memberId).trim() : null;
    if (callerMemberId && callerMemberId !== committee.chair.id && callerMemberId !== node.ownerMember) {
      return {
        ok: false,
        code: 'FORBIDDEN_SCOPE',
        message: `越权验收：节点 ${node.id} 归属委员 ${node.ownerMember}，非 ${callerMemberId}`,
      };
    }

    const decision = String(args.decision || '').trim().toLowerCase();
    if (!['verified', 'rework', 'escalate'].includes(decision)) {
      return { ok: false, code: 'BAD_DECISION', message: 'decision 必须是 verified | rework | escalate' };
    }
    const notes = String(args.notes || '').trim().slice(0, 1200);
    node.reviewNotes = notes || null;
    node.updatedAt = nowIso();

    if (decision === 'verified') {
      node.status = 'verified';
      releaseWriteLock(committee.dag, node.id);

      if (node.assignedEngineer) {
        try { await swarm.killMember(committee.swarmId, node.assignedEngineer, { reason: `node ${node.id} verified`, archive: false, cascade: false }); } catch {}
      }

      const newlyReady = refreshDagReadiness(committee.dag);
      for (const nxt of newlyReady) {
        const nxtOwnerRoster = committee.memberRuntime[nxt.ownerMember]?.execSwarmName;
        if (nxtOwnerRoster) {
          await swarm.post(committee.swarmId, {
            agent: 'committee-sm',
            channel: `branch:${nxt.ownerMember}`,
            mentions: [nxtOwnerRoster],
            kind: 'directive',
            text: `@${nxtOwnerRoster} 节点 [${nxt.id}] (${nxt.title}) 依赖与写域锁均已就绪，请调用 dag_dispatch_node 派发执行工程师。`,
            autoWake: true,
          });
        }
      }

      const dagSummary = summarizeDag(committee.dag);
      if (dagSummary.allVerified) {
        this._notifyChair(committee, {
          kind: 'DAG_COMPLETED',
          summary: `全部 ${dagSummary.total} 个 DAG 节点均已通过责任委员局部验收，可调用 committee_audit（推荐，0-token 程序取证+分级审计）或 committee_accept。`,
          detail: dagSummary,
        });
      }

      await this._persist();
      await this._recordEvent('dag.node.verified', { committeeId: committee.committeeId, nodeId: node.id, newlyReady: newlyReady.map((x) => x.id) }, `dag:ver:${committee.committeeId}:${node.id}`);
      return {
        ok: true,
        committeeId: committee.committeeId,
        nodeId: node.id,
        status: node.status,
        newlyReady: newlyReady.map((x) => x.id),
        allVerified: dagSummary.allVerified,
      };
    }

    if (decision === 'rework') {
      node.reworkCount += 1;
      if (node.reworkCount > node.maxRetries) {
        return {
          ok: false,
          code: 'MAX_RETRIES_EXCEEDED',
          message: `节点 ${node.id} 已达最大返工次数 (${node.maxRetries})，请改为 decision="escalate" 上报书记或更换方案`,
        };
      }
      node.status = 'running';
      let woke = null;
      if (node.assignedEngineer) {
        try { await swarm.resetMemberSupervision(committee.swarmId, node.assignedEngineer, { pause: false }); } catch {}
        woke = await swarm.post(committee.swarmId, {
          agent: committee.memberRuntime[node.ownerMember]?.execSwarmName || node.ownerMember,
          channel: `dag:${node.id}`,
          mentions: [node.assignedEngineer],
          kind: 'directive',
          text: `@${node.assignedEngineer} [第 ${node.reworkCount} 次局部返工] ${notes || '请按验收标准补全后重新提交 dag_task_report'}`,
          autoWake: true,
        });
      }
      await this._persist();
      return {
        ok: true,
        committeeId: committee.committeeId,
        nodeId: node.id,
        status: node.status,
        reworkCount: node.reworkCount,
        woke: woke?.woke || [],
      };
    }

    // decision === 'escalate'：释放写域锁、唤醒无冲突等待节点、挂起全局并唤醒书记请用户拍板
    node.status = 'escalated';
    node.escalationReason = notes || '责任委员上报阻塞';
    releaseWriteLock(committee.dag, node.id);
    const newlyReady = refreshDagReadiness(committee.dag);
    if (committee.phase === 'EXECUTING') {
      transitionCommittee(committee, 'ESCALATED', `node ${node.id} escalated by ${node.ownerMember}`);
    }
    this._notifyChair(committee, {
      kind: 'ESCALATION',
      summary: `节点 [${node.id}] (${node.title}) 由委员 ${node.ownerMember} 升级上报：${node.escalationReason}`,
      detail: { nodeId: node.id, ownerMember: node.ownerMember, report: node.report, notes },
    });
    await this._persist();
    await this._recordEvent('dag.node.escalated', { committeeId: committee.committeeId, nodeId: node.id, ownerMember: node.ownerMember }, `dag:esc:${committee.committeeId}:${node.id}:${Date.now()}`);
    return {
      ok: true,
      committeeId: committee.committeeId,
      phase: committee.phase,
      nodeId: node.id,
      status: node.status,
      newlyReady: newlyReady.map((x) => x.id),
      escalatedToChair: true,
    };
  }

  async engineerControl(args = {}) {
    await this.init();
    const swarm = this._requireSwarm();
    const committee = this._getCommittee(args.committeeId);
    if (!committee || !committee.dag) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会或 DAG' };
    const node = getDagNode(committee.dag, args.nodeId);
    if (!node) return { ok: false, code: 'NODE_NOT_FOUND', message: '找不到节点: ' + args.nodeId };

    const callerMemberId = args.memberId ? String(args.memberId).trim() : null;
    if (callerMemberId && callerMemberId !== committee.chair.id && callerMemberId !== node.ownerMember) {
      return { ok: false, code: 'FORBIDDEN_SCOPE', message: `越权控制：节点 ${node.id} 归属 ${node.ownerMember}` };
    }
    if (!node.assignedEngineer) {
      return { ok: false, code: 'NO_ENGINEER', message: `节点 ${node.id} 当前没有活跃执行工程师` };
    }

    const action = String(args.action || '').trim();
    if (action === 'steer') {
      return swarm.steerMember(committee.swarmId, node.assignedEngineer, args.text || '');
    }
    if (action === 'cancel') {
      const k = await swarm.killMember(committee.swarmId, node.assignedEngineer, { reason: args.reason || 'canceled by owner', cascade: false });
      releaseWriteLock(committee.dag, node.id);
      node.status = 'ready';
      node.assignedEngineer = null;
      const newlyReady = refreshDagReadiness(committee.dag);
      await this._persist();
      return { ok: true, canceled: true, kill: k, nodeId: node.id, status: node.status, newlyReady: newlyReady.map((x) => x.id) };
    }
    if (action === 'switch_model') {
      return swarm.switchModel(committee.swarmId, node.assignedEngineer, {
        provider: args.provider,
        model: args.model,
        host: args.host,
        reason: args.reason || 'committee model switch',
      });
    }
    return { ok: false, code: 'BAD_ACTION', message: 'action 必须是 steer | cancel | switch_model' };
  }

  async superviseNode(args = {}) {
    await this.init();
    const swarm = this._requireSwarm();
    const committee = this._getCommittee(args.committeeId);
    if (!committee || !committee.dag) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会或 DAG' };
    const node = getDagNode(committee.dag, args.nodeId);
    if (!node) return { ok: false, code: 'NODE_NOT_FOUND', message: '找不到节点: ' + args.nodeId };

    const callerMemberId = args.memberId ? String(args.memberId).trim() : null;
    if (callerMemberId && callerMemberId !== committee.chair.id && callerMemberId !== node.ownerMember) {
      return { ok: false, code: 'FORBIDDEN_SCOPE', message: `越权监督：节点 ${node.id} 归属 ${node.ownerMember}` };
    }
    if (!node.assignedEngineer) {
      return { ok: false, code: 'NO_ENGINEER', message: `节点 ${node.id} 当前没有活跃执行工程师` };
    }

    const res = await swarm.superviseMember(committee.swarmId, node.assignedEngineer, {
      force: Boolean(args.force),
      injectNow: args.injectNow !== false,
      customPrompt: args.customPrompt || '',
    });
    return {
      ...res,
      committeeId: committee.committeeId,
      nodeId: node.id,
      nodeStatus: node.status,
      ownerMember: node.ownerMember,
    };
  }

  // ══════════════════════════════════════════════════════════════
  // 7.5 0-Token 程序取证门 + 分级去重零上下文审计 + 基线回滚
  // ══════════════════════════════════════════════════════════════
  _collectAllowedWriteScopes(committee) {
    if (!committee.dag || !Array.isArray(committee.dag.nodes)) return [];
    const scopes = [];
    for (const n of committee.dag.nodes) {
      if (n.readOnly) continue;
      for (const sc of (n.writeScope || [])) {
        if (sc === '*') return []; // 含全局写域时不限制白名单
        if (sc && !scopes.includes(sc)) scopes.push(sc);
      }
    }
    return scopes;
  }

  async startAudit(args = {}) {
    await this.init();
    const swarm = this._requireSwarm();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };
    if (!committee.dag) return { ok: false, code: 'NO_DAG', message: '委员会没有 DAG 记录' };

    const perm = checkToolPermission({ toolName: 'committee_audit', role: 'chair', phase: committee.phase });
    if (!perm.ok) return perm;

    const dagSum = summarizeDag(committee.dag);
    if (!dagSum.allVerified && !args.force) {
      return {
        ok: false,
        code: 'DAG_INCOMPLETE',
        message: `尚有未通过局部验收的节点（verified ${dagSum.counts.verified}/${dagSum.total}），如需强行审计请传 force=true`,
        dag: dagSum,
      };
    }

    const profile = normalizeAcceptanceProfile(args.acceptanceProfile || committee.acceptanceProfile);
    committee.acceptanceProfile = profile;
    const auditRound = (committee.audit?.round || 0) + 1;
    const maxAuditRetries = Number.isInteger(args.maxAuditRetries) ? Math.max(0, Math.min(args.maxAuditRetries, 4)) : (committee.audit?.maxAuditRetries ?? 2);

    if (committee.phase !== 'AUDITING') {
      const tr = transitionCommittee(committee, 'AUDITING', `start forensic gate & audit R${auditRound} (${profile})`);
      if (!tr.ok) return tr;
    }

    const allowedWriteScopes = Array.isArray(args.allowedWriteScopes)
      ? args.allowedWriteScopes
      : this._collectAllowedWriteScopes(committee);
    const verifyCommands = Array.isArray(args.verifyCommands)
      ? args.verifyCommands
      : (committee.verifyCommands || []);

    const forensic = await runForensicCheck({
      cwd: args.cwd || committee.cwd,
      baseline: committee.baseline,
      allowedWriteScopes,
      verifyCommands,
      commandTimeoutMs: args.commandTimeoutMs || 60000,
    });
    let forensicPath = null;
    try {
      forensicPath = await this.store.writeRunArtifact(
        committee.committeeId,
        `audit/forensic-r${auditRound}.json`,
        forensic,
      );
    } catch {}

    committee.audit = {
      round: auditRound,
      profile,
      maxAuditRetries,
      reworkCount: committee.audit?.reworkCount || 0,
      forensic,
      forensicPath,
      auditorName: null,
      report: null,
      history: committee.audit?.history || [],
      startedAt: nowIso(),
    };

    // 1. quick-fix 档位：0 LLM 会话，纯靠 0-token 程序取证门 + 测试命令定案
    if (profile === 'quick-fix') {
      if (forensic.passed) {
        transitionCommittee(committee, 'DONE', `quick-fix forensic gate passed (R${auditRound})`);
        this._notifyChair(committee, {
          kind: 'AUDIT_READY',
          summary: `quick-fix 程序取证门一次通过（改动 ${forensic.changedFiles.length} 文件，0 越界，0 作弊，命令全绿），已进入 DONE 待${this.userLabel}确认。`,
          detail: { profile, forensic },
        });
      } else {
        transitionCommittee(committee, 'ESCALATED', `quick-fix forensic gate failed (R${auditRound})`);
        this._notifyChair(committee, {
          kind: 'ESCALATION',
          summary: `quick-fix 程序取证门失败：越界 ${forensic.scopeViolations.length}、作弊信号 ${forensic.cheatSignals.length}、失败命令 ${forensic.commandResults.filter((c) => !c.ok).length}`,
          detail: { profile, forensic },
        });
      }
      await this._persist();
      return {
        ok: true,
        committeeId: committee.committeeId,
        phase: committee.phase,
        profile,
        auditRound,
        llmSessionsSpawned: 0,
        forensic,
        forensicPath,
      };
    }

    // 2. 若程序取证门直接失守且 skipAuditorOnForensicFail=true，省去 LLM 费用直接升级
    if (!forensic.passed && args.skipAuditorOnForensicFail) {
      transitionCommittee(committee, 'ESCALATED', `forensic gate failed fast (R${auditRound})`);
      this._notifyChair(committee, {
        kind: 'ESCALATION',
        summary: `程序取证门拦截：越界 ${forensic.scopeViolations.length}、作弊信号 ${forensic.cheatSignals.length}、失败命令 ${forensic.commandResults.filter((c) => !c.ok).length}（已快速升级，可调用 committee_rollback 回退）`,
        detail: { profile, forensic },
      });
      await this._persist();
      return {
        ok: true,
        committeeId: committee.committeeId,
        phase: committee.phase,
        profile,
        auditRound,
        llmSessionsSpawned: 0,
        forensicFailedFast: true,
        forensic,
        forensicPath,
      };
    }

    // 3. standard / architecture 档位：拉起 1 位零上下文独立审计员（绝不携带工程师聊天历史）
    const auditorSpec = {
      ...(committee.defaultAuditorSpec || {}),
      ...(args.auditorSpec && typeof args.auditorSpec === 'object' ? args.auditorSpec : {}),
      ...(args.host ? { host: args.host } : {}),
      ...(args.provider ? { provider: args.provider } : {}),
      ...(args.model ? { model: args.model } : {}),
    };
    const audHost = auditorSpec.host || 'dsh';
    const auditorName = `auditor-r${auditRound}`;
    const actorToken = this._issueActorToken(committee, {
      actorId: auditorName,
      role: 'auditor',
      phase: 'AUDITING',
      round: auditRound,
    });
    const auditSkills = normalizeSkills([...(committee.skills || []), ...(args.skills || [])]);
    const auditSkillPack = this._resolveSkillSet(auditSkills, { cwd: args.cwd || committee.cwd, inlineMode: committee.skillMode });
    const packet = buildAuditPacket({
      committee,
      forensicReport: forensic,
      baseCommit: committee.baseline?.baseCommit || null,
      actorToken,
      skills: auditSkills,
      resolvedSkills: auditSkillPack.resolved,
      auditRound,
    });

    const toolFactory = audHost === 'dsh'
      ? () => this._buildAuditTools(committee.committeeId, auditorName)
      : null;
    const addRes = await swarm.addMember(committee.swarmId, {
      name: auditorName,
      role: 'auditor',
      tier: 2,
      parent: committee.chair.id,
      host: audHost,
      provider: auditorSpec.provider || null,
      model: auditorSpec.model || null,
      preset: audHost === 'dsh' ? (auditorSpec.preset || 'standard') : null,
      cwd: args.cwd || committee.cwd,
      title: `[独立审计/${auditorName}] ${committee.topic}`,
      channel: 'audit',
      brief: `第 ${auditRound} 轮零上下文证据审计已派发（profile=${profile}）`,
      prompt: packet,
      tools: toolFactory ? toolFactory() : null,
      toolFactory,
      queueIfFull: true,
      meta: { committeeId: committee.committeeId, role: 'auditor', auditRound },
    });

    committee.audit.auditorName = auditorName;
    committee.audit.actorToken = actorToken;
    await this._persist();
    await this._recordEvent('audit.started', {
      committeeId: committee.committeeId,
      auditRound,
      profile,
      forensicPassed: forensic.passed,
      auditorName,
      host: audHost,
    }, `cm:audit:start:${committee.committeeId}:r${auditRound}`);

    return {
      ok: true,
      committeeId: committee.committeeId,
      phase: committee.phase,
      profile,
      auditRound,
      llmSessionsSpawned: addRes.ok ? 1 : 0,
      auditorName,
      actorToken,
      auditorDispatched: addRes,
      forensic,
      forensicPath,
    };
  }

  async submitAuditReport(args = {}) {
    await this.init();
    const swarm = this._requireSwarm();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };

    const perm = checkToolPermission({ toolName: 'committee_audit_report', role: 'auditor', phase: committee.phase });
    if (!perm.ok) return perm;
    if (!committee.audit) return { ok: false, code: 'NO_ACTIVE_AUDIT', message: '当前没有活跃审计轮次' };

    const auditorName = String(args.auditorName || committee.audit.auditorName || `auditor-r${committee.audit.round}`);
    const tokRes = this._checkActorToken(committee, args, {
      actorId: auditorName,
      role: 'auditor',
      phase: 'AUDITING',
      round: committee.audit.round,
    });
    if (!tokRes.ok) return tokRes;

    const verdict = String(args.verdict || '').trim().toUpperCase();
    if (!VALID_AUDIT_VERDICTS.includes(verdict)) {
      return { ok: false, code: 'BAD_VERDICT', message: `verdict 必须是 ${VALID_AUDIT_VERDICTS.join(' | ')} 之一` };
    }

    const report = {
      auditorName,
      round: committee.audit.round,
      verdict,
      summary: String(args.summary || '').trim().slice(0, 1200),
      findings: Array.isArray(args.findings) ? args.findings.slice(0, 16).map((f) => (typeof f === 'string' ? f.slice(0, 300) : f)) : [],
      reproCommands: Array.isArray(args.reproCommands) ? args.reproCommands.slice(0, 8).map((c) => String(c).slice(0, 240)) : [],
      deterministicTestFailure: Boolean(args.deterministicTestFailure || committee.audit.forensic?.deterministicTestFailure),
      at: nowIso(),
    };
    committee.audit.report = report;
    committee.audit.history.push(report);

    // 销毁短命审计员会话
    if (committee.audit.auditorName) {
      try {
        await swarm.killMember(committee.swarmId, committee.audit.auditorName, { reason: `audit R${committee.audit.round} completed (${verdict})`, archive: false, cascade: false });
      } catch {}
    }

    const profile = committee.audit.profile || committee.acceptanceProfile || 'standard';
    const forensicPassed = Boolean(committee.audit.forensic?.passed);
    const hasPriorEscalation = (committee.phaseHistory || []).some((h) => h.to === 'ESCALATED');
    let nextAction = 'done';
    let acceptanceDispatched = null;

    if (verdict === 'CONFIRMED' && forensicPassed) {
      if (profile === 'standard' && !hasPriorEscalation) {
        // 分级去重：standard 档 + 程序取证全绿 + 零上下文审计 CONFIRMED + 历史无 ESCALATED -> 直达 DONE，省去重复全员 ACCEPTANCE！
        transitionCommittee(committee, 'DONE', `standard audit CONFIRMED (R${committee.audit.round}), skipped redundant ACCEPTANCE`);
        nextAction = 'done_skipped_redundant_acceptance';
        this._notifyChair(committee, {
          kind: 'AUDIT_READY',
          summary: `独立审计 CONFIRMED（standard 档且无历史升级），已去重跳过冗余集体验收并进入 DONE 待${this.userLabel}最终确认。`,
          detail: { profile, report, forensic: committee.audit.forensic },
        });
      } else {
        // architecture 档或历史曾 ESCALATED：携带完整取证+审计证据包进入全体委员最终 ACCEPTANCE
        nextAction = 'escalated_to_collective_acceptance';
        const accRes = await this.startAcceptance({
          committeeId: committee.committeeId,
          verificationNotes: `独立审计员结论: ${verdict} — ${report.summary}`,
          force: true,
        });
        acceptanceDispatched = accRes;
      }
    } else if (verdict === 'SUSPECT') {
      nextAction = 'suspect_routed_to_collective_acceptance';
      const accRes = await this.startAcceptance({
        committeeId: committee.committeeId,
        verificationNotes: `独立审计员标记 SUSPECT，请全体委员基于证据包集体裁决：${report.summary}`,
        force: true,
      });
      acceptanceDispatched = accRes;
    } else {
      // REJECTED（或 CONFIRMED 但程序取证门未过）
      const canRework = report.deterministicTestFailure && (committee.audit.reworkCount < committee.audit.maxAuditRetries);
      if (canRework) {
        committee.audit.reworkCount += 1;
        transitionCommittee(committee, 'EXECUTING', `audit REJECTED with deterministic failure (rework ${committee.audit.reworkCount}/${committee.audit.maxAuditRetries})`);
        nextAction = 'targeted_rework';
        this._notifyChair(committee, {
          kind: 'AUDIT_REWORK',
          summary: `独立审计 REJECTED（存在可复现测试失败，第 ${committee.audit.reworkCount}/${committee.audit.maxAuditRetries} 次定向返工）：${report.summary}`,
          detail: { report, forensic: committee.audit.forensic },
        });
      } else {
        transitionCommittee(committee, 'ESCALATED', `audit REJECTED (${report.deterministicTestFailure ? 'max retries reached' : 'non-deterministic/forensic rejection'})`);
        nextAction = 'escalated';
        this._notifyChair(committee, {
          kind: 'ESCALATION',
          summary: `独立审计 REJECTED 并升级（可人工裁决或调用 committee_rollback 回退基线）：${report.summary}`,
          detail: { report, forensic: committee.audit.forensic },
        });
      }
    }

    await this._persist();
    await this._recordEvent('audit.reported', {
      committeeId: committee.committeeId,
      auditRound: committee.audit.round,
      verdict,
      nextAction,
      phase: committee.phase,
    }, `cm:audit:rep:${committee.committeeId}:r${committee.audit.round}`);

    return {
      ok: true,
      committeeId: committee.committeeId,
      phase: committee.phase,
      verdict,
      nextAction,
      acceptanceDispatched,
      report,
    };
  }

  async rollback(args = {}) {
    await this.init();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };

    const perm = checkToolPermission({ toolName: 'committee_rollback', role: 'chair', phase: committee.phase });
    if (!perm.ok) return perm;

    const writeScopes = Array.isArray(args.writeScopes)
      ? args.writeScopes
      : this._collectAllowedWriteScopes(committee);
    const res = await rollbackToBaseCommit({
      cwd: args.cwd || committee.cwd,
      baseCommit: args.baseCommit || committee.baseline?.baseCommit || null,
      writeScopes,
    });
    if (!res.ok) return res;

    if (!Array.isArray(committee.rollbacks)) committee.rollbacks = [];
    const rec = {
      ...res,
      reason: String(args.reason || 'chair rollback').slice(0, 240),
      at: nowIso(),
    };
    committee.rollbacks.push(rec);
    await this._persist();
    await this._recordEvent('committee.rollback', {
      committeeId: committee.committeeId,
      baseCommit: res.baseCommit,
      revertedScopes: res.revertedScopes,
    }, `cm:rb:${committee.committeeId}:${Date.now()}`);

    return {
      ok: true,
      committeeId: committee.committeeId,
      phase: committee.phase,
      ...rec,
    };
  }

  // ══════════════════════════════════════════════════════════════
  // 8. 最终一轮集体技术验收与结案解散
  // ══════════════════════════════════════════════════════════════
  async startAcceptance(args = {}) {
    await this.init();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };
    if (!committee.dag) return { ok: false, code: 'NO_DAG', message: '委员会没有 DAG 记录' };

    const dagSum = summarizeDag(committee.dag);
    if (!dagSum.allVerified && !args.force) {
      return {
        ok: false,
        code: 'DAG_INCOMPLETE',
        message: `尚有未通过局部验收的节点（verified ${dagSum.counts.verified}/${dagSum.total}），如需强行验收请传 force=true`,
        dag: dagSum,
      };
    }

    const tr = transitionCommittee(committee, 'ACCEPTANCE', 'start final collective acceptance');
    if (!tr.ok) return tr;

    const round = (committee.acceptance?.round || 0) + 1;
    committee.acceptance = {
      round,
      reports: {},
      roundsHistory: committee.acceptance?.roundsHistory || [],
      adoptedConditions: [],
      tally: null,
      chairVote: 'abstain',
      veto: false,
      userDecision: null,
    };

    const dispatched = await this._dispatchReviewRound(committee, 'acceptance', round, {
      verificationNotes: args.verificationNotes || '',
      auditSummary: committee.audit || null,
    });
    await this._persist();
    return {
      ok: true,
      committeeId: committee.committeeId,
      phase: committee.phase,
      round,
      dispatched,
    };
  }

  async _cleanupSwarmMembers(committee, reason, archive = false) {
    try {
      const swarm = this._requireSwarm();
      const sw = swarm.getSwarm(committee.swarmId);
      if (!sw) return;
      for (const m of sw.roster.list({ includeKilled: false })) {
        if (m.host === 'external') continue;
        try { await swarm.killMember(committee.swarmId, m.name, { reason, archive, cascade: false }); } catch {}
      }
    } catch {}
  }

  async dissolve(args = {}) {
    await this.init();
    const committee = this._getCommittee(args.committeeId);
    if (!committee) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };
    const reason = String(args.reason || 'committee dissolved').slice(0, 200);
    if (committee.phase !== 'CLOSED') {
      transitionCommittee(committee, 'CLOSED', reason);
    }
    if (committee.dag) committee.dag.activeLocks = {};
    await this._cleanupSwarmMembers(committee, reason, Boolean(args.archive));
    await this._persist();
    await this._recordEvent('dissolved', { committeeId: committee.committeeId, reason }, `cm:dissolve:${committee.committeeId}`);
    return { ok: true, committeeId: committee.committeeId, phase: committee.phase, reason };
  }

  // ══════════════════════════════════════════════════════════════
  // 9. 全景查询与只读看板（支持 Commit-Reveal 未封轮脱敏）
  // ══════════════════════════════════════════════════════════════
  /**
   * 只读原始快照（仅给 lib/graph.mjs 使用，绝不挂 HTTP 路由）。
   * 返回内部 committee 引用与 swarmStatus，由调用方负责脱敏。
   */
  getCommitteeSnapshotRaw(committeeId = null) {
    const rawId = committeeId === 'latest' ? null : committeeId;
    const c = this._getCommittee(rawId);
    if (!c) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };
    let swarmStatus = null;
    try {
      const swarm = this._requireSwarm();
      const st = swarm.getStatus(c.swarmId, { includeKilled: true, includeAcked: false, recentBoard: 20 });
      if (st && st.ok) swarmStatus = st;
    } catch {}
    return {
      ok: true,
      committeeId: c.committeeId,
      committee: c,
      swarmStatus,
      sourceSeq: this.store.getLedgerSeq(),
    };
  }

  /**
   * SSE 白名单快照（C2）：只给 phase/round/submittedCount/pendingMembers/时间戳，绝不带票面。
   */
  getStreamSnapshot(committeeId = null) {
    const rawId = committeeId === 'latest' ? null : committeeId;
    const c = this._getCommittee(rawId);
    if (!c) return null;
    const phase = c.phase;
    const sealed = isSealedPhase(phase);
    const allMemberIds = (c.members || []).map((m) => m.id);
    let round = c.deliberation?.round ?? null;
    let discussionRound = c.discussion?.activeRound ?? null;
    let submittedMembers = [];

    if (phase === 'DELIBERATING') {
      round = c.deliberation?.round ?? null;
      submittedMembers = Object.keys(c.deliberation?.reports || {});
    } else if (phase === 'FINAL_VOTING') {
      round = c.deliberation?.round ?? null;
      submittedMembers = Object.keys(c.deliberation?.finalReports || {});
    } else if (phase === 'DISCUSSING') {
      round = c.discussion?.activeRound ?? null;
      discussionRound = round;
      submittedMembers = Object.keys(c.discussion?.currentEntries || {});
    } else if (phase === 'ACCEPTANCE') {
      round = c.acceptance?.round ?? null;
      submittedMembers = Object.keys(c.acceptance?.reports || {});
    }

    return {
      ok: true,
      committeeId: c.committeeId,
      rev: [c.updatedAt || '', phase].join('|'),
      phase,
      round,
      discussionRound,
      submittedCount: submittedMembers.length,
      totalMembers: allMemberIds.length,
      pendingMembers: allMemberIds.filter((id) => !submittedMembers.includes(id)),
      sealed,
      updatedAt: c.updatedAt || null,
    };
  }

  /**
   * 只读全景（兼容旧调用）：未封轮阶段强制脱敏，DECIDED 前隐藏身份映射。
   */
  getStatus(committeeId = null, { redactSealed = false } = {}) {
    const c = this._getCommittee(committeeId);
    if (!c) return { ok: false, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };
    const sealed = isSealedPhase(c.phase);
    const identityRevealed = isIdentityRevealed(c.phase);
    let swarmStatus = null;
    let rosterByName = new Map();
    try {
      const swarm = this._requireSwarm();
      swarmStatus = swarm.getStatus(c.swarmId, { includeKilled: false, includeAcked: false, recentBoard: 15 });
      if (swarmStatus && swarmStatus.ok && Array.isArray(swarmStatus.roster)) {
        rosterByName = new Map(swarmStatus.roster.map((m) => [m.name, m]));
      }
    } catch {}

    const allMemberIds = c.members.map((m) => m.id);
    let deliberationView = c.deliberation;
    let discussionView = c.discussion;
    let acceptanceView = c.acceptance;

    if (redactSealed) {
      if (c.phase === 'DELIBERATING') {
        const sub = Object.keys(c.deliberation?.reports || {});
        deliberationView = {
          ...c.deliberation,
          sealed: true,
          submittedMembers: sub,
          pendingMembers: allMemberIds.filter((id) => !sub.includes(id)),
          reports: {},
        };
      } else if (c.phase === 'FINAL_VOTING') {
        const sub = Object.keys(c.deliberation?.finalReports || {});
        deliberationView = {
          ...c.deliberation,
          sealed: true,
          submittedMembers: sub,
          pendingMembers: allMemberIds.filter((id) => !sub.includes(id)),
          finalReports: {},
          reports: {},
        };
      }
      if (c.phase === 'DISCUSSING' && c.discussion) {
        const sub = Object.keys(c.discussion.currentEntries || {});
        discussionView = {
          ...c.discussion,
          sealed: true,
          submittedMembers: sub,
          pendingMembers: allMemberIds.filter((id) => !sub.includes(id)),
          currentEntries: {},
        };
      }
      if (c.phase === 'ACCEPTANCE' && c.acceptance) {
        const sub = Object.keys(c.acceptance.reports || {});
        acceptanceView = {
          ...c.acceptance,
          sealed: true,
          submittedMembers: sub,
          pendingMembers: allMemberIds.filter((id) => !sub.includes(id)),
          reports: {},
        };
      }
    }

    // DECIDED 之前：面向公开只读视图（redactSealed=true）的 claims 与已封轮讨论轮次一律剥离 memberId、
    // 按 alias 重排、at 覆写为 sealedAt（C3 去匿名化防护）；未要求脱敏的内部调用保留原始 memberId 以兼容既有语义。
    if (redactSealed && !identityRevealed && discussionView) {
      discussionView = {
        ...discussionView,
        claims: redactClaims(c),
        rounds: redactDiscussionRounds(c),
      };
    }

    const auditView = c.audit ? {
      round: c.audit.round,
      profile: c.audit.profile,
      reworkCount: c.audit.reworkCount,
      maxAuditRetries: c.audit.maxAuditRetries,
      auditorName: c.audit.auditorName,
      forensic: c.audit.forensic,
      forensicPath: c.audit.forensicPath,
      report: c.audit.report,
      historyCount: (c.audit.history || []).length,
    } : null;

    const statusView = {
      ok: true,
      committeeId: c.committeeId,
      swarmId: c.swarmId,
      phase: c.phase,
      sealed,
      identityRevealed,
      deliberationMode: c.deliberationMode || 'blind_only',
      acceptanceProfile: c.acceptanceProfile || 'standard',
      topic: c.topic,
      question: c.question,
      cwd: c.cwd || null,
      chair: c.chair ? { id: c.chair.id, host: c.chair.host, model: c.chair.model || null } : null,
      // 成员投影：DECIDED 之前只给 alias/role，隐藏模型/宿主→别名映射
      members: identityRevealed
        ? c.members
        : c.members.map((m) => ({
          alias: (c.aliasMap || {})[m.id] || '匿名委员',
          role: m.role || null,
          tier: m.tier || 2,
        })),
      aliasMap: identityRevealed ? (c.aliasMap || {}) : {},
      conditions: c.conditions,
      deliberation: deliberationView,
      discussion: discussionView || null,
      finalAnalysis: c.finalAnalysis || null,
      baseline: c.baseline ? {
        isGit: c.baseline.isGit,
        baseCommit: c.baseline.baseCommit,
        initialDirtyCount: (c.baseline.initialDirtyFiles || []).length,
        trackedTestFiles: Object.keys(c.baseline.testBaseline || {}).length,
        capturedAt: c.baseline.capturedAt,
      } : null,
      dag: c.dag ? {
        summary: summarizeDag(c.dag),
        topoOrder: c.dag.topoOrder,
        nodes: c.dag.nodes.map((n) => {
          const eng = n.assignedEngineer ? rosterByName.get(n.assignedEngineer) : null;
          const supState = eng?.meta?.supervision?.state || null;
          return supState ? { ...n, supervisionState: supState } : n;
        }),
      } : null,
      audit: auditView,
      rollbacks: c.rollbacks || [],
      acceptance: acceptanceView,
      chairInbox: (c.chairInbox || []).slice(-15),
      phaseHistory: (c.phaseHistory || []).slice(-15),
      sourceSeq: this.store.getLedgerSeq(),
      swarm: swarmStatus && swarmStatus.ok ? {
        counts: swarmStatus.counts,
        hosts: swarmStatus.hosts,
        roster: swarmStatus.roster,
        attentions: swarmStatus.attentions,
        recentBoard: swarmStatus.recentBoard,
      } : null,
      createdAt: c.createdAt,
      updatedAt: c.updatedAt,
    };
    return redactSealed ? redactStatusView(statusView, c, { redactSealed: true }) : statusView;
  }

  overview() {
    let hosts = null;
    try { hosts = this._requireSwarm().adapterCapabilities(); } catch {}
    const items = this.state.order
      .map((id) => this.state.committees[id])
      .filter(Boolean)
      .reverse()
      .map((c) => ({
        committeeId: c.committeeId,
        swarmId: c.swarmId,
        phase: c.phase,
        deliberationMode: c.deliberationMode || 'blind_only',
        acceptanceProfile: c.acceptanceProfile || 'standard',
        topic: c.topic,
        chair: c.chair,
        memberCount: c.members.length,
        deliberationRound: c.deliberation?.round || 0,
        discussionRound: c.discussion?.activeRound || 0,
        deliberationOutcome: c.deliberation?.tally?.outcome || null,
        auditVerdict: c.audit?.report?.verdict || null,
        dag: c.dag ? summarizeDag(c.dag) : null,
        unreadChairNotices: (c.chairInbox || []).filter((n) => !n.read).length,
        createdAt: c.createdAt,
        updatedAt: c.updatedAt,
      }));
    return { ok: true, hosts, total: items.length, committees: items };
  }

  /**
   * 受控只读查阅已封轮的专家评审报告与结构化 findings：
   *   - 4 个密封态无条件拒绝（REPORT_SEALED），绝不破 Commit-Reveal 红线；
   *   - requireRevealed=true（用于 HTTP 公开面）在 DECIDED 之前一律拒绝（403 REPORT_SEALED）；
   *   - DECIDED 之前（如 AWAITING_USER 书记汇报）严格匿名化：按 alias 排序、隐藏 memberId/host/model、
   *     统一覆写 at 为封轮时间，永不输出 reportBodyPath / rationalePath 等本机路径；
   *   - DECIDED 之后附带实名 memberId / expertId / host / model，仍永不输出私有绝对路径。
   */
  async readReports({
    committeeId = null,
    roundKind = 'latest',
    memberId = null,
    includeBody = true,
    requireRevealed = false,
  } = {}) {
    await this.init();
    const c = this._getCommittee(committeeId);
    if (!c) return { ok: false, status: 404, code: 'COMMITTEE_NOT_FOUND', message: '找不到委员会' };

    const phase = String(c.phase || 'OPEN');
    const sealed = isSealedPhase(phase);
    const revealed = isIdentityRevealed(phase);
    if (sealed || (requireRevealed && !revealed)) {
      return {
        ok: false,
        status: 403,
        code: 'REPORT_SEALED',
        phase,
        sealed,
        identityRevealed: revealed,
        message: sealed
          ? `当前阶段 (${phase}) 处于 Commit-Reveal 密封期，禁止读取委员报告`
          : `当前阶段 (${phase}) 尚未 DECIDED，公开面禁止读取逐委员报告`,
      };
    }

    const kind = String(roundKind || 'latest').trim().toLowerCase();
    let sourceReports = {};
    let resolvedKind = 'anchor';
    let sealedAt = c.updatedAt || null;

    const lastHistOf = (bucket, wantKind) => {
      const hist = Array.isArray(bucket?.roundsHistory) ? bucket.roundsHistory : [];
      for (let i = hist.length - 1; i >= 0; i--) {
        if (!wantKind || hist[i].roundKind === wantKind) return hist[i];
      }
      return hist[hist.length - 1] || null;
    };

    if (kind === 'acceptance') {
      sourceReports = c.acceptance?.reports || {};
      resolvedKind = 'acceptance';
      sealedAt = lastHistOf(c.acceptance, 'acceptance')?.at || sealedAt;
    } else if (kind === 'final') {
      sourceReports = c.deliberation?.finalReports || {};
      resolvedKind = 'final';
      sealedAt = lastHistOf(c.deliberation, 'final')?.at || sealedAt;
    } else if (kind === 'anchor') {
      sourceReports = c.deliberation?.anchorReports || c.deliberation?.reports || {};
      resolvedKind = 'anchor';
      sealedAt = lastHistOf(c.deliberation, 'anchor')?.at || sealedAt;
    } else {
      // latest: 优先 acceptance(非空且处于验收之后) -> finalReports(非空) -> reports
      if (c.acceptance && Object.keys(c.acceptance.reports || {}).length && ['DONE', 'CLOSED'].includes(phase)) {
        sourceReports = c.acceptance.reports;
        resolvedKind = 'acceptance';
        sealedAt = lastHistOf(c.acceptance, 'acceptance')?.at || sealedAt;
      } else if (c.deliberation?.finalReports && Object.keys(c.deliberation.finalReports).length) {
        sourceReports = c.deliberation.finalReports;
        resolvedKind = 'final';
        sealedAt = lastHistOf(c.deliberation, 'final')?.at || sealedAt;
      } else {
        sourceReports = c.deliberation?.reports || c.deliberation?.anchorReports || {};
        resolvedKind = 'anchor';
        sealedAt = lastHistOf(c.deliberation, 'anchor')?.at || sealedAt;
      }
    }

    const memberById = new Map((c.members || []).map((m) => [m.id, m]));
    const aliasMap = c.aliasMap || {};
    const wantMember = memberId ? String(memberId).trim() : null;

    let entries = Object.entries(sourceReports || {});
    if (wantMember) {
      if (!revealed) {
        // DECIDED 之前允许按 alias 查询，禁止按真实 memberId 探测去匿名化
        entries = entries.filter(([mid]) => (aliasMap[mid] || '') === wantMember);
      } else {
        entries = entries.filter(([mid]) => mid === wantMember || (aliasMap[mid] || '') === wantMember);
      }
      if (!entries.length) {
        return { ok: false, status: 404, code: 'REPORT_NOT_FOUND', message: `未找到委员报告: ${wantMember}` };
      }
    }

    const items = [];
    for (const [mid, rep] of entries) {
      if (!rep || typeof rep !== 'object') continue;
      const m = memberById.get(mid) || {};
      const alias = aliasMap[mid] || '匿名委员';
      let reportBody = null;
      if (includeBody && (rep.reportBodyChars > 0 || rep.reportBodyPath)) {
        const tag = rep.roundKind === 'acceptance'
          ? `acc-r${rep.round || 1}`
          : (rep.roundKind === 'final' ? 'final' : `r${rep.round || 1}`);
        reportBody = await this.store.readRunArtifact(c.committeeId, `reports/${mid}-${tag}.md`);
      }

      const item = {
        alias,
        role: m.role || null,
        expertName: rep.expertName || m.expertName || null,
        round: rep.round ?? null,
        roundKind: rep.roundKind || resolvedKind,
        vote: rep.vote || 'abstain',
        confidence: rep.confidence || 'medium',
        opinion: rep.opinion || '',
        conditions: Array.isArray(rep.conditions) ? rep.conditions.slice() : [],
        blockers: Array.isArray(rep.blockers) ? rep.blockers.slice() : [],
        replan: Boolean(rep.replan),
        findings: Array.isArray(rep.findings) ? rep.findings : [],
        findingsSummary: rep.findingsSummary || summarizeFindings(rep.findings),
        artifacts: Array.isArray(rep.artifacts) ? rep.artifacts.slice() : [],
        reportBodyChars: Number(rep.reportBodyChars) || (reportBody ? reportBody.length : 0),
        reportBodyPreview: rep.reportBodyPreview || (reportBody ? reportBody.slice(0, 600) : ''),
        ...(includeBody ? { reportBody: reportBody || '' } : {}),
        changeReason: rep.changeReason || '',
        targetRefs: Array.isArray(rep.targetRefs) ? rep.targetRefs.slice() : [],
        at: revealed ? (rep.at || sealedAt) : sealedAt,
      };
      if (revealed) {
        item.memberId = mid;
        item.expertId = rep.expertId || m.expertId || null;
        item.host = m.reviewHost || m.host || null;
        item.model = m.reviewModel || m.model || null;
        item.resolvedSkillNames = Array.isArray(m.resolvedSkills) ? m.resolvedSkills.map((s) => s.name) : [];
      }
      items.push(item);
    }

    items.sort((a, b) => String(a.alias || '').localeCompare(String(b.alias || '')));

    return {
      ok: true,
      committeeId: c.committeeId,
      phase,
      identityRevealed: revealed,
      roundKind: resolvedKind,
      total: items.length,
      reports: items,
      ...(wantMember && items.length === 1 ? { report: items[0] } : {}),
    };
  }

  dispose() {
    for (const buf of this._chairWakeBuffers.values()) {
      if (buf.timer) clearTimeout(buf.timer);
    }
    this._chairWakeBuffers.clear();
  }
}
