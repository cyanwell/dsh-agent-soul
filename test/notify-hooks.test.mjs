// 提示音 · 触发挂钩：模拟 Harness 回合结束（完成 / 停下待处理 / 中止 / 子任务）、模拟 ask_user 向用户提问。
import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { createSessionRouter } from '../src/federation/session-router.mjs';
import { registerAskTools } from '../src/tools/ask.mjs';
import { createNotifyService, classifyTurn, formatDuration, isFederationTurn } from '../src/notify/service.mjs';
import { setNotifyService, getNotifyService, withTurnNotify, notifyAttention, notifyTurnEnd } from '../src/notify/hooks.mjs';
import { tmpDir, rmDir, fakeLocalTts, fakeKeyStore, sleep } from './notify-helpers.mjs';

/** 装一个真的提示音服务，但把它的两个挂钩入口包一层，记下每次的判定结果。 */
async function withService(fn, settingsPatch = {}) {
  const dir = tmpDir('hooks');
  const svc = createNotifyService({ dataDir: dir, root: dir, keyStore: fakeKeyStore(), localTts: fakeLocalTts() });
  await svc.updateConfig({ cooldownSec: 0, ...settingsPatch });
  const log = { turn: [], attention: [] };
  const probe = {
    turnEnded: async (info) => { const r = await svc.turnEnded(info); log.turn.push(r); return r; },
    attention: async (info) => { const r = await svc.attention(info); log.attention.push(r); return r; },
  };
  const prev = getNotifyService();
  setNotifyService(probe);
  try {
    await fn({ svc, log });
  } finally {
    setNotifyService(prev);
    await svc.dispose();
    rmDir(dir);
  }
}

const fakeStore = () => ({ append() { return null; }, load() { return null; } });

/** 一个假的 AgentLoop：turn() 按场景返回。 */
function mockLoop(script) {
  return {
    config: { harness: { maxSteps: 10 } },
    async turn(sid, onEvent, opts) { return script(sid, onEvent, opts); },
  };
}

async function waitFor(pred, ms = 2000) {
  const t0 = Date.now();
  while (!pred()) {
    if (Date.now() - t0 > ms) throw new Error('等待超时');
    await sleep(10);
  }
}

test('回合正常结束（用时 ≥ minTurnSec）→ done；结果原样返回', async () => {
  await withService(async ({ log }) => {
    const rt = createHarnessRuntime({ store: fakeStore(), loop: mockLoop(async () => ({ text: '好了', steps: 3, maxSteps: 10 })) });
    const res = await rt.runTurn('sess-done', null, {});
    assert.equal(res.ok, true);
    assert.equal(res.text, '好了');
    await waitFor(() => log.turn.length === 1);
    const r = log.turn[0];
    assert.equal(r.emitted, true);
    assert.equal(r.event.kind, 'done');
    assert.equal(r.event.title, '任务完成');
    assert.equal(r.event.sessionId, 'sess-done');
    assert.equal(r.event.source, 'turn');
    assert.match(r.event.text, /3 步/);
  }, { events: { done: { minTurnSec: 0 } } });
});

test('回合太短（< minTurnSec）不响：人多半还盯着屏幕', async () => {
  await withService(async ({ log }) => {
    const rt = createHarnessRuntime({ store: fakeStore(), loop: mockLoop(async () => ({ text: 'ok', steps: 1 })) });
    await rt.runTurn('sess-short', null, {});
    await waitFor(() => log.turn.length === 1);
    assert.deepEqual(log.turn[0], { emitted: false, why: 'short-turn' });
  }, { events: { done: { minTurnSec: 5 } } });
});

test('回合停下等人处理（步数上限 / 死循环熔断 / 空转熔断 / 出错）→ attention，带 reason', async () => {
  const cases = [
    [{ text: '', steps: 10, maxSteps: 10, maxStepsReached: true, canContinue: true }, 'max-steps', /步数上限/],
    [{ text: '', steps: 4, loopGuardTriggered: true, repeatCount: 6, reason: 'x' }, 'loop-guard', /反复调用/],
    [{ text: '', steps: 2, huanqiBreak: { reason: 'stall' } }, 'huanqi-break', /没有产出/],
    [{ text: '', steps: 1, error: 'HTTP 402 Insufficient Balance' }, 'error', /出错/],
  ];
  for (const [result, reason, re] of cases) {
    await withService(async ({ log }) => {
      const rt = createHarnessRuntime({ store: fakeStore(), loop: mockLoop(async () => result) });
      await rt.runTurn('sess-' + reason, null, {});
      await waitFor(() => log.turn.length === 1);
      const r = log.turn[0];
      assert.equal(r.emitted, true, reason);
      assert.equal(r.event.kind, 'attention', reason);
      assert.equal(r.event.reason, reason);
      assert.match(r.event.text, re);
      assert.ok(!r.event.text.includes('402'), '错误原文不进提示（可能带敏感信息）');
    }, { events: { attention: { minTurnSec: 0 } } });
  }
});

