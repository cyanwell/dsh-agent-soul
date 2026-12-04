// Powertools 实时状态：Harness 回合事件 → orb.mode 10 态、时间线、子代理、后台任务、进度与额度胶囊。
import test from 'node:test';
import assert from 'node:assert/strict';

import { createLiveTracker, toolKind, ORB_MODES, TIMELINE_MAX } from '../src/powertools/live.mjs';
import { createRequestStore } from '../src/powertools/store.mjs';
import { normalizeRecord, currentRequestContext, withRequestContext } from '../src/powertools/telemetry.mjs';
import { defaultPricing } from '../src/powertools/pricing.mjs';

class FakeLoop {
  #secret = 'private-ok';
  constructor() { this.calls = []; }
  turn(sid, onEvent, opts) {
    const probe = this.#secret; // observeLoop 之后 this 仍是原实例，私有字段可读
    const ctl = { sid, opts, probe, ctx: currentRequestContext() };
    ctl.promise = new Promise((resolve, reject) => { ctl.resolve = resolve; ctl.reject = reject; });
    ctl.emit = (ev) => onEvent && onEvent(ev);
    this.calls.push(ctl);
    return ctl.promise;
  }
}

function setup(extra = {}) {
  let t = 1_000_000;
  const clock = { now: () => t, advance: (ms) => { t += ms; } };
  const loop = new FakeLoop();
  const tracker = createLiveTracker({ requestStore: createRequestStore(), now: clock.now, ...extra });
  tracker.observeLoop(loop);
  return { loop, tracker, clock };
}

const mode = (tracker, sid) => tracker.snapshot(sid).orb.mode;

test('一次完整回合：connecting → solving → composing → searching → working → connecting(子代理) → complete', async () => {
  const forwarded = [];
  const { loop, tracker, clock } = setup();
  const p = loop.turn('s-main', (ev) => forwarded.push(ev.kind), {});
  const ctl = loop.calls[0];
  assert.equal(ctl.probe, 'private-ok');
  assert.deepEqual(ctl.ctx, { source: 'harness', sessionId: 's-main' }, '回合里的模型调用带上会话上下文');

  assert.equal(mode(tracker, 's-main'), 'connecting', '刚开始 = 等待模型');
  assert.equal(tracker.snapshot('s-main').task.headline, '等待模型响应');
  ctl.emit({ kind: 'step', step: 1, maxSteps: 120 });
  clock.advance(100);
  ctl.emit({ kind: 'delta', type: 'reasoning', delta: '…' });
  assert.equal(mode(tracker, 's-main'), 'solving');
  clock.advance(300);
  ctl.emit({ kind: 'delta', type: 'text', delta: '好' });
  assert.equal(mode(tracker, 's-main'), 'composing');
  ctl.emit({ kind: 'tool', callId: 'c1', name: 'read_file', args: { path: 'src/web/galaxy.html' } });
  assert.equal(mode(tracker, 's-main'), 'searching');
  assert.equal(tracker.snapshot('s-main').task.headline, '正在执行：read_file');
  clock.advance(3500);
  ctl.emit({ kind: 'tool_result', callId: 'c1', name: 'read_file', ok: true });
  assert.equal(mode(tracker, 's-main'), 'connecting');
  ctl.emit({ kind: 'step', step: 2 });
  ctl.emit({ kind: 'tool', callId: 'c2', name: 'run_shell', args: { command: 'npm test --token=abcdefgh' } });
  assert.equal(mode(tracker, 's-main'), 'working');
  clock.advance(1200);
  ctl.emit({ kind: 'tool_result', callId: 'c2', name: 'run_shell', ok: false });
  ctl.emit({ kind: 'tool', callId: 'c3', name: 'delegate', args: { task: '去查资料' } });
  assert.equal(mode(tracker, 's-main'), 'connecting', '委派子代理 = 协作');
  ctl.emit({ kind: 'tool_result', callId: 'c3', name: 'delegate', ok: true });
  ctl.emit({ kind: 'context_compacted', savedTokens: 12000, reason: 'watermark' });
  clock.advance(500);
  ctl.resolve({ text: 'done', steps: 3 });
  assert.deepEqual(await p, { text: 'done', steps: 3 }, '返回值原样透传');
  assert.ok(forwarded.includes('tool') && forwarded.includes('tool_result'), '原 onEvent 照常收到事件');

  const snap = tracker.snapshot('s-main');
  assert.equal(snap.orb.mode, 'complete');
  assert.equal(snap.orb.label, '已完成');
  assert.equal(snap.task.status, 'done');
  assert.equal(snap.task.steps, 3);
  assert.equal(snap.task.toolCalls, 3);
  assert.equal(snap.task.elapsedMs, 5600);
  assert.equal(snap.active, false);
  const kinds = snap.timeline.map((e) => e.kind);
  assert.deepEqual(kinds, ['think', 'reply', 'tool', 'tool', 'tool', 'compact']);
  const read = snap.timeline.find((e) => e.name === 'read_file');
  assert.equal(read.status, 'ok');
  assert.equal(read.durationMs, 3500);
  assert.equal(read.detail, 'src/web/galaxy.html');
  const shell = snap.timeline.find((e) => e.name === 'run_shell');
  assert.equal(shell.status, 'error');
  assert.ok(!shell.detail.includes('abcdefgh'), '工具参数摘要也脱敏：' + shell.detail);
  assert.ok(snap.timeline.every((e) => e.status !== 'running'), '回合结束后没有悬空的 running');
  assert.equal(snap.polling.activeMs, 1000);
  assert.equal(snap.polling.idleMs, 5000);
});

