import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import {
  inspectEngineerTrace,
  buildSupervisionPrompt,
  trailingCycle,
} from '../soul-swarm/lib/behavior-watchdog.mjs';
import { normalizeTraceFrames } from '../soul-swarm/lib/adapters.mjs';
import { SwarmManager } from '../soul-swarm/lib/swarm-manager.mjs';
import { CommitteeOrchestrator } from '../agent-committee/lib/orchestrator.mjs';

test('huanqi algorithms detect reasoning loops and exact cycles without false positives on normal text/separators', () => {
  // 正常分隔线绝不误判周期死循环
  assert.equal(trailingCycle('标题\n' + '-'.repeat(800) + '\n结束', 512, 512), 0);
  // 精确周期重复必须命中
  const bleed = '正在尝试修复模块依赖关系并且检查导出符号。'.repeat(40);
  assert.ok(trailingCycle(bleed, 512, 512) >= 512);

  // 连续 3 步高度重复推理命中 reasoning_loop
  const baseThought = '我现在需要检查 auth.mjs 第 42 行的 token 过期时间校验逻辑，确认毫秒和秒单位是否混用，同时核对测试用例中的模拟时钟偏移问题。';
  const trace = [
    { seq: 1, kind: 'step' },
    { seq: 2, kind: 'reasoning', text: baseThought, hasOutput: true },
    { seq: 3, kind: 'step' },
    { seq: 4, kind: 'reasoning', text: baseThought + ' 再看一眼。', hasOutput: true },
    { seq: 5, kind: 'step' },
    { seq: 6, kind: 'reasoning', text: baseThought + ' 还是看一眼。', hasOutput: true },
  ];
  const v = inspectEngineerTrace({ events: trace, hostStatus: 'running' });
  assert.equal(v.triggered, true);
  assert.ok(v.signals.some((s) => s.kind === 'reasoning_loop'));

  // 连续 2 步纯空想无产出命中 reasoning_only_stall
  const v2 = inspectEngineerTrace({
    events: [
      { seq: 1, kind: 'reasoning', text: '想一步...', hasOutput: false },
      { seq: 2, kind: 'reasoning', text: '再想一步不同内容...', hasOutput: false },
    ],
    hostStatus: 'running',
  });
  assert.equal(v2.triggered, true);
  assert.ok(v2.signals.some((s) => s.kind === 'reasoning_only_stall'));
});

