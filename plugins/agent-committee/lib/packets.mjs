// packets.mjs —— v0.4.2 多宿主成员规格标准化（含 AI 专家档案与 SKILL.md 预加载）与双层指令包生成器。
import path from 'node:path';
import { normalizeExpertId, normalizeSkillInlineMode } from './experts.mjs';

const VALID_HOSTS = ['dsh', 'antigravity', 'soul', 'external'];

export function normalizeHost(raw, fallback = 'dsh') {
  const s = String(raw || '').trim().toLowerCase();
  return VALID_HOSTS.includes(s) ? s : fallback;
}

export function normalizeSkills(raw) {
  if (!Array.isArray(raw)) return [];
  return [...new Set(raw.map((x) => String(x || '').trim()).filter(Boolean))].slice(0, 12);
}

export function formatExpertBlock(member) {
  if (!member || typeof member !== 'object') return [];
  const hasExpert = Boolean(
    member.expertId
    || member.expertName
    || member.methodology
    || (Array.isArray(member.checklist) && member.checklist.length)
    || member.reportGuidance,
  );
  if (!hasExpert) return [];
  const lines = [
    `【AI 专家评审身份：${member.expertName || member.role || member.expertId || '领域专家'}${member.expertId ? ` (${member.expertId})` : ''}】`,
    '请严格立足本专家视角独立挑刺与找盲区，勿被通用泛泛之谈敷衍，也勿在公开意见中暴露底层模型品牌。',
  ];
  if (member.methodology) {
    lines.push('审查方法论: ' + String(member.methodology).slice(0, 1200));
  }
  if (Array.isArray(member.checklist) && member.checklist.length) {
    lines.push('本专家必查盲区清单:');
    for (const item of member.checklist.slice(0, 10)) {
      lines.push('- ' + String(item).slice(0, 220));
    }
  }
  if (member.reportGuidance) {
    lines.push('专家输出格式侧重: ' + String(member.reportGuidance).slice(0, 400));
  }
  return lines;
}

export function formatSkillsBlock(skills, resolvedSkills = []) {
  const resolved = Array.isArray(resolvedSkills) ? resolvedSkills.filter((s) => s && s.path) : [];
  const rawList = normalizeSkills(skills);
  if (!resolved.length && !rawList.length) return [];

  const lines = [];
  if (resolved.length) {
    lines.push('【已装载领域技能（AI 专家方法论外挂，共 ' + resolved.length + ' 项）】');
    for (const sk of resolved) {
      const header = `- [${sk.name}]${sk.description ? ` ${sk.description}` : ''} | 路径: ${sk.path}`;
      lines.push(header);
      if (sk.excerpt) {
        lines.push('  <<<SKILL_METHODOLOGY>>>');
        lines.push(sk.excerpt);
        lines.push('  <<<END_SKILL_METHODOLOGY>>>');
        if (sk.truncated) {
          lines.push(`  （注：以上已预加载前 ${sk.inlinedChars}/${sk.totalChars} 字核心方法论；如需完整细则请 read_file 读取上述路径）`);
        }
      } else {
        lines.push('  （请先 read_file 读取上述 SKILL.md 路径后再按其方法论开展工作）');
      }
    }
  }

  const coveredRefs = new Set(resolved.map((s) => String(s.ref || '').trim()));
  const unresolvedRefs = rawList.filter((ref) => !coveredRefs.has(ref));
  if (unresolvedRefs.length) {
    lines.push('附加领域技能提示（如为本地 SKILL.md 路径，请先读取再行动）：');
    for (const s of unresolvedRefs) lines.push('- ' + s);
  }
  return lines;
}

function expandScopeDisplay(scopes, cwd) {
  if (!Array.isArray(scopes) || scopes.length === 0) return '只读，禁止写文件';
  return scopes.map((sc) => {
    const s = String(sc || '').trim();
    if (!cwd || s === '*' || path.isAbsolute(s)) return s;
    const abs = path.resolve(cwd, s);
    return `${s} (${abs})`;
  }).join(', ');
}

/**
 * 标准化单个委员规格：支持按阶段灵活选宿主、按 expert ID 挂载 AI 专家档案以及 skills[] 领域技能包。
 * 显式字段优先覆盖专家档案默认值，skills 取并集去重。
 */
