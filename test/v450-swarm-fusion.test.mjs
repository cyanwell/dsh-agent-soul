/**
 * AgentSoul 4.5 — Swarm v2 深度融合端到端实测套件
 *
 * 覆盖 5 大核心融合能力：
 *  1. 有序共享消息板（严格递增 #seq + refs/tags 解析 + since 增量游标 + seqs 精确拉取 + 冷恢复）
 *  2. 轻量多频道隔离（main + #channel，subscribe/unsubscribe/archive + @#channel 精准门铃）
 *  3. 门铃式 @mention 零空转唤醒 + 四态状态机（waiting/working/stopped/killed）+ mentionsOnly + PR #69 暂离/请回/定向敲门兼容
 *  4. 结构化 plan.json 作战总览（Goal + Tasks + Threads）持久化读写与实时更新 + TeamHub/HTTP 路由 + 鉴权/只读/委员会密封脱敏
 *  5. 内置红队守门闭环（Author / Verifier 只读红线 / fileOwnership 冲突校验 / [done] 自动触发 Verifier / [stall] 看门狗破僵 / 保留上下文热切模型 + workspaceMode 契约）
 */

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { EventBus } from '../src/events/bus.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { createPluginHost } from '../src/kernel/plugin-host.mjs';
import { createBuiltinPluginDescriptors, createFirstClassRepoPluginDescriptors } from '../src/plugins/index.mjs';
import { createTeamHub } from '../src/team/team-hub.mjs';
import { createServer } from '../src/web/server.mjs';
import { SwarmManager } from '../plugins/soul-swarm/lib/swarm-manager.mjs';
import {
  extractMentions,
  extractChannelMentions,
  extractSeqRefs,
  extractControlTags,
} from '../plugins/soul-swarm/lib/board.mjs';
import {
  pathMatchesOwnership,
  patternsOverlap,
} from '../plugins/soul-swarm/lib/protocol.mjs';

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function readToken(dataDir) {
  return fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();
}

async function reqJson(baseUrl, method, urlPath, { body = null, token = null } = {}) {
  const headers = {};
  let payload = undefined;
  if (token) headers['x-soul-token'] = token;
  if (body !== null) {
    payload = JSON.stringify(body);
    headers['content-type'] = 'application/json';
  }
  const resp = await fetch(baseUrl + urlPath, { method, headers, body: payload });
  const text = await resp.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  return { status: resp.status, json, text };
}

function createMockSoulAdapters() {
  const calls = { spawn: [], followup: [], steer: [], dispose: [] };
  const sessions = new Map();
  const soul = {
    name: 'soul',
    capabilities: { create: true, followup: true, steer: true, cancel: true, dispose: true, scopedTools: false, freeParking: true },
    isOnline: () => true,
    async spawn(spec) {
      calls.spawn.push(spec);
      sessions.set(spec.sessionId, {
        status: spec.prompt ? 'running' : 'idle',
        provider: spec.provider || null,
        model: spec.model || null,
        lastError: null,
        live: true,
        history: spec.prompt ? [spec.prompt] : [],
      });
      return { ok: true, host: 'soul', sessionId: spec.sessionId, delivered: Boolean(spec.prompt) };
    },
    async followup(arg) {
      calls.followup.push(arg);
      const s = sessions.get(arg.sessionId);
      if (s) {
        s.status = 'running';
        if (arg.provider) s.provider = arg.provider;
        if (arg.model) s.model = arg.model;
        s.history.push(arg.text);
      }
      return { ok: true, delivered: true };
    },
    async steer(arg) {
      calls.steer.push(arg);
      return { ok: true, delivered: true };
    },
    async cancel() {
      return { ok: true, cancelled: true };
    },
    async dispose(arg) {
      calls.dispose.push(arg);
      sessions.delete(arg.sessionId);
      return { ok: true };
    },
    async probeStatus({ sessionId }) {
      const s = sessions.get(sessionId);
      if (!s) return { ok: true, live: false, status: 'offline', lastError: null };
      return { ok: true, live: s.status === 'running', status: s.status, lastError: s.lastError };
    },
    disposeAll() {},
  };

  const external = {
    name: 'external',
    capabilities: { create: false, followup: false, steer: false, cancel: false, dispose: true, scopedTools: false, freeParking: true },
    isOnline: () => true,
    async spawn(spec) {
      return { ok: true, host: 'external', sessionId: spec.sessionId || 'ext-1', delivered: false };
    },
    async followup() {
      return { ok: true, delivered: false, queuedForPoll: true };
    },
    async steer() {
      return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' };
    },
    async cancel() {
      return { ok: false, unsupported: true, code: 'CAPABILITY_UNSUPPORTED' };
    },
    async dispose() {
      return { ok: true };
    },
    async probeStatus() {
      return { ok: true, live: true, status: 'waiting', lastError: null };
    },
    disposeAll() {},
  };

  return { adapters: { soul, dsh: soul, external }, calls, sessions };
}