test('redundant testing detector catches useless re-tests while allowing normal edit->test TDD', () => {
  // 正常 TDD：改代码 -> 跑测 -> 改代码 -> 跑测（不误报！）
  const normalTdd = [
    { seq: 1, kind: 'step' },
    { seq: 2, kind: 'tool_call', name: 'edit_file', argsText: '{"Path":"src/a.mjs"}' },
    { seq: 3, kind: 'tool_result', text: 'ok', isError: false },
    { seq: 4, kind: 'step' },
    { seq: 5, kind: 'tool_call', name: 'run_shell', argsText: '{"command":"node --test test/a.test.mjs"}' },
    { seq: 6, kind: 'tool_result', text: '✖ fail 1 AssertionError', isError: true },
    { seq: 7, kind: 'step' },
    { seq: 8, kind: 'tool_call', name: 'edit_file', argsText: '{"Path":"src/a.mjs"}' },
    { seq: 9, kind: 'tool_result', text: 'ok', isError: false },
    { seq: 10, kind: 'step' },
    { seq: 11, kind: 'tool_call', name: 'run_shell', argsText: '{"command":"node --test test/a.test.mjs"}' },
    { seq: 12, kind: 'tool_result', text: 'ℹ pass 5\nℹ fail 0', isError: false },
  ];
  const okVerdict = inspectEngineerTrace({ events: normalTdd, hostStatus: 'running' });
  assert.equal(okVerdict.triggered, false, 'normal edit->test TDD must not trigger false positive');

  // 异常 1：未改代码连续跑 2 次相同测试命令
  const noEditLoop = [
    { seq: 1, kind: 'tool_call', name: 'run_shell', argsText: '{"command":"node --test test/a.test.mjs"}' },
    { seq: 2, kind: 'tool_result', text: 'ℹ pass 5\nℹ fail 0', isError: false },
    { seq: 3, kind: 'tool_call', name: 'run_shell', argsText: '{"command":"node --test test/a.test.mjs"}' },
    { seq: 4, kind: 'tool_result', text: 'ℹ pass 5\nℹ fail 0', isError: false },
  ];
  const vNoEdit = inspectEngineerTrace({ events: noEditLoop, hostStatus: 'running' });
  assert.equal(vNoEdit.triggered, true);
  assert.ok(vNoEdit.signals.some((s) => s.kind === 'redundant_testing' && s.subkind === 'test_without_edit'));

  // 异常 2：全绿后不改代码仍追加不同测试命令拖着不交报告
  const overTesting = [
    { seq: 1, kind: 'tool_call', name: 'run_shell', argsText: '{"command":"node --test test/a.test.mjs"}' },
    { seq: 2, kind: 'tool_result', text: 'ℹ pass 5\nℹ fail 0', isError: false },
    { seq: 3, kind: 'tool_call', name: 'run_shell', argsText: '{"command":"npm test -- --grep auth"}' },
    { seq: 4, kind: 'tool_result', text: '3 passed, 0 failed', isError: false },
    { seq: 5, kind: 'tool_call', name: 'run_shell', argsText: '{"command":"vitest run src/auth"}' },
    { seq: 6, kind: 'tool_result', text: 'All 3 tests passed', isError: false },
  ];
  const vOver = inspectEngineerTrace({ events: overTesting, hostStatus: 'running', config: { maxAnyTestWithoutEdit: 5 } });
  assert.equal(vOver.triggered, true);
  assert.ok(vOver.signals.some((s) => s.kind === 'redundant_testing' && s.subkind === 'over_testing_after_pass'));

  // 异常 3：连续 3 次同错测试失败（即使每次改了点无关代码）
  const repeatedFail = [];
  let s = 1;
  for (let i = 0; i < 3; i++) {
    repeatedFail.push({ seq: s++, kind: 'tool_call', name: 'edit_file', argsText: `{"Path":"src/a.mjs","n":${i}}` });
    repeatedFail.push({ seq: s++, kind: 'tool_result', text: 'ok', isError: false });
    repeatedFail.push({ seq: s++, kind: 'tool_call', name: 'run_shell', argsText: '{"command":"node --test test/a.test.mjs"}' });
    repeatedFail.push({ seq: s++, kind: 'tool_result', text: '✖ AssertionError [ERR_ASSERTION]: expected token payload userId to equal 42 at src/a.mjs:44:12', isError: true });
  }
  const vFail = inspectEngineerTrace({ events: repeatedFail, hostStatus: 'running' });
  assert.equal(vFail.triggered, true);
  assert.ok(vFail.signals.some((s) => s.kind === 'redundant_testing' && s.subkind === 'repeated_test_failure'));
});

test('Antigravity-style cadence review and silent_idle detection work and reset after report', () => {
  const manySteps = [];
  for (let i = 1; i <= 10; i++) {
    manySteps.push({ seq: i * 2 - 1, kind: 'step' });
    manySteps.push({ seq: i * 2, kind: 'tool_call', name: 'read_file', argsText: `{"path":"src/f${i}.mjs"}` });
  }
  const vCadence = inspectEngineerTrace({ events: manySteps, hostStatus: 'running', config: { maxStepsWithoutReport: 10 } });
  assert.equal(vCadence.triggered, true);
  assert.ok(vCadence.signals.some((s) => s.kind === 'cadence_overdue'));

  // 一旦调用 dag_task_report，计数清零不再触发
  manySteps.push({ seq: 21, kind: 'tool_call', name: 'dag_task_report', argsText: '{"status":"submitted"}' });
  const vAfterReport = inspectEngineerTrace({ events: manySteps, hostStatus: 'idle', config: { maxStepsWithoutReport: 10 } });
  assert.equal(vAfterReport.triggered, false);

  // 未汇报却静默变 idle → 必须命中 silent_idle
  const silentIdle = inspectEngineerTrace({
    events: [{ seq: 1, kind: 'step' }, { seq: 2, kind: 'text', text: '我做好了！' }],
    hostStatus: 'idle',
    lastActivityAtMs: 1000,
    nowMs: 25000,
  });
  assert.equal(silentIdle.triggered, true);
  assert.ok(silentIdle.signals.some((s) => s.kind === 'silent_idle'));

  const prompt = buildSupervisionPrompt({
    memberName: 'eng-n1-a1',
    nodeId: 'n1',
    ownerMember: 'arch',
    signals: silentIdle.signals,
    nudgeCount: 1,
    maxNudges: 2,
  });
  assert.ok(prompt.includes('dag_task_report'));
  assert.ok(prompt.includes('silent_idle'));
});