export function normalizeMemberSpec(raw, { expertRegistry = null } = {}) {
  if (!raw || typeof raw !== 'object') return null;
  const id = String(raw.id || raw.name || '').trim();
  if (!id || !/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,47}$/.test(id)) return null;

  const rawExpert = raw.expert || raw.expertId || raw.expert_id || null;
  let expertProfile = null;
  if (rawExpert) {
    const expId = normalizeExpertId(rawExpert);
    if (!expId || !(expertRegistry instanceof Map) || !expertRegistry.has(expId)) {
      const available = expertRegistry instanceof Map ? [...expertRegistry.keys()].join(', ') : '';
      return {
        _error: {
          code: 'UNKNOWN_EXPERT',
          message: `委员 ${id} 指定的 AI 专家不存在: ${String(rawExpert)}${available ? `（可用专家: ${available}）` : ''}`,
        },
      };
    }
    expertProfile = expertRegistry.get(expId);
  }

  const host = normalizeHost(raw.host || (expertProfile && expertProfile.defaultHost), 'dsh');
  const reviewHost = normalizeHost(raw.reviewHost || raw.review_host, host);
  const execHost = normalizeHost(raw.execHost || raw.exec_host, host === 'antigravity' ? 'dsh' : host);

  const provider = raw.provider
    ? String(raw.provider).trim()
    : (expertProfile && expertProfile.defaultProvider ? String(expertProfile.defaultProvider).trim() : null);
  const model = raw.model
    ? String(raw.model).trim()
    : (expertProfile && expertProfile.defaultModel ? String(expertProfile.defaultModel).trim() : null);
  const reviewProvider = raw.reviewProvider ? String(raw.reviewProvider).trim() : provider;
  const reviewModel = raw.reviewModel ? String(raw.reviewModel).trim() : (model || (reviewHost === 'antigravity' ? 'pro' : null));
  const execProvider = raw.execProvider ? String(raw.execProvider).trim() : provider;
  const execModel = raw.execModel ? String(raw.execModel).trim() : model;

  if (reviewHost === 'dsh' && (!reviewProvider || !reviewModel)) {
    return null;
  }

  const preset = raw.preset
    ? String(raw.preset).trim()
    : (expertProfile && expertProfile.defaultPreset ? String(expertProfile.defaultPreset).trim() : null);
  const role = raw.role
    ? String(raw.role).trim().slice(0, 80)
    : (expertProfile ? expertProfile.role : 'committee-member');
  const focus = raw.focus
    ? String(raw.focus).trim().slice(0, 400)
    : (expertProfile ? expertProfile.focus : '');
  const methodology = raw.methodology
    ? String(raw.methodology).trim().slice(0, 1200)
    : (expertProfile ? expertProfile.methodology : '');
  const checklistRaw = Array.isArray(raw.checklist)
    ? raw.checklist
    : (expertProfile && Array.isArray(expertProfile.checklist) ? expertProfile.checklist : []);
  const checklist = [...new Set(checklistRaw.map((x) => String(x || '').trim().slice(0, 220)).filter(Boolean))].slice(0, 10);
  const reportGuidance = (raw.reportGuidance || raw.report_guidance)
    ? String(raw.reportGuidance || raw.report_guidance).trim().slice(0, 400)
    : (expertProfile ? expertProfile.reportGuidance : '');
  const mergedSkills = normalizeSkills([
    ...(expertProfile && Array.isArray(expertProfile.skills) ? expertProfile.skills : []),
    ...(Array.isArray(raw.skills) ? raw.skills : []),
  ]);
  const skillMode = (raw.skillMode || raw.skill_mode)
    ? normalizeSkillInlineMode(raw.skillMode || raw.skill_mode, 'summary')
    : null;

  return {
    id,
    host,
    reviewHost,
    execHost,
    provider,
    model,
    reviewProvider,
    reviewModel,
    execProvider,
    execModel,
    preset,
    role,
    focus,
    expertId: expertProfile ? expertProfile.id : null,
    expertName: expertProfile ? expertProfile.name : null,
    methodology,
    checklist,
    reportGuidance,
    skills: mergedSkills,
    skillMode,
    reasoningEffort: raw.reasoningEffort ? String(raw.reasoningEffort).trim() : null,
    maxTokens: Number.isFinite(Number(raw.maxTokens)) && Number(raw.maxTokens) > 0 ? Number(raw.maxTokens) : null,
    enabled: raw.enabled !== false,
  };
}

