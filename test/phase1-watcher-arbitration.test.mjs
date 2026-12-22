import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';

import {
  createSessionWatcher,
  getGlobalSessionWatcher,
  setGlobalCompanionFocusArbitration,
} from '../src/companion/session-watcher.mjs';
import { createDesktopContextWatcher } from '../src/companion/desktop-context-watcher.mjs';
import { handleCompanionHttp } from '../src/companion/http.mjs';
import { needsAuth } from '../src/web/auth.mjs';
import {
  HTTP_WRITE_ROUTES,
  HTTP_GET_READ_ROUTES,
  classifyHttp,
} from '../src/security/write-manifest.mjs';
import { createServer } from '../src/web/server.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';

function makeTmpDir(tag) {
  return fs.mkdtempSync(path.join(os.tmpdir(), `as-phase1-1b-${tag}-`));
}

function makeMockSsePair() {
  const frames = [];
  const req = new EventEmitter();
  const res = new EventEmitter();
  res.writableEnded = false;
  res.destroyed = false;
  res.writeHead = () => {};
  res.flushHeaders = () => {};
  res.write = (chunk) => {
    frames.push(String(chunk));
  };
  res.end = () => {
    res.writableEnded = true;
  };
  return {
    req,
    res,
    frames,
    reminders() {
      return frames
        .filter((f) => f.startsWith('event: watch_reminder\n'))
        .map((f) => {
          const m = f.match(/data: (.*)\n/);
          return m ? JSON.parse(m[1]) : null;
        })
        .filter(Boolean);
    },
    delegationStatuses() {
      return frames
        .filter((f) => f.startsWith('event: delegation_status\n'))
        .map((f) => {
          const m = f.match(/data: (.*)\n/);
          return m ? JSON.parse(m[1]) : null;
        })
        .filter(Boolean);
    },
  };
}

function makeMockDelegationWorker(initialWorkerSid = 'worker_fixed_01') {
  const calls = {
    enqueue: [],
    replaceQueued: [],
    abortRunning: [],
    closeTaskModal: [],
    setModalExpanded: [],
  };
  let modalExpanded = false;
  let runningTask = {
    taskId: 'task-run-1',
    status: 'running',
    rawUserInput: '跑回归测试',
    foregroundSid: 'pet-fg-1',
  };
  let queuedTask = {
    taskId: 'task-q-1',
    status: 'queued',
    rawUserInput: '检查构建产物',
    foregroundSid: 'pet-fg-1',
  };
  let closedTasksSinceCompact = 0;

  return {
    calls,
    setState(patch = {}) {
      if (patch.modalExpanded !== undefined) modalExpanded = Boolean(patch.modalExpanded);
      if (patch.runningTask !== undefined) runningTask = patch.runningTask;
      if (patch.queuedTask !== undefined) queuedTask = patch.queuedTask;
    },
    enqueue(payload) {
      calls.enqueue.push(payload);
      return {
        ok: true,
        queued: true,
        workerSid: initialWorkerSid,
        taskId: `task-enq-${calls.enqueue.length}`,
        payload,
      };
    },
    replaceQueued(payload) {
      calls.replaceQueued.push(payload);
      queuedTask = {
        taskId: `task-rep-${calls.replaceQueued.length}`,
        status: 'queued',
        rawUserInput: payload.rawUserInput,
        foregroundSid: payload.foregroundSid || 'pet-fg-1',
      };
      return {
        ok: true,
        replaced: true,
        queuedTask,
      };
    },
    abortRunning(opts = {}) {
      calls.abortRunning.push(opts);
      const prev = runningTask;
      if (opts.runQueuedNext && queuedTask) {
        runningTask = { ...queuedTask, status: 'running' };
        queuedTask = null;
      } else {
        runningTask = null;
      }
      return {
        ok: true,
        aborted: Boolean(prev),
        abortedTaskId: prev ? prev.taskId : null,
        runningTask,
        queuedTask,
      };
    },
    closeTaskModal(opts = {}) {
      calls.closeTaskModal.push(opts);
      modalExpanded = false;
      closedTasksSinceCompact++;
      const compacted = closedTasksSinceCompact >= 3;
      if (compacted) closedTasksSinceCompact = 0;
      return {
        ok: true,
        closed: true,
        eventWritten: 'delegated_task_closed',
        compacted,
        closedTasksSinceCompact,
      };
    },
    setModalExpanded(expanded, opts = {}) {
      calls.setModalExpanded.push({ expanded: Boolean(expanded), opts });
      modalExpanded = Boolean(expanded);
      return { ok: true, modalExpanded };
    },
    getStatus() {
      return {
        ok: true,
        workerSid: initialWorkerSid,
        modalExpanded,
        runningTask,
        queuedTask,
        recentTasks: [],
        closedTasksSinceCompact,
        queueLimit: 2,
      };
    },
  };
}

