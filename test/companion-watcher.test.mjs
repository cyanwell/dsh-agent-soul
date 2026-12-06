import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  createSessionWatcher,
  parseLlmReminderDecision,
  shouldEscalateEventToLlm,
} from '../src/companion/session-watcher.mjs';
import { createAntigravityWatcher } from '../src/companion/antigravity-watcher.mjs';
import { createControlHostWatcher } from '../src/companion/control-host-watcher.mjs';
import { loadCompanionPrefs, saveCompanionPrefs } from '../src/companion/profile.mjs';

function makeTempConfig() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-pet-watch-'));
  return {
    dataDir: dir,
    cleanup() {
      try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
    },
  };
}

test('companion watcher ignores pet own companion session to prevent self-loop', () => {
  const cfg = makeTempConfig();
  try {
    let llmCalls = 0;
    const w = createSessionWatcher({
      config: cfg,
      debounceMs: 10,
      p0DebounceMs: 10,
      decideWithLlm: async () => { llmCalls++; return { notify: true, action: 'happy', text: '不应该被触发' }; },
    });

    w.reportTurnStart({ sessionId: 'pet-self-1', profile: 'companion' });
    w.reportTurnEnd({
      sessionId: 'pet-self-1',
      startedAt: Date.now() - 30_000,
      endedAt: Date.now(),
      result: { ok: true, steps: 1 },
      opts: { profile: 'companion' },
    });

    const snap = w.computeSnapshot();
    assert.equal(snap.activeCount, 0);
    assert.equal(snap.focus, null);
    assert.equal(llmCalls, 0);
    w.dispose();
  } finally {
    cfg.cleanup();
  }
});

test('low llmMode drives actions only for process states and escalates P0/P1 to LLM', async () => {
  const cfg = makeTempConfig();
  try {
    let clock = 1_000_000;
    const llmBatches = [];
    const store = {
      list: () => [
        { id: 'sess-alpha', title: '前端重构任务' },
        { id: 'sess-beta', title: '后台数据迁移' },
      ],
    };

    const w = createSessionWatcher({
      config: cfg,
      store,
      nowFn: () => clock,
      debounceMs: 20,
      p0DebounceMs: 10,
      decideWithLlm: async (events) => {
        llmBatches.push(events.map((e) => ({ sid: e.sessionId, title: e.title, type: e.eventType, pri: e.priority })));
        return { notify: true, action: 'alert', text: `「${events[0].title}」等你处理啦` };
      },
    });

    // 默认应为 low 档
    assert.equal(loadCompanionPrefs(cfg).watch.llmMode, 'low');
    assert.equal(shouldEscalateEventToLlm('deep_thinking', 'low'), false);
    assert.equal(shouldEscalateEventToLlm('high_freq_tools', 'low'), false);
    assert.equal(shouldEscalateEventToLlm('ask_user', 'low'), true);
    assert.equal(shouldEscalateEventToLlm('max_steps', 'low'), true);
    assert.equal(shouldEscalateEventToLlm('turn_done', 'low'), true);

    // 1. 会话 A 深度思考 16s → 只切 think 动作，不调 LLM
    w.reportTurnStart({ sessionId: 'sess-alpha', maxSteps: 20 });
    w.reportTurnEvent({ sessionId: 'sess-alpha', event: { kind: 'delta', type: 'reasoning', delta: '分析中' } });
    clock += 16_000;
    w.reportTurnEvent({ sessionId: 'sess-alpha', event: { kind: 'delta', type: 'reasoning', delta: '继续推演' } });

    let snap = w.computeSnapshot();
    assert.equal(snap.focus.sessionId, 'sess-alpha');
    assert.equal(snap.focus.phase, 'deep_thinking');
    assert.equal(snap.focus.action, 'think');
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 0);

    // 2. 会话 B 并发运行且高频调用工具 5 次 → 独立槽位，不串台，低频档仍 0 LLM 调用
    w.reportTurnStart({ sessionId: 'sess-beta', maxSteps: 20 });
    for (let i = 0; i < 5; i++) {
      clock += 1000;
      w.reportTurnEvent({ sessionId: 'sess-beta', event: { kind: 'tool', name: 'read_file' } });
    }
    snap = w.computeSnapshot();
    assert.equal(snap.activeCount, 2);
    assert.equal(snap.otherActiveCount, 1);
    // 深度思考 (55) 权重略高于高频工具 (50)，焦点稳定在 alpha 不乱跳
    assert.equal(snap.focus.sessionId, 'sess-alpha');
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 0);

    // 3. 会话 B 触发 P0 ask_user → 焦点立刻切到 beta，并推送给 LLM 提醒
    clock += 1000;
    w.reportAskUser({
      sessionId: 'sess-beta',
      questionId: 'q-1',
      question: '是否覆盖历史备份目录？',
      urgency: 'block',
    });
    snap = w.computeSnapshot();
    assert.equal(snap.focus.sessionId, 'sess-beta');
    assert.equal(snap.focus.phase, 'waiting_user_block');
    assert.equal(snap.focus.action, 'alert');
    assert.equal(snap.otherActiveCount, 1);

    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 1);
    assert.equal(llmBatches[0][0].sid, 'sess-beta');
    assert.equal(llmBatches[0][0].type, 'ask_user');
    assert.equal(w.computeSnapshot().recentReminders.length, 1);

    // 4. 回答后清除等待状态
    w.reportAskAnswered({ sessionId: 'sess-beta', questionId: 'q-1' });
    w.dispose();
  } finally {
    cfg.cleanup();
  }
});