export function resolveMembers(requested, { expertRegistry = null } = {}) {
  if (!Array.isArray(requested) || requested.length < 2) {
    return { ok: false, code: 'NO_MEMBERS', message: '召集委员会至少需要指定 2 位委员（members 数组）' };
  }
  const members = [];
  const seen = new Set();
  for (let i = 0; i < requested.length; i++) {
    const norm = normalizeMemberSpec(requested[i], { expertRegistry });
    if (norm && norm._error) {
      return { ok: false, code: norm._error.code, message: norm._error.message };
    }
    if (!norm) {
      return {
        ok: false,
        code: 'BAD_MEMBER',
        message: `第 ${i + 1} 位委员规格无效（需要合法 id；DSH 宿主需提供 provider 与 model，Antigravity 可只提供 host='antigravity' 与 model='pro'）`,
      };
    }
    if (seen.has(norm.id)) {
      return { ok: false, code: 'DUPLICATE_MEMBER', message: '重复的委员 id: ' + norm.id };
    }
    seen.add(norm.id);
    members.push(norm);
  }
  return { ok: true, members };
}

export function normalizeChairSpec(raw) {
  const r = (raw && typeof raw === 'object') ? raw : {};
  const host = normalizeHost(r.host, 'external');
  return {
    id: String(r.id || 'chair').trim() || 'chair',
    host,
    sessionId: r.sessionId ? String(r.sessionId).trim() : null,
    provider: r.provider ? String(r.provider).trim() : null,
    model: r.model ? String(r.model).trim() : (host === 'antigravity' || host === 'external' ? 'gemini4-neon' : null),
  };
}

function buildVoteRubric({ isExpert = false } = {}) {
  const base = [
    '请从以下四种票型中严格选一票（治理信封头，供状态机计票与门控使用）：',
    '  approve  = 同意（局部小建议不阻塞方案推进）',
    '  limited  = 有限同意（存在必须修正的局部重大问题；必须填写 conditions 修正清单）',
    '  reject   = 反对（方案方向或结构有根本缺陷，需大幅修改）',
    '  abstain  = 弃权（信息不全无法判断）',
    '双层交卷格式要求：',
    '1. 治理信封头（必填）：vote、opinion（<=200~400 字浓缩核心判断）、confidence，以及必要的 conditions（limited 必填）与 blockers。',
  ];
  if (isExpert) {
    base.push(
      '2. 专家深度载荷（你以 AI 专家身份参审，请按专业方法论填写）：',
      '   - findings：结构化分级问题数组 [{ severity: "critical"|"high"|"medium"|"low"|"info", category, title, location, detail, evidence, suggestion }]（critical/high 发现会自动进入讨论 Claim 注册表）；',
      '   - reportBody：完整专家评审报告 Markdown（最高 24000 字，服务端自动落盘并在封轮后呈报书记与用户，不受 400 字截断限制）；',
      '   - artifacts：可选，评审过程中生成或核验的关键分析文件路径列表；',
      '   - rationale：可选 <=3000 字个人推演留档（防跨轮失忆，仅本人回放；若未填 rationale 且提交了 reportBody，系统会自动截选 reportBody 供你跨轮回放）。',
      '3. 取证边界：你可只读查阅与本议题直接相关的源码或文档以核实证据，严禁修改业务仓库文件，严禁偷看其他委员意见或暴露模型品牌。',
      '务必调用 committee_report 工具（若你在 Antigravity 中运行，请通过 MCP server "agent-soul" 的 call_mcp_tool 直接调用 committee_report）提交 { committeeId, memberId, actorToken, opinion, vote, confidence, conditions, blockers, replan, findings, reportBody, artifacts, rationale }。不要只输出纯文本而不调用工具。',
    );
  } else {
    base.push(
      '2. 可选扩展载荷：可附带 findings（结构化分级缺陷列表）、reportBody（完整 Markdown 评审报告，最高 24000 字，封轮后可供书记与用户查阅）、artifacts 与 rationale（<=3000 字个人防失忆留档）。',
      '务必调用 committee_report 工具（若你在 Antigravity 中运行，请通过 MCP server "agent-soul" 的 call_mcp_tool 直接调用 committee_report）提交 { committeeId, memberId, actorToken, opinion, vote, confidence, conditions, blockers, replan, findings, reportBody, artifacts, rationale }。不要只输出纯文本而不调用工具，也不要改动代码仓库。',
    );
  }
  return base;
}

