'use strict';
// 鸿蒙绑定的主机验证：tools/uniffi-bindgen-arkts 生成的 ArkTS 包（tsc 转成 JS）→ N-API 适配层（主机版 .node）→ soul-ffi。
// 用例逐条对照安卓的 FfiRoundTripTest。Node 实现了同一套 N-API，所以这里验证的是绑定层本身。
//
// 用法和鸿蒙 App 一样，全程不在非 JS 线程上回调 JS（生成的适配层不允许这样做）：
//   - 加密器：Rust 侧的 memoryKeyCipher（App 里数据密钥用 HUKS 包好存起来，这里用随机密钥）
//   - 引擎事件：EngineEventQueue（拉取式）
//   - 回合流：TurnEventQueue（拉取式），循环 await nextBatch 直到 Finished
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

// xtask ohos-host-test 把 ArkTS 包转成的 JS 目录放在 SOUL_OHOS_HOST_JS
const jsDir = process.env.SOUL_OHOS_HOST_JS;
if (!jsDir) {
  console.error('先跑 cargo xtask ohos-host-test（它会设置 SOUL_OHOS_HOST_JS）');
  process.exit(2);
}
const api = require(path.join(jsDir, 'soul-ffi-napi.js'));
api.uniffiLoad();

const FFI_API_VERSION = 16;
const roots = [];

function config(root) {
  return {
    dataRoot: path.join(root, 'data'),
    cacheDir: path.join(root, 'cache'),
    appVersion: 'ohos-host-test',
    deviceModel: 'node-host',
    androidApi: 0,
    locale: 'zh-CN',
    debugTools: true,
  };
}

function open() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-ohos-rt-'));
  roots.push(root);
  const key = new Uint8Array(crypto.randomBytes(32));
  const events = new api.EngineEventQueue();
  const engine = api.SoulEngine.open(config(root), api.memoryKeyCipher(key), events.events());
  return { root, key, events, engine };
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const withTimeout = (p, ms, what) =>
  Promise.race([p, sleep(ms).then(() => { throw new Error('超时：' + what); })]);

/** 拉一个回合的全部事件，直到 Finished（或超时）。 */
async function drainTurn(queue, timeoutMs) {
  const events = [];
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const batch = await queue.nextBatch(64, 1000n);
    events.push(...batch);
    if (batch.some((e) => e.tag === 'Finished')) return events;
  }
  throw new Error('超时：回合没有结束，已收到 ' + events.length + ' 个事件');
}

/** 把引擎事件队列里现有的都取出来。 */
async function drainEngine(queue) {
  const out = [];
  for (;;) {
    const batch = await queue.nextBatch(64, 200n);
    if (batch.length === 0) return out;
    out.push(...batch);
  }
}

const results = [];
async function test(name, fn) {
  const ctx = open();
  try {
    await fn(ctx);
    results.push({ name, ok: true });
    console.log('ok   ' + name);
  } catch (e) {
    results.push({ name, ok: false, error: String((e && e.stack) || e) });
    console.log('FAIL ' + name + '\n     ' + String((e && e.message) || e));
  } finally {
    try { ctx.engine.destroy(); } catch {}
  }
}