async function bootTestServer(tag, { delegationWorker = null } = {}) {
  const savedWatchEnv = {
    AGENT_SOUL_DISABLE_DESKTOP_WATCH: process.env.AGENT_SOUL_DISABLE_DESKTOP_WATCH,
    AGENT_SOUL_DISABLE_AGY_WATCH: process.env.AGENT_SOUL_DISABLE_AGY_WATCH,
    AGENT_SOUL_DISABLE_CONTROL_WATCH: process.env.AGENT_SOUL_DISABLE_CONTROL_WATCH,
  };
  process.env.AGENT_SOUL_DISABLE_DESKTOP_WATCH = '1';
  process.env.AGENT_SOUL_DISABLE_AGY_WATCH = '1';
  process.env.AGENT_SOUL_DISABLE_CONTROL_WATCH = '1';

  const dir = makeTmpDir(tag);
  const config = {
    host: '127.0.0.1',
    port: 0,
    dataDir: dir,
    quiet: true,
    __managedTemp: true,
    llm: { protocol: 'openai', baseUrl: 'http://127.0.0.1:9', apiKey: '', model: 'mock-chat' },
    context: { maxFrames: 20, windowTokens: 128000 },
  };
  const store = new SessionStore(dir);
  const tools = new ToolRegistry();
  const seenLoopTurns = [];
  const delegateResults = [];

  const fakeLoop = {
    llm: { ready: () => false, stats: () => ({ ready: false }) },
    config,
    async turn(sessionId, onEvent, turnOpts) {
      seenLoopTurns.push({ sessionId, turnOpts });
      if (turnOpts && turnOpts.toolPolicy === 'delegate-only' && typeof turnOpts.onDelegateToBackend === 'function') {
        const res = await turnOpts.onDelegateToBackend({
          rawUserInput: '帮我检查构建状态',
          recentTurns: [{ role: 'user', text: '帮我检查构建状态' }],
          attachments: [],
          emotion: 'focus',
          replyToUser: '收到，交给我后台处理啦',
        });
        delegateResults.push(res);
      }
      if (typeof onEvent === 'function') {
        onEvent({ kind: 'text', text: 'ok' });
      }
      return { text: 'ok', steps: 1, maxSteps: turnOpts?.maxSteps ?? 1 };
    },
  };
  const harnessRuntime = createHarnessRuntime({ store, loop: fakeLoop, tools });
  const srv = createServer({
    store,
    loop: fakeLoop,
    tools,
    config,
    harnessRuntime,
    delegationWorker,
  });
  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;
  const token = fs.readFileSync(path.join(dir, 'token.txt'), 'utf8').trim();
  const baseUrl = `http://127.0.0.1:${port}`;

  const close = async () => {
    try { srv.closeAllConnections?.(); } catch {}
    await new Promise((resolve) => srv.close(resolve));
    try { store.closeAll?.(); } catch {}
    for (const [k, v] of Object.entries(savedWatchEnv)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
    fs.rmSync(dir, { recursive: true, force: true });
  };

  return { dir, store, srv, port, baseUrl, token, harnessRuntime, seenLoopTurns, delegateResults, close };
}

test('铁律 ①：路线 B boundSessionId 自抑制提醒与焦点覆盖，同时完整保留其他后台会话 P0/P1 提醒', async () => {
  const dir = makeTmpDir('rule1');
  try {
    let clock = 10_000_000;
    const llmBatches = [];
    const w = createSessionWatcher({
      config: { dataDir: dir },
      nowFn: () => clock,
      debounceMs: 20,
      p0DebounceMs: 10,
      decideWithLlm: async (events) => {
        llmBatches.push(events);
        return { notify: true, action: 'alert', text: `「${events[0].title}」需要你看看` };
      },
    });
    const sse = makeMockSsePair();
    w.attachSse(sse.req, sse.res);

    // 切到 Route B 并附身绑定 sess-bound
    w.setCompanionFocusArbitration({ brainMode: 'route_b', boundSessionId: 'sess-bound' });
    assert.deepEqual(w.computeSnapshot().arbitration, {
      brainMode: 'route_b',
      boundSessionId: 'sess-bound',
      workerSessionId: null,
      workerModalExpanded: false,
      workerRunning: false,
    });

    // 附身会话自身发生高权重 P0 ask_user + P1 turn_done -> 必须完全抑制气泡与焦点动作覆盖
    w.reportTurnStart({ sessionId: 'sess-bound', title: '附身主会话', maxSteps: 20 });
    w.reportAskUser({
      sessionId: 'sess-bound',
      questionId: 'q-bound-1',
      question: '要继续重构吗？',
      urgency: 'block',
    });
    assert.equal(w.computeSnapshot().focus, null, 'Route B 附身会话绝不能覆盖桌宠焦点动作');
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 0, 'Route B 附身会话自身 P0 不应进入 LLM 提醒队列');
    assert.equal(sse.reminders().length, 0, 'Route B 附身会话自身不应发送 watch_reminder');

    // 另一条后台会话 sess-other 并发发生 P0 ask_user -> 必须正常夺焦点并发提醒！
    clock += 2000;
    w.reportTurnStart({ sessionId: 'sess-other', title: '后台数据迁移', maxSteps: 20 });
    w.reportAskUser({
      sessionId: 'sess-other',
      questionId: 'q-other-1',
      question: '是否备份旧索引？',
      urgency: 'block',
    });
    const snapWithOther = w.computeSnapshot();
    assert.equal(snapWithOther.focus?.sessionId, 'sess-other', '其他后台会话 P0 必须正常成为焦点');
    assert.equal(snapWithOther.focus?.action, 'alert');

    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 1);
    assert.equal(llmBatches[0][0].sessionId, 'sess-other');
    assert.equal(sse.reminders().length, 1);
    assert.equal(sse.reminders()[0].focusSessionId, 'sess-other');

    // 另一条后台会话 sess-other-2 发生 P1 长回合完工 -> 同样正常保留提醒！
    w.reportTurnStart({ sessionId: 'sess-other-2', title: '后台编译任务', maxSteps: 20 });
    clock += 18_000;
    w.reportTurnEnd({
      sessionId: 'sess-other-2',
      startedAt: clock - 18_000,
      endedAt: clock,
      result: { ok: true, steps: 3 },
    });
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 2);
    assert.equal(llmBatches[1][0].sessionId, 'sess-other-2');
    assert.equal(llmBatches[1][0].eventType, 'turn_done');
    assert.equal(sse.reminders().length, 2);

    // 验证防抖窗内切到 Route B 绑定某会话时，待合并队列中该会话的未派发提醒也会被立即清理不误报
    w.reportTurnStart({ sessionId: 'sess-mid', title: '中途附身会话', maxSteps: 20 });
    w.reportAskUser({ sessionId: 'sess-mid', questionId: 'q-mid', question: '防抖窗内问题', urgency: 'block' });
    w.setCompanionFocusArbitration({ brainMode: 'route_b', boundSessionId: 'sess-mid' });
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 2, '防抖窗内被附身绑定的会话不应再触发 watch_reminder');

    // 切回 Route A 并结束其他会话后，原 sess-bound 恢复正常焦点与提醒
    w.reportAskAnswered({ sessionId: 'sess-other', questionId: 'q-other-1' });
    w.reportTurnEnd({ sessionId: 'sess-other', startedAt: clock, endedAt: clock, result: { ok: true, steps: 1 } });
    w.reportAskAnswered({ sessionId: 'sess-mid', questionId: 'q-mid' });
    w.reportTurnEnd({ sessionId: 'sess-mid', startedAt: clock, endedAt: clock, result: { ok: true, steps: 1 } });
    w.setCompanionFocusArbitration({ brainMode: 'route_a', boundSessionId: null });
    assert.equal(w.computeSnapshot().focus?.sessionId, 'sess-bound');
    clock += 1000;
    w.reportAskUser({
      sessionId: 'sess-bound',
      taskId: 'bound-after-route-a',
      questionId: 'q-bound-2',
      question: '切回路线 A 后需要确认',
      urgency: 'block',
    });
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 3);
    assert.equal(llmBatches[2][0].sessionId, 'sess-bound');

    w.dispose();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('铁律 ②：已展开接管弹窗的 workerSessionId 自抑制，关闭弹窗后恢复完工/P0 提醒与焦点', async () => {
  const dir = makeTmpDir('rule2');
  try {
    let clock = 20_000_000;
    const llmBatches = [];
    const w = createSessionWatcher({
      config: { dataDir: dir },
      nowFn: () => clock,
      debounceMs: 20,
      p0DebounceMs: 10,
      decideWithLlm: async (events) => {
        llmBatches.push(events);
        return { notify: true, action: 'happy', text: `「${events[0].title}」有动态啦` };
      },
    });
    const sse = makeMockSsePair();
    w.attachSse(sse.req, sse.res);

    // 展开后台固定工作会话弹窗
    w.setCompanionFocusArbitration({
      workerSessionId: 'worker-fixed-1',
      workerModalExpanded: true,
      workerRunning: true,
    });

    // 弹窗展开期间：worker-fixed-1 触发 P0 阻塞与完工，均被自抑制（不发气泡、不抢焦点）
    w.reportTurnStart({ sessionId: 'worker-fixed-1', title: '后台委派工位', taskId: 'task-open-1' });
    w.reportAskUser({
      sessionId: 'worker-fixed-1',
      taskId: 'task-open-1',
      questionId: 'wq-1',
      question: '弹窗里正在看的问题',
      urgency: 'block',
    });
    assert.equal(w.computeSnapshot().focus, null, '弹窗展开期间 workerSessionId 不应覆盖焦点动作');
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 0);
    assert.equal(sse.reminders().length, 0);

    // 用户关闭弹窗 -> 解除抑制
    w.setCompanionFocusArbitration({ workerModalExpanded: false });
    assert.equal(w.computeSnapshot().arbitration.workerModalExpanded, false);

    // 关窗后新任务完工 (P1) 或遇 P0 阻塞 -> 恢复正常弹窗/气泡提醒与焦点！
    w.reportAskAnswered({ sessionId: 'worker-fixed-1', questionId: 'wq-1' });
    w.reportTurnStart({ sessionId: 'worker-fixed-1', title: '后台委派工位', taskId: 'task-closed-2' });
    clock += 16_000;
    w.reportTurnEnd({
      sessionId: 'worker-fixed-1',
      taskId: 'task-closed-2',
      startedAt: clock - 16_000,
      endedAt: clock,
      result: { ok: true, steps: 4 },
    });
    assert.equal(w.computeSnapshot().focus?.sessionId, 'worker-fixed-1');
    assert.equal(w.computeSnapshot().focus?.phase, 'done_recent');
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 1);
    assert.equal(llmBatches[0][0].sessionId, 'worker-fixed-1');
    assert.equal(llmBatches[0][0].taskId, 'task-closed-2');
    assert.equal(sse.reminders().length, 1);
    assert.equal(sse.reminders()[0].focusSessionId, 'worker-fixed-1');

    // 关窗后遇 P0 阻塞同样立即提醒
    w.reportTurnStart({ sessionId: 'worker-fixed-1', title: '后台委派工位', taskId: 'task-closed-3' });
    w.reportAskUser({
      sessionId: 'worker-fixed-1',
      taskId: 'task-closed-3',
      questionId: 'wq-2',
      question: '是否推送分支？',
      urgency: 'block',
    });
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 2);
    assert.equal(llmBatches[1][0].eventType, 'ask_user');
    assert.equal(sse.reminders().length, 2);

    // 真实 Group 1A 契约兼容：origin='companion_delegation' 携带 parentSessionId/subtaskId 时绝不被 includeSubtask=false 丢弃，且自动提取 subtaskId 做去重
    w.reportAskAnswered({ sessionId: 'worker-fixed-1', questionId: 'wq-2' });
    w.reportTurnStart({
      sessionId: 'worker-fixed-1',
      title: '后台委派工位',
      origin: 'companion_delegation',
      parentSessionId: 'pet-fg-1',
      subtaskId: 'dt_real_99',
    });
    clock += 3_000;
    w.reportTurnEnd({
      sessionId: 'worker-fixed-1',
      startedAt: clock - 3_000,
      endedAt: clock,
      result: { ok: true, steps: 2 },
      opts: { origin: 'companion_delegation', parentSessionId: 'pet-fg-1', subtaskId: 'dt_real_99' },
    });
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 3);
    assert.equal(llmBatches[2][0].eventType, 'turn_done');
    assert.equal(llmBatches[2][0].taskId, 'dt_real_99');

    // [MEDIUM-1] 后台 180s 熔断（delegated_timeout 与 turn_timeout:delegated）必须 100% 触发 P0 turn_timeout 提醒，而用户主动中止静默
    w.reportTurnStart({
      sessionId: 'worker-fixed-1',
      title: '后台委派工位',
      origin: 'companion_delegation',
      parentSessionId: 'pet-fg-1',
      subtaskId: 'dt_timeout_1',
    });
    clock += 180_000;
    w.reportTurnEnd({
      sessionId: 'worker-fixed-1',
      startedAt: clock - 180_000,
      endedAt: clock,
      result: { ok: false, aborted: true, reason: 'delegated_timeout', steps: 12 },
      opts: { origin: 'companion_delegation', parentSessionId: 'pet-fg-1', subtaskId: 'dt_timeout_1' },
    });
    assert.equal(w.computeSnapshot().focus?.phase, 'stopped_alert');
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 4, 'delegated_timeout 必须触发 P0 turn_timeout 提醒');
    assert.equal(llmBatches[3][0].eventType, 'turn_timeout');
    assert.equal(llmBatches[3][0].priority, 'P0');
    assert.equal(llmBatches[3][0].taskId, 'dt_timeout_1');

    w.reportTurnStart({
      sessionId: 'worker-fixed-1',
      title: '后台委派工位',
      origin: 'companion_delegation',
      parentSessionId: 'pet-fg-1',
      subtaskId: 'dt_timeout_2',
    });
    clock += 180_000;
    w.reportTurnEnd({
      sessionId: 'worker-fixed-1',
      startedAt: clock - 180_000,
      endedAt: clock,
      result: { ok: false, aborted: true, reason: 'turn_timeout:delegated', steps: 15 },
      opts: { origin: 'companion_delegation', parentSessionId: 'pet-fg-1', subtaskId: 'dt_timeout_2' },
    });
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 5, 'turn_timeout:delegated 也必须触发 P0 turn_timeout 提醒');
    assert.equal(llmBatches[4][0].eventType, 'turn_timeout');
    assert.equal(llmBatches[4][0].priority, 'P0');
    assert.equal(llmBatches[4][0].taskId, 'dt_timeout_2');

    // 用户主动中止仍静默不打扰
    w.reportTurnStart({
      sessionId: 'worker-fixed-1',
      title: '后台委派工位',
      origin: 'companion_delegation',
      parentSessionId: 'pet-fg-1',
      subtaskId: 'dt_user_abort',
    });
    clock += 5_000;
    w.reportTurnEnd({
      sessionId: 'worker-fixed-1',
      startedAt: clock - 5_000,
      endedAt: clock,
      result: { ok: false, aborted: true, reason: 'user_aborted', steps: 2 },
      opts: { origin: 'companion_delegation', parentSessionId: 'pet-fg-1', subtaskId: 'dt_user_abort' },
    });
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 5, '用户主动中止不应误报超时提醒');

    w.dispose();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('铁律 ③：workerRunning=true 时 isHostIdleForDesktop 强制返回 false，全面压制 P3 桌面感知与搭话', () => {
  const dir = makeTmpDir('rule3');
  try {
    let clock = 30_000_000;
    const cfg = {
      dataDir: dir,
      companion: {
        watch: {
          enabled: true,
          llmMode: 'low',
          desktop: {
            enabled: true,
            chatterEnabled: true,
            pace: 'chatty',
            hostIdleGraceSec: 30,
            minStableSec: 60,
          },
        },
      },
    };
    const hostWatcher = createSessionWatcher({ config: cfg, nowFn: () => clock });
    const deskWatcher = createDesktopContextWatcher({
      config: cfg,
      watcher: hostWatcher,
      nowFn: () => clock,
      enableSystemMediaProbe: false,
    });
    hostWatcher.setDesktopContextProvider(deskWatcher);

    // 构造稳定休闲桌面态
    deskWatcher.reportDesktopSample({
      primary: {
        category: 'game',
        processName: 'eldenring.exe',
        appLabel: 'Steam · ELDEN RING',
        safeTitle: 'ELDEN RING',
        platform: 'steam',
        pid: 101,
      },
      idleSec: 1,
    });
    clock += 90_000;

    // 未运行后台 worker：宿主空闲，P3 桌面感知生效
    assert.equal(hostWatcher.isHostIdleForDesktop(30), true);
    assert.equal(deskWatcher.computeContextSnapshot().hostIdle, true);
    assert.equal(hostWatcher.computeSnapshot().focus?.origin, 'desktop');

    // 后台 worker 运行中（即使 slots 里没有任何活跃槽位）：必须强制压制 P3！
    hostWatcher.setCompanionFocusArbitration({
      workerSessionId: 'worker-fixed-1',
      workerRunning: true,
    });
    assert.equal(hostWatcher.isHostIdleForDesktop(0), false, 'workerRunning=true 时 graceSec=0 也必须返回 false');
    assert.equal(hostWatcher.isHostIdleForDesktop(30), false);
    assert.equal(deskWatcher.computeContextSnapshot().hostIdle, false);
    assert.equal(hostWatcher.computeSnapshot().focus, null, 'workerRunning=true 时 P3 视觉焦点必须让位');
    assert.equal(
      hostWatcher.emitDesktopChatter({ text: '打老头环好玩吗', sceneKey: 'game', via: 'desktop_llm' }),
      null,
      'workerRunning=true 时正式 P3 休闲搭话必须零插嘴'
    );

    // 后台 worker 结束运行：P3 恢复空闲接管
    hostWatcher.setCompanionFocusArbitration({ workerRunning: false });
    assert.equal(hostWatcher.isHostIdleForDesktop(30), true);
    assert.equal(hostWatcher.computeSnapshot().focus?.origin, 'desktop');

    // 验证全局桥 setGlobalCompanionFocusArbitration 零抛错且生效
    const prevGlobal = getGlobalSessionWatcher().getCompanionFocusArbitration();
    try {
      const updated = setGlobalCompanionFocusArbitration({ workerRunning: true, brainMode: 'route_b', boundSessionId: 'g-sess' });
      assert.equal(updated.workerRunning, true);
      assert.equal(updated.brainMode, 'route_b');
      assert.equal(updated.boundSessionId, 'g-sess');
      assert.equal(getGlobalSessionWatcher().isHostIdleForDesktop(0), false);
    } finally {
      setGlobalCompanionFocusArbitration(prevGlobal);
    }

    deskWatcher.stop();
    hostWatcher.dispose();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('铁律 ④：(sessionId, taskId, phase) 三元组去重防重复提醒，且支持 256 条有界淘汰', async () => {
  const dir = makeTmpDir('rule4');
  try {
    let clock = 40_000_000;
    const llmBatches = [];
    const w = createSessionWatcher({
      config: { dataDir: dir },
      nowFn: () => clock,
      debounceMs: 20,
      p0DebounceMs: 10,
      decideWithLlm: async (events) => {
        llmBatches.push(events);
        return { notify: true, action: 'alert', text: `提醒：${events[0].eventType}` };
      },
    });

    // 1. 同一 (sessionId, taskId, phase) 的 P0 ask_user 连续触发（P0 不受 cooldown 限制，全靠三元组去重）
    w.reportTurnStart({ sessionId: 'worker-dedup', title: '后台工位', taskId: 'task-p0-1' });
    w.reportAskUser({ sessionId: 'worker-dedup', taskId: 'task-p0-1', questionId: 'q1', question: '确认吗？', urgency: 'block' });
    // 待合并阶段重复上报
    w.reportAskUser({ sessionId: 'worker-dedup', taskId: 'task-p0-1', questionId: 'q1', question: '确认吗？', urgency: 'block' });
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 1);

    // 已派发阶段再次重复上报同一 (worker-dedup, task-p0-1, waiting_user_block) -> 依然必须去重！
    w.reportAskUser({ sessionId: 'worker-dedup', taskId: 'task-p0-1', questionId: 'q1', question: '确认吗？', urgency: 'block' });
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 1, '已派发的同三元组 P0 绝不能重复触发提醒气泡');

    // 换新 taskId -> 必须正常放行！
    w.reportAskUser({ sessionId: 'worker-dedup', taskId: 'task-p0-2', questionId: 'q2', question: '第二个任务确认？', urgency: 'block' });
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 2);
    assert.equal(llmBatches[1][0].taskId, 'task-p0-2');

    // 2. 同一 (sessionId, taskId, phase) 的 P1 turn_done，即便超过 cooldownSec(60s) 仍由三元组去重挡住
    w.reportTurnStart({ sessionId: 'worker-dedup-2', title: '后台工位2', taskId: 'task-done-1' });
    clock += 15_000;
    w.reportTurnEnd({
      sessionId: 'worker-dedup-2',
      taskId: 'task-done-1',
      startedAt: clock - 15_000,
      endedAt: clock,
      result: { ok: true, steps: 2 },
    });
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 3);

    clock += 120_000; // 远超 60s 冷却窗
    w.reportTurnEnd({
      sessionId: 'worker-dedup-2',
      taskId: 'task-done-1',
      startedAt: clock - 15_000,
      endedAt: clock,
      result: { ok: true, steps: 2 },
    });
    await w.flushPendingBatch();
    assert.equal(llmBatches.length, 3, '同 (sessionId, taskId, done_recent) 过冷却后仍不可重复派发');

    // 3. reportTurnEvent 透传 taskId 与 256 上限有界淘汰验证
    const wCap = createSessionWatcher({
      config: { dataDir: dir },
      nowFn: () => clock,
      debounceMs: 5,
      p0DebounceMs: 5,
      decideWithLlm: async () => ({ notify: true, action: 'alert', text: 'cap-ok' }),
    });
    for (let i = 0; i < 260; i++) {
      wCap.reportTurnStart({ sessionId: 'cap-s', taskId: `cap-task-${i}` });
      wCap.reportAskUser({ sessionId: 'cap-s', taskId: `cap-task-${i}`, question: `q-${i}`, urgency: 'block' });
      await wCap.flushPendingBatch();
    }
    const callsAfter260 = wCap.computeSnapshot().stats.llmCalls;
    assert.equal(callsAfter260, 260);

    // cap-task-259 仍在最近 256 条内 -> 重复必须被去重
    wCap.reportAskUser({ sessionId: 'cap-s', taskId: 'cap-task-259', question: 'dup', urgency: 'block' });
    await wCap.flushPendingBatch();
    assert.equal(wCap.computeSnapshot().stats.llmCalls, 260, '最近 256 条内三元组必须命中去重');

    // cap-task-0 已超出 256 上限被淘汰 -> 重新上报可再次派发
    wCap.reportAskUser({ sessionId: 'cap-s', taskId: 'cap-task-0', question: 'evicted', urgency: 'block' });
    await wCap.flushPendingBatch();
    assert.equal(wCap.computeSnapshot().stats.llmCalls, 261, '超出 256 上限的最老三元组应已被有界淘汰');

    wCap.dispose();
    w.dispose();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('鉴权与只读写面 manifest 登记：4 条新写面全鉴权+标 write，status 标 read 保持只读约定', () => {
  const newWritePaths = [
    '/api/companion/brain-mode',
    '/api/companion/delegation/abort',
    '/api/companion/delegation/replace',
    '/api/companion/delegation/close-modal',
  ];

  for (const p of newWritePaths) {
    assert.equal(needsAuth(p, 'POST'), true, `POST ${p} 必须鉴权`);
    assert.ok(HTTP_WRITE_ROUTES[`POST ${p}`], `HTTP_WRITE_ROUTES 必须登记 POST ${p}`);
    assert.equal(classifyHttp('POST', p).verdict, 'write', `classifyHttp POST ${p} 必须为 write`);
  }

  // 只读路由约定与 GET /api/companion/state 保持一致
  assert.equal(needsAuth('/api/companion/delegation/status', 'GET'), false);
  assert.equal(needsAuth('/api/companion/delegation/status', 'HEAD'), false);
  assert.equal(needsAuth('/api/companion/delegation/status', 'POST'), true);
  assert.equal(needsAuth('/api/companion/state', 'GET'), false);
  assert.equal(HTTP_GET_READ_ROUTES.includes('/api/companion/delegation/status'), true);
  assert.equal(classifyHttp('GET', '/api/companion/delegation/status').verdict, 'read');
});

test('真实 HTTP 端到端：双脑与委派控制 5 路由鉴权(401)、只读门(SOUL_READONLY)、仲裁同步与 /api/turn 委派接线', async () => {
  const mockWorker = makeMockDelegationWorker('worker_e2e_01');
  const ctx = await bootTestServer('http-e2e', { delegationWorker: mockWorker });
  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  const prevGlobalArb = getGlobalSessionWatcher().getCompanionFocusArbitration();

  try {
    delete process.env.AGENT_SOUL_READONLY;

    // 1. 4 条新 POST 写面无 token 全部返回 401
    for (const ep of [
      '/api/companion/brain-mode',
      '/api/companion/delegation/abort',
      '/api/companion/delegation/replace',
      '/api/companion/delegation/close-modal',
    ]) {
      const rNoAuth = await fetch(`${ctx.baseUrl}${ep}`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({}),
      });
      assert.equal(rNoAuth.status, 401, `无 token 访问 POST ${ep} 必须返回 401`);
    }

    // 2. GET /api/companion/delegation/status 与 GET /api/companion/state 只读免 token 200
    const rStatus0 = await fetch(`${ctx.baseUrl}/api/companion/delegation/status`);
    assert.equal(rStatus0.status, 200);
    const st0 = await rStatus0.json();
    assert.equal(st0.ok, true);
    assert.equal(st0.brainMode, 'route_a');
    assert.equal(st0.boundSessionId, null);
    assert.equal(st0.workerSid, 'worker_e2e_01');
    assert.equal(st0.queueLimit, 2);

    const rState0 = await fetch(`${ctx.baseUrl}/api/companion/state`);
    assert.equal(rState0.status, 200);
    const state0 = await rState0.json();
    assert.equal(state0.ok, true);
    assert.equal(state0.brainMode, 'route_a');
    assert.equal(state0.boundSessionId, null);
    assert.equal(state0.delegation?.workerSid, 'worker_e2e_01');
    assert.equal(state0.delegation?.queueLimit, 2);

    // 3. POST /api/companion/brain-mode 非法参数 400 + 合法切 Route B 同步 watcher 仲裁
    const rBadMode = await fetch(`${ctx.baseUrl}/api/companion/brain-mode`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({ brainMode: 'route_invalid' }),
    });
    assert.equal(rBadMode.status, 400);

    const rMode = await fetch(`${ctx.baseUrl}/api/companion/brain-mode`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({
        brainMode: 'route_b',
        boundSessionId: 'host-bound-88',
        modalExpanded: true,
      }),
    });
    assert.equal(rMode.status, 200);
    const modeJson = await rMode.json();
    assert.equal(modeJson.ok, true);
    assert.equal(modeJson.brainMode, 'route_b');
    assert.equal(modeJson.boundSessionId, 'host-bound-88');
    assert.equal(modeJson.modalExpanded, true);
    assert.equal(modeJson.arbitration.brainMode, 'route_b');
    assert.equal(modeJson.arbitration.boundSessionId, 'host-bound-88');
    assert.equal(modeJson.arbitration.workerSessionId, 'worker_e2e_01');
    assert.equal(modeJson.arbitration.workerModalExpanded, true);
    assert.equal(modeJson.arbitration.workerRunning, true);
    assert.equal(mockWorker.calls.setModalExpanded.length, 1);
    assert.equal(mockWorker.calls.setModalExpanded[0].expanded, true);

    // 再次 GET /api/companion/delegation/status 与 /api/companion/state 应反映最新状态
    const st1 = await (await fetch(`${ctx.baseUrl}/api/companion/delegation/status`)).json();
    assert.equal(st1.brainMode, 'route_b');
    assert.equal(st1.boundSessionId, 'host-bound-88');
    assert.equal(st1.modalExpanded, true);

    // 4. POST /api/companion/delegation/replace
    const rRep = await fetch(`${ctx.baseUrl}/api/companion/delegation/replace`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({
        foregroundSid: 'pet-fg-1',
        rawUserInput: '改成先检查 Rust 编译告警',
        recentTurns: [{ role: 'user', text: '前一句' }],
        attachments: [],
        emotion: 'focus',
        replyToUser: '好嘞，换掉排队任务啦',
      }),
    });
    assert.equal(rRep.status, 200);
    const repJson = await rRep.json();
    assert.equal(repJson.ok, true);
    assert.equal(repJson.replaced, true);
    assert.equal(mockWorker.calls.replaceQueued.length, 1);
    assert.equal(mockWorker.calls.replaceQueued[0].rawUserInput, '改成先检查 Rust 编译告警');

    // 5. POST /api/companion/delegation/abort
    const rAbort = await fetch(`${ctx.baseUrl}/api/companion/delegation/abort`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({ taskId: 'task-run-1', runQueuedNext: true }),
    });
    assert.equal(rAbort.status, 200);
    const abortJson = await rAbort.json();
    assert.equal(abortJson.ok, true);
    assert.equal(abortJson.aborted, true);
    assert.equal(mockWorker.calls.abortRunning.length, 1);
    assert.equal(mockWorker.calls.abortRunning[0].runQueuedNext, true);

    // 6. POST /api/companion/delegation/close-modal -> 置 modalExpanded=false 并同步 watcher
    const rClose = await fetch(`${ctx.baseUrl}/api/companion/delegation/close-modal`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({
        taskId: 'task-run-1',
        foregroundSid: 'pet-fg-1',
        summaryNote: '单测全部通过',
      }),
    });
    assert.equal(rClose.status, 200);
    const closeJson = await rClose.json();
    assert.equal(closeJson.ok, true);
    assert.equal(closeJson.eventWritten, 'delegated_task_closed');
    assert.equal(closeJson.modalExpanded, false);
    assert.equal(closeJson.arbitration.workerModalExpanded, false);
    assert.equal(mockWorker.calls.closeTaskModal.length, 1);
    assert.equal(mockWorker.calls.closeTaskModal[0].summaryNote, '单测全部通过');

    // 验证 brain-mode / abort / replace / close-modal 变更成功后会向 SSE 推送实时 delegation_status 事件
    const sseWatcher = createSessionWatcher({ config: { dataDir: ctx.dir, __managedTemp: true } });
    const sseClient = makeMockSsePair();
    sseWatcher.attachSse(sseClient.req, sseClient.res);
    const runDirectPost = async (pathname, bodyObj) => {
      const req = new EventEmitter();
      req.method = 'POST';
      req.headers = {};
      process.nextTick(() => {
        req.emit('data', Buffer.from(JSON.stringify(bodyObj), 'utf8'));
        req.emit('end');
      });
      const res = {
        statusCode: 0,
        headers: {},
        body: '',
        writableEnded: false,
        writeHead(s, h = {}) { this.statusCode = s; this.headers = h; },
        end(c) { if (c !== undefined) this.body += String(c); this.writableEnded = true; },
      };
      await handleCompanionHttp(req, res, pathname, {
        config: { dataDir: ctx.dir, __managedTemp: true },
        delegationWorker: mockWorker,
        watcher: sseWatcher,
      });
      return res;
    };
    assert.equal((await runDirectPost('/api/companion/brain-mode', { brainMode: 'route_a', boundSessionId: null, modalExpanded: true })).statusCode, 200);
    assert.equal((await runDirectPost('/api/companion/delegation/replace', { rawUserInput: 'SSE 替换推送测试' })).statusCode, 200);
    assert.equal((await runDirectPost('/api/companion/delegation/abort', { runQueuedNext: true })).statusCode, 200);
    assert.equal((await runDirectPost('/api/companion/delegation/close-modal', { taskId: 'task-run-1' })).statusCode, 200);
    const pushedStatuses = sseClient.delegationStatuses();
    assert.equal(pushedStatuses.length, 4, '4 个委派写操作成功后均应推送 delegation_status SSE 事件');
    assert.equal(pushedStatuses[0].brainMode, 'route_a');
    assert.equal(pushedStatuses[0].modalExpanded, true);
    assert.equal(pushedStatuses[3].modalExpanded, false);
    assert.equal(pushedStatuses[3].workerSid, 'worker_e2e_01');
    sseWatcher.dispose();

    // 7. /api/turn(profile='companion', toolPolicy='delegate-only') 注入 onDelegateToBackend 且 maxSteps=1
    const petSid = ctx.store.create(ctx.dir, 'companion-pet', { id: 'pet-delegate-turn-1' }).id;
    const rTurn = await fetch(`${ctx.baseUrl}/api/turn`, {
      method: 'POST',
      headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/json' },
      body: JSON.stringify({
        sessionId: petSid,
        text: '帮我检查构建状态',
        profile: 'companion',
        toolPolicy: 'delegate-only',
      }),
    });
    assert.equal(rTurn.status, 200);
    const sseBody = await rTurn.text();
    assert.ok(sseBody.includes('"kind":"start"'));
    assert.ok(sseBody.includes('"maxSteps":1'), 'delegate-only 必须强制 effectiveMaxSteps=1');
    assert.equal(ctx.seenLoopTurns.length, 1);
    assert.equal(ctx.seenLoopTurns[0].turnOpts.maxSteps, 1);
    assert.equal(typeof ctx.seenLoopTurns[0].turnOpts.onDelegateToBackend, 'function');
    assert.equal(mockWorker.calls.enqueue.length, 1);
    assert.equal(mockWorker.calls.enqueue[0].foregroundSid, petSid);
    assert.equal(mockWorker.calls.enqueue[0].rawUserInput, '帮我检查构建状态');
    assert.equal(ctx.delegateResults[0]?.ok, true);

    // 8. AGENT_SOUL_READONLY=1 时 4 条写面统一拒绝 403 SOUL_READONLY / UNAVAILABLE，且只读 status 仍 200
    process.env.AGENT_SOUL_READONLY = '1';
    const prevCalls = {
      abort: mockWorker.calls.abortRunning.length,
      replace: mockWorker.calls.replaceQueued.length,
      close: mockWorker.calls.closeTaskModal.length,
    };
    for (const [ep, payload] of [
      ['/api/companion/brain-mode', { brainMode: 'route_a' }],
      ['/api/companion/delegation/abort', { taskId: 'x' }],
      ['/api/companion/delegation/replace', { rawUserInput: 'x' }],
      ['/api/companion/delegation/close-modal', { taskId: 'x' }],
    ]) {
      const rRo = await fetch(`${ctx.baseUrl}${ep}`, {
        method: 'POST',
        headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      });
      assert.equal(rRo.status, 403, `只读模式下 POST ${ep} 必须返回 403`);
      const roJson = await rRo.json();
      assert.equal(roJson.code, 'SOUL_READONLY');
      assert.equal(roJson.reason, 'UNAVAILABLE');
      assert.notEqual(roJson.code, 'SOUL_OFFLINE');
    }
    assert.equal(mockWorker.calls.abortRunning.length, prevCalls.abort);
    assert.equal(mockWorker.calls.replaceQueued.length, prevCalls.replace);
    assert.equal(mockWorker.calls.closeTaskModal.length, prevCalls.close);

    const rRoStatus = await fetch(`${ctx.baseUrl}/api/companion/delegation/status`);
    assert.equal(rRoStatus.status, 200, '只读模式下 GET /api/companion/delegation/status 必须仍放行');
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    setGlobalCompanionFocusArbitration(prevGlobalArb);
    await ctx.close();
  }
});