test('报错 / 中止 / 等待确认 / 待命', async () => {
  const questions = { digestAll: () => ({ open: [{ id: 'q1', sessionId: 's-ask', question: '要不要删掉旧日志？', urgency: 'block', askedAt: new Date(2000).toISOString() }], answered: [] }) };
  const { loop, tracker } = setup({ questionStore: questions });

  const pErr = loop.turn('s-err', null, {});
  loop.calls[0].emit({ kind: 'error', message: 'LLM HTTP 402: Insufficient Balance' });
  loop.calls[0].resolve({ error: 'LLM HTTP 402: Insufficient Balance' });
  await pErr;
  const e = tracker.snapshot('s-err');
  assert.equal(e.orb.mode, 'error');
  assert.equal(e.task.status, 'error');
  assert.match(e.task.detail, /402/);

  const ac = new AbortController();
  const pAb = loop.turn('s-ab', null, { signal: ac.signal });
  loop.calls[1].emit({ kind: 'delta', type: 'text', delta: 'x' });
  ac.abort('user_aborted');
  assert.equal(mode(tracker, 's-ab'), 'stopped', '一中止就显示停止，不等底层回合收尾');
  assert.equal(tracker.snapshot('s-ab').task.headline, '正在停止');
  loop.calls[1].resolve({ aborted: true, reason: 'user_aborted' });
  await pAb;
  assert.equal(mode(tracker, 's-ab'), 'stopped');
  assert.equal(tracker.snapshot('s-ab').task.status, 'aborted');

  const pAsk = loop.turn('s-ask', null, {});
  loop.calls[2].emit({ kind: 'tool', callId: 'q', name: 'ask_user', args: { question: '要不要删掉旧日志？' } });
  loop.calls[2].resolve({ text: '我问了一个问题', steps: 1 });
  await pAsk;
  const ask = tracker.snapshot('s-ask');
  assert.equal(ask.orb.mode, 'breathing');
  assert.equal(ask.task.status, 'waiting');
  assert.equal(ask.task.detail, '要不要删掉旧日志？');
  assert.equal(ask.orb.since, 2000);
  assert.equal(ask.questions.length, 1);

  const idle = tracker.snapshot('nobody');
  assert.equal(idle.orb.mode, 'idle');
  assert.equal(idle.orb.since, null);
  assert.equal(idle.task.status, 'idle', 'task 永远是对象，空闲时 status=idle');
  assert.equal(idle.task.headline, '待命');
  assert.equal(idle.task.startedAt, null);
  assert.deepEqual(idle.timeline, []);
  for (const m of ['complete', 'idle', 'stopped', 'error', 'solving', 'searching', 'working', 'composing', 'connecting', 'breathing']) {
    assert.ok(ORB_MODES.includes(m));
  }
  assert.equal(ORB_MODES.length, 10);
});

test('错误详情与遥测同一份脱敏：回显的长提示词折叠、密钥打码', async () => {
  const { loop, tracker } = setup();
  const p = loop.turn('s-leak', null, {});
  const echoed = 'LLM HTTP 400: ' + JSON.stringify({ error: { message: 'bad request near "PROMPT-SECRET-TEXT 0123456789abcdef" token=abcdefgh123' } });
  loop.calls[0].emit({ kind: 'error', message: echoed });
  loop.calls[0].resolve({ error: echoed });
  await p;
  const snap = tracker.snapshot('s-leak');
  const all = JSON.stringify(snap);
  assert.ok(!all.includes('PROMPT-SECRET-TEXT'), all);
  assert.ok(!all.includes('abcdefgh123'), all);
  assert.match(snap.task.detail, /^HTTP 400：/);
});

