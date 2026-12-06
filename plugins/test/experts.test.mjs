// test/experts.test.mjs —— AI 专家档案、SKILL.md 自动发现/预加载/安全拦截、双层专家评审载荷与红队脱敏验收。

import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';

import { activate } from '../agent-committee/index.mjs';
import { CommitteeOrchestrator } from '../agent-committee/lib/orchestrator.mjs';
import { SwarmManager } from '../soul-swarm/lib/swarm-manager.mjs';
import {
  BUILTIN_EXPERTS,
  loadExpertRegistry,
  parseSkillMarkdown,
  resolveSkills,
  discoverLocalSkills,
  normalizeFindings,
  summarizeFindings,
} from '../agent-committee/lib/experts.mjs';

function makeTempDir(prefix = 'cm-experts-') {
  return fs.mkdtemp(path.join(os.tmpdir(), prefix));
}

function createMockAdapters(capturedPrompts = []) {
  let seq = 0;
  const mk = (name, caps) => ({
    name,
    capabilities: Object.freeze(caps),
    isOnline: () => true,
    async spawn(spec) {
      seq += 1;
      const sid = `${name}-s-${seq}`;
      capturedPrompts.push({ kind: 'spawn', host: name, sessionId: sid, title: spec.title, prompt: spec.prompt || '' });
      return { ok: true, host: name, sessionId: sid, delivered: true };
    },
    async followup({ sessionId, text }) {
      capturedPrompts.push({ kind: 'followup', host: name, sessionId, prompt: text || '' });
      return { ok: true, delivered: true };
    },
    async steer() { return { ok: true, delivered: true }; },
    async cancel() { return { ok: true, cancelled: true }; },
    async dispose() { return { ok: true }; },
    async probeStatus() { return { ok: true, live: false, status: 'idle' }; },
    async readRecentTrace() { return { ok: true, events: [] }; },
    disposeAll() {},
  });
  return {
    dsh: mk('dsh', { create: true, followup: true, steer: true, cancel: true, dispose: true, scopedTools: true, freeParking: true }),
    antigravity: mk('antigravity', { create: true, followup: false, steer: false, cancel: false, dispose: true, scopedTools: false, freeParking: false }),
    soul: mk('soul', { create: true, followup: true, steer: true, cancel: true, dispose: true, scopedTools: false, freeParking: true }),
    external: mk('external', { create: false, followup: false, steer: false, cancel: false, dispose: true, scopedTools: false, freeParking: true }),
  };
}

function createFakeReqRes({ ip = '127.0.0.1', method = 'GET', headers = {}, query = {} } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.headers = { ...headers };
  req.query = query;
  req.socket = { remoteAddress: ip };
  req.connection = req.socket;

  const res = new EventEmitter();
  const resHeaders = {};
  const chunks = [];
  res.statusCode = 200;
  res.headersSent = false;
  res.writableEnded = false;
  res.writeHead = (status, hdrs = {}) => {
    res.statusCode = status;
    for (const [k, v] of Object.entries(hdrs || {})) resHeaders[String(k).toLowerCase()] = v;
    res.headersSent = true;
    return res;
  };
  res.write = (c) => { chunks.push(String(c)); return true; };
  res.end = (c) => { if (c) chunks.push(String(c)); res.writableEnded = true; return res; };
  res.body = () => chunks.join('');
  res.headers = resHeaders;
  return { req, res };
}

async function invokeRoute(handler, { params = {}, query = {}, ip = '127.0.0.1' } = {}) {
  const { req, res } = createFakeReqRes({ ip, query });
  const ret = await handler(req, res, { params, query });
  if (!res.headersSent && ret !== undefined) {
    res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' });
    res.end(JSON.stringify(ret));
  }
  return {
    status: res.statusCode,
    body: res.body(),
    json: () => JSON.parse(res.body()),
  };
}

