'use strict';
// 鸿蒙绑定的主机验证：uniffi-bindgen-arkts 生成的 ArkTS 包（tsc 转成 JS）→ N-API 适配层（主机版 .node）→ soul_ffi.dll。
// 用例逐条照安卓的 FfiRoundTripTest（P0）。Node 实现了同一套 N-API，所以这里验证的是绑定层本身。
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

// xtask ohos-host-test 把 ArkTS 包转成的 JS 目录放在 SOUL_OHOS_HOST_JS
const jsDir = process.env.SOUL_OHOS_HOST_JS;
if (!jsDir) { console.error('先跑 cargo xtask ohos-host-test（它会设置 SOUL_OHOS_HOST_JS）'); process.exit(2); }
const api = require(path.join(jsDir, 'soul-ffi-napi.js'));
api.uniffiLoad();

// SecretCipher：AES-256-GCM，按 alias 一把内存密钥（测试用；鸿蒙上换成 HUKS）
class MemCipher {
  constructor() { this.keys = new Map(); }
  key(alias) {
    if (!this.keys.has(alias)) this.keys.set(alias, crypto.randomBytes(32));
    return this.keys.get(alias);
  }
  encrypt(alias, plaintext) {
    const iv = crypto.randomBytes(12);
    const c = crypto.createCipheriv('aes-256-gcm', this.key(alias), iv);
    const body = Buffer.concat([c.update(Buffer.from(plaintext)), c.final()]);
    return new Uint8Array(Buffer.concat([iv, c.getAuthTag(), body]));
  }
  decrypt(alias, ciphertext) {
    const b = Buffer.from(ciphertext);
    const d = crypto.createDecipheriv('aes-256-gcm', this.key(alias), b.subarray(0, 12));
    d.setAuthTag(b.subarray(12, 28));
    return new Uint8Array(Buffer.concat([d.update(b.subarray(28)), d.final()]));
  }
}

class Events {
  constructor() { this.started = 0; this.finished = 0; }
  onTurnStarted() { this.started += 1; }
  onTurnFinished() { this.finished += 1; }
  onDoctorReport() {}
  onHeartbeat() {}
  onInboxChanged() {}
  onReadOnly() {}
  onAttention() {}
}

// TurnObserver：记下文字批次、顺序和「结束之后还有没有回调」
class Observer {
  constructor() {
    this.text = ''; this.chunks = 0; this.lastSeq = -1n; this.outOfOrder = false;
    this.finished = null; this.afterFinish = 0;
    this.done = new Promise((resolve) => { this.resolve = resolve; });
  }
  guard() { if (this.finished) this.afterFinish += 1; }
  onState() { this.guard(); }
  onText(turnId, chunk) {
    this.guard();
    if (chunk.seq <= this.lastSeq) this.outOfOrder = true;
    this.lastSeq = chunk.seq; this.text += chunk.text; this.chunks += 1;
  }
  onReasoning() { this.guard(); }
  onTool() { this.guard(); }
  onAskUser() { this.guard(); }
  onApproval() { this.guard(); }
  onUsage() { this.guard(); }
  onFinished(turnId, summary) {
    this.guard();
    if (!this.finished) { this.finished = summary; this.resolve(summary); }
  }
}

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
  const engine = api.SoulEngine.open(config(root), new MemCipher(), new Events());
  return { root, engine };
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const withTimeout = (p, ms, what) => Promise.race([p, sleep(ms).then(() => { throw new Error('超时：' + what); })]);

const results = [];
async function test(name, fn) {
  const { root, engine } = open();
  try {
    await fn(engine, root);
    results.push({ name, ok: true });
    console.log('ok   ' + name);
  } catch (e) {
    results.push({ name, ok: false, error: String((e && e.stack) || e) });
    console.log('FAIL ' + name + '\n     ' + String((e && e.message) || e));
  } finally {
    try { engine.destroy(); } catch {}
  }
}