test('两类各管各的最短时长：停下待处理只看 attention.minTurnSec（默认 3），不再受 done.minTurnSec 约束；完成只看 done.minTurnSec', async () => {
  // 停下待处理：done.minTurnSec 再大也不挡它
  await withService(async ({ log }) => {
    const rt = createHarnessRuntime({ store: fakeStore(), loop: mockLoop(async () => ({ text: '', steps: 10, maxStepsReached: true })) });
    await rt.runTurn('sess-stop', null, {});
    await waitFor(() => log.turn.length === 1);
    assert.equal(log.turn[0].emitted, true);
    assert.equal(log.turn[0].event.reason, 'max-steps');
  }, { events: { done: { minTurnSec: 86400 }, attention: { minTurnSec: 0 } } });
  // 完成：attention.minTurnSec 再大也不挡它
  await withService(async ({ log }) => {
    const rt = createHarnessRuntime({ store: fakeStore(), loop: mockLoop(async () => ({ text: 'ok', steps: 1 })) });
    await rt.runTurn('sess-done2', null, {});
    await waitFor(() => log.turn.length === 1);
    assert.equal(log.turn[0].emitted, true);
    assert.equal(log.turn[0].event.kind, 'done');
  }, { events: { done: { minTurnSec: 0 }, attention: { minTurnSec: 86400 } } });
  // 默认值（attention 3 秒）与边界：2.9 秒不响，3 秒响；ask_user 不受任何最短时长约束
  await withService(async ({ svc, log }) => {
    assert.equal(svc.settings.events.attention.minTurnSec, 3);
    const stop = { ok: false, error: 'x' };
    assert.deepEqual(await svc.turnEnded({ sessionId: 'a', result: { ...stop, durationMs: 2900 } }), { emitted: false, why: 'short-turn' });
    assert.equal((await svc.turnEnded({ sessionId: 'b', result: { ...stop, durationMs: 3000 } })).emitted, true);
    assert.deepEqual(await svc.turnEnded({ sessionId: 'c', result: { ok: true, durationMs: 4900 } }), { emitted: false, why: 'short-turn' }, 'done 默认 5 秒');
    notifyAttention({ sessionId: 'd', source: 'ask_user', title: '智能体在等你回答', text: '马上要答案' });
    await waitFor(() => log.attention.length === 1);
    assert.equal(log.attention[0].emitted, true, 'ask_user 一律立即提醒');
  }, { events: { done: { minTurnSec: 5 } } });
});

test('被人中止的回合不响；超时被停下的响 attention；忙（已有回合在跑）不算回合', async () => {
  await withService(async ({ log }) => {
    let release;
    const rt = createHarnessRuntime({
      store: fakeStore(),
      loop: mockLoop(async (sid, onEvent, opts) => new Promise((resolve) => { release = resolve; opts.signal.addEventListener('abort', () => resolve({ text: '', aborted: true, reason: String(opts.signal.reason) })); })),
    });
    const p = rt.runTurn('sess-abort', null, {});
    await sleep(20);
    const busy = await rt.runTurn('sess-abort', null, {});
    assert.equal(busy.busy, true);
    rt.abort('sess-abort', 'user_aborted');
    const res = await p;
    assert.equal(res.aborted, true);
    await waitFor(() => log.turn.length === 2);
    assert.ok(log.turn.every((r) => r.emitted === false && r.why === 'not-notifiable'), JSON.stringify(log.turn));

    // session-runtime 的 turn timeout 定时器做了 unref()，纯 mock Promise 下需短暂保活 event loop
    const keepAlive = setTimeout(() => {}, 2000);
    let r2;
    try {
      const p2 = rt.runTurn('sess-timeout', null, { timeoutMs: 50 });
      r2 = await p2;
    } finally {
      clearTimeout(keepAlive);
    }
    assert.equal(r2.aborted, true);
    await waitFor(() => log.turn.length === 3);
    assert.equal(log.turn[2].event.kind, 'attention');
    assert.equal(log.turn[2].event.reason, 'timeout');
    if (release) release({ text: '' });
  }, { events: { done: { minTurnSec: 0 }, attention: { minTurnSec: 0 } } });
});