test('Expert registry loads 5 built-ins, hot-loads custom JSON profiles, and parses/validates SKILL.md safely', async () => {
  const dir = await makeTempDir('cm-exp-reg-');
  try {
    // 1. 内置 5 位专家与自定义专家热覆盖
    await fs.mkdir(path.join(dir, 'experts'), { recursive: true });
    await fs.writeFile(
      path.join(dir, 'experts', 'db-consistency.json'),
      JSON.stringify({
        name: '数据库一致性专家',
        role: '数据库事务与索引评审专家',
        focus: '审查事务边界、WAL 落盘与迁移回滚',
        methodology: '先画所有写入路径与锁序，再核验崩溃恢复',
        checklist: ['原子写与 WAL', '零停机迁移'],
        skills: ['db-audit'],
      }),
      'utf8',
    );
    await fs.writeFile(
      path.join(dir, 'experts', 'arch-reviewer.json'),
      JSON.stringify({
        id: 'arch-reviewer',
        name: '定制架构严审专家',
        role: '定制架构专家',
        focus: '定制侧重点',
      }),
      'utf8',
    );

    const reg = loadExpertRegistry({ dataDir: dir });
    assert.equal(BUILTIN_EXPERTS.length, 5);
    assert.equal(reg.size, 6);
    assert.equal(reg.get('db-consistency').source, 'custom');
    assert.equal(reg.get('db-consistency').overridesBuiltin, false);
    assert.equal(reg.get('arch-reviewer').name, '定制架构严审专家');
    assert.equal(reg.get('arch-reviewer').overridesBuiltin, true);

    // 2. SKILL.md 解析（含多行 YAML description）+ 自动发现 + 预算截断 + 凭据文件安全拒绝
    const skillRoot = path.join(dir, 'skills-root');
    const skillDir = path.join(skillRoot, 'db-audit');
    await fs.mkdir(skillDir, { recursive: true });
    const longBody = '# 数据库审计方法论\n\n' + '核心检查步骤：检查原子写盘与索引基线。\n'.repeat(180);
    await fs.writeFile(
      path.join(skillDir, 'SKILL.md'),
      `---\nname: db-audit\ndescription: >-\n  Verify atomic writes,\n  crash recovery, and lock ordering.\n---\n\n${longBody}`,
      'utf8',
    );
    const unsafeEnv = path.join(dir, '.env');
    await fs.writeFile(unsafeEnv, 'API_KEY=SHOULD_NEVER_BE_READ\n', 'utf8');
    const unsafeToken = path.join(dir, 'token.txt');
    await fs.writeFile(unsafeToken, 'SUPER_SECRET_TOKEN\n', 'utf8');

    const parsed = parseSkillMarkdown(`---\nname: demo\ndescription: >-\n  line1\n  line2\n---\n# Title\nBody`);
    assert.equal(parsed.name, 'demo');
    assert.equal(parsed.description, 'line1 line2');
    assert.ok(parsed.body.includes('# Title'));

    const discovered = discoverLocalSkills({ skillRoots: [skillRoot], includeDefaultRoots: false });
    assert.equal(discovered.skills.length, 1);
    assert.equal(discovered.skills[0].skillId, 'db-audit');

    const res = resolveSkills({
      refs: ['db-audit', 'non-existent-skill', unsafeEnv, unsafeToken],
      skillRoots: [skillRoot],
      includeDefaultRoots: false,
      inlineMode: 'summary',
      maxCharsPerSkill: 500,
    });
    assert.equal(res.resolved.length, 1);
    assert.equal(res.resolved[0].name, 'db-audit');
    assert.equal(res.resolved[0].truncated, true);
    assert.ok(res.resolved[0].inlinedChars <= 500);
    assert.equal(res.missing.length, 1);
    assert.equal(res.missing[0].ref, 'non-existent-skill');
    assert.equal(res.rejected.length, 2, '.env 与 token.txt 必须被安全策略拒绝');
    assert.equal(JSON.stringify(res).includes('SHOULD_NEVER_BE_READ'), false);
    assert.equal(JSON.stringify(res).includes('SUPER_SECRET_TOKEN'), false);

    // 3. findings 标准化（对象别名 + 字符串容错）
    const findings = normalizeFindings([
      { severity: 'p0', category: 'security', title: '越权读取', file: 'index.mjs:12', desc: '缺少回环检查', fix: '加回环闸门' },
      '普通字符串发现自动归一化',
    ]);
    assert.equal(findings.length, 2);
    assert.equal(findings[0].severity, 'critical');
    assert.equal(findings[0].location, 'index.mjs:12');
    assert.equal(findings[1].severity, 'medium');
    const sum = summarizeFindings(findings);
    assert.deepEqual(sum, { total: 2, critical: 1, high: 0, medium: 1, low: 0, info: 0 });
  } finally {
    await fs.rm(dir, { recursive: true, force: true });
  }
});