export function buildDecisionPacket({
  committeeId,
  swarmId,
  member,
  round,
  roundKind = 'anchor',
  topic,
  context,
  question,
  replanIf = [],
  lastConditions = [],
  priorSummary = '',
  actorToken = null,
  digestText = '',
  skills = [],
  resolvedSkills = [],
  cwd = null,
}) {
  const isFinal = roundKind === 'final';
  const mergedSkills = normalizeSkills([...(member.skills || []), ...(skills || [])]);
  const isExpert = Boolean(
    member.expertId
    || member.methodology
    || (Array.isArray(member.checklist) && member.checklist.length)
    || mergedSkills.length
    || (Array.isArray(resolvedSkills) && resolvedSkills.length),
  );
  const lines = [
    isFinal
      ? '你是智能体委员会独立委员。有限讨论已全部封轮，现进入最终独立投票（FINAL_VOTING）。请仅基于事实与证据独立落票，切勿盲目从众。'
      : '你是智能体委员会独立委员。请仅根据本任务包独立判断，盲审阶段严禁与其他委员串通，也不要在意见中暴露你的模型品牌。',
    `委员会 ID: ${committeeId} | Swarm ID: ${swarmId} | 你的成员 ID: ${member.id} | ${isFinal ? '最终独立投票' : `第 ${round} 轮盲审`}`,
  ];
  if (cwd) lines.push('目标工作区绝对路径: ' + cwd);
  if (actorToken) lines.push(`身份凭证 actorToken: ${actorToken}（调用 committee_report 时务必原样传入 actorToken 参数）`);
  if (member.role) lines.push('你的职责角色: ' + member.role);
  if (member.focus) lines.push('你的审查侧重点: ' + member.focus);
  lines.push(...formatExpertBlock(member));
  lines.push(...formatSkillsBlock(mergedSkills, resolvedSkills));
  lines.push(
    '议题: ' + String(topic || ''),
    '背景上下文: ' + String(context || '').slice(0, 3000),
    '待决策问题: ' + String(question || ''),
  );
  if (priorSummary && round === 1 && !isFinal) {
    lines.push('历史重审背景: ' + String(priorSummary).slice(0, 800));
  }
  if (Array.isArray(replanIf) && replanIf.length) {
    lines.push('触发重审信号（如发现以下任一情况，请置 replan=true 而非强行通过）：');
    for (const sig of replanIf.slice(0, 10)) lines.push('- ' + String(sig).slice(0, 240));
  }
  if (isFinal && digestText) {
    lines.push('', digestText, '');
    lines.push('终投改判纪律：如果你的终投票型与首轮盲审锚定票型不同，必须在 committee_report 中额外填写 changeReason（说服你的具体事实/论据）与 targetRefs（对应 claimId 或 #seq）。无新证据切勿随大流改票。');
  } else if (round > 1 && Array.isArray(lastConditions) && lastConditions.length) {
    lines.push(`当前为第 ${round} 轮复核，委员会已采纳上一轮以下修正条件：`);
    for (const c of lastConditions.slice(0, 12)) lines.push('- ' + String(c).slice(0, 240));
    lines.push('请基于已修正方案重新判断；如你的关切已被解决，请转投 approve。');
  }
  lines.push(...buildVoteRubric({ isExpert }));
  return lines.join('\n');
}