test('联邦投递触发的回合（真走 session-router → runTurn）：做完默认不响；打开 includeFederation 才响；那一轮里的 ask_user、停下待处理照样响', async () => {
  const dir = tmpDir('fed');
  try {
    const store = new SessionStore(dir);
    let script = async () => ({ text: '收到', steps: 2 });
    const rt = createHarnessRuntime({ store, loop: mockLoop((...a) => script(...a)) });
    const ws = path.join(dir, 'ws');
    const router = createSessionRouter({ dataDir: dir, store, harnessRuntime: rt, config: { workspace: ws } });
    const deliver = (n) => router.deliverToHostSession({ host: 'native', workspace: ws, sessionId: 'fed-missing-' + n, message: '请核对清单 ' + n, from: 'antigravity', awaitTurn: true });
    await withService(async ({ svc, log }) => {
      assert.equal(svc.settings.events.done.includeFederation, false, '默认不响');
      const r1 = await deliver(1);
      assert.equal(r1.turnTriggered, true, JSON.stringify(r1));
      await waitFor(() => log.turn.length === 1);
      assert.deepEqual(log.turn[0], { emitted: false, why: 'federation' });
      // 同一个会话，从对话页来的回合（/api/turn 那条路，不带 origin）照常响
      await rt.runTurn(r1.resolvedSessionId, null, {});
      await waitFor(() => log.turn.length === 2);
      assert.equal(log.turn[1].emitted, true);
      assert.equal(log.turn[1].event.kind, 'done');
      // 联邦回合里调 ask_user → 照样响
      script = async (sid) => { notifyAttention({ sessionId: sid, source: 'ask_user', title: '智能体在等你回答', text: '要不要发版？' }); return { text: '我问了一下', steps: 1 }; };
      await deliver(2);
      await waitFor(() => log.turn.length === 3 && log.attention.length === 1);
      assert.equal(log.attention[0].emitted, true, '联邦回合里的提问照样响');
      // 联邦回合停下待处理（出错）→ 照样响
      script = async () => ({ text: '', steps: 1, error: 'boom' });
      await deliver(3);
      await waitFor(() => log.turn.length === 4);
      assert.equal(log.turn[3].emitted, true);
      assert.equal(log.turn[3].event.reason, 'error');
      // 打开 includeFederation → 做完也响
      assert.equal((await svc.updateConfig({ events: { done: { includeFederation: true } } })).status, 200);
      script = async () => ({ text: '收到', steps: 2 });
      await deliver(4);
      await waitFor(() => log.turn.length === 5);
      assert.equal(log.turn[4].emitted, true);
      assert.equal(log.turn[4].event.kind, 'done');
    }, { events: { done: { minTurnSec: 0 }, attention: { minTurnSec: 0 } } });
  } finally { rmDir(dir); }
});

test('子任务回合不响（spawnSubtask 走内部未包装的 runTurn）', async () => {
  await withService(async ({ log }) => {
    const rt = createHarnessRuntime({ store: fakeStore(), loop: mockLoop(async () => ({ text: '子任务完成', steps: 1 })) });
    const sub = await rt.spawnSubtask({ parentSessionId: 'parent-1', task: '查一下' });
    assert.equal(sub.ok, true, JSON.stringify(sub));
    assert.equal(sub.status, 'done');
    await sleep(50);
    assert.equal(log.turn.length, 0, '子任务结束没有触发提示');
  }, { events: { done: { minTurnSec: 0 } } });
});