test('End-to-end AI expert blind_then_debate: skill preload, strictSkills, critical finding opens debate & claims, reportBody anti-amnesia fallback', async () => {
  const dir = await makeTempDir('cm-exp-e2e-');
  const swDir = path.join(dir, 'swarm');
  const cmDir = path.join(dir, 'committee');
  const skillRoot = path.join(dir, 'skills');
  const prompts = [];
  let swarm;
  let orch;
  try {
    await fs.mkdir(path.join(skillRoot, 'arch-check'), { recursive: true });
    await fs.mkdir(path.join(skillRoot, 'sec-redteam'), { recursive: true });
    await fs.writeFile(
      path.join(skillRoot, 'arch-check', 'SKILL.md'),
      '---\nname: arch-check\ndescription: State machine invariant review\n---\n# 架构核验\n必须核对全部状态机死胡同与锁释放路径。',
      'utf8',
    );
    await fs.writeFile(
      path.join(skillRoot, 'sec-redteam', 'SKILL.md'),
      '---\nname: sec-redteam\ndescription: Red-team isolation audit\n---\n# 安全红队\n必须核查密封期字段泄漏与路径穿越。',
      'utf8',
    );

    swarm = new SwarmManager({ dataDir: swDir, adapters: createMockAdapters(prompts), enableMonitor: false });
    await swarm.init();
    orch = new CommitteeOrchestrator({
      dataDir: cmDir,
      getSwarm: () => swarm,
      coalesceMs: 0,
      requireActorToken: true,
      skillRoots: [skillRoot],
      includeDefaultSkillRoots: false,
    });
    await orch.init();

    // 1. 不存在的专家名必须报错拦截
    const badExp = await orch.convene({
      topic: '无效专家校验',
      question: '测试',
      members: [
        { id: 'm1', expert: 'no-such-expert', host: 'antigravity', model: 'claude-opus-5-5-high' },
        { id: 'm2', expert: 'security-auditor', host: 'dsh', provider: 'mock', model: 'm-fast' },
      ],
    });
    assert.equal(badExp.ok, false);
    assert.equal(badExp.code, 'UNKNOWN_EXPERT');

    // 2. strictSkills=true 拦住缺失技能
    const badSkill = await orch.convene({
      topic: '严格技能校验',
      question: '测试',
      strictSkills: true,
      members: [
        { id: 'm1', expert: 'arch-reviewer', skills: ['missing-skill-xyz'], host: 'antigravity', model: 'claude-opus-5-5-high' },
        { id: 'm2', expert: 'security-auditor', host: 'dsh', provider: 'mock', model: 'm-fast' },
      ],
    });
    assert.equal(badSkill.ok, false);
    assert.equal(badSkill.code, 'SKILL_NOT_FOUND');

    // 3. 异构模型 × 异种专家技能正式召集（blind_then_debate，autoSkipOnCompatibleLimited 默认 true）
    const conv = await orch.convene({
      topic: '网关鉴权与并发锁重构方案评审',
      question: '该方案是否存在架构死锁或安全泄密盲区？',
      deliberationMode: 'blind_then_debate',
      members: [
        { id: 'opus-arch', expert: 'arch-reviewer', skills: ['arch-check'], host: 'antigravity', model: 'claude-opus-5-5-high' },
        { id: 'ds-sec', expert: 'security-auditor', skills: ['sec-redteam'], host: 'dsh', provider: 'mock', model: 'deepseek-v4.1-flash' },
      ],
    });
    assert.equal(conv.ok, true);
    assert.equal(conv.phase, 'DELIBERATING');
    assert.equal(conv.expertsAttached.length, 2);

    // 验证任务包已内嵌专家方法论、必查清单、真实预加载的 SKILL.md 正文与双层交卷格式
    const archPrompt = prompts.find((p) => p.title && p.title.includes('opus-arch'))?.prompt || '';
    const secPrompt = prompts.find((p) => p.title && p.title.includes('ds-sec'))?.prompt || '';
    assert.ok(archPrompt.includes('AI 专家评审身份：架构与边界严审专家'));
    assert.ok(archPrompt.includes('必须核对全部状态机死胡同与锁释放路径'));
    assert.ok(archPrompt.includes('reportBody'));
    assert.ok(secPrompt.includes('AI 专家评审身份：安全与红队审计专家'));
    assert.ok(secPrompt.includes('必须核查密封期字段泄漏与路径穿越'));

    const tokArch = conv.dispatched.find((d) => d.memberId === 'opus-arch').actorToken;
    const tokSec = conv.dispatched.find((d) => d.memberId === 'ds-sec').actorToken;

    // 4. 两位专家均投 limited（无 blockers），但安全专家报出 1 条 critical finding + 5000 字长报告（且未填 rationale）
    const longSecReport = '# 安全红队深度评审报告\n\nUNIQUE_LONG_REPORT_ANCHOR_MARKER\n\n' + '详细攻击链推演与修复清单。\n'.repeat(300);
    const r1 = await orch.submitReport({
      committeeId: conv.committeeId,
      memberId: 'opus-arch',
      actorToken: tokArch,
      vote: 'limited',
      opinion: '架构总体可行，需补全写域锁超时回收与回滚幂等。',
      conditions: ['补全锁超时回收'],
      confidence: 'high',
      findings: [
        { severity: 'high', category: 'concurrency', title: '异常分支未释放写域锁', location: 'lib/dag.mjs:88', detail: '节点异常退出时未唤醒等待队列', suggestion: '在 catch 中调用 releaseWriteLock' },
      ],
      reportBody: '# 架构评审完整报告\n\n1. 状态机核查...\n2. 并发写域锁分析...',
      artifacts: ['docs/arch-notes.md'],
    });
    assert.equal(r1.ok, true);
    assert.equal(r1.sealed, true);

    // 密封期内 readReports 必须返回 REPORT_SEALED
    const sealedRead = await orch.readReports({ committeeId: conv.committeeId });
    assert.equal(sealedRead.ok, false);
    assert.equal(sealedRead.code, 'REPORT_SEALED');

    const r2 = await orch.submitReport({
      committeeId: conv.committeeId,
      memberId: 'ds-sec',
      actorToken: tokSec,
      vote: 'limited',
      opinion: '发现高危越权读取路径，需先加回环与密封校验。',
      conditions: ['专家报告接口强制回环与密封检查'],
      confidence: 'high',
      findings: [
        { severity: 'critical', category: 'security', title: '密封期报告侧车可被直读', location: 'index.mjs:590', detail: '未校验 isIdentityRevealed 导致提前泄密', suggestion: '加 403 REPORT_SEALED 拦截' },
      ],
      reportBody: longSecReport,
    });
    assert.equal(r2.ok, true);

    // 因为存在 critical finding，即使全员 limited 也必须触发 DISCUSSING，绝不短路跳过！
    const stDisc = orch.getStatus(conv.committeeId, { redactSealed: false });
    assert.equal(stDisc.phase, 'DISCUSSING');
    assert.ok(stDisc.discussion.gate.triggers.includes('has_critical_finding'));
    // high & critical findings 均自动登记进 Claim 注册表
    const findingClaims = stDisc.discussion.claims.filter((c) => c.kind === 'finding');
    assert.equal(findingClaims.length, 2, 'critical 与 high 级 finding 应自动进入 Claim 注册表');

    // 验证讨论轮安全专家虽然没填 rationale，但自动回退加载了自己的 reportBody 前 3000 字防失忆；且匿名卡片含结构化 finding
    const secDiscPrompt = prompts.filter((p) => p.kind === 'followup' || (p.title && p.title.includes('ds-sec'))).slice(-1)[0]?.prompt || '';
    assert.ok(secDiscPrompt.includes('UNIQUE_LONG_REPORT_ANCHOR_MARKER'), '未填 rationale 时应自动摘录 reportBody 防跨轮失忆');
    assert.ok(secDiscPrompt.includes('专家结构化发现'), '讨论匿名卡片应附带结构化 findings 供跨专家交叉质询');
    assert.ok(secDiscPrompt.includes('异常分支未释放写域锁'), '架构专家的高危 finding 应对安全专家可见以打破盲区');

    // 5. 推进完 1 轮讨论 + 终投 -> AWAITING_USER -> 匿名读取报告 -> DECIDED -> 实名读取报告
    const rawC = orch.getCommitteeSnapshotRaw(conv.committeeId).committee;
    const d1Res = await orch.sealRound({ committeeId: conv.committeeId, forceAdvance: true });
    assert.equal(d1Res.ok, true);
    assert.equal(orch.getCommitteeSnapshotRaw(conv.committeeId).committee.phase, 'FINAL_VOTING');

    // 终投提交
    const finSnap = orch.getCommitteeSnapshotRaw(conv.committeeId).committee;
    const finTok1 = orch._issueActorToken(finSnap, { actorId: 'opus-arch', role: 'member', phase: 'FINAL_VOTING', round: 1 });
    const finTok2 = orch._issueActorToken(finSnap, { actorId: 'ds-sec', role: 'member', phase: 'FINAL_VOTING', round: 1 });
    await orch.submitReport({
      committeeId: conv.committeeId,
      memberId: 'opus-arch',
      actorToken: finTok1,
      vote: 'limited',
      opinion: '认同安全专家补充，合并条件后有限同意。',
      conditions: ['补全锁超时回收', '报告接口强制密封校验'],
      findings: [{ severity: 'high', title: '写域锁异常路径释放', detail: '需补 catch 释放' }],
      reportBody: '# 终投架构报告\n\n已吸收安全视角。',
    });
    await orch.submitReport({
      committeeId: conv.committeeId,
      memberId: 'ds-sec',
      actorToken: finTok2,
      vote: 'limited',
      opinion: '补齐两项硬条件后可放行。',
      conditions: ['报告接口强制密封校验'],
      reportBody: longSecReport,
    });

    assert.equal(orch.getCommitteeSnapshotRaw(conv.committeeId).committee.phase, 'AWAITING_USER');

    // AWAITING_USER：书记通过 readReports 可看完整报告但严格匿名，无 memberId / host / model / reportBodyPath
    const anonReports = await orch.readReports({ committeeId: conv.committeeId, roundKind: 'final' });
    assert.equal(anonReports.ok, true);
    assert.equal(anonReports.identityRevealed, false);
    assert.equal(anonReports.reports.length, 2);
    for (const r of anonReports.reports) {
      assert.equal(r.memberId, undefined, 'AWAITING_USER 阶段不得暴露 memberId');
      assert.equal(r.model, undefined, 'AWAITING_USER 阶段不得暴露 model');
      assert.equal(r.reportBodyPath, undefined, '任何阶段不得暴露 reportBodyPath');
      assert.ok(r.alias.startsWith('委员 '));
      assert.ok(r.reportBody.length > 10);
    }
    assert.ok(anonReports.reports.some((r) => r.reportBody.includes('UNIQUE_LONG_REPORT_ANCHOR_MARKER') && r.reportBodyChars > 3500));

    // DECIDED 前禁止用真实 memberId 探测去匿名化
    const probeByRealId = await orch.readReports({ committeeId: conv.committeeId, memberId: 'ds-sec' });
    assert.equal(probeByRealId.ok, false);
    assert.equal(probeByRealId.code, 'REPORT_NOT_FOUND');

    // 用户拍板进入 DECIDED 后实名可读，仍不暴露私有绝对路径
    const dec = await orch.userDecide({ committeeId: conv.committeeId, decision: 'approve', note: '按两位专家条件执行' });
    assert.equal(dec.ok, true);
    assert.equal(dec.phase, 'DECIDED');

    const revealedReports = await orch.readReports({ committeeId: conv.committeeId, memberId: 'ds-sec', roundKind: 'final' });
    assert.equal(revealedReports.ok, true);
    assert.equal(revealedReports.identityRevealed, true);
    assert.equal(revealedReports.report.memberId, 'ds-sec');
    assert.equal(revealedReports.report.expertId, 'security-auditor');
    assert.equal(revealedReports.report.reportBodyPath, undefined);
    assert.ok(revealedReports.report.reportBody.includes('UNIQUE_LONG_REPORT_ANCHOR_MARKER'));
    assert.ok(rawC.committeeId === conv.committeeId);
  } finally {
    if (orch) orch.dispose();
    if (swarm) swarm.dispose();
    await fs.rm(dir, { recursive: true, force: true });
  }
});