export function buildDiscussionPacket({
  committeeId,
  swarmId,
  member,
  discussionRound,
  maxDiscussionRounds,
  deliberationMode,
  actorToken = null,
  digestText = '',
  topic,
  context = '',
  question,
  cwd = null,
  skills = [],
  resolvedSkills = [],
}) {
  const isFirstDebateSeed = deliberationMode === 'debate_then_vote' && discussionRound === 1;
  const mergedSkills = normalizeSkills([...(member.skills || []), ...(skills || [])]);
  const lines = [
    '你是智能体委员会匿名委员，现处于状态机管控的有限讨论阶段（DISCUSSING）。发言全程匿名，请勿提及你的模型品牌或厂商名。',
    `委员会 ID: ${committeeId} | Swarm ID: ${swarmId} | 你的成员 ID: ${member.id} | 讨论第 ${discussionRound}/${maxDiscussionRounds} 轮 | 模式: ${deliberationMode}`,
  ];
  if (cwd) lines.push('目标工作区绝对路径: ' + cwd);
  if (actorToken) lines.push(`身份凭证 actorToken: ${actorToken}（调用 committee_discuss 时务必原样传入 actorToken 参数）`);
  if (member.role) lines.push('你的职责角色: ' + member.role);
  if (member.focus) lines.push('你的审查侧重点: ' + member.focus);
  lines.push(...formatExpertBlock(member));
  lines.push(...formatSkillsBlock(mergedSkills, resolvedSkills));
  lines.push('议题: ' + String(topic || ''));
  if (isFirstDebateSeed) {
    lines.push('背景上下文: ' + String(context || '').slice(0, 3000));
  }
  lines.push('待决策问题: ' + String(question || ''));

  if (isFirstDebateSeed) {
    lines.push(
      '',
      '本轮为 debate_then_vote 第 1 轮盲立论（尚无其他委员发言）：',
      '- 请将 stance 设为 "propose"，targetRefs 置为 []；',
      '- 在 delta（<=600 字）中给出你的核心主张、关键依据与潜在风险；',
      '- 可在 newClaims 中列出最多 4 条需要全体审议的硬约束条件。',
    );
  } else {
    lines.push('', digestText, '');
    lines.push(
      '本轮有限讨论硬规则（由状态机强制校验）：',
      '1. stance 必须是 concur | challenge | refine | concede 之一（禁止复读，必须针对具体论点回应）；',
      '2. targetRefs 必填：引用至少 1 条 Claim ID（如 ["C1", "C3"]）或前轮板序号（如 ["#12"]）；',
      '3. delta 必填且严格 <=600 字：只写新增论据、反证、修正方案或明确让步理由；',
      '4. 可选填写 proposedResolution（<=300 字收敛提案）、openQuestions（最多 2 个待澄清问题）、claimUpdates（[{ claimId, status: "open"|"accepted"|"rejected"|"merged", note }]）与 newClaims。',
    );
  }

  lines.push(
    '',
    `务必调用 committee_discuss 工具（若你在 Antigravity 中运行，请通过 MCP server "agent-soul" 的 call_mcp_tool 直接调用 committee_discuss）提交 { committeeId: "${committeeId}", memberId: "${member.id}", discussionRound: ${discussionRound}, actorToken, stance, targetRefs, delta, proposedResolution, openQuestions, claimUpdates, newClaims }。提交后立即结束本回合等待封轮。`,
  );
  return lines.join('\n');
}

export function buildMemberBranchPacket({ committee, member, nodes, userLabel = '用户', resolvedSkills = [] }) {
  const ul = String(userLabel || '用户').trim() || '用户';
  const lines = [
    `你是委员会 ${committee.committeeId} 的第二级责任委员（${member.id} / ${member.role}）。`,
    `Swarm ID: ${committee.swarmId} | 议题: ${committee.topic}`,
    committee.cwd ? `目标工作区绝对路径: ${committee.cwd}` : '',
    `委员会决议已获${ul}批准，现进入三级并行执行阶段。以下 DAG 任务节点由你全权负责督办：`,
  ];
  lines.push(...formatSkillsBlock(member.skills, resolvedSkills));
  for (const n of nodes) {
    lines.push(
      `- [${n.id}] (${n.status}) ${n.title}`,
      `  依赖: ${n.dependsOn.length ? n.dependsOn.join(', ') : '无'} | 写域: ${n.readOnly ? '只读' : n.writeScope.join(', ')}`,
      n.description ? `  说明: ${n.description.slice(0, 400)}` : '',
      n.acceptanceCriteria.length ? `  验收标准: ${n.acceptanceCriteria.join('；')}` : '',
    );
  }
  lines.push(
    '',
    '二级委员工作守则（严禁越权或噪音上报）：',
    '1. 对你名下已处于 ready 的节点，调用 dag_dispatch_node({ committeeId, memberId, nodeId }) 拉起第三级执行工程师干活。',
    '2. 执行工程师完工后会通过公共板 @你 并提交报告（含五段结构化 handoff）；请亲自核验产物并调用 dag_review_node({ committeeId, memberId, nodeId, decision: "verified"|"rework"|"escalate", notes })。',
    '3. 日常编译错误、漏测、小幅返工全部在你与工程师之间闭环消化（rework），不要惊动第一级书记。',
    `4. 仅当触发 replan_if、超过最大重试仍无法解决、或需要${ul}做重大方向拍板时，才在 dag_review_node 中选择 decision="escalate" 上报书记。`,
    '5. 等待工程师执行时直接结束本回合即可（DSH 免费挂起），收到汇报时底座会自动唤醒你。',
  );
  return lines.filter((l) => l !== '').join('\n');
}