(async () => {
  await test('syncCallInfoAndInstallMarker', async (engine, root) => {
    assert.ok(engine.debugPing().startsWith('pong'));
    const info = engine.info();
    assert.equal(info.ffiApiVersion, 15);
    assert.equal(info.uniffiVersion, '0.33.0');
    assert.ok(info.components.some((c) => c.slot === 'atomic-write' && c.implementation.endsWith('atomic_write')));
    assert.ok(info.components.some((c) => c.slot === 'tls' && c.implementation.endsWith('tls_selftest')));
    assert.ok(fs.existsSync(path.join(root, 'data', 'install.json')), 'install.json 应已写入');
  });

  await test('suspendCallRunsOnEngineRuntime', async (engine) => {
    const s = await withTimeout(engine.debugPingAsync(50n), 10000, 'debugPingAsync');
    assert.ok(s.includes('soul-rt'), s);
  });

  await test('demoTurnStreamsInOrderAndFinishesExactlyOnce', async (engine) => {
    const ob = new Observer();
    const handle = engine.debugDemoTurn(ob);
    const summary = await withTimeout(ob.done, 15000, 'demo turn');
    await sleep(300);
    assert.equal(summary.outcome, api.TurnOutcome.Completed);
    assert.ok(ob.text.startsWith('你好，灵魂。'), ob.text.slice(0, 40));
    assert.ok(ob.text.endsWith('再归约进 Compose 的状态。'), ob.text.slice(-40));
    assert.ok(ob.chunks >= 2, '应分多批推送，实际 ' + ob.chunks);
    assert.equal(ob.outOfOrder, false, '文本批次 seq 不连续');
    assert.equal(ob.afterFinish, 0, 'on_finished 之后不应再有回调');
    assert.ok(handle.isFinished());
    handle.destroy();
  });

  await test('cancelIsIdempotent', async (engine) => {
    const ob = new Observer();
    const handle = engine.debugDemoTurn(ob);
    await sleep(120);
    handle.cancel();
    handle.cancel();
    const summary = await withTimeout(ob.done, 15000, 'cancelled turn');
    await sleep(300);
    handle.cancel();
    assert.equal(summary.outcome, api.TurnOutcome.Cancelled);
    assert.equal(ob.afterFinish, 0);
    handle.destroy();
  });

  await test('cipherRoundtripRepeated', async (engine) => {
    // 鸿蒙 / Node 的 JS 线程是单线程：密码器回调由引擎经线程安全函数回到 JS 线程执行
    for (let i = 1; i <= 8; i++) assert.equal(engine.debugCipherRoundtrip('sk-并发-' + i + '-' + process.hrtime.bigint()), true);
  });

  await test('tlsSelftest', async (engine) => {
    const s = engine.debugTlsSelftest();
    assert.ok(s.includes('provider=ring') && s.includes('random=ok') && s.includes('client=ok'), s);
  });

  await test('errorsMapToTypedErrors', async (engine) => {
    const expectErr = (fn, variant, check) => {
      try { fn(); } catch (e) {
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

  await test('panicBecomesErrorAndEngineSurvives', async (engine) => {
    assert.throws(() => engine.debugPanic());
    assert.ok(engine.debugPing().startsWith('pong'));
  });

  await test('secondOpenOnSameRootIsBusy', async (engine, root) => {
    try {
      api.SoulEngine.open(config(root), new MemCipher(), new Events());
      assert.fail('第二次打开同一数据根应被拒');
    } catch (e) {
      assert.ok(e instanceof api.SoulError, String(e));
      assert.equal(e.variant, 'Busy');
      assert.equal(e.payload.code, 'ENGINE_OPEN');
    }
  });

  for (const r of roots) { try { fs.rmSync(r, { recursive: true, force: true }); } catch {} }
  const failed = results.filter((r) => !r.ok);
  console.log(JSON.stringify({ passed: results.length - failed.length, failed: failed.length }));
  if (failed.length) { for (const f of failed) console.log('--- ' + f.name + '\n' + f.error); process.exitCode = 1; }
  // 引擎的后台线程不阻止退出
  setTimeout(() => process.exit(process.exitCode || 0), 500);
})();