test('异常透传：原 turn 抛错时观察者记 error 并原样抛出', async () => {
  const loop = { turn: async () => { throw new Error('炸了'); } };
  const tracker = createLiveTracker({ requestStore: createRequestStore() });
  tracker.observeLoop(loop);
  assert.equal(tracker.observeLoop(loop), false, '幂等：不会套两层');
  await assert.rejects(() => loop.turn('s-x', null, {}), /炸了/);
  assert.equal(mode(tracker, 's-x'), 'error');
});

test('子代理：嵌套回合记 parentSessionId，运行中让父会话显示协作；子任务 / 后台任务 / 待办进度', async () => {
  const subtasks = [
    { id: 'sub_1', parentSessionId: 's-p', sessionId: 's-c1', task: '整理测试报告', status: 'running', durationMs: 4000, steps: 2 },
    { id: 'sub_2', parentSessionId: 's-p', sessionId: 's-c2', task: '翻译文档', status: 'failed', durationMs: 900, steps: 1 },
  ];
  const harnessRuntime = {
    activeTurns: new Map(),
    listSubtasks: ({ parentSessionId, status } = {}) => subtasks.filter((s) => (!parentSessionId || s.parentSessionId === parentSessionId) && (!status || s.status === status)),
    getSubtask: (id) => subtasks.find((s) => s.id === id || s.sessionId === id) || null,
  };
  const jobManager = { list: () => [
    { jobId: 'job-1', command: 'npm run build', status: 'running', elapsedMs: 3000, exitCode: null },
    { jobId: 'job-2', command: 'npm test', status: 'done', elapsedMs: 9000, exitCode: 1 },
    { jobId: 'job-3', command: 'ping', status: 'killed', elapsedMs: 100, exitCode: null },
  ] };
  const todoStore = { read: (sid) => (sid === 's-p' ? [
    { content: '读设计稿', status: 'completed' }, { content: '写接口', status: 'in_progress' }, { content: '写测试', status: 'pending' }, { content: '提交', status: 'pending' },
  ] : []) };
  const { loop, tracker } = setup({ harnessRuntime, jobManager, todoStore });

  const pParent = loop.turn('s-p', null, {});
  loop.calls[0].emit({ kind: 'tool', callId: 't1', name: 'spawn_subtask', args: { task: '整理测试报告' } });
  // 子代理在父回合的工具调用里跑：异步上下文里带着父会话
  const pDelegate = withRequestContext({ source: 'harness', sessionId: 's-p' }, () => loop.turn('s-d', null, {}));
  const child = loop.calls[1];
  assert.deepEqual(child.ctx, { source: 'harness', sessionId: 's-d' });
  assert.equal(tracker.trackers.get('s-d').parentSessionId, 's-p');

  const snap = tracker.snapshot('s-p');
  assert.equal(snap.orb.mode, 'connecting');
  assert.match(snap.task.headline, /子代理协作中（2 个）/, 'Harness 子任务 1 个 + 委派子会话 1 个');
  assert.deepEqual(snap.subagents.map((s) => [s.title, s.status]), [['整理测试报告', 'running'], ['翻译文档', 'error'], ['会话 s-d', 'running']]);
  assert.deepEqual(snap.background.map((b) => [b.id, b.status]), [['job-1', 'running'], ['job-3', 'stopped'], ['job-2', 'error']]);
  assert.deepEqual(snap.task.progress, { done: 1, total: 4, pct: 0.25, current: '写接口' });

  child.resolve({ text: 'ok', steps: 1 });
  await pDelegate;
  loop.calls[0].resolve({ text: 'ok', steps: 1 });
  await pParent;
  assert.equal(tracker.defaultSessionId(), 's-p', '默认取最近的顶层 Harness 会话，不取子会话');
});