export function buildEngineerNodePacket({
  committee,
  node,
  engineerName,
  reworkNotes = '',
  dispatchPath = null,
  upstreamSummaries = [],
  skills = [],
  resolvedSkills = [],
  cwd = null,
}) {
  const effectiveCwd = cwd || node.cwd || committee.cwd || null;
  const mergedSkills = normalizeSkills([...(node.skills || []), ...(skills || [])]);
  const lines = [
    `你是委员会 ${committee.committeeId} 的第三级执行工程师（@${engineerName}），直属责任委员：@${node.ownerMember}。`,
    `Swarm ID: ${committee.swarmId} | 任务节点: ${node.id} (${node.title}) | 第 ${node.attempts} 次执行`,
  ];
  if (effectiveCwd) lines.push('目标工作区绝对路径: ' + effectiveCwd);
  if (dispatchPath) lines.push('只读任务书存档路径（插件私有目录，勿写入业务工作区）: ' + dispatchPath);
  lines.push(...formatSkillsBlock(mergedSkills, resolvedSkills));
  lines.push(
    '任务详情:',
    node.description || node.title,
    '允许修改的写域（严格遵守，严禁越界修改范围外文件）: ' + (node.readOnly ? '只读，禁止写文件' : expandScopeDisplay(node.writeScope, effectiveCwd)),
  );
  if (Array.isArray(upstreamSummaries) && upstreamSummaries.length) {
    lines.push('前置已通过依赖节点的验证产物与结论（请直接复用，勿破坏上游契约）：');
    for (const u of upstreamSummaries) {
      lines.push(`- [${u.nodeId}] ${u.title}`);
      if (u.artifacts && u.artifacts.length) lines.push(`  产物: ${u.artifacts.join(', ')}`);
      if (u.conclusion || u.summary) lines.push(`  结论: ${String(u.conclusion || u.summary).slice(0, 300)}`);
    }
  }
  if (committee.conditions && committee.conditions.length) {
    lines.push('委员会采纳的硬约束条件:');
    for (const c of committee.conditions.slice(0, 10)) lines.push('- ' + c);
  }
  if (node.acceptanceCriteria && node.acceptanceCriteria.length) {
    lines.push('本节点验收标准:');
    for (const a of node.acceptanceCriteria) lines.push('- ' + a);
  }
  if (node.replanIf && node.replanIf.length) {
    lines.push('停机上报信号（遇到以下任一情况立即停工并提交 status="blocked"）：');
    for (const r of node.replanIf) lines.push('- ' + r);
  }
  if (reworkNotes) {
    lines.push('--- 责任委员返工意见（请逐条修复后重交）---', reworkNotes.slice(0, 1200));
  }
  lines.push(
    '',
    '执行守则：',
    '1. 完成实现并跑完自验后，务必调用 dag_task_report({ committeeId, nodeId, engineerName, status: "submitted"|"blocked", summary, artifacts, verified, blockers, handoff: { observation, logicChain, caveats, conclusion, verificationMethod } })。',
    '2. 请务必认真填写五段式 handoff（observation / logicChain / caveats / conclusion / verificationMethod），严禁在业务工作区创建临时状态文件或黑板文件。',
    '3. 首次单步失败请自行排查修复；若同一验证连续两次失败、依赖前提缺失或触发停机信号，立即停手报告 status="blocked"。',
    '4. 你不是委员也不是书记：禁止重新决策方案，禁止修改写域外文件，交工后结束回合等待责任委员验收。',
  );
  return lines.join('\n');
}

