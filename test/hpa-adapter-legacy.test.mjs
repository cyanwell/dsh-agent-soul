// HPA legacy 适配器 —— 旧 ctx 方言 → HPA（含端到端：旧插件真的能跑在新 host 上）
// 运行方式：node test/hpa-adapter-legacy.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';

import { createLegacyAdapter, createLegacyBridge, LEGACY_ADAPTER_ID } from '../src/hpa/adapters/legacy.mjs';
import { createAdapterPipeline, createDefaultAdapters } from '../src/hpa/adapters/index.mjs';
import { createCordisAdapter } from '../src/hpa/adapters/cordis.mjs';
import { validateDescriptor, ERROR_CODES } from '../src/hpa/contract.mjs';
import { Host } from '../src/hpa/host.mjs';
import { Loader } from '../src/hpa/loader.mjs';

const adapter = createLegacyAdapter();

/** 一个典型的旧方言插件 */
const legacyPlugin = (over = {}) => ({
  id: 'legacy-demo',
  name: '旧方言演示插件',
  version: '0.9.0',
  capabilities: ['tool', 'route', 'service', 'timer'],
  activate(ctx) {
    ctx.registerRoute('GET', '/api/p/legacy/ping', () => ({ pong: true }));
    ctx.registerTool({ name: 'legacy_echo', description: '旧工具', handler: (a) => ({ echo: a.x }) });
    ctx.registerService('legacy-svc', { hello: () => 'hi' });
    ctx.onDispose(() => { ctx.__disposed = true; });
    ctx.setInterval(() => {}, 1000);
  },
  ...over,
});

/* ── matches ── */

test('认领有 activate() 的旧插件', () => {
  assert.strictEqual(adapter.matches(legacyPlugin()), true);
});

test('不抢 cordis 的活（有 apply 的归 cordis）', () => {
  assert.strictEqual(adapter.matches({ apply() {} }), false);
});

test('不认领空对象', () => {
  assert.strictEqual(adapter.matches({}), false);
  assert.strictEqual(adapter.matches(null), false);
});

/* ── toSpc ── */

test('toSpc 产出能过契约校验的描述符', () => {
  const spc = adapter.toSpc(legacyPlugin());
  const r = validateDescriptor(spc);
  assert.strictEqual(r.ok, true, JSON.stringify(r.errors));
  assert.strictEqual(spc.id, 'legacy-demo');
  assert.strictEqual(spc.version, '0.9.0');
  assert.strictEqual(spc.meta.legacy, true);
  assert.ok(Array.isArray(spc.meta.legacyApi) && spc.meta.legacyApi.length >= 4);
});

test('旧插件默认 inline（内置可信代码）', () => {
  assert.strictEqual(adapter.toSpc(legacyPlugin()).isolation, 'inline');
});

test('非法 id 被归一成合法 id', () => {
  const spc = adapter.toSpc(legacyPlugin({ id: 'Legacy Demo!', name: 'x' }));
  assert.match(spc.id, /^[a-z0-9][a-z0-9_-]{0,63}$/);
  assert.strictEqual(spc.meta.sourceId, 'Legacy Demo!');
});

test('verify 会说明方言是有损转换', () => {
  const v = adapter.verify(adapter.toSpc(legacyPlugin()));
  assert.strictEqual(v.ok, true);
  assert.ok(v.warnings.some((w) => w.code === ERROR_CODES.ADAPTER_PARTIAL));
});

/* ── 桥：单个函数级语义 ── */

test('桥把 registerRoute(method, path, handler) 转成对象参数', async () => {
  const seen = [];
  const fakeCtx = {
    pluginId: 'p', config: {}, log: () => {},
    registerRoute: async (def) => { seen.push(def); return { ok: true }; },
    unregisterRoute: () => {},
    resource: { any() {} },
  };
  const bridge = createLegacyBridge(fakeCtx);
  bridge.registerRoute('POST', '/api/p/x/act', () => 1);
  await Promise.resolve();
  assert.deepStrictEqual(seen, [{ path: '/api/p/x/act', handler: seen[0].handler }]);
  assert.strictEqual(typeof seen[0].handler, 'function');
  assert.strictEqual(seen[0].method, undefined);
});

test('桥的两参写法也兼容', async () => {
  const seen = [];
  const fakeCtx = {
    pluginId: 'p', config: {}, log: () => {},
    registerRoute: async (def) => { seen.push(def); return { ok: true }; },
    unregisterRoute: () => {},
    resource: { any() {} },
  };
  createLegacyBridge(fakeCtx).registerRoute('/api/p/x/only-path', () => 1);
  await Promise.resolve();
  assert.strictEqual(seen[0].path, '/api/p/x/only-path');
});

test('桥的 registerTool 同步返回 dispose 函数，调用后真的摘掉工具', async () => {
  const removed = [];
  const fakeCtx = {
    pluginId: 'p', config: {}, log: () => {},
    registerTool: async () => ({ ok: true }),
    unregisterTool: (n) => removed.push(n),
    resource: { any() {} },
  };
  const bridge = createLegacyBridge(fakeCtx);
  const dispose = bridge.registerTool({ name: 't1', handler: () => 1 });
  assert.strictEqual(typeof dispose, 'function');
  dispose();
  dispose(); // 幂等
  assert.deepStrictEqual(removed, ['t1']);
});

test('桥的 on(evt)：插件没声明 event 能力时给日志，而不是静默', () => {
  const logs = [];
  const fakeCtx = { pluginId: 'p', config: {}, log: (m) => logs.push(m), resource: { any() {} } };
  const off = createLegacyBridge(fakeCtx).on('plugin:*', () => {});
  assert.strictEqual(typeof off, 'function');
  assert.ok(logs.some((l) => l.includes('没声明')), '应当说明是因为没声明 event 能力');
});