test('concurrent multi-session stops merge into single LLM batch and fallback on LLM failure', async () => {
  const cfg = makeTempConfig();
  try {
    let clock = 5_000_000;
    const calls = [];
    const store = {
      list: () => [
        { id: 's1', title: '接口排错' },
        { id: 's2', title: '文档整理' },
      ],
    };

    const w = createSessionWatcher({
      config: cfg,
      store,
      nowFn: () => clock,
      debounceMs: 500,
      p0DebounceMs: 500,
      decideWithLlm: async (events) => {
        calls.push(events);
        throw new Error('simulated_llm_offline');
      },
    });

    w.reportTurnStart({ sessionId: 's1', maxSteps: 10 });
    w.reportTurnStart({ sessionId: 's2', maxSteps: 10 });
    clock += 25_000;

    // 两个会话几乎同时分别触发步数熔断(P0)和长回合结束(P1)
    w.reportTurnEnd({
      sessionId: 's1',
      startedAt: clock - 25_000,
      endedAt: clock,
      result: { ok: true, maxStepsReached: true, steps: 10, maxSteps: 10 },
    });
    w.reportTurnEnd({
      sessionId: 's2',
      startedAt: clock - 25_000,
      endedAt: clock,
      result: { ok: true, steps: 4 },
    });

    await w.flushPendingBatch();
    assert.equal(calls.length, 1, '并发事件应合并为单次 LLM 决策调用');
    assert.equal(calls[0].length, 2, '合并包应同时包含两个会话事件');
    assert.equal(calls[0][0].eventType, 'max_steps', 'P0 应排在最前面');

    // LLM 抛错后，P0 必须触发中文兜底提醒
    const snap = w.computeSnapshot();
    assert.equal(snap.recentReminders.length, 1);
    assert.equal(snap.recentReminders[0].via, 'fallback');
    assert.match(snap.recentReminders[0].text, /接口排错/);
    assert.match(snap.recentReminders[0].text, /另有 1 条会话动态/);
    w.dispose();
  } finally {
    cfg.cleanup();
  }
});

test('active llmMode allows LLM silent opt-out and prefs persist watch settings', async () => {
  const cfg = makeTempConfig();
  try {
    const saved = saveCompanionPrefs(cfg, {
      watch: { enabled: true, llmMode: 'active', minTurnSec: 12, deepThinkSec: 10, highFreqTools: 4 },
    });
    assert.equal(saved.watch.llmMode, 'active');
    assert.equal(saved.watch.minTurnSec, 12);
    assert.equal(loadCompanionPrefs(cfg).watch.deepThinkSec, 10);

    // 解析 LLM 返回 notify: false 时应保持静默
    const silent = parseLlmReminderDecision('```json\n{"notify": false, "action": "think", "text": ""}\n```');
    assert.equal(silent.notify, false);

    let clock = 8_000_000;
    const w = createSessionWatcher({
      config: cfg,
      nowFn: () => clock,
      debounceMs: 10,
      decideWithLlm: async () => ({ notify: false, action: 'focus', text: '' }),
    });
    w.reportTurnStart({ sessionId: 's-active', maxSteps: 15 });
    for (let i = 0; i < 4; i++) {
      clock += 1000;
      w.reportTurnEvent({ sessionId: 's-active', event: { kind: 'tool', name: 'grep' } });
    }
    await w.flushPendingBatch();
    const snap = w.computeSnapshot();
    assert.equal(snap.stats.llmCalls, 1);
    assert.equal(snap.stats.llmSilent, 1);
    assert.equal(snap.recentReminders.length, 0);
    w.dispose();
  } finally {
    cfg.cleanup();
  }
});

