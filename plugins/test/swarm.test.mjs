import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { SwarmManager } from '../soul-swarm/lib/swarm-manager.mjs';
import { extractMentions } from '../soul-swarm/lib/board.mjs';

function createMockAdapters() {
  const calls = [];
  const sessions = new Map();
  const dsh = {
    name: 'dsh',
    capabilities: { create: true, followup: true, steer: true, cancel: true, dispose: true, scopedTools: true, freeParking: true },
    isOnline: () => true,
    async spawn(spec) {
      calls.push({ op: 'dsh.spawn', spec });
      sessions.set(spec.sessionId, { status: 'running', lastError: null, live: true });
      return { ok: true, host: 'dsh', sessionId: spec.sessionId, delivered: Boolean(spec.prompt) };
    },
    async followup(arg) {
      calls.push({ op: 'dsh.followup', arg });
      const s = sessions.get(arg.sessionId);
      if (s) s.status = 'running';
      return { ok: true, delivered: true };
    },
    async steer(arg) {
      calls.push({ op: 'dsh.steer', arg });
      return { ok: true, delivered: true };
    },
    async cancel(arg) {
      calls.push({ op: 'dsh.cancel', arg });
      return { ok: true, cancelled: true };
    },
    async dispose(arg) {
      calls.push({ op: 'dsh.dispose', arg });
      sessions.delete(arg.sessionId);
      return { ok: true };
    },
    async probeStatus({ sessionId }) {
      const s = sessions.get(sessionId);
      if (!s) return { ok: true, live: false, status: 'offline', lastError: null };
      return { ok: true, ...s };
    },
    disposeAll() {},
  };
  const antigravity = {
    name: 'antigravity',
    capabilities: { create: true, followup: false, steer: false, cancel: false, dispose: true, scopedTools: false, freeParking: false },
    isOnline: () => true,
    async spawn(spec) {
      calls.push({ op: 'agy.spawn', spec });
      const sid = 'agy-' + Math.random().toString(36).slice(2, 10);
      sessions.set(sid, { status: 'RUN_STATE_RUNNING', lastError: null, live: true });
      return { ok: true, host: 'antigravity', sessionId: sid, delivered: Boolean(spec.prompt) };
    },
    async followup() {
      return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED', message: 'no followup on antigravity' };
    },
    async steer() {
      return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' };
    },
    async cancel() {
      return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' };
    },
    async dispose(arg) {
      calls.push({ op: 'agy.dispose', arg });
      sessions.delete(arg.sessionId);
      return { ok: true, archived: true };
    },
    async probeStatus({ sessionId }) {
      const s = sessions.get(sessionId);
      if (!s) return { ok: true, live: false, status: 'RUN_STATE_IDLE', lastError: null };
      return { ok: true, ...s };
    },
    disposeAll() {},
  };
  const external = {
    name: 'external',
    capabilities: { create: false, followup: false, steer: false, cancel: false, dispose: true, scopedTools: false, freeParking: true },
    isOnline: () => true,
    async spawn(spec) { return { ok: true, host: 'external', sessionId: spec.sessionId || 'ext-1', delivered: false }; },
    async followup() { return { ok: true, delivered: false, queuedForPoll: true }; },
    async steer() { return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' }; },
    async cancel() { return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' }; },
    async dispose() { return { ok: true }; },
    async probeStatus() { return { ok: true, live: true, status: 'waiting', lastError: null }; },
    disposeAll() {},
  };
  return { adapters: { dsh, antigravity, soul: dsh, external }, calls, sessions };
}

test('extractMentions parses @name and deduplicates explicit mentions', () => {
  const m = extractMentions('请 @member-a 和 (@eng_1) 核对，不要改 email@example.com', ['member-a', '@chair']);
  assert.deepEqual(m.sort(), ['chair', 'eng_1', 'member-a']);
});

test('soul-swarm enforces concurrency, nesting depth, and queue draining on free parking', async () => {
  const tmpDir = await fs.mkdtemp(path.join(os.tmpdir(), 'soul-swarm-test-'));
  try {
    let now = Date.now();
    const { adapters, calls, sessions } = createMockAdapters();
    const mgr = new SwarmManager({
      dataDir: tmpDir,
      adapters,
      monitorIntervalMs: 0,
      stuckMs: 60000,
      clock: () => now,
    });
    await mgr.init();

    const created = await mgr.createSwarm({
      title: '三级限流测试',
      owner: 'chair',
      maxConcurrentAgents: 2,
      maxNestingDepth: 3,
      maxTurnsPerAgent: 2,
    });
    assert.equal(created.ok, true);
    const swId = created.swarmId;

    // Tier 1 external chair（不占执行槽）
    const chairRes = await mgr.registerExternalMember(swId, { name: 'chair', role: 'chair', tier: 1, model: 'gemini4-neon' });
    assert.equal(chairRes.ok, true);

    // Tier 2 member-a & member-b（占满 2 个并发槽）
    const m1 = await mgr.addMember(swId, { name: 'member-a', role: 'member', parent: 'chair', host: 'dsh', provider: 'provider-a', model: 'deepseek-v4.1-flash', brief: '管模块A' });
    assert.equal(m1.ok, true);
    assert.equal(m1.member.tier, 2);
    assert.equal(m1.member.status, 'working');

    const m2 = await mgr.addMember(swId, { name: 'member-b', role: 'member', parent: 'chair', host: 'dsh', provider: 'provider-b', model: 'deepseek-v4-1-flash', brief: '管模块B' });
    assert.equal(m2.ok, true);

    // 并发槽满：不带 queueIfFull 必须返回 MAX_CONCURRENT_EXCEEDED
    const m3Denied = await mgr.addMember(swId, { name: 'eng-a1', role: 'engineer', parent: 'member-a', host: 'dsh', brief: '写接口' });
    assert.equal(m3Denied.ok, false);
    assert.equal(m3Denied.code, 'MAX_CONCURRENT_EXCEEDED');

    // 深度超过 3 层（先建 Tier 3，再尝试 Tier 4）
    const m3Queued = await mgr.addMember(swId, { name: 'eng-a1', role: 'engineer', parent: 'member-a', host: 'dsh', brief: '写接口', queueIfFull: true });
    assert.equal(m3Queued.ok, true);
    assert.equal(m3Queued.queued, true);

    // 模拟 member-a 在 DSH 回合结束变 idle → monitor tick 把它切回免费 waiting 并自动出队拉起 eng-a1
    sessions.get(m1.member.sessionId).status = 'idle';
    await mgr.tickAllMonitors();

    const st = mgr.getStatus(swId);
    assert.equal(st.roster.find((x) => x.name === 'member-a').status, 'waiting');
    const eng = st.roster.find((x) => x.name === 'eng-a1');
    assert.ok(eng, 'eng-a1 should be dequeued and spawned');
    assert.equal(eng.tier, 3);
    assert.equal(eng.status, 'working');

    // 尝试在 eng-a1 (tier 3) 下再派第 4 层 → 必须报 MAX_DEPTH_EXCEEDED
    const tier4 = await mgr.addMember(swId, { name: 'sub-4', role: 'worker', parent: 'eng-a1', host: 'dsh', brief: '越层' });
    assert.equal(tier4.ok, false);
    assert.equal(tier4.code, 'MAX_DEPTH_EXCEEDED');

    // @member-a 门铃唤醒 waiting 态的 member-a（当前 working 为 member-b + eng-a1 = 2，需先让 member-b 回 idle）
    sessions.get(m2.member.sessionId).status = 'idle';
    await mgr.tickAllMonitors();

    const postRes = await mgr.post(swId, { agent: 'eng-a1', channel: 'dag:auth', text: '@member-a 代码写完了请验收' });
    assert.equal(postRes.ok, true);
    assert.equal(postRes.woke.length, 1);
    assert.equal(postRes.woke[0].name, 'member-a');
    assert.equal(postRes.woke[0].delivered, true);
    assert.equal(calls.filter((c) => c.op === 'dsh.followup').length, 1);

    // member-a 已用 2/2 轮，再回到 waiting 后再次唤醒必须触发 QUOTA_EXCEEDED
    sessions.get(m1.member.sessionId).status = 'idle';
    await mgr.tickAllMonitors();
    const wakeQuota = await mgr.wakeMember(swId, 'member-a');
    assert.equal(wakeQuota.ok, false);
    assert.equal(wakeQuota.code, 'QUOTA_EXCEEDED');

    // 级联 kill member-a 必须同步回收其下属 eng-a1
    const killRes = await mgr.killMember(swId, 'member-a', { reason: 'done' });
    assert.equal(killRes.ok, true);
    assert.deepEqual(killRes.killed.sort(), ['eng-a1', 'member-a']);

    await mgr.dispose();
  } finally {
    await fs.rm(tmpDir, { recursive: true, force: true });
  }
});

test('soul-swarm monitor detects stuck, loop, failure and handles Antigravity one-shot honestly', async () => {
  const tmpDir = await fs.mkdtemp(path.join(os.tmpdir(), 'soul-swarm-mon-'));
  try {
    let now = Date.now();
    const { adapters, sessions } = createMockAdapters();
    const attentions = [];
    const mgr = new SwarmManager({
      dataDir: tmpDir,
      adapters,
      monitorIntervalMs: 0,
      stuckMs: 60000,
      clock: () => now,
    });
    mgr.onAttention((att) => attentions.push(att));
    await mgr.init();

    const { swarmId } = await mgr.createSwarm({ title: '告警与AGY测试', maxConcurrentAgents: 4 });
    const agy = await mgr.addMember(swarmId, { name: 'rev-neon', role: 'reviewer', host: 'antigravity', model: 'pro', brief: '请独立审查' });
    assert.equal(agy.ok, true);
    assert.equal(agy.member.wakeMode, 'one-shot');

    // Antigravity 不支持 followup / steer，必须明确报 CAPABILITY_UNSUPPORTED
    const fu = await mgr.wakeMember(swarmId, 'rev-neon');
    assert.equal(fu.ok, false);
    assert.equal(fu.code, 'CAPABILITY_UNSUPPORTED');
    const stRes = await mgr.steerMember(swarmId, 'rev-neon', '改方向');
    assert.equal(stRes.ok, false);
    assert.equal(stRes.code, 'CAPABILITY_UNSUPPORTED');

    // 模拟时间推进 2 分钟触发 stuck
    now += 120000;
    await mgr.tickAllMonitors();
    assert.ok(attentions.some((a) => a.kind === 'stuck' && a.agent === 'rev-neon'));

    // 模拟重复发 3 次一样的话触发 loop
    for (let i = 0; i < 3; i++) {
      await mgr.post(swarmId, { agent: 'rev-neon', text: '正在重试连接接口 12345', autoWake: false });
    }
    await mgr.tickAllMonitors();
    const loopAtt = attentions.find((a) => a.kind === 'loop' && a.agent === 'rev-neon');
    assert.ok(loopAtt);

    // 消警测试
    const ackRes = mgr.ackAttention(swarmId, loopAtt.id, 'chair');
    assert.equal(ackRes.ok, true);
    assert.equal(ackRes.attention.acked, true);

    // 模拟宿主报错触发 failure
    const dshM = await mgr.addMember(swarmId, { name: 'eng-1', role: 'engineer', host: 'dsh', brief: '干活' });
    sessions.get(dshM.member.sessionId).lastError = '429 rate limit exceeded';
    await mgr.tickAllMonitors();
    assert.ok(attentions.some((a) => a.kind === 'failure' && a.agent === 'eng-1'));

    // 换模型续跑测试
    const swRes = await mgr.switchModel(swarmId, 'eng-1', { provider: 'provider-b', model: 'deepseek-v4-1-flash', reason: 'rate limit' });
    assert.equal(swRes.ok, true);
    assert.equal(swRes.member.provider, 'provider-b');
    assert.equal(swRes.member.status, 'working');

    // 重启冷恢复测试：新实例加载旧目录，原先 working 的成员应自动置为 stopped
    await mgr.dispose();
    const mgr2 = new SwarmManager({ dataDir: tmpDir, adapters, monitorIntervalMs: 0, clock: () => now });
    await mgr2.init();
    const recovered = mgr2.getStatus(swarmId);
    assert.equal(recovered.ok, true);
    assert.equal(recovered.roster.find((x) => x.name === 'eng-1').status, 'stopped');
    assert.ok(recovered.counts.boardSeq >= 4);

    await mgr2.dispose();
  } finally {
    await fs.rm(tmpDir, { recursive: true, force: true });
  }
});