test('桥的 on(evt)：声明了就真接到事件总线上', async () => {
  const { createEventBus } = await import('../src/hpa/events.mjs');
  const bus = createEventBus();
  const got = [];
  const fakeCtx = {
    pluginId: 'p',
    config: {},
    log: () => {},
    resource: { any() {} },
    on: (pattern, fn) => bus.on(pattern, fn, 'p'),
  };
  createLegacyBridge(fakeCtx).on('plugin:*', (payload, name) => got.push(name));
  bus.emit('plugin:activated', { pluginId: 'x' });
  assert.deepStrictEqual(got, ['plugin:activated']);
});

/* ── 端到端：旧插件跑在新 host 上 ── */

test('端到端：旧方言插件经 loader 装载后能调工具、走路由、取服务', async (t) => {
  const host = new Host({ logger: () => {} });
  t.after(() => host.deactivate('legacy-demo'));
  const loader = new Loader({ host });

  const r = await loader.load(legacyPlugin());
  assert.strictEqual(r.ok, true, JSON.stringify(r));
  assert.strictEqual(r.adapterId, LEGACY_ADAPTER_ID);
  assert.strictEqual(r.state, 'active');

  // 工具
  const out = await host.invokeTool('legacy_echo', { x: 'hi' });
  assert.strictEqual(out.ok, true);
  assert.deepStrictEqual(out.value, { echo: 'hi' });

  // 路由
  const route = host.findRoute('/api/p/legacy/ping');
  assert.ok(route && typeof route.handler === 'function');
  assert.deepStrictEqual(await route.handler({}), { pong: true });

  // 服务（impl 没丢）
  const svc = host.ctx.getService('legacy-svc');
  assert.ok(svc);
  assert.strictEqual(svc.pluginId, 'legacy-demo');
  assert.strictEqual(svc.impl.hello(), 'hi');
});

test('端到端：停用后工具/路由/服务全部释放', async () => {
  const host = new Host({ logger: () => {} });
  const loader = new Loader({ host });
  await loader.load(legacyPlugin());

  assert.ok(host.snapshot().tools.includes('legacy_echo'));
  await host.deactivate('legacy-demo');

  assert.ok(!host.snapshot().tools.includes('legacy_echo'));
  assert.strictEqual(host.findRoute('/api/p/legacy/ping'), null);
  assert.strictEqual(host.ctx.getService('legacy-svc'), null);
  assert.strictEqual(host.registry.get('legacy-demo').state, 'registered');
});

/* ── 终局验收：三个真内置插件经 legacy 适配器上 HPA ── */

test('三个真内置插件都能经 legacy 适配器装进 HPA host，且停用后干净', async () => {
  const { createBuiltinPluginDescriptors } = await import('../src/plugins/index.mjs');
  const { createDshHarnessPlugin } = await import('../src/plugins/dsh-harness-plugin.mjs');
  const { createPeerWatchdogPlugin } = await import('../src/plugins/peer-watchdog-plugin.mjs');

  const host = new Host({ logger: () => {} });
  const loader = new Loader({ host });

  const sources = [
    createBuiltinPluginDescriptors()[0],
    createDshHarnessPlugin({}),
    createPeerWatchdogPlugin({}),
  ];

  for (const src of sources) {
    const r = await loader.load(src, { env: { listServices: () => host.registry.allServices() } });
    assert.strictEqual(r.ok, true, `${src.id}: ${r.code} ${r.message || ''}`);
    assert.strictEqual(r.adapterId, LEGACY_ADAPTER_ID);
    assert.strictEqual(r.state, 'active', src.id + ' 应当是 active');
  }

  // 实际装配出的东西
  const snap = host.snapshot();
  assert.ok(snap.tools.length >= 8, '工具数不对：' + snap.tools.join(','));
  assert.ok(snap.tools.includes('soul_telemetry_status'));
  assert.ok(snap.tools.includes('dsh_status'));
  assert.ok(snap.tools.includes('dualcore_status'));
  assert.ok(snap.routes.includes('/api/p/watchdog/status'));
  assert.ok(host.registry.allServices().includes('telemetry'));

  // 工具真能调
  const ping = await host.invokeTool('soul_telemetry_ping', {});
  assert.strictEqual(ping.ok, true);

  // 全部停用后不留垃圾
  for (const rec of host.registry.all()) {
    const off = await host.deactivate(rec.id);
    assert.strictEqual(off.ok, true);
  }
  assert.strictEqual(host.snapshot().tools.length, 0);
  assert.strictEqual(host.snapshot().routes.length, 0);
  assert.deepStrictEqual(host.registry.allServices(), []);
});

test('默认管道：cordis 优先，legacy 兜底', () => {
  const pipe = createAdapterPipeline(createDefaultAdapters());
  assert.deepStrictEqual(pipe.list(), ['adapter-cordis', 'adapter-entrypoint', 'adapter-legacy', 'adapter-npm']);

  const cordisSrc = { file: 'a.mjs', module: { apply() {} } };
  assert.strictEqual(pipe.resolve(cordisSrc).id, 'adapter-cordis');
  assert.strictEqual(pipe.resolve(legacyPlugin()).id, 'adapter-legacy');
});

test('适配器自身也是一张合法描述符', () => {
  const r = validateDescriptor(createLegacyAdapter());
  assert.strictEqual(r.ok, true, JSON.stringify(r.errors));
  assert.deepStrictEqual(createLegacyAdapter().capabilities, ['adapter']);
  assert.ok(createCordisAdapter().id !== createLegacyAdapter().id);
});