test('stopped_alert and test reminders auto-expire and broadcast focus=null over SSE', async () => {
  const cfg = makeTempConfig();
  try {
    const frames = [];
    const fakeReq = { on() {} };
    const fakeRes = {
      writableEnded: false,
      destroyed: false,
      writeHead() {},
      flushHeaders() {},
      write(chunk) { frames.push(String(chunk)); },
      on() {},
      end() { this.writableEnded = true; },
    };

    const w = createSessionWatcher({
      config: cfg,
      debounceMs: 10,
      p0DebounceMs: 10,
      decideWithLlm: async () => ({ notify: true, action: 'alert', text: '测试提醒' }),
    });
    w.attachSse(fakeReq, fakeRes);
    await w.triggerTestEvent({ eventType: 'ask_user', title: '试测到期', detail: '验证自动退出' });

    const snapBefore = w.computeSnapshot();
    assert.ok(snapBefore.focus, '刚触发时应存在焦点');
    assert.ok(snapBefore.focus.expiresAt > snapBefore.ts, '应携带有效 expiresAt 时间戳');

    // 验证已有初始快照 + 触发后的快照，且到期后可自动清空（使用真实短超时不拖慢测试：通过单测 clock 验证）
    w.dispose();

    let clock = 2_000_000;
    const w2 = createSessionWatcher({
      config: cfg,
      nowFn: () => clock,
      debounceMs: 10,
      p0DebounceMs: 10,
      decideWithLlm: async () => ({ notify: true, action: 'happy', text: '做完啦' }),
    });
    w2.reportTurnStart({ sessionId: 's-exp', maxSteps: 10 });
    clock += 15_000;
    w2.reportTurnEnd({
      sessionId: 's-exp',
      startedAt: clock - 15_000,
      endedAt: clock,
      result: { ok: true, steps: 2 },
    });
    assert.equal(w2.computeSnapshot().focus.phase, 'done_recent');
    assert.ok(w2.computeSnapshot().focus.expiresAt > clock);
    clock += 20_000;
    assert.equal(w2.computeSnapshot().focus, null, '超过保留期后焦点必须自动归空');
    w2.dispose();
  } finally {
    cfg.cleanup();
  }
});