test('默认会话：只挑 Harness 来源；手机 / QQ（source=chat）的回合不当默认', async () => {
  const { loop, tracker, clock } = setup();
  const p1 = loop.turn('s-h', null, {});
  loop.calls[0].resolve({ text: 'a' });
  await p1;
  clock.advance(1000);
  const p2 = withRequestContext({ source: 'chat' }, () => loop.turn('s-chat', null, {}));
  assert.deepEqual(loop.calls[1].ctx, { source: 'chat', sessionId: 's-chat' });
  loop.calls[1].resolve({ text: 'b' });
  await p2;
  assert.equal(tracker.trackers.get('s-chat').source, 'chat');
  assert.equal(tracker.defaultSessionId(), 's-h');
  assert.equal(tracker.snapshot().sessionId, 's-h');
});

test('额度胶囊：上下文占用（只认收录模型）、前缀缓存命中（骤降 = error）、有定价才给 5h / 本周花费', () => {
  const store = createRequestStore();
  const now = Date.now();
  const add = (o) => store.add(normalizeRecord({ ts: now - 60000, status: 'ok', source: 'harness', sessionId: 's-q', provider: 'deepseek-official', model: 'deepseek-chat', ...o }));
  add({ inputTokens: 10000, outputTokens: 100, cacheReadTokens: 9000 });
  add({ ts: now - 30000, inputTokens: 120000, outputTokens: 1000, cacheReadTokens: 1000 });
  let pricing = defaultPricing();
  const tracker = createLiveTracker({ requestStore: store, getPricing: () => pricing });
  let q = Object.fromEntries(tracker.snapshot('s-q').quotas.map((x) => [x.key, x]));
  assert.equal(q.context.limit, 131072);
  assert.equal(q.context.used, 121000);
  assert.equal(q.context.level, 'error', '≥90% 占用');
  assert.equal(q.context.display, '92%');
  assert.equal(q.cache.level, 'error', '这一条是骤降');
  assert.equal(q.cache.display, '1%');
  assert.ok(!q.spend5h && !q.spendWeek, '价格表为空时不给花费胶囊');

  pricing = { ...defaultPricing(), models: [{ model: 'deepseek-chat', group: '', thinkingTags: [], standard: { input: 1, cacheRead: null, cacheWrite: null, output: 1 }, discount: null }] };
  q = Object.fromEntries(tracker.snapshot('s-q').quotas.map((x) => [x.key, x]));
  assert.equal(q.spend5h.window, '5h');
  assert.equal(q.spendWeek.window, '周');
  // label 是行名（= group）：按 label 分行的客户端也会把两个花费胶囊放进同一行
  for (const x of Object.values(q)) assert.equal(x.label, x.group, x.key);
  assert.equal(q.spend5h.label, q.spendWeek.label);
  assert.equal(q.spend5h.used, (10000 + 100 + 120000 + 1000) / 1e6);
  assert.equal(q.spend5h.display, '$0.13');

  // 未收录的自定义模型：不猜上下文窗口
  store.add(normalizeRecord({ ts: now - 1000, status: 'ok', source: 'harness', sessionId: 's-custom', provider: 'my', model: 'my-own-model', inputTokens: 5000, outputTokens: 10, cacheReadTokens: 0 }));
  const c = tracker.snapshot('s-custom').quotas.find((x) => x.key === 'context');
  assert.equal(c.limit, null);
  assert.equal(c.pct, null);
  assert.equal(c.display, '5.01K');
  const cache = tracker.snapshot('s-custom').quotas.find((x) => x.key === 'cache');
  assert.equal(cache.level, 'ok', '会话第一条请求没命中缓存是正常的');
});

test('时间线最多 50 条；工具名分类', async () => {
  const { loop, tracker } = setup();
  const p = loop.turn('s-long', null, {});
  for (let i = 0; i < 70; i++) {
    loop.calls[0].emit({ kind: 'tool', callId: 'c' + i, name: 'grep_search', args: { pattern: 'x' + i } });
    loop.calls[0].emit({ kind: 'tool_result', callId: 'c' + i, name: 'grep_search', ok: true });
  }
  loop.calls[0].resolve({ text: '' });
  await p;
  const snap = tracker.snapshot('s-long');
  assert.equal(snap.timeline.length, TIMELINE_MAX);
  assert.equal(snap.timeline.at(-1).detail, 'x69');
  assert.equal(toolKind('read_file'), 'search');
  assert.equal(toolKind('echo_query'), 'search');
  assert.equal(toolKind('ledger_write'), 'work');
  assert.equal(toolKind('run_shell'), 'work');
  assert.equal(toolKind('spawn_subtask'), 'subagent');
  assert.equal(toolKind('mcp__srv__web_search'), 'search');
  assert.equal(toolKind('something_else'), 'work');
});
