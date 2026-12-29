/**
 * AgentSoul 多智能体群聊室（Federation Room v1.6）回归测试套件
 *
 * 完整覆盖 v1.6 架构方案第六节强制新增的 7 项回归测试（用例 21–27）：
 * 21. 剩 1 回合时同时点名 3 人 + 后台扫描 + 主人催促并发撞车
 * 22. 暂停期间加人并触发旧队列补位
 * 23. 分别注入事务提交失败与导出 board.jsonl 失败
 * 24. 派发请求发出后崩溃，宿主无法对账
 * 25. 正式回复、重复回复、启动回执乱序抵达
 * 26. 四人两轮改稿，额度分别设为 6 与 8（含缺审名单与送主人审阅）
 * 27. 普通协作板与 chat_room 群聊并存互不干扰
 */

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { SwarmManager } from '../plugins/soul-swarm/lib/swarm-manager.mjs';

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

test('用例 21：剩 1 回合时同时点名 3 人，后台扫描与主人催促并发撞车 → 仅启动 1 次且预留+消耗仅 +1', async (t) => {
  const dir = makeTempDir('soul-chatroom-21-');
  let dispatchCount = 0;
  const mgr = new SwarmManager({
    dataDir: dir,
    monitorIntervalMs: 0,
    chatRoomDispatchFn: async (permit) => {
      dispatchCount += 1;
      await new Promise((r) => setTimeout(r, 20));
      return { delivered: true, modelStarted: true, runId: `run_${permit.turnId}` };
    },
  });
  t.after(async () => {
    await mgr.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await mgr.init();

  // 最低额度 2，先消耗 1 回合，剩余 1 回合
  const created = await mgr.createSwarm({
    id: 'room_21',
    title: '并发撞车测试',
    owner: 'owner',
    mode: 'chat_room',
    sharedTurnLimit: 2,
    schedulePolicy: 'directed_qa',
  });
  assert.equal(created.ok, true);

  for (const name of ['qibai', 'hajimao', 'claude', 'dafeiyu']) {
    const a = await mgr.addMember('room_21', { name, host: 'soul', executionMode: 'auto' });
    assert.equal(a.ok, true);
    assert.equal(a.dispatched, false);
  }

  // 先正常消耗第 1 回合
  const first = await mgr.chatRoomScheduler.scheduleRoom('room_21', { trigger: 'first' });
  assert.equal(first.ok, true);
  await mgr.post('room_21', {
    agent: first.permit.memberId,
    turnId: first.permit.turnId,
    generation: first.permit.generation,
    text: '第一回合完成',
    autoWake: false,
  });
  assert.equal(dispatchCount, 1);

  // 现在仅剩 1 回合！同时点名 3 人 + 后台扫描 + 主人催促并发撞车
  const sw = mgr.getSwarm('room_21');
  const results = await Promise.all([
    mgr.post('room_21', { agent: 'owner', text: '@hajimao @claude @dafeiyu 大家快来', isOwnerMessage: true, autoWake: true }),
    mgr._wakeIfUnreadMention(sw, 'claude'),
    mgr.chatRoomScheduler.scheduleRoom('room_21', { preferredMemberId: 'dafeiyu', trigger: 'owner_nudge' }),
    mgr.chatRoomScheduler.scheduleRoom('room_21', { preferredMemberId: 'qibai', trigger: 'bg_scan' }),
  ]);

  assert.equal(dispatchCount, 2, '剩余 1 回合时并发撞车，总启动次数只能再增加 1 次');
  const room = mgr.chatRoomStore.getRoom('room_21');
  assert.equal(room.turnsConsumed + room.turnsReserved, 2, '预留与消耗合计仅增加 1（总计 2）');
  assert.ok(results[0].ok);
});

test('用例 22：暂停期间加人并触发旧队列补位 → 零启动，恢复后按新 membershipRevision 名单选人', async (t) => {
  const dir = makeTempDir('soul-chatroom-22-');
  const dispatchedMembers = [];
  const mgr = new SwarmManager({
    dataDir: dir,
    monitorIntervalMs: 0,
    chatRoomDispatchFn: async (permit) => {
      dispatchedMembers.push(permit.memberId);
      return { delivered: true, modelStarted: true, runId: `run_${permit.turnId}` };
    },
  });
  t.after(async () => {
    await mgr.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await mgr.init();

  await mgr.createSwarm({ id: 'room_22', mode: 'chat_room', sharedTurnLimit: 6 });
  await mgr.addMember('room_22', { name: 'qibai', host: 'soul', executionMode: 'auto' });

  // 主人暂停房间
  const paused = await mgr.controlChatRoom('room_22', {
    action: 'pause',
    ownerVerified: true,
    ownerRequestId: 'req_pause_1',
  });
  assert.equal(paused.ok, true);
  assert.equal(paused.room.roomState, 'paused');
  const revBeforeAdd = paused.room.membershipRevision;

  // 暂停期间加人 + 强行触发旧 _drainQueue 补位
  const added = await mgr.addMember('room_22', { name: 'dafeiyu', host: 'soul', executionMode: 'auto' });
  assert.equal(added.ok, true);
  assert.equal(added.room.membershipRevision, revBeforeAdd + 1);

  const sw = mgr.getSwarm('room_22');
  sw.spawnQueue.push({ name: 'ghost', host: 'soul' });
  await mgr._drainQueue(sw);
  await mgr.chatRoomScheduler.scheduleRoom('room_22', { trigger: 'during_pause' });

  assert.equal(dispatchedMembers.length, 0, '暂停期间加人与旧队列补位必须零启动');

  // 恢复后按新 membershipRevision 选人
  const resumed = await mgr.controlChatRoom('room_22', {
    action: 'resume',
    ownerVerified: true,
    ownerRequestId: 'req_resume_1',
  });
  assert.equal(resumed.ok, true);
  assert.equal(dispatchedMembers.length, 1);
  assert.equal(resumed.scheduled.permit.membershipRevision, revBeforeAdd + 1);
});

test('用例 23：分别注入事务提交失败与导出 board.jsonl 失败 → 前者无可见消息，后者可重建且不重复扣费', async (t) => {
  const dir = makeTempDir('soul-chatroom-23-');
  const mgr = new SwarmManager({
    dataDir: dir,
    monitorIntervalMs: 0,
    chatRoomDispatchFn: async (permit) => ({ delivered: true, modelStarted: true, runId: `run_${permit.turnId}` }),
  });
  t.after(async () => {
    await mgr.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await mgr.init();

  await mgr.createSwarm({ id: 'room_23', mode: 'chat_room', sharedTurnLimit: 6 });
  await mgr.addMember('room_23', { name: 'qibai', host: 'soul', executionMode: 'auto' });

  const s1 = await mgr.chatRoomScheduler.scheduleRoom('room_23', { trigger: 't1' });
  assert.equal(s1.ok, true);

  // 23a. 注入事务提交失败：应回滚且无可见消息
  assert.throws(() => {
    mgr.chatRoomScheduler.settleReply('room_23', {
      turnId: s1.permit.turnId,
      generation: s1.permit.generation,
      memberId: 'qibai',
      text: '这条不应该落盘',
      beforeCommitHook: () => {
        throw new Error('INJECTED_TX_COMMIT_FAILURE');
      },
    });
  }, /INJECTED_TX_COMMIT_FAILURE/);

  const afterFail = await mgr.readBoard('room_23');
  assert.equal(afterFail.entries.length, 0, '事务失败后不得有任何可见消息');

  // 23b. 注入导出 board.jsonl 失败：事务库仍正常提交，且可从事务库重建不重复扣费
  const exportPath = path.join(dir, 'swarms', 'room_23', 'board.jsonl');
  const settled = mgr.chatRoomScheduler.settleReply(
    'room_23',
    {
      turnId: s1.permit.turnId,
      generation: s1.permit.generation,
      memberId: 'qibai',
      text: '正式落盘的答复',
    },
    {
      boardExportPath: exportPath,
      writeFileFn: () => {
        throw new Error('INJECTED_BOARD_EXPORT_FAILURE');
      },
    },
  );
  assert.equal(settled.ok, true);
  assert.match(settled.boardExportWarning, /INJECTED_BOARD_EXPORT_FAILURE/);
  assert.equal(mgr.chatRoomStore.getRoom('room_23').turnsConsumed, 1);

  // 从事务库重建 board.jsonl，预算不重复扣费
  const rebuilt = mgr.chatRoomStore.exportBoardJsonl('room_23', exportPath);
  assert.equal(rebuilt.ok, true);
  assert.equal(rebuilt.count, 1);
  assert.equal(mgr.chatRoomStore.getRoom('room_23').turnsConsumed, 1);
  assert.ok(fs.readFileSync(exportPath, 'utf8').includes('正式落盘的答复'));
});

test('用例 24：派发请求发出后崩溃且宿主无法对账 → 重启后保持暂停、保留预留、不重复派发', async (t) => {
  const dir = makeTempDir('soul-chatroom-24-');
  let dispatchCalls = 0;

  const mgr1 = new SwarmManager({
    dataDir: dir,
    monitorIntervalMs: 0,
    chatRoomDispatchFn: async () => {
      dispatchCalls += 1;
      // 模拟发出后连接中断，无法确认宿主是否启动
      return { ambiguousLost: true, error: 'connection_reset_after_send' };
    },
  });
  await mgr1.init();
  await mgr1.createSwarm({ id: 'room_24', mode: 'chat_room', sharedTurnLimit: 4 });
  await mgr1.addMember('room_24', { name: 'qibai', host: 'soul', executionMode: 'auto' });

  const r1 = await mgr1.chatRoomScheduler.scheduleRoom('room_24', { trigger: 'start' });
  assert.equal(r1.ok, false);
  assert.equal(r1.ambiguousLost, true);
  assert.equal(r1.room.roomState, 'paused');
  assert.equal(r1.room.turnsReserved, 1);
  await mgr1.dispose();

  // 模拟进程重启
  const mgr2 = new SwarmManager({
    dataDir: dir,
    monitorIntervalMs: 0,
    chatRoomDispatchFn: async () => {
      dispatchCalls += 1;
      return { delivered: true, modelStarted: true };
    },
  });
  t.after(async () => {
    await mgr2.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await mgr2.init();

  const recoveredRoom = mgr2.chatRoomStore.getRoom('room_24');
  assert.equal(recoveredRoom.roomState, 'paused', '重启后必须保持暂停');
  assert.equal(recoveredRoom.turnsReserved, 1, '重启后必须保留预留');

  // 尝试调度：必须被拒绝，绝不盲重发
  const retry = await mgr2.chatRoomScheduler.scheduleRoom('room_24', { trigger: 'after_restart' });
  assert.equal(retry.ok, false);
  assert.equal(dispatchCalls, 1, '重启后不得重复派发');
});

test('用例 25：正式回复、重复回复、启动回执乱序抵达 → 仅落盘 1 条、计 1 次消耗、冲突内容拒绝', async (t) => {
  const dir = makeTempDir('soul-chatroom-25-');
  const mgr = new SwarmManager({
    dataDir: dir,
    monitorIntervalMs: 0,
    // 模拟回执延迟：先不返回 modelStarted
    chatRoomDispatchFn: async (permit) => ({ delivered: true, modelStarted: false, runId: `run_${permit.turnId}` }),
  });
  t.after(async () => {
    await mgr.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await mgr.init();

  await mgr.createSwarm({ id: 'room_25', mode: 'chat_room', sharedTurnLimit: 6 });
  await mgr.addMember('room_25', { name: 'qibai', host: 'soul', executionMode: 'auto' });

  const s = await mgr.chatRoomScheduler.scheduleRoom('room_25', { trigger: 'start' });
  assert.equal(s.ok, true);
  assert.equal(mgr.chatRoomStore.getRoom('room_25').turnsReserved, 1);
  assert.equal(mgr.chatRoomStore.getRoom('room_25').turnsConsumed, 0);

  // 1. 正式回复先于 model_started 回执抵达
  const reply1 = await mgr.post('room_25', {
    agent: 'qibai',
    turnId: s.permit.turnId,
    generation: s.permit.generation,
    text: '这是正式答复 A',
    autoWake: false,
  });
  assert.equal(reply1.ok, true);
  assert.equal(reply1.idempotent, false);
  assert.equal(mgr.chatRoomStore.getRoom('room_25').turnsConsumed, 1);
  assert.equal(mgr.chatRoomStore.getRoom('room_25').turnsReserved, 0);

  // 2. 同内容重复回复 → 幂等返回原收据，不重复落盘不重复扣费
  const replyDup = await mgr.post('room_25', {
    agent: 'qibai',
    turnId: s.permit.turnId,
    generation: s.permit.generation,
    text: '这是正式答复 A',
    autoWake: false,
  });
  assert.equal(replyDup.ok, true);
  assert.equal(replyDup.idempotent, true);
  assert.equal(replyDup.receipt.roomSeq, reply1.receipt.roomSeq);

  // 3. 冲突内容重复回复 → 拒绝
  const replyConflict = await mgr.post('room_25', {
    agent: 'qibai',
    turnId: s.permit.turnId,
    generation: s.permit.generation,
    text: '篡改后的答复 B',
    autoWake: false,
  });
  assert.equal(replyConflict.ok, false);
  assert.equal(replyConflict.code, 'CONFLICTING_DUPLICATE_REPLY');

  // 4. 迟到的 model_started 回执抵达 → 幂等返回，绝不再扣额
  const lateAck = mgr.chatRoomStore.recordDispatchOutcomeTx('room_25', s.permit.turnId, s.permit.generation, {
    outcome: 'model_started',
    runId: `run_${s.permit.turnId}`,
  });
  assert.equal(lateAck.ok, true);
  assert.equal(lateAck.idempotent, true);
  assert.equal(mgr.chatRoomStore.getRoom('room_25').turnsConsumed, 1);
  assert.equal((await mgr.readBoard('room_25')).entries.length, 1);
});

test('用例 26：四人两轮改稿，额度 6 时精确列出 2 份缺审后暂停；额度 8 时全部复审通过送主人审阅', async (t) => {
  const dir = makeTempDir('soul-chatroom-26-');
  const mgr = new SwarmManager({
    dataDir: dir,
    monitorIntervalMs: 0,
    chatRoomDispatchFn: async (permit) => ({ delivered: true, modelStarted: true, runId: `run_${permit.turnId}` }),
  });
  t.after(async () => {
    await mgr.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await mgr.init();

  async function runTwoRoundReview(roomId, limit) {
    await mgr.createSwarm({
      id: roomId,
      mode: 'chat_room',
      sharedTurnLimit: limit,
      reviewPolicy: { requiredReviewers: ['hajimao', 'claude', 'dafeiyu'] },
    });
    for (const name of ['qibai', 'hajimao', 'claude', 'dafeiyu']) {
      await mgr.addMember(roomId, { name, host: 'soul', executionMode: 'auto' });
    }

    const steps = [
      // 第一轮：栖白提 A 稿 + 3 位各审 1 次
      { member: 'qibai', artifact: 'doc-1', hash: 'hash-A', disp: null, text: '提交 A 稿' },
      { member: 'hajimao', artifact: 'doc-1', hash: 'hash-A', disp: 'request_changes', text: 'A 稿需修改' },
      { member: 'claude', artifact: 'doc-1', hash: 'hash-A', disp: 'approve', text: 'A 稿通过' },
      { member: 'dafeiyu', artifact: 'doc-1', hash: 'hash-A', disp: 'approve', text: 'A 稿通过' },
      // 第二轮：栖白改 B 稿 + 3 位复审
      { member: 'qibai', artifact: 'doc-1', hash: 'hash-B', disp: null, text: '提交 B 稿' },
      { member: 'hajimao', artifact: 'doc-1', hash: 'hash-B', disp: 'approve', text: 'B 稿复审通过' },
      { member: 'claude', artifact: 'doc-1', hash: 'hash-B', disp: 'approve', text: 'B 稿复审通过' },
      { member: 'dafeiyu', artifact: 'doc-1', hash: 'hash-B', disp: 'approve', text: 'B 稿复审通过' },
    ];

    let exhaustedRes = null;
    for (const st of steps) {
      const s = await mgr.chatRoomScheduler.scheduleRoom(roomId, { trigger: 'step', allowDirectedQa: false });
      if (!s.ok) {
        exhaustedRes = s;
        break;
      }
      assert.equal(s.permit.memberId, st.member);
      await mgr.post(roomId, {
        agent: st.member,
        turnId: s.permit.turnId,
        generation: s.permit.generation,
        text: st.text,
        candidateArtifactId: st.artifact,
        baseContentHash: st.hash,
        reviewDisposition: st.disp,
        autoWake: false,
      });
    }
    return {
      exhaustedRes,
      room: mgr.chatRoomStore.getRoom(roomId),
      reviewSummary: mgr.chatRoomStore.evaluateReviewStatus(roomId),
    };
  }

  // 额度 6：B 稿仅收到 hajimao 1 份复审后耗尽，精确列出 claude 与 dafeiyu 2 份缺审并暂停
  const res6 = await runTwoRoundReview('room_26_limit6', 6);
  assert.equal(res6.exhaustedRes.code, 'TURN_LIMIT_EXHAUSTED');
  assert.equal(res6.room.roomState, 'paused');
  assert.deepEqual(res6.reviewSummary.missingReviewers, ['claude', 'dafeiyu']);
  assert.equal(res6.reviewSummary.readyForOwnerReview, false);

  // 额度 8：3 位全部复审通过，满足送主人审阅条件
  const res8 = await runTwoRoundReview('room_26_limit8', 8);
  assert.equal(res8.exhaustedRes, null);
  assert.deepEqual(res8.reviewSummary.missingReviewers, []);
  assert.equal(res8.reviewSummary.readyForOwnerReview, true);
});

test('用例 27：普通协作板与 chat_room 群聊并存 → 普通板行为不变，群聊严格排队，预算互不干扰', async (t) => {
  const dir = makeTempDir('soul-chatroom-27-');
  const mgr = new SwarmManager({
    dataDir: dir,
    monitorIntervalMs: 0,
    chatRoomDispatchFn: async (permit) => ({ delivered: true, modelStarted: true, runId: `run_${permit.turnId}` }),
  });
  t.after(async () => {
    await mgr.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await mgr.init();

  // 创建普通协作板（mode 默认 swarm）
  const normal = await mgr.createSwarm({ id: 'normal_board', title: '普通协作板' });
  assert.equal(normal.ok, true);
  assert.equal(normal.mode, 'swarm');
  await mgr.addMember('normal_board', { name: 'ext1', host: 'external' });
  await mgr.addMember('normal_board', { name: 'ext2', host: 'external' });

  // 创建 chat_room 群聊
  const chat = await mgr.createSwarm({ id: 'chat_27', mode: 'chat_room', sharedTurnLimit: 3 });
  assert.equal(chat.ok, true);
  await mgr.addMember('chat_27', { name: 'qibai', host: 'soul', executionMode: 'auto' });
  await mgr.addMember('chat_27', { name: 'dafeiyu', host: 'soul', executionMode: 'auto' });

  // 普通板同时 @ext1 @ext2：保持原有逐个唤醒行为
  const normalPost = await mgr.post('normal_board', {
    agent: 'owner',
    text: '@ext1 @ext2 同步开工',
    autoWake: true,
  });
  assert.equal(normalPost.ok, true);
  assert.equal(normalPost.woke.length, 2, '普通协作板保持原有逐个唤醒行为');

  // 群聊发帖同时 @qibai @dafeiyu：严格排队，仅启动 1 人，且预算独立
  const chatPost = await mgr.post('chat_27', {
    agent: 'owner',
    text: '@qibai @dafeiyu 顺序讨论',
    isOwnerMessage: true,
    autoWake: true,
  });
  assert.equal(chatPost.ok, true);
  assert.equal(chatPost.scheduled.ok, true);
  assert.equal(mgr.chatRoomStore.getRoom('chat_27').turnsConsumed, 1);
  assert.equal(mgr.getSwarm('normal_board').board.entries.length, 1);
});

test('Codex uses recent room context, reuses one agent and never posts logs or stale replies', async t => {
  const { EventEmitter } = await import('node:events');
  const engine = new EventEmitter();
  const prompts = [];
  engine.spawnAgent = ({ prompt }) => {
    prompts.push(prompt);
    return { id: 'cx' };
  };
  engine.getAgent = id => ({ id, status: 'done', lastMessage: 'stale' });
  engine.steerAgent = (id, prompt) => {
    assert.equal(id, 'cx');
    prompts.push(prompt);
  };
  engine.getTurnReply = () => 'clean reply';
  const dir = makeTempDir('soul-chatroom-codex-');
  const mgr = new SwarmManager({ dataDir: dir, codexEngine: engine, monitorIntervalMs: 0 });
  t.after(async () => {
    await mgr.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await mgr.init();
  const id = 'codex-room';
  await mgr.createSwarm({ id, mode: 'chat_room', sharedTurnLimit: 10 });
  mgr.chatRoomStore.addMember(id, {
    memberId: 'codex', memberInstanceId: 'codex:codex', host: 'codex',
    executionMode: 'auto', displayName: '小助手',
  });
  const send = (text, autoWake = true) => mgr.post(id, { agent: 'owner', isOwnerMessage: true, text, autoWake });
  for (let i = 0; i < 35; i++) await send('history-' + i, false);
  const last = () => mgr.chatRoomStore.readMessages(id, {}).at(-1).text;
  await send('@小助手 latest');
  engine.emit('output', { id: 'cx', text: 'Warning: private log' });
  engine.emit('state', { id: 'cx', status: 'done' });
  await new Promise(resolve => setImmediate(resolve));
  assert.match(prompts[0], /@小助手 latest/);
  assert.doesNotMatch(prompts[0], /history-10/);
  assert.equal(last(), 'clean reply');
  await send('@小助手 again');
  engine.emit('state', { id: 'cx', status: 'error' });
  await new Promise(resolve => setImmediate(resolve));
  assert.match(prompts[1], /clean reply/);
  assert.match(last(), /未能生成回复/);
  assert.equal(engine.listenerCount('state'), 0);
});

test('Codex room server isolates threads, handles early events and ignores duplicates and cancelled turns', async () => {
  const { RoomServer } = await import('../plugins/soul-swarm/lib/codex-room-server.mjs');
  const server = new RoomServer({ _redact: text => text });
  const replies = [];
  const efforts = [];
  let threads = 0;
  const done = (threadId, id, text) => server.event({
    method: 'turn/completed',
    params: { threadId, turn: { id, status: 'completed', items: [{ type: 'agentMessage', text }] } },
  });
  server.start = async () => {};
  server.rpc = async (method, params) => {
    if (method === 'thread/start') return { thread: { id: String(++threads) } };
    if (method === 'turn/start') {
      efforts.push(params.effort);
      const id = String(efforts.length);
      if (id === '3') done(params.threadId, id, 'early');
      return { turn: { id } };
    }
  };
  const ask = (room, effort = 'low') => server.chat(room, 'test', effort, text => replies.push([room, text]));
  const a = await ask('A');
  const b = await ask('B');
  assert.notEqual(a, b);
  done(b, '1', 'wrong thread');
  done(b, '2', 'second');
  done(a, '1', 'first');
  done(a, '1', 'duplicate');
  assert.equal(await ask('A', 'medium'), a);
  await ask('B');
  server.cancel('B');
  done(b, '4', 'late');
  assert.deepEqual(efforts, ['low', 'low', 'medium', 'low']);
  assert.deepEqual(replies, [['B', 'second'], ['A', 'first'], ['A', 'early']]);
  assert.equal(server.active.size, 0);
  server.close(true);
});