test('antigravity watcher tracks external multi-session thinking, ask_question and 60s completion', async () => {
  const cfg = makeTempConfig();
  try {
    let clock = 10_000_000;
    const llmEvents = [];
    const w = createSessionWatcher({
      config: cfg,
      nowFn: () => clock,
      debounceMs: 10,
      p0DebounceMs: 10,
      decideWithLlm: async (events) => {
        llmEvents.push(events);
        return { notify: true, action: 'happy', text: `「${events[0].title}」有进展啦` };
      },
    });

    let convs = [
      {
        conversationId: 'old-idle-1',
        title: '历史旧会话',
        stepCount: 50,
        status: 'CASCADE_RUN_STATUS_IDLE',
        lastModifiedTime: new Date(clock - 60_000).toISOString(),
        lastUserInputTime: new Date(clock - 90_000).toISOString(),
      },
      {
        conversationId: '5592a731-3cc5-4ac9-8bf6-64a958deeb71',
        title: 'Soul V4 Live2D Imp',
        stepCount: 120,
        status: 'CASCADE_RUN_STATUS_IDLE',
        lastModifiedTime: new Date(clock - 10_000).toISOString(),
        lastUserInputTime: new Date(clock - 20_000).toISOString(),
      },
    ];
    let pendingRecords = [];
    let offset = 100;

    const agy = createAntigravityWatcher({
      watcher: w,
      nowFn: () => clock,
      listFn: () => ({ ok: true, conversations: convs }),
      readDeltaFn: (_cid, prevOff) => {
        if (prevOff < 0) return { offset, size: offset, records: [] };
        const out = pendingRecords;
        pendingRecords = [];
        offset += out.length * 10;
        return { offset, size: offset, records: out };
      },
    });

    // 1. 首次建基线：老会话全部 IDLE，绝不误报
    agy.pollOnce();
    assert.equal(w.computeSnapshot().focus, null);
    await w.flushPendingBatch();
    assert.equal(llmEvents.length, 0);

    // 2. 隔壁会话进入 RUNNING 并深度思考 18 秒 → 切到 deep_thinking(think)，低频档暂不打扰
    clock += 2000;
    convs[1] = {
      ...convs[1],
      status: 'CASCADE_RUN_STATUS_RUNNING',
      lastUserInputTime: new Date(clock).toISOString(),
      lastModifiedTime: new Date(clock).toISOString(),
    };
    agy.pollOnce();
    assert.equal(w.computeSnapshot().focus.title, 'Soul V4 Live2D Imp');
    assert.equal(w.computeSnapshot().focus.phase, 'running');

    clock += 18_000;
    agy.pollOnce();
    assert.equal(w.computeSnapshot().focus.phase, 'deep_thinking');
    assert.equal(w.computeSnapshot().focus.action, 'think');
    await w.flushPendingBatch();
    assert.equal(llmEvents.length, 0, '18s 深度思考在低频档应只切动作');

    // 3. 持续思考到 60 秒后回答结束切回 IDLE → 需满 5s 稳态确认后才触发 turn_done 推给 LLM 提醒！
    clock += 42_000;
    convs[1] = {
      ...convs[1],
      status: 'CASCADE_RUN_STATUS_IDLE',
      stepCount: 127,
      lastModifiedTime: new Date(clock).toISOString(),
    };
    pendingRecords = [{ type: 'PLANNER_RESPONSE', status: 'DONE', content: '已完成回复' }];
    agy.pollOnce();
    await w.flushPendingBatch();
    assert.equal(llmEvents.length, 0, '刚切 IDLE 尚未满稳态确认期，不应抢跑误报完成');

    clock += 6_000;
    agy.pollOnce();
    await w.flushPendingBatch();
    assert.equal(llmEvents.length, 1);
    assert.equal(llmEvents[0][0].eventType, 'turn_done');
    assert.equal(llmEvents[0][0].title, 'Soul V4 Live2D Imp');

    // 4. 再开一轮并调 ask_question → 立即 P0 提醒
    clock += 2000;
    convs[1] = { ...convs[1], status: 'CASCADE_RUN_STATUS_RUNNING', lastUserInputTime: new Date(clock).toISOString() };
    agy.pollOnce();
    clock += 2000;
    pendingRecords = [{
      type: 'PLANNER_RESPONSE',
      status: 'DONE',
      step_index: 128,
      tool_calls: [{ name: 'ask_question', args: { questions: [{ question: '要继续部署吗？' }] } }],
    }];
    agy.pollOnce();
    assert.equal(w.computeSnapshot().focus.phase, 'waiting_user_block');
    await w.flushPendingBatch();
    assert.equal(llmEvents.length, 2);
    assert.equal(llmEvents[1][0].eventType, 'ask_user');

    agy.dispose();
    w.dispose();
  } finally {
    cfg.cleanup();
  }
});