export function buildAuditPacket({
  committee,
  forensicReport,
  baseCommit = null,
  actorToken = null,
  skills = [],
  resolvedSkills = [],
  auditRound = 1,
}) {
  const lines = [
    '你是智能体委员会独立零上下文证据审计员（Zero-Context Auditor）。你未参与方案设计与代码编写，不继承任何工程师对话历史。',
    `委员会 ID: ${committee.committeeId} | Swarm ID: ${committee.swarmId} | 审计第 ${auditRound} 轮 | 验收档位: ${committee.acceptanceProfile || 'standard'}`,
  ];
  if (committee.cwd) lines.push('目标工作区绝对路径: ' + committee.cwd);
  if (baseCommit) lines.push('基线 baseCommit: ' + baseCommit);
  if (actorToken) lines.push(`身份凭证 actorToken: ${actorToken}（调用 committee_audit_report 时务必原样传入 actorToken 参数）`);
  lines.push(...formatSkillsBlock(skills, resolvedSkills));
  lines.push(
    `原议题: ${committee.topic}`,
    `原问题: ${committee.question}`,
  );
  if (Array.isArray(committee.conditions) && committee.conditions.length) {
    lines.push('委员会硬约束条件:');
    for (const c of committee.conditions.slice(0, 12)) lines.push('- ' + c);
  }
  if (committee.dag && Array.isArray(committee.dag.nodes)) {
    lines.push('DAG 节点交付清单（仅含规格、产物路径与结论，不含实现者聊天记录）：');
    for (const n of committee.dag.nodes) {
      lines.push(`- [${n.id}] (${n.status}) ${n.title}`);
      if (Array.isArray(n.acceptanceCriteria) && n.acceptanceCriteria.length) {
        lines.push(`  验收标准: ${n.acceptanceCriteria.join('；')}`);
      }
      if (Array.isArray(n.artifacts) && n.artifacts.length) {
        lines.push(`  声称产物: ${n.artifacts.join(', ')}`);
      }
      const concl = n.report?.handoff?.conclusion || n.report?.summary || '';
      if (concl) lines.push(`  交付结论: ${String(concl).slice(0, 300)}`);
    }
  }
  if (forensicReport) {
    lines.push(
      '',
      '【0-Token 程序取证门（Forensic Gate）确定性报告】',
      `- 程序取证结论 passed: ${Boolean(forensicReport.passed)}`,
      `- 真实改动文件 (${(forensicReport.changedFiles || []).length}): ${(forensicReport.changedFiles || []).join(', ') || '无'}`,
      `- writeScope 越界告警 (${(forensicReport.scopeViolations || []).length}): ${(forensicReport.scopeViolations || []).map((v) => v.file).join(', ') || '无'}`,
      `- 测试作弊/断言削弱信号 (${(forensicReport.cheatSignals || []).length}): ${(forensicReport.cheatSignals || []).map((s) => `${s.file}:${s.kind}`).join(', ') || '无'}`,
    );
    for (const cr of (forensicReport.commandResults || [])) {
      lines.push(`- 命令 [${cr.ok ? 'PASS' : 'FAIL'} exit=${cr.exitCode}]: ${cr.command}`);
      if (!cr.ok && cr.stderrTail) lines.push(`  stderr: ${String(cr.stderrTail).slice(0, 300)}`);
    }
  }
  lines.push(
    '',
    '审计纪律（证据驱动，禁止口头放行）：',
    '1. 亲自核查改动代码、边界条件、安全/回归风险，并独立复跑必要验证命令。',
    '2. 严格给出三选一结论 verdict：',
    '   - CONFIRMED = 实证达标，无阻塞缺陷；',
    '   - SUSPECT   = 存在高风险疑点或架构/语义隐忧，需提交全体委员集体裁决；',
    '   - REJECTED  = 存在明确缺陷、越界修改、测试造假或可复现失败。',
    '3. 务必调用 committee_audit_report({ committeeId, actorToken, verdict, summary, findings, reproCommands, deterministicTestFailure }) 提交审计报告（若你在 Antigravity 中运行，请通过 MCP server "agent-soul" 的 call_mcp_tool 直接调用）。仅当存在可确定性复现的测试/命令失败时将 deterministicTestFailure 置为 true。',
  );
  return lines.join('\n');
}