test('normalizeTraceFrames parses real DSH session event shapes accurately', () => {
  const dshRaw = [
    { type: 'step/start', seq: 10, time: 1000, data: { turn: 1, step: 1 } },
    {
      type: 'assistant/message',
      seq: 11,
      time: 1100,
      data: {
        message: {
          content: [
            { type: 'reasoning', text: '先跑测试检查当前状态' },
            { type: 'tool-call', name: 'run_code', arguments: '{"code":"await tools.run_shell({ command: \\"node --test\\" })"}' },
          ],
        },
      },
    },
    { type: 'tool/result', seq: 12, time: 1200, data: { message: { content: [{ type: 'text', text: 'ℹ pass 4\nℹ fail 0' }] } } },
  ];
  const norm = normalizeTraceFrames(dshRaw, 'dsh');
  assert.equal(norm.some((e) => e.kind === 'step'), true);
  assert.equal(norm.some((e) => e.kind === 'reasoning'), true);
  assert.equal(norm.some((e) => e.kind === 'tool_call' && e.name === 'run_code'), true);
  assert.equal(norm.some((e) => e.kind === 'tool_result'), true);
});

test('End-to-end committee engineer supervision: steer nudge -> cooldown -> 2nd nudge -> break-turn & escalate to Tier-2 member (not chair)', async () => {
  const tmpDir = await fs.mkdtemp(path.join(os.tmpdir(), 'committee-watchdog-'));
  try {
    let now = 1_700_000_000_000;
    const ops = [];
    const sessions = new Map();
    const traces = new Map();

    const dsh = {
      name: 'dsh',
      capabilities: { create: true, followup: true, steer: true, cancel: true, dispose: true, scopedTools: true, freeParking: true },
      isOnline: () => true,
      async spawn(spec) {
        ops.push({ op: 'spawn', sessionId: spec.sessionId });
        sessions.set(spec.sessionId, { status: 'running', lastError: null, live: true });
        traces.set(spec.sessionId, []);
        return { ok: true, host: 'dsh', sessionId: spec.sessionId, delivered: true };
      },
      async followup(arg) {
        ops.push({ op: 'followup', sessionId: arg.sessionId, text: arg.text });
        const s = sessions.get(arg.sessionId);
        if (s) s.status = 'running';
        return { ok: true, delivered: true };
      },
      async steer(arg) {
        ops.push({ op: 'steer', sessionId: arg.sessionId, text: arg.text });
        return { ok: true, delivered: true };
      },
      async cancel(arg) {
        ops.push({ op: 'cancel', sessionId: arg.sessionId, reason: arg.reason });
        return { ok: true, cancelled: true };
      },
      async dispose(arg) {
        ops.push({ op: 'dispose', sessionId: arg.sessionId });
        sessions.delete(arg.sessionId);
        return { ok: true };
      },
      async probeStatus({ sessionId }) {
        const s = sessions.get(sessionId);
        return s ? { ok: true, ...s } : { ok: true, live: false, status: 'offline', lastError: null };
      },
      async readRecentTrace({ sessionId }) {
        return { ok: true, source: 'dsh', events: traces.get(sessionId) || [] };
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
      async readRecentTrace() { return { ok: true, source: 'external', events: [] }; },
      disposeAll() {},
    };

    const swarm = new SwarmManager({
      dataDir: path.join(tmpDir, 'swarm'),
      adapters: { dsh, antigravity: external, soul: dsh, external },
      monitorIntervalMs: 0,
      clock: () => now,
    });
    await swarm.init();

    const orch = new CommitteeOrchestrator({
      dataDir: path.join(tmpDir, 'committee'),
      getSwarm: () => swarm,
      coalesceMs: 0,
    });
    await orch.init();

    const { committeeId: cid } = await orch.convene({
      topic: '监督闭环测试',
      question: '验证工程师行为监督？',
      chair: { id: 'chair-neon', host: 'external', model: 'gemini4-neon' },
      supervision: { maxNudges: 2, cooldownMs: 60000, cooldownMinSteps: 2, maxSameTestWithoutEdit: 2 },
      members: [
        { id: 'arch', host: 'dsh', provider: 'provider-a', model: 'deepseek-v4.1-flash' },
        { id: 'impl', host: 'dsh', provider: 'provider-b', model: 'deepseek-v4-1-flash' },
      ],
    });
    await orch.submitReport({ committeeId: cid, memberId: 'arch', opinion: 'ok', vote: 'approve' });
    await orch.submitReport({ committeeId: cid, memberId: 'impl', opinion: 'ok', vote: 'approve' });
    await orch.userDecide({ committeeId: cid, decision: 'approve' });
    await orch.planDag({ committeeId: cid, nodes: [{ id: 'n-auth', title: '认证模块', ownerMember: 'arch', writeScope: ['src/auth/'] }] });
    await orch.startDag({ committeeId: cid });

    // 让二级委员 arch 回合空闲变 waiting（准备随时接收升级告警）
    const archExec = swarm.getStatus(orch.getStatus(cid).swarmId).roster.find((m) => m.name === 'exec-arch');
    sessions.get(archExec.sessionId).status = 'idle';
    await swarm.tickAllMonitors();

    // 派发三级工程师
    const disp = await orch.dispatchNode({ committeeId: cid, memberId: 'arch', nodeId: 'n-auth' });
    assert.equal(disp.ok, true);
    const engSid = orch.getStatus(cid).dag.nodes[0].engineerSessionId;
    const chairInboxBefore = orch.getStatus(cid).chairInbox.length;

    // 模拟工程师未改代码连续跑 2 次同一测试命令
    traces.set(engSid, [
      { seq: 1, kind: 'step' },
      { seq: 2, kind: 'tool_call', name: 'run_shell', argsText: '{"command":"node --test test/auth.test.mjs"}' },
      { seq: 3, kind: 'tool_result', text: 'ℹ pass 3\nℹ fail 0', isError: false },
      { seq: 4, kind: 'step' },
      { seq: 5, kind: 'tool_call', name: 'run_shell', argsText: '{"command":"node --test test/auth.test.mjs"}' },
      { seq: 6, kind: 'tool_result', text: 'ℹ pass 3\nℹ fail 0', isError: false },
    ]);

    // 第 1 次巡检：自动通过 steer 注入第 1 次停工汇报提醒
    await swarm.tickAllMonitors();
    assert.equal(ops.filter((o) => o.op === 'steer' && o.sessionId === engSid).length, 1);
    assert.ok(ops.find((o) => o.op === 'steer' && o.sessionId === engSid).text.includes('dag_task_report'));

    // 冷却期内（只过 10s）：绝不刷屏重复注入
    now += 10000;
    await swarm.tickAllMonitors();
    assert.equal(ops.filter((o) => o.op === 'steer' && o.sessionId === engSid).length, 1);

    // 冷却过后（+70s）工程师仍无视提醒再跑测试 → 自动注入第 2 次（最终）提醒
    now += 70000;
    traces.get(engSid).push(
      { seq: 7, kind: 'step' },
      { seq: 8, kind: 'tool_call', name: 'run_shell', argsText: '{"command":"node --test test/auth.test.mjs"}' },
      { seq: 9, kind: 'tool_result', text: 'ℹ pass 3\nℹ fail 0', isError: false },
    );
    await swarm.tickAllMonitors();
    assert.equal(ops.filter((o) => o.op === 'steer' && o.sessionId === engSid).length, 2);
    assert.ok(ops.filter((o) => o.op === 'steer' && o.sessionId === engSid)[1].text.includes('最终停工汇报指令'));

    // 再过冷却期仍不汇报 → 第 2 级升级：break-turn cancel + followup 强令 + 唤醒二级责任委员 exec-arch（不越级打扰书记！）
    now += 70000;
    traces.get(engSid).push(
      { seq: 10, kind: 'step' },
      { seq: 11, kind: 'tool_call', name: 'run_shell', argsText: '{"command":"node --test test/auth.test.mjs"}' },
    );
    await swarm.tickAllMonitors();
    assert.equal(ops.filter((o) => o.op === 'cancel' && o.sessionId === engSid).length, 1, 'must cancel runaway turn on maxNudges escalation');
    assert.ok(ops.some((o) => o.op === 'followup' && o.sessionId === archExec.sessionId && o.text.includes('工程师行为监督升级')), 'must wake Tier-2 owner member');
    assert.equal(orch.getStatus(cid).chairInbox.length, chairInboxBefore, 'escalation goes to Tier-2 member first, not spamming chair');

    // 验证越权监督检查：impl 试图监督归属 arch 的节点必须报 FORBIDDEN_SCOPE
    const badSup = await orch.superviseNode({ committeeId: cid, memberId: 'impl', nodeId: 'n-auth', force: true });
    assert.equal(badSup.ok, false);
    assert.equal(badSup.code, 'FORBIDDEN_SCOPE');

    // 验证看板透出 supervisionState
    const stNow = orch.getStatus(cid);
    assert.equal(stNow.dag.nodes[0].supervisionState.nudgeCount, 2);
    assert.equal(stNow.dag.nodes[0].supervisionState.escalated, true);

    // 工程师终于提交 dag_task_report → 监督自动暂停清零，后续 tick 不再误催
    await orch.submitTaskReport({ committeeId: cid, nodeId: 'n-auth', status: 'submitted', summary: '认证模块完成' });
    assert.equal(orch.getStatus(cid).dag.nodes[0].supervisionState.paused, true);
    assert.equal(orch.getStatus(cid).dag.nodes[0].supervisionState.nudgeCount, 0);

    // 二级委员退回返工 → 监督自动重新激活
    await orch.reviewNode({ committeeId: cid, memberId: 'arch', nodeId: 'n-auth', decision: 'rework', notes: '补单测' });
    assert.equal(orch.getStatus(cid).dag.nodes[0].supervisionState.paused, false);

    orch.dispose();
    await swarm.dispose();
  } finally {
    await fs.rm(tmpDir, { recursive: true, force: true });
  }
});

test('DSH standard preset tool names (pwsh/write/edit) are classified accurately and active writes grant cadence headroom', () => {
  // 正常 DSH standard TDD：write -> pwsh(node --test) -> edit -> pwsh(node --test)
  const dshTdd = [
    { seq: 1, kind: 'step' },
    { seq: 2, kind: 'tool_call', name: 'write', argsText: '{"path":"tools/a.mjs"}' },
    { seq: 3, kind: 'tool_result', text: 'written', isError: false },
    { seq: 4, kind: 'step' },
    { seq: 5, kind: 'tool_call', name: 'pwsh', argsText: '{"command":"node --test tools/a.test.mjs"}' },
    { seq: 6, kind: 'tool_result', text: '✖ fail 1', isError: true },
    { seq: 7, kind: 'step' },
    { seq: 8, kind: 'tool_call', name: 'edit', argsText: '{"path":"tools/a.mjs"}' },
    { seq: 9, kind: 'tool_result', text: 'edited', isError: false },
    { seq: 10, kind: 'step' },
    { seq: 11, kind: 'tool_call', name: 'pwsh', argsText: '{"command":"node --test tools/a.test.mjs"}' },
    { seq: 12, kind: 'tool_result', text: 'ℹ pass 4\nℹ fail 0', isError: false },
  ];
  const vOk = inspectEngineerTrace({ events: dshTdd, hostStatus: 'running' });
  assert.equal(vOk.triggered, false);
  assert.equal(vOk.metrics.writeCallsInWindow, 2);
  assert.equal(vOk.metrics.testCallsInWindow, 2);

  // 未改代码连续跑 2 次 pwsh(node --test) 必须命中 redundant_testing
  const dshNoEdit = [
    { seq: 1, kind: 'tool_call', name: 'pwsh', argsText: '{"command":"node --test tools/a.test.mjs"}' },
    { seq: 2, kind: 'tool_result', text: 'ℹ pass 4\nℹ fail 0', isError: false },
    { seq: 3, kind: 'tool_call', name: 'pwsh', argsText: '{"command":"node --test tools/a.test.mjs"}' },
    { seq: 4, kind: 'tool_result', text: 'ℹ pass 4\nℹ fail 0', isError: false },
  ];
  const vDup = inspectEngineerTrace({ events: dshNoEdit, hostStatus: 'running' });
  assert.equal(vDup.triggered, true);
  assert.ok(vDup.signals.some((s) => s.kind === 'redundant_testing'));

  // 活跃编码宽限：15 步纯读触发 cadence_overdue，但含 write 时放宽至 15+5=20 步
  const activeCoding16 = [];
  for (let i = 1; i <= 16; i++) {
    activeCoding16.push({ seq: i * 2 - 1, kind: 'step' });
    activeCoding16.push({
      seq: i * 2,
      kind: 'tool_call',
      name: i === 12 ? 'write' : 'read',
      argsText: `{"path":"src/f${i}.mjs"}`,
    });
  }
  const vGrace = inspectEngineerTrace({ events: activeCoding16, hostStatus: 'running' });
  assert.equal(vGrace.triggered, false, 'active writer should get +5 cadence headroom before nudge');
});