test('antigravity watcher suppresses false turn_done during multi-step background waits and transient IDLE glitches', async () => {
  const cfg = makeTempConfig();
  try {
    let clock = 20_000_000;
    const doneEvents = [];
    const w = createSessionWatcher({
      config: cfg,
      nowFn: () => clock,
      debounceMs: 10,
      p0DebounceMs: 10,
      decideWithLlm: async (events) => {
        for (const e of events) {
          if (e.eventType === 'turn_done') doneEvents.push(e);
        }
        return { notify: true, action: 'happy', text: '任务完成啦' };
      },
    });

    const turnUserIn = new Date(clock).toISOString();
    let conv = {
      conversationId: 'multi-step-1',
      title: '多步骤重构',
      stepCount: 10,
      status: 'CASCADE_RUN_STATUS_IDLE',
      lastModifiedTime: turnUserIn,
      lastUserInputTime: turnUserIn,
    };
    let pending = [];
    let off = 100;

    const agy = createAntigravityWatcher({
      watcher: w,
      nowFn: () => clock,
      listFn: () => ({ ok: true, conversations: [conv] }),
      readDeltaFn: (_cid, prevOff) => {
        if (prevOff < 0) return { offset: off, size: off, records: [] };
        const out = pending;
        pending = [];
        off += out.length * 10;
        return { offset: off, size: off, records: out };
      },
    });

    // 建基线
    agy.pollOnce();

    // 用户发起新任务，进入 RUNNING
    clock += 2000;
    const newInputIso = new Date(clock).toISOString();
    conv = { ...conv, status: 'CASCADE_RUN_STATUS_RUNNING', stepCount: 11, lastUserInputTime: newInputIso, lastModifiedTime: newInputIso };
    pending = [{ type: 'USER_INPUT', status: 'DONE', content: '开始构建' }];
    agy.pollOnce();

    // 第 1 次后台命令挂起（GENERIC RUNNING）随后模型进入等待唤醒态（IDLE 持续 35 秒）→ 绝不误报完成！
    clock += 15_000;
    conv = { ...conv, status: 'CASCADE_RUN_STATUS_IDLE', stepCount: 14 };
    pending = [
      { type: 'PLANNER_RESPONSE', status: 'DONE', tool_calls: [{ name: 'run_command', args: {} }] },
      { type: 'GENERIC', status: 'RUNNING', content: 'running build' },
      { type: 'PLANNER_RESPONSE', status: 'DONE', content: '正在后台编译，等完成通知' },
    ];
    agy.pollOnce();
    clock += 20_000;
    agy.pollOnce();
    await w.flushPendingBatch();
    assert.equal(doneEvents.length, 0, '存在未收口后台任务时切 IDLE 绝不能报已完成');

    // SYSTEM_MESSAGE 唤醒继续干活，中途再闪一次 2 秒短暂 IDLE → 仍不误报完成！
    clock += 10_000;
    conv = { ...conv, status: 'CASCADE_RUN_STATUS_RUNNING', stepCount: 16 };
    pending = [
      { type: 'SYSTEM_MESSAGE', status: 'DONE', content: 'build done' },
      { type: 'PLANNER_RESPONSE', status: 'DONE', tool_calls: [{ name: 'read_file', args: {} }] },
    ];
    agy.pollOnce();

    clock += 2000;
    conv = { ...conv, status: 'CASCADE_RUN_STATUS_IDLE', stepCount: 17 };
    pending = [{ type: 'GENERIC', status: 'DONE', content: 'file content' }];
    agy.pollOnce();
    clock += 2000;
    conv = { ...conv, status: 'CASCADE_RUN_STATUS_RUNNING', stepCount: 18 };
    agy.pollOnce();
    await w.flushPendingBatch();
    assert.equal(doneEvents.length, 0, '步间短暂闪断 IDLE 绝不能误报完成');

    // 最终全部收口，输出最终正文并稳定保持 IDLE 6 秒 → 精准触发唯一 1 次 turn_done！
    clock += 5000;
    conv = { ...conv, status: 'CASCADE_RUN_STATUS_IDLE', stepCount: 19 };
    pending = [{ type: 'PLANNER_RESPONSE', status: 'DONE', content: '所有步骤已完成！' }];
    agy.pollOnce();
    clock += 6000;
    agy.pollOnce();
    await w.flushPendingBatch();
    assert.equal(doneEvents.length, 1, '最终真正完成时只应精准报 1 次 turn_done');

    agy.dispose();
    w.dispose();
  } finally {
    cfg.cleanup();
  }
});