test('直接调用 handleCompanionHttp 在 AGENT_SOUL_READONLY=1 下同样自守只读边界', async () => {
  const dir = makeTmpDir('http-ro-direct');
  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  const localWatcher = createSessionWatcher({ config: { dataDir: dir } });
  const mockWorker = makeMockDelegationWorker('worker_direct_01');
  try {
    process.env.AGENT_SOUL_READONLY = '1';
    for (const ep of [
      '/api/companion/brain-mode',
      '/api/companion/delegation/abort',
      '/api/companion/delegation/replace',
      '/api/companion/delegation/close-modal',
    ]) {
      const req = new EventEmitter();
      req.method = 'POST';
      req.headers = {};
      process.nextTick(() => {
        req.emit('data', Buffer.from(JSON.stringify({ brainMode: 'route_b', rawUserInput: 'x' }), 'utf8'));
        req.emit('end');
      });
      const res = {
        statusCode: 0,
        headers: {},
        body: '',
        writableEnded: false,
        writeHead(status, headers = {}) {
          this.statusCode = status;
          this.headers = headers;
        },
        end(chunk) {
          if (chunk !== undefined) this.body += String(chunk);
          this.writableEnded = true;
        },
      };
      await handleCompanionHttp(req, res, ep, {
        config: { dataDir: dir },
        delegationWorker: mockWorker,
        watcher: localWatcher,
      });
      assert.equal(res.statusCode, 403);
      const parsed = JSON.parse(res.body);
      assert.equal(parsed.code, 'SOUL_READONLY');
      assert.equal(parsed.reason, 'UNAVAILABLE');
    }
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    localWatcher.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
