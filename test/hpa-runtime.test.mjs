// HPA 运行时冒烟 —— 真实三个内置插件 + 真实网关 + 真实 HTTP 桥
// 运行方式：node test/hpa-runtime.test.mjs
//
// 和别的测试的区别：这里不构造 fixture，直接把 src/plugins 下**正在被旧 host 使用的那三个插件**
// 装进 HPA 运行时。它回答的是"接进真实进程会不会炸"，而不是"契约对不对"。
import test from 'node:test';
import assert from 'node:assert/strict';

import { createHpaRuntime, loadBuiltins, runtimeSnapshot } from '../src/kernel/hpa-bootstrap.mjs';

function fakeReq(url, method = 'GET') {
  const handlers = {};
  return {
    url,
    method,
    headers: {},
    on(evt, fn) {
      (handlers[evt] = handlers[evt] || []).push(fn);
      if (evt === 'end') setImmediate(() => fn());
      return this;
    },
  };
}

function fakeRes() {
  return {
    status: null,
    headers: {},
    body: null,
    writeHead(s, h) { this.status = s; this.headers = h; },
    setHeader(k, v) { this.headers[k] = v; },
    end(t) { this.body = t; },
    json() { try { return JSON.parse(this.body); } catch { return null; } },
  };
}

async function bootRuntime(t) {
  const { createBuiltinPluginDescriptors } = await import('../src/plugins/index.mjs');
  const { createDshHarnessPlugin } = await import('../src/plugins/dsh-harness-plugin.mjs');
  const { createPeerWatchdogPlugin } = await import('../src/plugins/peer-watchdog-plugin.mjs');

  const rt = createHpaRuntime({ logger: () => {} });
  t.after(async () => {
    for (const rec of rt.host.registry.all()) await rt.host.deactivate(rec.id);
  });

  const result = await loadBuiltins(rt, [
    createBuiltinPluginDescriptors()[0],
    createDshHarnessPlugin({}),
    createPeerWatchdogPlugin({}),
  ]);
  return { rt, result };
}

test('三个真内置插件能装进 HPA 运行时，且全部 active', async (t) => {
  const { result } = await bootRuntime(t);
  assert.deepStrictEqual(result.failed, [], JSON.stringify(result.failed));
  assert.deepStrictEqual(result.loaded.map((p) => p.id).sort(),
    ['dsh-external-harness', 'peer-watchdog', 'soul-echo-telemetry']);
  for (const p of result.loaded) assert.strictEqual(p.state, 'active', p.id + ' 不是 active');
});

test('装配结果：9 工具 / 5 路由 / 2 服务', async (t) => {
  const { rt } = await bootRuntime(t);
  const snap = runtimeSnapshot(rt);
  assert.strictEqual(snap.tools.length, 9, snap.tools.join(','));
  assert.strictEqual(snap.routes.length, 5, snap.routes.join(','));
  assert.deepStrictEqual(snap.services.sort(), ['peer-watchdog', 'telemetry']);
  assert.ok(snap.tools.includes('dualcore_status'));
  assert.ok(snap.routes.includes('/api/p/watchdog/status'));
});

test('事件总线接上了：soul-echo 订阅了 plugin:*', async (t) => {
  const { rt } = await bootRuntime(t);
  const snap = runtimeSnapshot(rt);
  assert.ok(snap.events.subscriptions >= 1, '应有订阅');
  assert.ok(snap.events.byPlugin['soul-echo-telemetry'] >= 1);
});

test('HTTP 桥：真插件的路由能返回真数据', async (t) => {
  const { rt } = await bootRuntime(t);

  const res = fakeRes();
  await rt.httpBridge.handle(fakeReq('/api/p/watchdog/status'), res);
  assert.strictEqual(res.status, 200);
  assert.strictEqual(res.json().plugin, 'peer-watchdog');

  const res2 = fakeRes();
  await rt.httpBridge.handle(fakeReq('/api/p/soul-echo-telemetry/status'), res2);
  assert.strictEqual(res2.status, 200);
  assert.strictEqual(res2.json().plugin, 'soul-echo-telemetry');
});

test('HTTP 桥：未知路由 404，非插件路径交还宿主', async (t) => {
  const { rt } = await bootRuntime(t);

  const res = fakeRes();
  await rt.httpBridge.handle(fakeReq('/api/p/nope'), res);
  assert.strictEqual(res.status, 404);

  const res2 = fakeRes();
  const out = await rt.httpBridge.handle(fakeReq('/api/health'), res2);
  assert.strictEqual(out, null);
  assert.strictEqual(res2.status, null, '不该写响应');
});

test('一次请求的路由延迟在可接受范围（100 次 < 500ms）', async (t) => {
  const { rt } = await bootRuntime(t);
  const t0 = process.hrtime.bigint();
  for (let i = 0; i < 100; i++) {
    const res = fakeRes();
    await rt.httpBridge.handle(fakeReq('/api/p/watchdog/status'), res);
  }
  const ms = Number(process.hrtime.bigint() - t0) / 1e6;
  assert.ok(ms < 500, `100 次路由分发用了 ${ms.toFixed(1)}ms`);
});

test('停用全部后：工具/路由/服务/订阅全部归零', async (t) => {
  const { rt } = await bootRuntime(t);
  for (const rec of rt.host.registry.all()) await rt.host.deactivate(rec.id);

  const snap = runtimeSnapshot(rt);
  assert.strictEqual(snap.tools.length, 0);
  assert.strictEqual(snap.routes.length, 0);
  assert.deepStrictEqual(snap.services, []);
  assert.strictEqual(snap.events.subscriptions, 0);
});