test('Red team HTTP & MCP security for expert reports: zero leak of findings/reportBody/reportBodyPath before DECIDED and loopback gate enforced', async () => {
  const dir = await makeTempDir('cm-exp-redteam-');
  const routes = new Map();
  const tools = new Map();
  const events = new EventEmitter();
  let disposeFn = null;
  let swarm;

  try {
    swarm = new SwarmManager({ dataDir: path.join(dir, 'swarm'), adapters: createMockAdapters(), enableMonitor: false });
    await swarm.init();

    const ctx = {
      pluginDataDir: path.join(dir, 'committee'),
      getService: (name) => (name === 'swarm' ? swarm : null),
      emit: (ev, payload) => events.emit(ev, { type: ev, payload }),
      on: (ev, fn) => { events.on(ev, fn); return () => events.off(ev, fn); },
      log: () => {},
      registerService: () => {},
      registerMcpTool: (def) => tools.set(def.name, def),
      registerRoute: (method, pattern, handler) => routes.set(`${method} ${pattern}`, handler),
      onDispose: (fn) => { disposeFn = fn; },
    };

    await activate(ctx);
    assert.ok(tools.has('committee_experts'));
    assert.ok(tools.has('committee_read_reports'));
    assert.ok(routes.has('GET /api/p/agent-committee/experts'));
    assert.ok(routes.has('GET /api/p/agent-committee/committees/:id/reports/:memberId'));

    // 1. /experts 回环闸门 + 无本机路径泄露
    const lanExp = await invokeRoute(routes.get('GET /api/p/agent-committee/experts'), { ip: '192.168.1.50' });
    assert.equal(lanExp.status, 403);
    const localExp = await invokeRoute(routes.get('GET /api/p/agent-committee/experts'), { ip: '127.0.0.1' });
    assert.equal(localExp.status, 200);
    assert.ok(localExp.json().totalExperts >= 5);
    assert.equal(localExp.body.includes(os.homedir()), false, '公开 /experts 路由不得暴露本机绝对目录');

    // 2. 注入金丝雀到未封轮和 AWAITING_USER 阶段，检验零泄露
    const canary = 'EXPERT_CANARY_' + crypto.randomBytes(4).toString('hex');
    const conv = await tools.get('committee_convene').handler({
      topic: '红队脱敏校验',
      question: '测试',
      members: [
        { id: 'exp-a', expert: 'arch-reviewer', host: 'antigravity', model: 'pro' },
        { id: 'exp-b', expert: 'security-auditor', host: 'dsh', provider: 'mock', model: 'fast' },
      ],
    });
    assert.equal(conv.ok, true);
    const tokA = conv.dispatched.find((d) => d.memberId === 'exp-a').actorToken;
    const tokB = conv.dispatched.find((d) => d.memberId === 'exp-b').actorToken;

    await tools.get('committee_report').handler({
      committeeId: conv.committeeId,
      memberId: 'exp-a',
      actorToken: tokA,
      vote: 'limited',
      opinion: `op-${canary}`,
      conditions: [`cond-${canary}`],
      findings: [{ severity: 'high', title: `find-${canary}`, detail: `detail-${canary}` }],
      reportBody: `# body-${canary}\n内容正文`,
      artifacts: [`art-${canary}.md`],
    });

    // 密封期（DELIBERATING）：所有 HTTP 路由与 MCP read_reports 一律零泄露
    const hStatusSealed = await invokeRoute(routes.get('GET /api/p/agent-committee/committees/:id'), { params: { id: conv.committeeId } });
    const hGraphSealed = await invokeRoute(routes.get('GET /api/p/agent-committee/committees/:id/graph'), { params: { id: conv.committeeId } });
    const hRepSealed = await invokeRoute(routes.get('GET /api/p/agent-committee/committees/:id/reports/:memberId'), { params: { id: conv.committeeId, memberId: 'exp-a' } });
    assert.equal(hStatusSealed.body.includes(canary), false);
    assert.equal(hGraphSealed.body.includes(canary), false);
    assert.equal(hRepSealed.status, 403);
    assert.equal(hRepSealed.json().code, 'REPORT_SEALED');

    // 第二位交票进入 AWAITING_USER：HTTP 公开面仍禁止直读报告（403）
    await tools.get('committee_report').handler({
      committeeId: conv.committeeId,
      memberId: 'exp-b',
      actorToken: tokB,
      vote: 'approve',
      opinion: '通过',
    });
    const hRepPreDecided = await invokeRoute(routes.get('GET /api/p/agent-committee/committees/:id/reports/:memberId'), { params: { id: conv.committeeId, memberId: 'exp-a' } });
    assert.equal(hRepPreDecided.status, 403);
    assert.equal(hRepPreDecided.json().code, 'REPORT_SEALED');
    const hGraphPreDecided = await invokeRoute(routes.get('GET /api/p/agent-committee/committees/:id/graph'), { params: { id: conv.committeeId } });
    assert.equal(hGraphPreDecided.body.includes(`find-${canary}`), false, 'AWAITING_USER 阶段 /graph 不得泄露逐委员 findings');
    assert.equal(hGraphPreDecided.body.includes(`detail-${canary}`), false, 'AWAITING_USER 阶段 /graph 不得泄露逐委员 finding 详情');
    assert.equal(hGraphPreDecided.body.includes(`body-${canary}`), false, 'AWAITING_USER 阶段 /graph 不得泄露逐委员 reportBody');
    assert.equal(hGraphPreDecided.body.includes(`art-${canary}`), false, 'AWAITING_USER 阶段 /graph 不得泄露逐委员 artifacts');
    assert.equal(hGraphPreDecided.body.includes('exp-a'), false, 'AWAITING_USER 阶段 /graph（含 board 封轮公示）不得泄露真实 memberId');

    // DECIDED 后：非回环仍 403，回环可读完整专家报告，且不含本机绝对路径
    await tools.get('committee_user_decide').handler({ committeeId: conv.committeeId, decision: 'approve' });
    const lanRep = await invokeRoute(routes.get('GET /api/p/agent-committee/committees/:id/reports/:memberId'), {
      params: { id: conv.committeeId, memberId: 'exp-a' },
      ip: '10.0.0.9',
    });
    assert.equal(lanRep.status, 403);

    const okRep = await invokeRoute(routes.get('GET /api/p/agent-committee/committees/:id/reports/:memberId'), {
      params: { id: conv.committeeId, memberId: 'exp-a' },
      ip: '127.0.0.1',
    });
    assert.equal(okRep.status, 200);
    const repData = okRep.json();
    assert.equal(repData.ok, true);
    assert.equal(repData.report.expertId, 'arch-reviewer');
    assert.ok(repData.report.reportBody.includes(`body-${canary}`));
    assert.equal(repData.report.findings[0].title, `find-${canary}`);
    assert.equal(okRep.body.includes('reportBodyPath'), false, 'HTTP 报告接口不得输出 reportBodyPath');
    assert.equal(okRep.body.includes(dir), false, 'HTTP 报告接口不得输出服务器临时绝对目录');

    // DECIDED 后 /graph 也带上专家元信息与 findingsSummary，无私有路径
    const hGraphDecided = await invokeRoute(routes.get('GET /api/p/agent-committee/committees/:id/graph'), { params: { id: conv.committeeId } });
    assert.equal(hGraphDecided.status, 200);
    const gj = hGraphDecided.json();
    assert.equal(gj.committee.members.find((m) => m.id === 'exp-a').expertId, 'arch-reviewer');
    assert.equal(gj.deliberation.reports['exp-a'].findingsSummary.high, 1);
    assert.equal(hGraphDecided.body.includes('reportBodyPath'), false);
  } finally {
    if (disposeFn) disposeFn();
    if (swarm) swarm.dispose();
    await fs.rm(dir, { recursive: true, force: true });
  }
});