export function buildAcceptancePacket({
  committee,
  member,
  round,
  lastConditions = [],
  verificationNotes = '',
  actorToken = null,
  auditSummary = null,
  skills = [],
  resolvedSkills = [],
  cwd = null,
}) {
  const mergedSkills = normalizeSkills([...(member.skills || []), ...(skills || [])]);
  const isExpert = Boolean(
    member.expertId
    || member.methodology
    || (Array.isArray(member.checklist) && member.checklist.length)
    || mergedSkills.length
    || (Array.isArray(resolvedSkills) && resolvedSkills.length),
  );
  const lines = [
    '你是智能体委员会独立委员，现执行项目收尾阶段的最终集体技术验收（仅一轮收口）。',
    `委员会 ID: ${committee.committeeId} | 你的成员 ID: ${member.id} | 验收第 ${round} 轮`,
  ];
  if (cwd || committee.cwd) lines.push('目标工作区绝对路径: ' + (cwd || committee.cwd));
  if (actorToken) lines.push(`身份凭证 actorToken: ${actorToken}（调用 committee_report 时务必原样传入 actorToken 参数）`);
  lines.push(...formatExpertBlock(member));
  lines.push(...formatSkillsBlock(mergedSkills, resolvedSkills));
  lines.push(
    `原议题: ${committee.topic}`,
    `原问题: ${committee.question}`,
  );
  if (Array.isArray(committee.conditions) && committee.conditions.length) {
    lines.push('前期采纳的硬约束条件:');
    for (const c of committee.conditions.slice(0, 12)) lines.push('- ' + c);
  }
  if (committee.dag && Array.isArray(committee.dag.nodes)) {
    lines.push('全部 DAG 节点交付清单:');
    for (const n of committee.dag.nodes) {
      lines.push(`- [${n.id}] (${n.status}, 责任委员 ${n.ownerMember}): ${n.title}`);
      if (n.report && n.report.summary) lines.push(`  摘要: ${String(n.report.summary).slice(0, 300)}`);
      if (Array.isArray(n.artifacts) && n.artifacts.length) lines.push(`  产物: ${n.artifacts.join(', ')}`);
      if (n.reviewNotes) lines.push(`  委员初验意见: ${String(n.reviewNotes).slice(0, 200)}`);
    }
  }
  if (auditSummary) {
    lines.push(
      '',
      '【独立程序取证与零上下文审计证据包】',
      `- 程序取证 passed: ${Boolean(auditSummary.forensic?.passed)} | 改动文件数: ${(auditSummary.forensic?.changedFiles || []).length} | 越界: ${(auditSummary.forensic?.scopeViolations || []).length} | 作弊信号: ${(auditSummary.forensic?.cheatSignals || []).length}`,
    );
    if (auditSummary.report) {
      lines.push(`- 独立审计员结论: ${auditSummary.report.verdict} | 摘要: ${String(auditSummary.report.summary || '').slice(0, 400)}`);
      if (Array.isArray(auditSummary.report.findings) && auditSummary.report.findings.length) {
        lines.push('- 审计发现:');
        for (const f of auditSummary.report.findings.slice(0, 8)) {
          lines.push('  * ' + (typeof f === 'string' ? f : JSON.stringify(f)).slice(0, 240));
        }
      }
      if (Array.isArray(auditSummary.report.reproCommands) && auditSummary.report.reproCommands.length) {
        lines.push('- 复现/验证命令: ' + auditSummary.report.reproCommands.join(' ; '));
      }
    }
  }
  if (verificationNotes) {
    lines.push('书记补充核验说明: ' + String(verificationNotes).slice(0, 1500));
  }
  if (round > 1 && lastConditions.length) {
    lines.push('上一轮验收修正项已处理:');
    for (const c of lastConditions.slice(0, 10)) lines.push('- ' + c);
  }
  lines.push('请判断整体交付是否满足原决议、约束条件与技术质量要求。', ...buildVoteRubric({ isExpert }));
  return lines.join('\n');
}
