import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { SwarmManager } from '../soul-swarm/lib/swarm-manager.mjs';
import { CommitteeOrchestrator } from '../agent-committee/lib/orchestrator.mjs';
import { validateAndBuildDag, acquireWriteLock, releaseWriteLock, refreshDagReadiness } from '../agent-committee/lib/dag.mjs';

function createMockAdapters() {
  const calls = [];
  const sessions = new Map();
  const dsh = {
    name: 'dsh',
    capabilities: { create: true, followup: true, steer: true, cancel: true, dispose: true, scopedTools: true, freeParking: true },
    isOnline: () => true,
    async spawn(spec) {
      calls.push({ op: 'dsh.spawn', sessionId: spec.sessionId, preset: spec.preset, tools: (spec.tools || []).map((t) => t.name) });
      sessions.set(spec.sessionId, { status: 'running', lastError: null, live: true });
      return { ok: true, host: 'dsh', sessionId: spec.sessionId, delivered: Boolean(spec.prompt) };
    },
    async followup(arg) {
      calls.push({ op: 'dsh.followup', sessionId: arg.sessionId, textHead: String(arg.text || '').slice(0, 80) });
      const s = sessions.get(arg.sessionId);
      if (s) s.status = 'running';
      return { ok: true, delivered: true };
    },
    async steer(arg) {
      calls.push({ op: 'dsh.steer', sessionId: arg.sessionId });
      return { ok: true, delivered: true };
    },
    async cancel(arg) {
      calls.push({ op: 'dsh.cancel', sessionId: arg.sessionId });
      return { ok: true, cancelled: true };
    },
    async dispose(arg) {
      calls.push({ op: 'dsh.dispose', sessionId: arg.sessionId });
      sessions.delete(arg.sessionId);
      return { ok: true };
    },
    async probeStatus({ sessionId }) {
      const s = sessions.get(sessionId);
      return s ? { ok: true, ...s } : { ok: true, live: false, status: 'offline', lastError: null };
    },
    disposeAll() {},
  };
  const antigravity = {
    name: 'antigravity',
    capabilities: { create: true, followup: false, steer: false, cancel: false, dispose: true, scopedTools: false, freeParking: false },
    isOnline: () => true,
    async spawn(spec) {
      const sid = 'agy-' + Math.random().toString(36).slice(2, 10);
      calls.push({ op: 'agy.spawn', sid, model: spec.model, title: spec.title });
      sessions.set(sid, { status: 'RUN_STATE_RUNNING', lastError: null, live: true });
      return { ok: true, host: 'antigravity', sessionId: sid, delivered: Boolean(spec.prompt) };
    },
    async followup() { return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' }; },
    async steer() { return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' }; },
    async cancel() { return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' }; },
    async dispose(arg) {
      calls.push({ op: 'agy.dispose', sessionId: arg.sessionId, archive: arg.archive });
      sessions.delete(arg.sessionId);
      return { ok: true, archived: true };
    },
    async probeStatus({ sessionId }) {
      const s = sessions.get(sessionId);
      return s ? { ok: true, ...s } : { ok: true, live: false, status: 'RUN_STATE_IDLE', lastError: null };
    },
    disposeAll() {},
  };
  const external = {
    name: 'external',
    capabilities: { create: false, followup: false, steer: false, cancel: false, dispose: true, scopedTools: false, freeParking: true },
    isOnline: () => true,
    async spawn(spec) { return { ok: true, host: 'external', sessionId: spec.sessionId || 'ext', delivered: false }; },
    async followup() { return { ok: true, delivered: false, queuedForPoll: true }; },
    async steer() { return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' }; },
    async cancel() { return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' }; },
    async dispose() { return { ok: true }; },
    async probeStatus() { return { ok: true, live: true, status: 'waiting', lastError: null }; },
    disposeAll() {},
  };
  return { adapters: { dsh, antigravity, soul: dsh, external }, calls, sessions };
}

test('DAG validator detects cycles, missing deps, and enforces writeScope prefix locks', () => {
  const cyc = validateAndBuildDag({
    committeeId: 'cm_1',
    validMemberIds: ['m1'],
    nodes: [
      { id: 'a', title: 'A', ownerMember: 'm1', dependsOn: ['b'] },
      { id: 'b', title: 'B', ownerMember: 'm1', dependsOn: ['a'] },
    ],
  });
  assert.equal(cyc.ok, false);
  assert.equal(cyc.code, 'DAG_CYCLE_DETECTED');

  const miss = validateAndBuildDag({
    committeeId: 'cm_1',
    validMemberIds: ['m1'],
    nodes: [{ id: 'a', title: 'A', ownerMember: 'm1', dependsOn: ['ghost'] }],
  });
  assert.equal(miss.ok, false);
  assert.equal(miss.code, 'MISSING_DEPENDENCY');

  const ok = validateAndBuildDag({
    committeeId: 'cm_1',
    validMemberIds: ['m1', 'm2'],
    nodes: [
      { id: 'api', title: 'API', ownerMember: 'm1', writeScope: ['src/api/'] },
      { id: 'api-auth', title: 'Auth', ownerMember: 'm2', writeScope: ['src/api/auth.mjs'] },
      { id: 'ui', title: 'UI', ownerMember: 'm2', writeScope: ['src/ui/'] },
      { id: 'audit', title: 'Audit', ownerMember: 'm1', readOnly: true },
      { id: 'merge', title: 'Merge', ownerMember: 'm1', dependsOn: ['api', 'ui'], writeScope: ['src/index.mjs'] },
    ],
  });
  assert.equal(ok.ok, true);
  assert.equal(ok.dag.writeScopeWarnings.length, 1);
  assert.deepEqual(ok.dag.writeScopeWarnings[0].nodes, ['api', 'api-auth']);

  const nApi = ok.dag.nodes.find((n) => n.id === 'api');
  const nAuth = ok.dag.nodes.find((n) => n.id === 'api-auth');
  const nUi = ok.dag.nodes.find((n) => n.id === 'ui');
  const nAudit = ok.dag.nodes.find((n) => n.id === 'audit');

  assert.equal(acquireWriteLock(ok.dag, nApi).ok, true);
  assert.equal(acquireWriteLock(ok.dag, nUi).ok, true);
  assert.equal(acquireWriteLock(ok.dag, nAudit).ok, true);
  // api-auth 与 api 写域重叠必须被锁住
  const locked = acquireWriteLock(ok.dag, nAuth);
  assert.equal(locked.ok, false);
  assert.equal(locked.code, 'WRITE_SCOPE_LOCKED');
  assert.equal(nAuth.status, 'waiting_lock');

  // 释放 api 锁并标记 api/ui verified 后，api-auth 和 merge 必须同时解锁为 ready
  releaseWriteLock(ok.dag, 'api');
  releaseWriteLock(ok.dag, 'ui');
  nApi.status = 'verified';
  nUi.status = 'verified';
  const newly = refreshDagReadiness(ok.dag).map((n) => n.id).sort();
  assert.deepEqual(newly, ['api-auth', 'merge']);
});

test('Full 3-tier cross-host committee lifecycle (Neon chair -> AGY/DSH members -> DSH engineers)', async () => {
  const tmpDir = await fs.mkdtemp(path.join(os.tmpdir(), 'committee-v03-'));
  try {
    const { adapters, calls } = createMockAdapters();
    const swarm = new SwarmManager({
      dataDir: path.join(tmpDir, 'swarm'),
      adapters,
      monitorIntervalMs: 0,
    });
    await swarm.init();

    const orch = new CommitteeOrchestrator({
      dataDir: path.join(tmpDir, 'committee'),
      getSwarm: () => swarm,
      coalesceMs: 0,
      defaultCwd: '/workspace/test-repo',
    });
    await orch.init();

    // 1. 召集委员会：书记 gemini4-neon (external)，委员 A 分阶段混编（审议用 AGY pro，执行切 DSH），委员 B 全程 DSH
    const conv = await orch.convene({
      topic: '三级编排架构验证',
      context: '验证跨宿主混编与三级闭环',
      question: '是否按模块并行开发并通过写域锁隔离？',
      chair: { id: 'chair-neon', host: 'external', model: 'gemini4-neon' },
      members: [
        {
          id: 'arch',
          reviewHost: 'antigravity',
          reviewModel: 'pro',
          execHost: 'dsh',
          execProvider: 'provider-a',
          execModel: 'deepseek-v4.1-flash',
          role: '架构委员',
        },
        {
          id: 'impl',
          host: 'dsh',
          provider: 'provider-b',
          model: 'deepseek-v4-1-flash',
          role: '工程委员',
        },
      ],
    });
    assert.equal(conv.ok, true);
    assert.equal(conv.phase, 'DELIBERATING');
    const cid = conv.committeeId;
    assert.equal(calls.filter((c) => c.op === 'agy.spawn').length, 1);
    assert.equal(calls.filter((c) => c.op === 'dsh.spawn').length, 1);

    // 2. 第 1 轮盲审：limited 不带 conditions 必须被拒
    const badLim = await orch.submitReport({ committeeId: cid, memberId: 'arch', opinion: '缺锁', vote: 'limited' });
    assert.equal(badLim.ok, false);
    assert.equal(badLim.code, 'CONDITIONS_REQUIRED');

    const r1a = await orch.submitReport({ committeeId: cid, memberId: 'arch', opinion: '需加写域锁', vote: 'limited', conditions: ['强制声明 writeScope'] });
    assert.equal(r1a.ok, true);
    assert.equal(r1a.allSubmitted, false);
    // AGY 委员交完 one-shot 票后自动归档
    assert.equal(calls.filter((c) => c.op === 'agy.dispose').length, 1);

    const r1b = await orch.submitReport({ committeeId: cid, memberId: 'impl', opinion: '同意思路', vote: 'approve' });
    assert.equal(r1b.ok, true);
    assert.equal(r1b.allSubmitted, true);
    assert.equal(r1b.phase, 'AWAITING_USER');
    assert.equal(r1b.tally.tally.outcome, 'passed');

    // 3. 书记开启第 2 轮复核（验证 DSH 委员复用会话 followup，AGY 委员重开 one-shot）
    const nextR = await orch.chairVote({ committeeId: cid, action: 'next_round' });
    assert.equal(nextR.ok, true);
    assert.equal(nextR.round, 2);
    assert.equal(calls.filter((c) => c.op === 'agy.spawn').length, 2);
    assert.equal(calls.filter((c) => c.op === 'dsh.followup').length, 1);

    await orch.submitReport({ committeeId: cid, memberId: 'arch', opinion: '条件已采纳，同意', vote: 'approve' });
    await orch.submitReport({ committeeId: cid, memberId: 'impl', opinion: '同意', vote: 'approve' });

    // 未经用户批准，禁止直接提交 DAG
    const earlyDag = await orch.planDag({
      committeeId: cid,
      nodes: [{ id: 'n1', title: 'T1', ownerMember: 'arch', writeScope: ['src/a/'] }],
    });
    assert.equal(earlyDag.ok, false);
    assert.equal(earlyDag.code, 'WRONG_PHASE');

    // 4. 用户批准 → 规划 3 节点 DAG → 启动三级执行
    const ud = await orch.userDecide({ committeeId: cid, decision: 'approve', note: '批准开干' });
    assert.equal(ud.ok, true);
    assert.equal(ud.phase, 'DECIDED');

    const dagPlan = await orch.planDag({
      committeeId: cid,
      nodes: [
        { id: 'n-core', title: '核心模块', ownerMember: 'arch', writeScope: ['src/core/'] },
        { id: 'n-core2', title: '核心补丁', ownerMember: 'arch', writeScope: ['src/core/patch.mjs'] },
        { id: 'n-ui', title: '看板界面', ownerMember: 'impl', writeScope: ['src/ui/'] },
        { id: 'n-int', title: '集成联调', ownerMember: 'impl', dependsOn: ['n-core', 'n-ui'], writeScope: ['src/index.mjs'] },
      ],
    });
    assert.equal(dagPlan.ok, true);
    assert.equal(dagPlan.phase, 'DAG_READY');
    assert.equal(dagPlan.dag.writeScopeWarnings.length, 1);

    const started = await orch.startDag({ committeeId: cid });
    assert.equal(started.ok, true);
    assert.equal(started.phase, 'EXECUTING');
    // arch 委员在执行阶段必须自动切到 execHost='dsh'
    assert.equal(started.activatedMembers.find((m) => m.memberId === 'arch').host, 'dsh');

    // 5. 权责隔离验证：impl 委员越权派发 arch 名下节点必须报 FORBIDDEN_SCOPE
    const forbidden = await orch.dispatchNode({ committeeId: cid, memberId: 'impl', nodeId: 'n-core' });
    assert.equal(forbidden.ok, false);
    assert.equal(forbidden.code, 'FORBIDDEN_SCOPE');

    // 6. 并行派发 n-core 与 n-ui；尝试同时派发写域冲突的 n-core2 必须被 writeScope 锁拦截
    const dCore = await orch.dispatchNode({ committeeId: cid, memberId: 'arch', nodeId: 'n-core' });
    assert.equal(dCore.ok, true);
    const dUi = await orch.dispatchNode({ committeeId: cid, memberId: 'impl', nodeId: 'n-ui' });
    assert.equal(dUi.ok, true);
    const dConflict = await orch.dispatchNode({ committeeId: cid, memberId: 'arch', nodeId: 'n-core2' });
    assert.equal(dConflict.ok, false);
    assert.equal(dConflict.code, 'WRITE_SCOPE_LOCKED');

    // 记录书记当前收件箱数量（校验下面局部返工绝不轰炸书记！）
    const chairInboxBefore = orch.getStatus(cid).chairInbox.length;

    // 7. 工程师提交 n-core → 委员 arch 打回局部返工 → 工程师重交 → 委员 arch 通过释放写域锁
    const rep1 = await orch.submitTaskReport({ committeeId: cid, nodeId: 'n-core', status: 'submitted', summary: '初版完成', artifacts: ['src/core/a.mjs'] });
    assert.equal(rep1.ok, true);
    const rework = await orch.reviewNode({ committeeId: cid, memberId: 'arch', nodeId: 'n-core', decision: 'rework', notes: '缺边界测试' });
    assert.equal(rework.ok, true);
    assert.equal(rework.reworkCount, 1);
    assert.equal(orch.getStatus(cid).chairInbox.length, chairInboxBefore, '局部返工绝不能打扰书记');

    await orch.submitTaskReport({ committeeId: cid, nodeId: 'n-core', status: 'submitted', summary: '补齐单测全绿', artifacts: ['src/core/a.mjs'] });
    const verCore = await orch.reviewNode({ committeeId: cid, memberId: 'arch', nodeId: 'n-core', decision: 'verified', notes: '通过' });
    assert.equal(verCore.ok, true);
    assert.ok(verCore.newlyReady.includes('n-core2'), '释放写域锁后 n-core2 自动恢复 ready');

    // 完成其余节点：n-ui, n-core2, n-int
    await orch.submitTaskReport({ committeeId: cid, nodeId: 'n-ui', status: 'submitted', summary: 'UI 完成' });
    const verUi = await orch.reviewNode({ committeeId: cid, memberId: 'impl', nodeId: 'n-ui', decision: 'verified' });
    assert.ok(verUi.newlyReady.includes('n-int'), 'n-core 与 n-ui 均 verified 后解锁下游 n-int');

    assert.equal((await orch.dispatchNode({ committeeId: cid, memberId: 'arch', nodeId: 'n-core2' })).ok, true);
    await orch.submitTaskReport({ committeeId: cid, nodeId: 'n-core2', status: 'submitted', summary: '补丁完成' });
    await orch.reviewNode({ committeeId: cid, memberId: 'arch', nodeId: 'n-core2', decision: 'verified' });

    assert.equal((await orch.dispatchNode({ committeeId: cid, memberId: 'impl', nodeId: 'n-int' })).ok, true);
    await orch.submitTaskReport({ committeeId: cid, nodeId: 'n-int', status: 'submitted', summary: '集成全绿' });
    const verInt = await orch.reviewNode({ committeeId: cid, memberId: 'impl', nodeId: 'n-int', decision: 'verified' });
    assert.equal(verInt.allVerified, true);

    // 全部节点完工后，书记收到 DAG_COMPLETED 汇报
    const inboxAfterDag = orch.getStatus(cid).chairInbox;
    assert.equal(inboxAfterDag[inboxAfterDag.length - 1].kind, 'DAG_COMPLETED');

    // 8. 最终一轮集体技术验收 → DONE → 解散归档
    const acc = await orch.startAcceptance({ committeeId: cid, verificationNotes: '全部单测通过' });
    assert.equal(acc.ok, true);
    assert.equal(acc.phase, 'ACCEPTANCE');
    await orch.submitReport({ committeeId: cid, memberId: 'arch', opinion: '交付达标', vote: 'approve' });
    const accEnd = await orch.submitReport({ committeeId: cid, memberId: 'impl', opinion: '验收通过', vote: 'approve' });
    assert.equal(accEnd.phase, 'DONE');

    const dis = await orch.dissolve({ committeeId: cid, reason: '项目完美交付' });
    assert.equal(dis.ok, true);
    assert.equal(dis.phase, 'CLOSED');

    orch.dispose();
    await swarm.dispose();
  } finally {
    await fs.rm(tmpDir, { recursive: true, force: true });
  }
});

test('Escalation pauses execution and notifies chair, then userDecide resumes cleanly', async () => {
  const tmpDir = await fs.mkdtemp(path.join(os.tmpdir(), 'committee-esc-'));
  try {
    const { adapters } = createMockAdapters();
    const swarm = new SwarmManager({ dataDir: path.join(tmpDir, 'swarm'), adapters, monitorIntervalMs: 0 });
    await swarm.init();
    const orch = new CommitteeOrchestrator({ dataDir: path.join(tmpDir, 'committee'), getSwarm: () => swarm, coalesceMs: 0 });
    await orch.init();

    const { committeeId: cid } = await orch.convene({
      topic: '升级恢复测试',
      question: '验证 escalate 与恢复',
      members: [
        { id: 'm1', host: 'dsh', provider: 'provider-a', model: 'deepseek-v4.1-flash' },
        { id: 'm2', host: 'dsh', provider: 'provider-b', model: 'deepseek-v4-1-flash' },
      ],
    });
    await orch.submitReport({ committeeId: cid, memberId: 'm1', opinion: 'ok', vote: 'approve' });
    await orch.submitReport({ committeeId: cid, memberId: 'm2', opinion: 'ok', vote: 'approve' });
    await orch.userDecide({ committeeId: cid, decision: 'approve' });
    await orch.planDag({ committeeId: cid, nodes: [{ id: 'n1', title: '关键改动', ownerMember: 'm1', writeScope: ['src/'] }] });
    await orch.startDag({ committeeId: cid });
    await orch.dispatchNode({ committeeId: cid, memberId: 'm1', nodeId: 'n1' });

    const esc = await orch.reviewNode({ committeeId: cid, memberId: 'm1', nodeId: 'n1', decision: 'escalate', notes: '触发 replan_if：需改底层协议' });
    assert.equal(esc.ok, true);
    assert.equal(esc.phase, 'ESCALATED');
    assert.equal(orch.getStatus(cid).chairInbox.slice(-1)[0].kind, 'ESCALATION');

    const resume = await orch.userDecide({ committeeId: cid, decision: 'approve', note: '允许改协议，继续执行' });
    assert.equal(resume.ok, true);
    assert.equal(resume.phase, 'EXECUTING');
    assert.equal(orch.getStatus(cid).dag.nodes[0].status, 'ready');

    orch.dispose();
    await swarm.dispose();
  } finally {
    await fs.rm(tmpDir, { recursive: true, force: true });
  }
});

test('Regression: scoped DSH tool handlers return plain objects, duplicate same-round votes are guarded, and unread @mentions wake on idle', async () => {
  const tmpDir = await fs.mkdtemp(path.join(os.tmpdir(), 'committee-reg-'));
  try {
    const spawnedTools = new Map();
    const sessionState = new Map();
    const followups = [];
    const dsh = {
      name: 'dsh',
      capabilities: { create: true, followup: true, steer: true, cancel: true, dispose: true, scopedTools: true, freeParking: true },
      isOnline: () => true,
      async spawn(spec) {
        sessionState.set(spec.sessionId, { live: true, status: 'running', lastError: null });
        if (Array.isArray(spec.tools)) spawnedTools.set(spec.sessionId, spec.tools);
        return { ok: true, host: 'dsh', sessionId: spec.sessionId, delivered: true };
      },
      async followup(arg) {
        followups.push(arg);
        const s = sessionState.get(arg.sessionId);
        if (s) s.status = 'running';
        return { ok: true, delivered: true };
      },
      async steer() { return { ok: true, delivered: true }; },
      async cancel() { return { ok: true, cancelled: true }; },
      async dispose(arg) { sessionState.delete(arg.sessionId); return { ok: true }; },
      async probeStatus({ sessionId }) { return { ok: true, ...(sessionState.get(sessionId) || { live: false, status: 'offline' }) }; },
      async readRecentTrace() { return { ok: true, source: 'dsh', events: [] }; },
      disposeAll() {},
    };
    const ext = {
      name: 'external',
      capabilities: { create: false, followup: false, steer: false, cancel: false, dispose: true, scopedTools: false, freeParking: true },
      isOnline: () => true,
      async spawn(spec) { return { ok: true, host: 'external', sessionId: spec.sessionId || 'ext', delivered: false }; },
      async followup() { return { ok: true, delivered: false }; },
      async steer() { return { ok: false, unsupported: true }; },
      async cancel() { return { ok: false, unsupported: true }; },
      async dispose() { return { ok: true }; },
      async probeStatus() { return { ok: true, live: true, status: 'waiting', lastError: null }; },
      async readRecentTrace() { return { ok: true, source: 'external', events: [] }; },
      disposeAll() {},
    };

    const swarm = new SwarmManager({
      dataDir: path.join(tmpDir, 'swarm'),
      adapters: { dsh, antigravity: ext, soul: dsh, external: ext },
      monitorIntervalMs: 0,
    });
    await swarm.init();
    const orch = new CommitteeOrchestrator({ dataDir: path.join(tmpDir, 'committee'), getSwarm: () => swarm, coalesceMs: 0 });
    await orch.init();

    const conv = await orch.convene({
      topic: '回归防呆测试',
      question: '验证对象返回与重复投票保护',
      members: [
        { id: 'm1', host: 'dsh', provider: 'provider-a', model: 'deepseek-v4.1-flash' },
        { id: 'm2', host: 'dsh', provider: 'provider-a', model: 'deepseek-v4.1-flash' },
      ],
    });
    const cid = conv.committeeId;
    const swId = conv.swarmId;
    const m1Rev = swarm.getStatus(swId).roster.find((m) => m.name === 'rev-m1-r1');
    const revTool = (spawnedTools.get(m1Rev.sessionId) || []).find((t) => t.name === 'committee_report');
    assert.ok(revTool, 'review member must get scoped committee_report tool');

    // 1. Scoped DSH tool handler MUST return a plain JS object (not JSON string)
    const toolRes = await revTool.handler({ opinion: '方案清晰，同意推进', vote: 'approve', confidence: 'high' });
    assert.equal(typeof toolRes, 'object');
    assert.equal(toolRes.ok, true);

    // 2. Same-round duplicate vote without overwrite:true must be idempotently guarded and preserve original vote
    const dupRes = await orch.submitReport({ committeeId: cid, memberId: 'm1', opinion: '误触发探针', vote: 'abstain' });
    assert.equal(dupRes.ok, true);
    assert.equal(dupRes.duplicate, true);
    assert.equal(dupRes.existingVote, 'approve');
    assert.equal(orch.getStatus(cid).deliberation.reports.m1.vote, 'approve');

    // 3. Unread @mention posted while a member is working must wake it once it transitions to idle
    const m2Rev = swarm.getStatus(swId).roster.find((m) => m.name === 'rev-m2-r1');
    assert.equal(m2Rev.status, 'working');
    const beforeWake = followups.filter((f) => f.sessionId === m2Rev.sessionId).length;
    await swarm.post(swId, { agent: 'chair', channel: 'general', mentions: ['rev-m2-r1'], text: '@rev-m2-r1 完成后请核查补充说明' });
    assert.equal(followups.filter((f) => f.sessionId === m2Rev.sessionId).length, beforeWake, 'should not wake while still working');
    sessionState.get(m2Rev.sessionId).status = 'idle';
    await swarm.tickAllMonitors();
    assert.equal(followups.filter((f) => f.sessionId === m2Rev.sessionId).length, beforeWake + 1, 'must auto-wake unread @mention when member becomes idle');

    // 4. Dynamic workspace cwd propagation: planDag cwd override + per-node cwd override
    await orch.submitReport({ committeeId: cid, memberId: 'm2', opinion: 'ok', vote: 'approve' });
    await orch.userDecide({ committeeId: cid, decision: 'approve' });
    const spawnCwds = [];
    const origSpawn = dsh.spawn.bind(dsh);
    dsh.spawn = async (spec) => {
      spawnCwds.push({ sessionId: spec.sessionId, cwd: spec.cwd });
      return origSpawn(spec);
    };
    await orch.planDag({
      committeeId: cid,
      cwd: 'D:/projects/repo-main',
      nodes: [
        { id: 'n-main', title: '主仓改动', ownerMember: 'm1', writeScope: ['src/'] },
        { id: 'n-sub', title: '子仓改动', ownerMember: 'm2', cwd: 'D:/projects/repo-sub', writeScope: ['pkg/'] },
      ],
    });
    await orch.startDag({ committeeId: cid });
    await orch.dispatchNode({ committeeId: cid, memberId: 'm1', nodeId: 'n-main' });
    await orch.dispatchNode({ committeeId: cid, memberId: 'm2', nodeId: 'n-sub' });
    assert.equal(spawnCwds.find((x) => x.sessionId.includes('eng-n-main'))?.cwd, 'D:/projects/repo-main');
    assert.equal(spawnCwds.find((x) => x.sessionId.includes('eng-n-sub'))?.cwd, 'D:/projects/repo-sub');

    orch.dispose();
    await swarm.dispose();
  } finally {
    await fs.rm(tmpDir, { recursive: true, force: true });
  }
});