test('1. 有序共享消息板：严格递增 #seq + #seq 引用与标签解析 + since 增量游标 + seqs 精确拉取 + 冷恢复', async (t) => {
  const dir = makeTempDir('as-v450-board-');
  const { adapters } = createMockSoulAdapters();
  const mgr = new SwarmManager({ dataDir: dir, adapters, monitorIntervalMs: 0 });
  t.after(async () => {
    await mgr.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await mgr.init();

  assert.deepEqual(extractMentions('@alice @all 看看 @#backend #4 #12 [done]').sort(), ['alice', 'all']);
  assert.deepEqual(extractChannelMentions('@#backend 和 (@#qa-gate) 同步'), ['backend', 'qa-gate']);
  assert.deepEqual(extractSeqRefs('参见 #12 与 #4，重复 #4 不重复计'), [4, 12]);
  assert.deepEqual(extractControlTags('@coordinator [DONE] 附带 [stall] 标记').sort(), ['done', 'stall']);

  const created = await mgr.createSwarm({ id: 'sw_seq_board', title: '有序消息板测试', owner: 'coordinator' });
  assert.equal(created.ok, true);
  await mgr.addMember('sw_seq_board', { name: 'worker-a', host: 'external', role: 'author' });

  const posts = [];
  for (let i = 1; i <= 5; i++) {
    const r = await mgr.post('sw_seq_board', {
      agent: 'coordinator',
      channel: i % 2 === 0 ? 'dev' : 'main',
      text: i === 4 ? '请复核 #2 和 #1 的设计结论 [review]' : `第 ${i} 条板报`,
      autoWake: false,
    });
    assert.equal(r.ok, true);
    assert.equal(r.entry.seq, i);
    posts.push(r.entry);
  }
  assert.deepEqual(posts[3].refs, [1, 2]);
  assert.deepEqual(posts[3].tags, ['review']);

  // 增量游标 since + 自动推进 reader lastReadSeq
  const inc = await mgr.readBoard('sw_seq_board', { since: 2, reader: 'worker-a' });
  assert.equal(inc.ok, true);
  assert.equal(inc.head, 5);
  assert.equal(inc.latestSeq, 5);
  assert.deepEqual(inc.entries.map((e) => e.seq), [3, 4, 5]);
  assert.equal(mgr.getSwarm('sw_seq_board').roster.get('worker-a').lastReadSeq, 5);

  // 精确 seqs 拉取（忽略 since 与 limit，忽略不存在的 #99）
  const exact = await mgr.readBoard('sw_seq_board', { since: 4, limit: 1, seqs: [5, 2, 99, 1] });
  assert.equal(exact.ok, true);
  assert.deepEqual(exact.entries.map((e) => e.seq), [1, 2, 5]);

  // 频道过滤
  const devOnly = await mgr.readBoard('sw_seq_board', { channel: 'dev' });
  assert.deepEqual(devOnly.entries.map((e) => e.seq), [2, 4]);

  // 重启冷恢复验证 seq 连续性与 #seq 精确读取
  await mgr.dispose();
  const mgr2 = new SwarmManager({ dataDir: dir, adapters, monitorIntervalMs: 0 });
  t.after(async () => { await mgr2.dispose(); });
  await mgr2.init();
  const afterRestart = await mgr2.readBoard('sw_seq_board', { seqs: [4] });
  assert.equal(afterRestart.entries.length, 1);
  assert.deepEqual(afterRestart.entries[0].refs, [1, 2]);
  const nextPost = await mgr2.post('sw_seq_board', { agent: 'coordinator', channel: 'main', text: '重启后第 6 条', autoWake: false });
  assert.equal(nextPost.entry.seq, 6);
});

test('2. 轻量多频道隔离（main + #channel / subscribe / unsubscribe / archive）与 @#channel 精准门铃', async (t) => {
  const dir = makeTempDir('as-v450-channels-');
  const { adapters, calls } = createMockSoulAdapters();
  const mgr = new SwarmManager({ dataDir: dir, adapters, monitorIntervalMs: 0 });
  t.after(async () => {
    await mgr.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await mgr.init();

  await mgr.createSwarm({ id: 'sw_ch', title: '频道隔离测试', owner: 'coordinator', channels: ['backend', 'frontend'] });
  await mgr.addMember('sw_ch', { name: 'eng-be', host: 'soul', role: 'author', channel: 'backend' });
  await mgr.addMember('sw_ch', { name: 'eng-fe', host: 'soul', role: 'author', channel: 'frontend' });
  await mgr.markMemberWaiting('sw_ch', 'eng-be');
  await mgr.markMemberWaiting('sw_ch', 'eng-fe');

  // 初始 0 次 followup
  assert.equal(calls.followup.length, 0);

  // @#backend 精准唤醒 eng-be，绝不惊动未订阅 #backend 的 eng-fe
  const p1 = await mgr.post('sw_ch', {
    agent: 'coordinator',
    channel: 'backend',
    text: '@#backend 请检查数据库索引变更',
    autoWake: true,
  });
  assert.equal(p1.ok, true);
  assert.deepEqual(p1.woke.map((w) => w.name), ['eng-be']);
  assert.equal(calls.followup.length, 1);
  assert.equal(mgr.getSwarm('sw_ch').roster.get('eng-be').status, 'working');
  assert.equal(mgr.getSwarm('sw_ch').roster.get('eng-fe').status, 'waiting');

  // 退订后再 @#backend → 0 唤醒
  await mgr.markMemberWaiting('sw_ch', 'eng-be');
  const unsub = await mgr.unsubscribeChannel('sw_ch', 'backend', 'eng-be');
  assert.equal(unsub.ok, true);
  const p2 = await mgr.post('sw_ch', {
    agent: 'coordinator',
    channel: 'backend',
    text: '@#backend 再次广播',
    autoWake: true,
  });
  assert.equal(p2.woke.length, 0);
  assert.equal(calls.followup.length, 1);

  // 归档 #backend 后禁止继续发帖；全局 main 禁止归档
  const archMain = await mgr.archiveChannel('sw_ch', 'main', { archived: true });
  assert.equal(archMain.ok, false);
  assert.equal(archMain.code, 'CANNOT_ARCHIVE_GLOBAL_CHANNEL');

  const archBe = await mgr.archiveChannel('sw_ch', 'backend', { archived: true });
  assert.equal(archBe.ok, true);
  assert.equal(archBe.channel.archived, true);

  const deniedPost = await mgr.post('sw_ch', { agent: 'coordinator', channel: 'backend', text: '归档后发帖应拦截' });
  assert.equal(deniedPost.ok, false);
  assert.equal(deniedPost.code, 'CHANNEL_ARCHIVED');

  // listChannels 默认隐藏已归档，includeArchived=true 可见
  const activeChs = mgr.listChannels('sw_ch', { includeArchived: false });
  assert.ok(!activeChs.channels.some((c) => c.name === 'backend'));
  const allChs = mgr.listChannels('sw_ch', { includeArchived: true });
  assert.ok(allChs.channels.some((c) => c.name === 'backend' && c.archived === true));
});

test('3. 门铃零空转唤醒 + 四态状态机（waiting/working/stopped/killed）+ mentionsOnly + PR #69 暂离/请回/定向敲门', async (t) => {
  const dir = makeTempDir('as-v450-states-');
  const { adapters, calls } = createMockSoulAdapters();
  const mgr = new SwarmManager({ dataDir: dir, adapters, monitorIntervalMs: 0 });
  t.after(async () => {
    await mgr.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await mgr.init();

  await mgr.createSwarm({ id: 'sw_states', title: '四态与门铃测试', owner: 'coordinator' });
  await mgr.addMember('sw_states', { name: 'alice', host: 'soul', role: 'author', mentionsOnly: true });
  await mgr.addMember('sw_states', { name: 'bob', host: 'soul', role: 'author', mentionsOnly: false });
  await mgr.addMember('sw_states', { name: 'carol', host: 'soul', role: 'author', mentionsOnly: true });

  // 全部切回 waiting（零消耗休眠态）
  await mgr.markMemberWaiting('sw_states', 'alice');
  await mgr.markMemberWaiting('sw_states', 'bob');
  await mgr.markMemberWaiting('sw_states', 'carol');

  // 普通无 @ 帖子：仅 mentionsOnly=false 的 bob 醒来，alice/carol 零消耗休眠不被惊动
  const pUnaddressed = await mgr.post('sw_states', {
    agent: 'coordinator',
    channel: 'main',
    text: '有一项开放任务无人认领，谁空闲可以接',
    autoWake: true,
  });
  assert.deepEqual(pUnaddressed.woke.map((w) => w.name), ['bob']);
  assert.equal(mgr.getSwarm('sw_states').roster.get('alice').status, 'waiting');
  assert.equal(mgr.getSwarm('sw_states').roster.get('bob').status, 'working');
  assert.equal(mgr.getSwarm('sw_states').roster.get('carol').status, 'waiting');

  // 将 carol 置为 stopped → 显式 @carol 门铃自动 revive 唤醒为 working
  const stoppedRes = await mgr.markMemberStopped('sw_states', 'carol', { reason: 'idle_unload' });
  assert.equal(stoppedRes.ok, true);
  assert.equal(stoppedRes.member.status, 'stopped');

  const pRevive = await mgr.post('sw_states', {
    agent: 'coordinator',
    channel: 'main',
    text: '@carol 请恢复并接手热修',
    autoWake: true,
  });
  assert.equal(pRevive.woke.length, 1);
  assert.equal(pRevive.woke[0].name, 'carol');
  assert.equal(pRevive.woke[0].revived, true);
  assert.equal(mgr.getSwarm('sw_states').roster.get('carol').status, 'working');

  // PR #69 兼容：alice 暂离（away）→ @alice / @all / broadcast 均不唤醒；return 后请回 + /to 定向敲门
  await mgr.markMemberWaiting('sw_states', 'bob');
  await mgr.markMemberWaiting('sw_states', 'carol');
  const awayRes = await mgr.setMemberAway('sw_states', 'alice', { reason: 'lunch' });
  assert.equal(awayRes.ok, true);
  assert.equal(awayRes.member.away, true);
  assert.equal(awayRes.member.meta.roundtableAway, true);
  assert.equal(awayRes.member.status, 'stopped');

  const pAll = await mgr.post('sw_states', {
    agent: 'coordinator',
    channel: 'main',
    text: '@all 同步一下当前进度',
    autoWake: true,
  });
  const aliceWoke = pAll.woke.find((w) => w.name === 'alice');
  assert.equal(aliceWoke.skipped, true);
  assert.equal(aliceWoke.reason, 'member_away');
  assert.equal(mgr.getSwarm('sw_states').roster.get('bob').status, 'working');
  assert.equal(mgr.getSwarm('sw_states').roster.get('carol').status, 'working');

  // 通过 steerControl 的 PR #69 /wake 语法请回 alice 并唤醒
  const wakeBack = await mgr.steerControl('sw_states', { target: 'alice', text: '/wake', sender: 'coordinator' });
  assert.equal(wakeBack.ok, true);
  assert.equal(wakeBack.action, 'wake');
  assert.equal(mgr.getSwarm('sw_states').roster.get('alice').away, false);
  assert.equal(mgr.getSwarm('sw_states').roster.get('alice').status, 'working');

  // PR #69 /to alice bob. 定向敲门
  await mgr.markMemberWaiting('sw_states', 'alice');
  await mgr.markMemberWaiting('sw_states', 'bob');
  const followupsBefore = calls.followup.length;
  const toRes = await mgr.steerControl('sw_states', {
    text: '/to alice bob. 请核对最终 API 契约',
    sender: 'coordinator',
  });
  assert.equal(toRes.ok, true);
  assert.equal(toRes.mode, 'multi');
  assert.deepEqual(toRes.targets, ['alice', 'bob']);
  assert.equal(calls.followup.length, followupsBefore + 2);

  // kill 终态不可再唤醒
  await mgr.killMember('sw_states', 'carol', { reason: 'task_finished' });
  assert.equal(mgr.getSwarm('sw_states').roster.get('carol').status, 'killed');
  const wakeKilled = await mgr.wakeMember('sw_states', 'carol');
  assert.equal(wakeKilled.ok, false);
  assert.equal(wakeKilled.code, 'MEMBER_KILLED');
});

test('4. 红队守门闭环（Author/Verifier 只读红线 + fileOwnership 独占域 + workspaceMode + [done] 审计触发 + [stall] 破僵 + 保留上下文热切模型）', async (t) => {
  const dir = makeTempDir('as-v450-redteam-');
  let now = Date.parse('2026-12-22T10:00:00.000Z');
  const { adapters, calls, sessions } = createMockSoulAdapters();
  const mgr = new SwarmManager({
    dataDir: dir,
    adapters,
    monitorIntervalMs: 0,
    stuckMs: 60_000,
    clock: () => now,
    modelPoolResolver: (poolName) => {
      const pools = {
        deepseek: { provider: 'deepseek', model: 'deepseek-v4.1-flash' },
        official: { provider: 'official', model: 'gpt-5.4' },
      };
      return poolName ? pools[poolName] : { available: true, pools };
    },
  });
  t.after(async () => {
    await mgr.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await mgr.init();

  // 使用 author-verifier 红队模板创建蜂群
  const created = await mgr.createSwarm({
    id: 'sw_redteam',
    title: 'Swarm v2 红队守门演练',
    owner: 'coordinator',
    template: 'author-verifier',
    stallMs: 60_000,
    plan: {
      goal: { title: '交付 Swarm v2', line: '完成有序板、门铃与红队守门闭环' },
      tasks: { 'eng-author': '实现核心协议', 'qa-verifier': '独立只读审计' },
      threads: [
        {
          id: 'th-core',
          title: '核心融合交付',
          goal: '后端全量绿灯',
          status: 'active',
          tasks: [{ id: 't1', member: 'eng-author', title: '落地模块', status: 'in_progress' }],
        },
      ],
    },
  });
  assert.equal(created.ok, true);
  assert.equal(created.meta.template, 'author-verifier');
  assert.equal(created.meta.protocol.stallWatchdog, true);

  // 登记 coordinator（external 成员，便于测试接收 [stall] 唤醒）
  await mgr.addMember('sw_redteam', { name: 'coordinator', host: 'soul', role: 'coordinator', workspaceMode: 'inherit' });
  await mgr.markMemberWaiting('sw_redteam', 'coordinator');

  // 非法 workspaceMode 拦截
  const badWs = await mgr.addMember('sw_redteam', {
    name: 'bad-ws',
    host: 'soul',
    role: 'author',
    workspaceMode: 'invalid-mode',
  });
  assert.equal(badWs.ok, false);
  assert.equal(badWs.code, 'BAD_WORKSPACE_MODE');

  // Author 声明独占 fileOwnership 与 workspaceMode='share'
  const authorRes = await mgr.addMember('sw_redteam', {
    name: 'eng-author',
    host: 'soul',
    role: 'author',
    workspaceMode: 'share',
    provider: 'official',
    model: 'gpt-5.4',
    fileOwnership: ['plugins/soul-swarm/**', 'src/team/**'],
    brief: '实现 Swarm v2',
  });
  assert.equal(authorRes.ok, true);
  assert.equal(authorRes.member.workspaceMode, 'share');
  assert.equal(authorRes.member.readOnly, false);
  const origSessionId = authorRes.member.sessionId;

  // 文件域重叠冲突必须拒绝
  const overlapRes = await mgr.addMember('sw_redteam', {
    name: 'eng-conflict',
    host: 'soul',
    role: 'author',
    workspaceMode: 'branch',
    fileOwnership: ['src/team/team-hub.mjs'],
  });
  assert.equal(overlapRes.ok, false);
  assert.equal(overlapRes.code, 'FILE_OWNERSHIP_CONFLICT');
  assert.equal(overlapRes.conflicts.length, 1);

  // Verifier 声明写权限 fileOwnership 必须触发只读红线拒绝
  const badVerifier = await mgr.addMember('sw_redteam', {
    name: 'qa-bad',
    host: 'soul',
    role: 'verifier',
    fileOwnership: ['test/**'],
  });
  assert.equal(badVerifier.ok, false);
  assert.equal(badVerifier.code, 'VERIFIER_READONLY_VIOLATION');

  // 合法只读 Verifier 登记并进入 waiting 休眠态
  const verifierRes = await mgr.addMember('sw_redteam', {
    name: 'qa-verifier',
    host: 'soul',
    role: 'verifier',
    workspaceMode: 'inherit',
    brief: '等待作者 [done] 后只读核验',
  });
  assert.equal(verifierRes.ok, true);
  assert.equal(verifierRes.member.readOnly, true);
  assert.equal(verifierRes.member.workspaceMode, 'inherit');
  await mgr.markMemberWaiting('sw_redteam', 'qa-verifier');

  // 写权限红线断言校验
  assert.equal(mgr.checkMemberWrite('sw_redteam', 'eng-author', 'src/team/team-hub.mjs').ok, true);
  assert.equal(mgr.checkMemberWrite('sw_redteam', 'eng-author', 'src/web/server.mjs').code, 'FILE_OWNERSHIP_VIOLATION');
  assert.equal(mgr.checkMemberWrite('sw_redteam', 'qa-verifier', 'src/team/team-hub.mjs').code, 'VERIFIER_READONLY_VIOLATION');

  // Author 发 @coordinator [done]（未显式 @qa-verifier）→ 自动触发只读 Verifier 审计闭环！
  const followupsBeforeDone = calls.followup.length;
  const donePost = await mgr.post('sw_redteam', {
    agent: 'eng-author',
    channel: 'main',
    text: '@coordinator [done] Swarm v2 核心融合已完成，请安排审计',
    autoWake: true,
  });
  assert.equal(donePost.ok, true);
  assert.ok(donePost.handoff, 'Author 发 [done] 必须产生红队 Verifier 交接记录');
  assert.equal(donePost.handoff.type, 'author_to_verifier');
  assert.equal(donePost.handoff.sourceSeq, donePost.entry.seq);
  assert.equal(donePost.handoff.verifiers[0].name, 'qa-verifier');
  assert.equal(mgr.getSwarm('sw_redteam').roster.get('qa-verifier').status, 'working');
  assert.equal(calls.followup.length, followupsBeforeDone + 2); // coordinator + qa-verifier

  // 保留上下文热切模型（通过多池别名 pool='deepseek'）：不 dispose、不 kill、sessionId 原封不动、历史帧延续！
  await mgr.markMemberWaiting('sw_redteam', 'eng-author');
  const disposeBefore = calls.dispose.length;
  const swModelRes = await mgr.switchModel('sw_redteam', 'eng-author', {
    pool: 'deepseek',
    reason: 'quota_low_hot_switch',
  });
  assert.equal(swModelRes.ok, true);
  assert.equal(swModelRes.contextPreserved, true);
  assert.equal(swModelRes.sessionId, origSessionId, '保留上下文热切不得更换 sessionId');
  assert.equal(calls.dispose.length, disposeBefore, '保留上下文热切不得调用 dispose/kill');
  assert.equal(swModelRes.member.provider, 'deepseek');
  assert.equal(swModelRes.member.model, 'deepseek-v4.1-flash');
  assert.equal(swModelRes.member.modelPool, 'deepseek');
  assert.equal(sessions.get(origSessionId).model, 'deepseek-v4.1-flash');
  assert.ok(sessions.get(origSessionId).history.length >= 2, '原会话历史应完整延续');

  // 静默破僵看门狗：时间推进 2 分钟触发 @coordinator [stall] 告警并唤醒 coordinator（重复 tick 自动去重不刷屏）
  await mgr.markMemberWaiting('sw_redteam', 'coordinator');
  await mgr.markMemberWaiting('sw_redteam', 'qa-verifier');
  // eng-author 保持 working 状态但静默超时
  now += 120_000;
  const tick1 = await mgr.tickAllMonitors();
  assert.ok(tick1.length >= 1);
  const boardAfterStall = await mgr.readBoard('sw_redteam', { channel: 'main' });
  const stallPosts = boardAfterStall.entries.filter((e) => Array.isArray(e.tags) && e.tags.includes('stall'));
  assert.equal(stallPosts.length, 1, '超时后应发出 1 条 @coordinator [stall] 破僵帖');
  assert.ok(stallPosts[0].text.includes('@coordinator [stall]'));
  assert.equal(mgr.getSwarm('sw_redteam').roster.get('coordinator').status, 'working');

  // 同一静默窗口内再次 tick：去重不重复刷屏
  await mgr.tickAllMonitors();
  const boardAfterSecondTick = await mgr.readBoard('sw_redteam', { channel: 'main' });
  const stallPosts2 = boardAfterSecondTick.entries.filter((e) => Array.isArray(e.tags) && e.tags.includes('stall'));
  assert.equal(stallPosts2.length, 1, '同窗口内 stall 看门狗应去重防刷屏');
});

test('5. plan.json 持久化 + TeamHub/HTTP 完整接口契约（board/plan/channels/model/seat/knock/stall-check）+ 鉴权/只读/委员会密封保护', async (t) => {
  const dir = makeTempDir('as-v450-http-');
  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  const bus = new EventBus();
  const store = new SessionStore(path.join(dir, 'sessions'));
  const tools = new ToolRegistry();
  const config = {
    host: '127.0.0.1',
    port: 0,
    dataDir: dir,
    quiet: true,
    llm: { provider: 'openai', model: 'gpt-test', apiKey: '' },
    web: { allowedHosts: [] },
  };
  const loop = {
    getToolOutput: () => null,
    listToolOutputs: () => [],
    turn: async () => ({ text: 'ok', steps: 1 }),
  };

  const firstClass = createFirstClassRepoPluginDescriptors({
    userPluginsDir: path.join(dir, 'plugins'),
    ids: ['soul-swarm', 'agent-committee'],
  });
  const pluginHost = createPluginHost({
    dataDir: dir,
    builtinPlugins: createBuiltinPluginDescriptors({ includeTelemetry: false, extraPlugins: firstClass }),
    tools,
    loop,
    bus,
    config,
    services: { store },
    log: () => {},
  });
  await pluginHost.startAll();

  const teamHub = createTeamHub({ dataDir: dir, pluginHost, store, bus });
  const server = createServer({
    store,
    loop,
    tools,
    config,
    bus,
    sched: { stop() {} },
    pluginHost,
    teamHub,
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const baseUrl = `http://127.0.0.1:${port}`;
  const token = readToken(dir);

  t.after(async () => {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    await teamHub.dispose();
    await pluginHost.disposeAll();
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(dir, { recursive: true, force: true });
  });

  // 1. 查询编排模板
  const tplRes = await reqJson(baseUrl, 'GET', '/api/team/swarm/templates');
  assert.equal(tplRes.status, 200);
  assert.ok(tplRes.json.templates.some((x) => x.id === 'author-verifier'));

  // 2. 创建 Swarm 并通过 HTTP 读写 plan / channels / board / seat / model / knock
  const swarmMgr = teamHub.getSwarm();
  const { adapters } = createMockSoulAdapters();
  swarmMgr.adapters.soul = adapters.soul;
  const created = await swarmMgr.createSwarm({ id: 'sw_http_v2', title: 'HTTP 联调蜂群', owner: 'coordinator', template: 'author-verifier' });
  assert.equal(created.ok, true);
  await swarmMgr.addMember('sw_http_v2', { name: 'dev-1', host: 'soul', role: 'author', workspaceMode: 'share', fileOwnership: ['plugins/soul-swarm/**'] });
  await swarmMgr.markMemberWaiting('sw_http_v2', 'dev-1');

  // 无 token 写 plan 必须 401
  const unauthPlan = await reqJson(baseUrl, 'POST', '/api/team/instances/swarm/sw_http_v2/plan', {
    body: { goal: { title: '未授权' } },
  });
  assert.equal(unauthPlan.status, 401);

  // 更新 plan.json（goal + tasks + threads）
  const updPlan = await reqJson(baseUrl, 'POST', '/api/team/instances/swarm/sw_http_v2/plan', {
    token,
    body: {
      goal: { title: 'AgentSoul 4.5 蜂群融合', line: '交付完整桌面与 Web 总览契约' },
      tasks: { 'dev-1': '完成核心 API 与单测' },
      threads: [
        {
          id: 'th-api',
          title: 'HTTP 总览契约',
          goal: '全接口实测通过',
          status: 'active',
          tasks: [{ id: 't-1', member: 'dev-1', title: '暴露 /plan 与 /board', status: 'done' }],
        },
      ],
    },
  });
  assert.equal(updPlan.status, 200);
  assert.equal(updPlan.json.plan.goal.title, 'AgentSoul 4.5 蜂群融合');
  assert.equal(updPlan.json.plan.tasks['dev-1'], '完成核心 API 与单测');
  assert.equal(updPlan.json.plan.threads[0].id, 'th-api');

  // 确认磁盘 plan.json 真实持久化
  const planFile = path.join(swarmMgr.swarmsDir, 'sw_http_v2', 'plan.json');
  assert.equal(fs.existsSync(planFile), true);
  const diskPlan = JSON.parse(fs.readFileSync(planFile, 'utf8'));
  assert.equal(diskPlan.goal.title, 'AgentSoul 4.5 蜂群融合');

  // GET /plan 与 GET /api/team/instances/swarm/:id 均返回结构化 plan
  const gotPlan = await reqJson(baseUrl, 'GET', '/api/team/instances/swarm/sw_http_v2/plan');
  assert.equal(gotPlan.status, 200);
  assert.equal(gotPlan.json.plan.revision, updPlan.json.plan.revision);

  const detail = await reqJson(baseUrl, 'GET', '/api/team/instances/swarm/sw_http_v2');
  assert.equal(detail.status, 200);
  assert.equal(detail.json.plan.goal.title, 'AgentSoul 4.5 蜂群融合');

  // Channels API：建频道 + 订阅
  const chCreate = await reqJson(baseUrl, 'POST', '/api/team/instances/swarm/sw_http_v2/channels', {
    token,
    body: { action: 'create', channel: 'ops', description: '运维域', subscribers: ['dev-1'] },
  });
  assert.equal(chCreate.status, 200);
  assert.equal(chCreate.json.channel.name, 'ops');

  // Board API：发帖 + 精确 seqs 拉取
  const post1 = await reqJson(baseUrl, 'POST', '/api/team/instances/swarm/sw_http_v2/board', {
    token,
    body: { agent: 'coordinator', channel: 'ops', text: '@#ops 启动巡检' },
  });
  assert.equal(post1.status, 200);
  const seq1 = post1.json.entry.seq;
  assert.equal(post1.json.woke[0].name, 'dev-1');

  const readSeqs = await reqJson(baseUrl, 'GET', `/api/team/instances/swarm/sw_http_v2/board?seqs=${seq1}`);
  assert.equal(readSeqs.status, 200);
  assert.deepEqual(readSeqs.json.entries.map((e) => e.seq), [seq1]);

  // 热切模型 API（保留上下文）
  const beforeSid = swarmMgr.getSwarm('sw_http_v2').roster.get('dev-1').sessionId;
  const swModel = await reqJson(baseUrl, 'POST', '/api/team/instances/swarm/sw_http_v2/members/dev-1/model', {
    token,
    body: { pool: 'deepseek', reason: 'http_hot_switch' },
  });
  assert.equal(swModel.status, 200);
  assert.equal(swModel.json.contextPreserved, true);
  assert.equal(swModel.json.sessionId, beforeSid);
  assert.equal(swModel.json.member.model, 'deepseek-v4.1-flash');

  // 席位控制 API（away -> return）
  const seatAway = await reqJson(baseUrl, 'POST', '/api/team/instances/swarm/sw_http_v2/members/dev-1/seat', {
    token,
    body: { action: 'away', reason: 'coffee' },
  });
  assert.equal(seatAway.status, 200);
  assert.equal(seatAway.json.member.away, true);

  const seatReturn = await reqJson(baseUrl, 'POST', '/api/team/instances/swarm/sw_http_v2/members/dev-1/seat', {
    token,
    body: { action: 'return' },
  });
  assert.equal(seatReturn.status, 200);
  assert.equal(seatReturn.json.member.away, false);
  assert.equal(seatReturn.json.member.status, 'waiting');

  // 定向敲门 API
  const knockRes = await reqJson(baseUrl, 'POST', '/api/team/instances/swarm/sw_http_v2/knock', {
    token,
    body: { targets: ['dev-1'], text: '请确认联调通过' },
  });
  assert.equal(knockRes.status, 200);
  assert.equal(knockRes.json.woke[0].name, 'dev-1');

  // 委员会密封红线验证：关联未封轮委员会的 Swarm 必须拒绝直读/写入 /plan、/board 及全部 5 条插件写路由 + TeamHub stall-check
  const sealedSw = await swarmMgr.createSwarm({
    id: 'sw_sealed_check',
    title: '密封测试',
    meta: { committeeId: 'cm_nonexistent_failclosed' },
  });
  assert.equal(sealedSw.ok, true);
  const sealedPlan = await reqJson(baseUrl, 'GET', '/api/team/instances/swarm/sw_sealed_check/plan');
  assert.equal(sealedPlan.status, 403);
  assert.equal(sealedPlan.json.code, 'COMMITTEE_SEALED');
  const sealedBoard = await reqJson(baseUrl, 'GET', '/api/team/instances/swarm/sw_sealed_check/board');
  assert.equal(sealedBoard.status, 403);
  assert.equal(sealedBoard.json.code, 'COMMITTEE_SEALED');

  // P1-2 回归：TeamHub /stall-check 必须拦截密封委员会
  const sealedTeamStall = await reqJson(baseUrl, 'POST', '/api/team/instances/swarm/sw_sealed_check/stall-check', {
    token,
    body: { force: true },
  });
  assert.equal(sealedTeamStall.status, 403);
  assert.equal(sealedTeamStall.json.code, 'COMMITTEE_SEALED');

  // P1-1 回归：plugins/soul-swarm 5 条写路由全部强制拦截密封委员会（403 COMMITTEE_SEALED）
  const sealedPluginRoutes = [
    { path: '/api/p/soul-swarm/swarms/sw_sealed_check/channels', body: { action: 'create', channel: 'leak' } },
    { path: '/api/p/soul-swarm/swarms/sw_sealed_check/members/dev-1/model', body: { pool: 'deepseek' } },
    { path: '/api/p/soul-swarm/swarms/sw_sealed_check/members/dev-1/seat', body: { action: 'away' } },
    { path: '/api/p/soul-swarm/swarms/sw_sealed_check/knock', body: { targets: ['dev-1'], text: 'inject' } },
    { path: '/api/p/soul-swarm/swarms/sw_sealed_check/stall-check', body: { force: true } },
  ];
  for (const item of sealedPluginRoutes) {
    const res = await reqJson(baseUrl, 'POST', item.path, { token, body: item.body });
    assert.equal(res.status, 403, `${item.path} 必须返回 403 COMMITTEE_SEALED`);
    assert.equal(res.json.code, 'COMMITTEE_SEALED', `${item.path} 错误码必须为 COMMITTEE_SEALED`);
  }

  // P1-2 回归：只读 TeamHub 直调 checkSwarmStall 必须拒绝且不得落盘
  const seqBeforeRoStall = swarmMgr.getSwarm('sw_http_v2').board.seq;
  const roTeamHub = createTeamHub({ dataDir: dir, pluginHost, store, bus, readonly: true });
  const directRoStall = await roTeamHub.checkSwarmStall('sw_http_v2', { force: true });
  assert.equal(directRoStall.ok, false);
  assert.equal(directRoStall.status, 403);
  assert.equal(directRoStall.code, 'SOUL_READONLY');
  assert.equal(swarmMgr.getSwarm('sw_http_v2').board.seq, seqBeforeRoStall, '只读 checkSwarmStall 绝不可写入 board.jsonl');

  // P1-4 回归：POST /api/team/soul/spawn 必须透传 template（激活模板协议与默认频道，非法模板返回 400 UNKNOWN_TEMPLATE）
  const badTplSpawn = await reqJson(baseUrl, 'POST', '/api/team/soul/spawn', {
    token,
    body: { title: '非法模板', prompt: '测试', role: 'author', template: 'no-such-template' },
  });
  assert.equal(badTplSpawn.status, 400);
  assert.equal(badTplSpawn.json.code, 'UNKNOWN_TEMPLATE');

  const tplSpawn = await reqJson(baseUrl, 'POST', '/api/team/soul/spawn', {
    token,
    body: {
      title: '桌面模板直启联调',
      prompt: '按 parallel-feature 模板启动并行开发',
      role: 'author',
      template: 'parallel-feature',
      workspaceMode: 'branch',
    },
  });
  assert.equal(tplSpawn.status, 200);
  assert.equal(tplSpawn.json.ok, true);
  assert.equal(tplSpawn.json.template, 'parallel-feature');
  assert.equal(tplSpawn.json.protocol.stallWatchdog, true);
  assert.equal(tplSpawn.json.protocol.autoTriggerVerifier, true);
  assert.equal(tplSpawn.json.member.workspaceMode, 'branch');
  const tplDetail = await reqJson(baseUrl, 'GET', `/api/team/instances/swarm/${tplSpawn.json.swarmId}`);
  assert.equal(tplDetail.status, 200);
  assert.equal(tplDetail.json.template, 'parallel-feature');
  const tplChNames = tplDetail.json.channels.map((c) => c.name || c.channel);
  assert.ok(tplChNames.includes('main') && tplChNames.includes('dev') && tplChNames.includes('qa'),
    'parallel-feature 模板应自动创建 main/dev/qa 默认频道，实际: ' + JSON.stringify(tplChNames));

  // 只读模式拦截写路由
  process.env.AGENT_SOUL_READONLY = '1';
  const roPlan = await reqJson(baseUrl, 'POST', '/api/team/instances/swarm/sw_http_v2/plan', {
    token,
    body: { goal: { title: 'readonly-blocked' } },
  });
  assert.equal(roPlan.status, 403);
  assert.equal(roPlan.json.code, 'SOUL_READONLY');
});

test('6. P1-3 回归：fileOwnership 前缀/后缀/多层 glob 通配符精确匹配、双向冲突检测与防 ReDoS', () => {
  // 具体路径 <-> glob 匹配
  assert.equal(pathMatchesOwnership('src/memory/echo-event-worlds.mjs', ['src/memory/echo-event*']), true);
  assert.equal(pathMatchesOwnership('src/memory/echo-kernel.mjs', ['src/memory/echo-event*']), false);
  assert.equal(pathMatchesOwnership('test/v450-echo.test.mjs', ['test/v450-*.test.mjs']), true);
  assert.equal(pathMatchesOwnership('test/v440-echo.test.mjs', ['test/v450-*.test.mjs']), false);
  assert.equal(pathMatchesOwnership('src/team/sub/deep.mjs', ['src/**/*.mjs']), true);
  assert.equal(pathMatchesOwnership('src/team/sub/deep.txt', ['src/**/*.mjs']), false);
  assert.equal(pathMatchesOwnership('src/team/team-hub.mjs', ['src/team']), true);
  assert.equal(pathMatchesOwnership('src/team-extra/a.mjs', ['src/team']), false);

  // glob <-> 具体路径 与 glob <-> glob 冲突交集
  assert.equal(patternsOverlap('src/memory/echo-event*', 'src/memory/echo-event-worlds.mjs'), true);
  assert.equal(patternsOverlap('src/memory/echo-event-worlds.mjs', 'src/memory/echo-event*'), true);
  assert.equal(patternsOverlap('test/v450-*.test.mjs', 'test/v450-echo.test.mjs'), true);
  assert.equal(patternsOverlap('test/v450-*.test.mjs', 'test/*-echo.test.mjs'), true);
  assert.equal(patternsOverlap('test/v450-*.test.mjs', 'test/v440-*.test.mjs'), false);
  assert.equal(patternsOverlap('src/team/a.mjs', 'src/team/b.mjs'), false);
  assert.equal(patternsOverlap('src/team/*.mjs', 'src/team'), true);
  assert.equal(patternsOverlap('src/**/*.mjs', 'src/team/team-hub.mjs'), true);
  assert.equal(patternsOverlap('plugins/soul-swarm/**', 'src/team/**'), false);

  // 防 ReDoS：病态多星号模式在毫秒级完成
  const t0 = Date.now();
  assert.equal(
    pathMatchesOwnership('src/' + 'a'.repeat(40) + 'c', ['src/' + 'a*'.repeat(12) + 'b']),
    false,
  );
  assert.equal(
    patternsOverlap('src/' + 'a*'.repeat(10) + 'b', 'src/' + 'a*'.repeat(10) + 'c'),
    false,
  );
  assert.ok(Date.now() - t0 < 500, 'glob 匹配与交集判定应线性/多项式级完成，无 ReDoS 风险');
});
async function directedFixture(t){
  const dir=makeTempDir('as-directed-wake-');
  const {adapters,calls}=createMockSoulAdapters();
  const mgr=new SwarmManager({dataDir:dir,adapters,monitorIntervalMs:0});
  t.after(async()=>{await mgr.dispose();fs.rmSync(dir,{recursive:true,force:true,maxRetries:3});});
  await mgr.init();
  await mgr.createSwarm({id:'direct',owner:'lead',channels:['review']});
  for(const name of ['alice','bob','carol']){
    await mgr.addMember('direct',{name,host:'soul',channel:'review',
      role:name==='carol'?'verifier':'author',mentionsOnly:name!=='bob'});
    await mgr.markMemberWaiting('direct',name);
  }
  return {mgr,calls};
}

test('Directed wake keeps quoted names, tags and channel text from starting other seats',async t=>{
  const {mgr,calls}=await directedFixture(t);
  const body='核对原文 @bob @all @#review [done]。';
  const r=await mgr.steerControl('direct',{channel:'review',text:'/to alice. '+body});
  assert.equal(r.ok,true);assert.deepEqual(r.targets,['alice']);
  assert.deepEqual(r.woke.map(w=>w.name),['alice']);
  assert.deepEqual(r.entry.mentions,['alice']);assert.ok(!r.entry.channelMentions?.length);
  assert.ok(r.entry.text.includes(body));
  assert.equal(calls.followup.length,1);
  assert.equal(mgr.getSwarm('direct').roster.get('bob').status,'waiting');
  await mgr.markMemberWaiting('direct','alice');
  const watched=await mgr.knockMembers('direct',{channel:'review',targets:['alice'],text:'请单独核对'});
  assert.deepEqual(watched.woke.map(w=>w.name),['alice']);
});

test('Directed wake rejects incomplete /to and missing targets before falling back to a broadcast',async t=>{
  const {mgr,calls}=await directedFixture(t);
  for(const text of ['/to','/to alice','/to alice all. 核对','/to unknown. 讨论']){
    const r=await mgr.steerControl('direct',{text});
    assert.equal(r.ok,false);assert.notEqual(r.mode,'broadcast');
  }
  assert.equal(calls.followup.length+calls.steer.length,0);
  const broadcast=await mgr.steerControl('direct',{text:'/to all. 逐人确认'});
  assert.equal(broadcast.mode,'broadcast');assert.equal(broadcast.targets.length,3);
});

test('Directed wake honors a rejected board write before touching adapters',async t=>{
  const {mgr,calls}=await directedFixture(t);
  assert.equal((await mgr.archiveChannel('direct','review',{archived:true})).ok,true);
  const r=await mgr.steerControl('direct',{target:'alice',channel:'review',text:'先看这份记录'});
  assert.equal(r.ok,false);assert.equal(r.code,'CHANNEL_ARCHIVED');
  assert.equal(calls.followup.length+calls.steer.length,0);
});