(async () => {
  await test('syncCallInfoAndInstallMarker', async ({ engine, root }) => {
    assert.ok(engine.debugPing().startsWith('pong'));
    const info = engine.info();
    assert.equal(info.ffiApiVersion, FFI_API_VERSION);
    assert.equal(info.uniffiVersion, '0.33.0');
    assert.ok(info.components.some((c) => c.slot === 'atomic-write' && c.implementation.endsWith('atomic_write')));
    assert.ok(info.components.some((c) => c.slot === 'tls' && c.implementation.endsWith('tls_selftest')));
    assert.ok(fs.existsSync(path.join(root, 'data', 'install.json')), 'install.json 应已写入');
  });

  await test('suspendCallRunsOnEngineRuntime', async ({ engine }) => {
    const s = await withTimeout(engine.debugPingAsync(50n), 10000, 'debugPingAsync');
    assert.ok(s.includes('soul-rt'), s);
  });

  await test('demoTurnStreamsInOrderAndFinishesExactlyOnce', async ({ engine, events }) => {
    const queue = new api.TurnEventQueue();
    const handle = engine.debugDemoTurn(queue.observer());
    const evs = await drainTurn(queue, 15000);
    await sleep(300);
    const texts = evs.filter((e) => e.tag === 'Text');
    const finished = evs.filter((e) => e.tag === 'Finished');
    assert.equal(finished.length, 1, 'Finished 恰好一次');
    assert.equal(evs[evs.length - 1].tag, 'Finished', 'Finished 是最后一个');
    assert.equal(finished[0].summary.outcome, api.TurnOutcome.Completed);
    const text = texts.map((e) => e.chunk.text).join('');
    assert.ok(text.startsWith('你好，灵魂。'), text.slice(0, 40));
    assert.ok(text.endsWith('再归约进 Compose 的状态。'), text.slice(-40));
    assert.ok(texts.length >= 2, '应分多批推送，实际 ' + texts.length);
    for (let i = 1; i < texts.length; i++) assert.ok(texts[i].chunk.seq > texts[i - 1].chunk.seq, '文本批次 seq 要递增');
    assert.equal(queue.isFinished(), true);
    assert.equal(queue.droppedAfterFinish(), 0n, 'Finished 之后不应再有事件');
    assert.deepEqual(await queue.nextBatch(64, 1000n), [], '取完后立即返回空');
    assert.ok(handle.isFinished());
    handle.destroy();
    // 引擎事件：TurnStarted 在 TurnFinished 前面
    const eng = (await drainEngine(events)).map((e) => e.tag);
    const started = eng.indexOf('TurnStarted');
    const ended = eng.indexOf('TurnFinished');
    assert.ok(started >= 0 && ended > started, '引擎事件顺序：' + JSON.stringify(eng));
  });

  await test('cancelIsIdempotent', async ({ engine }) => {
    const queue = new api.TurnEventQueue();
    const handle = engine.debugDemoTurn(queue.observer());
    await sleep(120);
    handle.cancel();
    handle.cancel();
    const evs = await drainTurn(queue, 15000);
    await sleep(300);
    handle.cancel();
    const finished = evs.filter((e) => e.tag === 'Finished');
    assert.equal(finished.length, 1);
    assert.equal(finished[0].summary.outcome, api.TurnOutcome.Cancelled);
    assert.equal(queue.droppedAfterFinish(), 0n);
    handle.destroy();
  });

  await test('memoryKeyCipherRoundtripRepeated', async ({ engine }) => {
    for (let i = 1; i <= 8; i++) {
      assert.equal(engine.debugCipherRoundtrip('sk-并发-' + i + '-' + process.hrtime.bigint()), true);
    }
  });

  await test('memoryKeyCipherRejectsWrongKeyLength', async () => {
    try {
      api.memoryKeyCipher(new Uint8Array(16));
      assert.fail('16 字节的密钥应被拒');
    } catch (e) {
      assert.ok(e instanceof api.SoulError, String(e));
      assert.equal(e.variant, 'Invalid');
      assert.equal(e.payload.code, 'CIPHER_KEY_LENGTH');
    }
  });

  await test('tlsSelftest', async ({ engine }) => {
    const s = engine.debugTlsSelftest();
    assert.ok(s.includes('provider=ring') && s.includes('random=ok') && s.includes('client=ok'), s);
  });

  await test('errorsMapToTypedErrors', async ({ engine }) => {
    const expectErr = (fn, variant, check) => {
      try {
        fn();
      } catch (e) {
        assert.ok(e instanceof api.SoulError, '应是 SoulError：' + e);
        assert.equal(e.variant, variant);
        check(e.payload);
        return;
      }
      assert.fail('应抛出 ' + variant);
    };
    expectErr(() => engine.debugFail('READONLY'), 'ReadOnly', (p) => assert.equal(p.code, 'SOUL_READONLY'));
    expectErr(() => engine.debugFail('GATE'), 'Gate', (p) => assert.equal(p.code, 'MO_NOT_CURRENT_LEAD'));
    expectErr(() => engine.debugFail('NETWORK_AFTER_SEND'), 'Network', (p) => assert.equal(p.phase, api.SendPhase.AfterSend));
    expectErr(() => engine.debugFail('HTTP_429'), 'Http', (p) => assert.equal(p.status, 429));
  });

  await test('panicBecomesErrorAndEngineSurvives', async ({ engine }) => {
    assert.throws(() => engine.debugPanic());
    assert.ok(engine.debugPing().startsWith('pong'));
  });

  await test('secondOpenOnSameRootIsBusy', async ({ root, key }) => {
    try {
      api.SoulEngine.open(config(root), api.memoryKeyCipher(key), new api.EngineEventQueue().events());
      assert.fail('第二次打开同一数据根应被拒');
    } catch (e) {
      assert.ok(e instanceof api.SoulError, String(e));
      assert.equal(e.variant, 'Busy');
      assert.equal(e.payload.code, 'ENGINE_OPEN');
    }
  });

  for (const r of roots) {
    try { fs.rmSync(r, { recursive: true, force: true }); } catch {}
  }
  const failed = results.filter((r) => !r.ok);
  console.log(JSON.stringify({ passed: results.length - failed.length, failed: failed.length }));
  if (failed.length) {
    for (const f of failed) console.log('--- ' + f.name + '\n' + f.error);
    process.exitCode = 1;
  }
  // 引擎的后台线程不阻止退出
  setTimeout(() => process.exit(process.exitCode || 0), 500);
})();