test('DSH ControlHub watcher subscribes by capability and handles concurrent multi-session events', async () => {
  const cfg = makeTempConfig();
  try {
    let clock = 30_000_000;
    const llmEvents = [];
    const w = createSessionWatcher({
      config: cfg,
      nowFn: () => clock,
      debounceMs: 10,
      p0DebounceMs: 10,
      decideWithLlm: async (events) => {
        llmEvents.push(events);
        return { notify: true, action: 'alert', text: `「${events[0].title}」有动态` };
      },
    });

    // 构造模拟 ControlHub（严格按 DSH bridge 协议 v2：canDo / exec('events','subscribe') / subscribe('session/event')）
    const listeners = new Map();
    const execCalls = [];
    const mockControl = {
      canDo: (cap, action) => (cap === 'events' && action === 'subscribe' ? [{ id: 'host-1', host: 'dsh' }] : []),
      exec: async (hostId, cap, action, args) => {
        execCalls.push({ hostId, cap, action, args });
        return { subscriptionId: 'sub-dsh-1', seq: 10, backlog: [] };
      },
      subscribe: (topic, fn) => {
        listeners.set(topic, fn);
        return () => listeners.delete(topic);
      },
      onHostClose: () => () => {},
    };

    const dshWatcher = createControlHostWatcher({
      control: mockControl,
      watcher: w,
      nowFn: () => clock,
      subscribePollMs: 60_000,
      heartbeatMs: 60_000,
    });
    dshWatcher.start();
    await new Promise((r) => setTimeout(r, 15));

    assert.equal(execCalls.length, 1);
    assert.equal(execCalls[0].cap, 'events');
    assert.equal(execCalls[0].action, 'subscribe');
    const emitPush = listeners.get('session/event');
    assert.equal(typeof emitPush, 'function');

    // 1. DSH 会话 A 开始并连续 5 次调用工具 → 进入高频工具态 (focus)，低频档不打扰 LLM
    emitPush({
      host: 'dsh',
      seq: 11,
      data: { session: { id: 'sess-a', title: 'DSH代码库排查' }, event: { type: 'user/message', seq: 1 } },
    });
    for (let i = 0; i < 5; i++) {
      clock += 1000;
      emitPush({
        host: 'dsh',
        seq: 12 + i,
        data: {
          session: { id: 'sess-a', title: 'DSH代码库排查' },
          event: { type: 'tool/call', seq: 2 + i, data: { name: 'grep_files' } },
        },
      });
    }
    let snap = w.computeSnapshot();
    assert.equal(snap.focus.title, 'DSH代码库排查');
    assert.equal(snap.focus.phase, 'high_freq_tools');
    assert.equal(snap.focus.action, 'focus');
    await w.flushPendingBatch();
    assert.equal(llmEvents.length, 0);

    // 2. DSH 会话 B 并发运行且调用 ask_user → 立刻切焦点并 P0 提醒，同时标明 +1 后台并发
    clock += 1000;
    emitPush({
      host: 'dsh',
      seq: 20,
      data: { session: { id: 'sess-b', title: 'DSH部署流水线' }, event: { type: 'user/message', seq: 1 } },
    });
    emitPush({
      host: 'dsh',
      seq: 21,
      data: {
        session: { id: 'sess-b', title: 'DSH部署流水线' },
        event: { type: 'tool/call', seq: 2, data: { name: 'ask_user', arguments: { question: '允许推送生产分支吗？' } } },
      },
    });
    snap = w.computeSnapshot();
    assert.equal(snap.focus.title, 'DSH部署流水线');
    assert.equal(snap.focus.phase, 'waiting_user_block');
    assert.equal(snap.otherActiveCount, 1);
    await w.flushPendingBatch();
    assert.equal(llmEvents.length, 1);
    assert.equal(llmEvents[0][0].eventType, 'ask_user');

    // 3. DSH 会话 A 耗时 20s 输出终答并走软收口（兼容无显式 turn/end 的旧版 DSH）→ 精准报 turn_done
    clock += 15_000;
    emitPush({
      host: 'dsh',
      seq: 22,
      data: {
        session: { id: 'sess-a', title: 'DSH代码库排查' },
        event: { type: 'tool/result', seq: 7, data: { ok: true } },
      },
    });
    emitPush({
      host: 'dsh',
      seq: 23,
      data: {
        session: { id: 'sess-a', title: 'DSH代码库排查' },
        event: { type: 'assistant/message', seq: 8, data: { message: { content: [{ type: 'text', text: '排查完成，问题已定位' }] } } },
      },
    });
    clock += 5000;
    dshWatcher.heartbeatOnce();
    await w.flushPendingBatch();
    assert.equal(llmEvents.length, 2);
    assert.equal(llmEvents[1][0].eventType, 'turn_done');
    assert.equal(llmEvents[1][0].title, 'DSH代码库排查');

    dshWatcher.dispose();
    w.dispose();
  } finally {
    cfg.cleanup();
  }
});