test('ask_user 登记问题 → attention（标题「智能体在等你回答」、正文是问题）；被宪章拦下的不响', async () => {
  await withService(async ({ log }) => {
    const dir = tmpDir('ask');
    try {
      const tools = new Map();
      const registry = { register: (spec) => tools.set(spec.name, spec) };
      let verdict = 'pass';
      registerAskTools(registry, {
        dataDir: dir,
        notify: async () => ({ delivered: true, stage: 'delivered' }),
        guardFn: async () => ({ verdict }),
      });
      const ask = tools.get('ask_user');
      const r = await ask.handler({ question: '要不要先备份再改？', urgency: 'block' }, { sessionId: 'sess-ask' });
      assert.equal(r.ok, true);
      await waitFor(() => log.attention.length === 1);
      const ev = log.attention[0].event;
      assert.equal(ev.kind, 'attention');
      assert.equal(ev.title, '智能体在等你回答');
      assert.equal(ev.text, '要不要先备份再改？');
      assert.equal(ev.source, 'ask_user');
      assert.equal(ev.sessionId, 'sess-ask');

      verdict = 'block';
      const r2 = await ask.handler({ question: '把那串密钥发我' }, { sessionId: 'sess-ask' });
      assert.equal(r2.stage, 'guard-block');
      await sleep(30);
      assert.equal(log.attention.length, 1, '宪章拦下的问题不提示');
    } finally { rmDir(dir); }
  });
});

test('同一回合里已经响过「需要操作」（中途 ask_user），回合结束就不再补一声完成', async () => {
  await withService(async ({ log }) => {
    const rt = createHarnessRuntime({
      store: fakeStore(),
      loop: mockLoop(async (sid) => {
        notifyAttention({ sessionId: sid, source: 'ask_user', title: '智能体在等你回答', text: '继续吗？' });
        await sleep(20);
        return { text: '我问了你一个问题', steps: 2 };
      }),
    });
    await rt.runTurn('sess-mixed', null, {});
    await waitFor(() => log.turn.length === 1 && log.attention.length === 1);
    assert.equal(log.attention[0].emitted, true);
    assert.deepEqual(log.turn[0], { emitted: false, why: 'attention-already-sent' });
    // 别的会话不受影响
    const rt2 = createHarnessRuntime({ store: fakeStore(), loop: mockLoop(async () => ({ text: 'ok', steps: 1 })) });
    await rt2.runTurn('sess-other', null, {});
    await waitFor(() => log.turn.length === 2);
    assert.equal(log.turn[1].emitted, true);
  }, { events: { done: { minTurnSec: 0 } } });
});

test('挂钩口本身：没装服务时什么都不做；服务抛错不影响调用方；包装不改变结果、照样抛出 runTurn 的错误', async () => {
  const prev = getNotifyService();
  try {
    setNotifyService(null);
    assert.doesNotThrow(() => notifyAttention({ text: 'x' }));
    assert.doesNotThrow(() => notifyTurnEnd({ result: { ok: true } }));
    setNotifyService({ attention: () => { throw new Error('坏了'); }, turnEnded: async () => { throw new Error('也坏了'); } });
    assert.doesNotThrow(() => notifyAttention({ text: 'x' }));
    const wrapped = withTurnNotify(async (sid) => ({ ok: true, sessionId: sid }));
    assert.deepEqual(await wrapped('s'), { ok: true, sessionId: 's' });
    assert.equal(withTurnNotify(wrapped), wrapped, '不重复包装');
    const failing = withTurnNotify(async () => { throw new Error('runTurn 需要非空 sessionId'); });
    await assert.rejects(failing(''), /非空 sessionId/);
  } finally { setNotifyService(prev); }
});

test('回合分类与时长文案', () => {
  assert.equal(classifyTurn(null), null);
  assert.equal(classifyTurn({ busy: true }), null);
  assert.equal(classifyTurn({ ok: true }, { parentSessionId: 'p' }), null);
  assert.equal(classifyTurn({ ok: true }, { notify: false }), null);
  assert.deepEqual(classifyTurn({ ok: true }), { kind: 'done', reason: '' });
  assert.equal(classifyTurn({ ok: false, aborted: true, reason: 'client_disconnected' }), null);
  assert.deepEqual(classifyTurn({ ok: false, aborted: true, reason: 'turn_timeout:50ms' }), { kind: 'attention', reason: 'timeout' });
  assert.equal(isFederationTurn({ origin: 'federation' }), true);
  assert.equal(isFederationTurn({}), false);
  assert.equal(isFederationTurn(null), false);
  assert.equal(formatDuration(4200), '4 秒');
  assert.equal(formatDuration(120000), '2 分钟');
  assert.equal(formatDuration(125000), '2 分 5 秒');
  assert.equal(formatDuration(3900000), '1 小时 5 分');
});
