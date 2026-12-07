// HPA 事件总线 —— 通配、隔离、生命周期接线
// 运行方式：node test/hpa-events.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';

import { createEventBus, matchesPattern } from '../src/hpa/events.mjs';
import { Host } from '../src/hpa/host.mjs';
import { createLegacyBridge } from '../src/hpa/adapters/legacy.mjs';
import { ERROR_CODES } from '../src/hpa/contract.mjs';

/* ── 通配匹配 ── */

test('精确名只匹配自己', () => {
  assert.strictEqual(matchesPattern('plugin:activated', 'plugin:activated'), true);
  assert.strictEqual(matchesPattern('plugin:activated', 'plugin:failed'), false);
});

test('plugin:* 匹配整族', () => {
  assert.strictEqual(matchesPattern('plugin:*', 'plugin:activated'), true);
  assert.strictEqual(matchesPattern('plugin:*', 'cache:hit'), false);
});

test('* 匹配一切', () => {
  assert.strictEqual(matchesPattern('*', '任意事件'), true);
});

test('中缀通配 cache:hit*', () => {
  assert.strictEqual(matchesPattern('cache:hit*', 'cache:hit:l1'), true);
  assert.strictEqual(matchesPattern('cache:hit*', 'cache:miss'), false);
});

/* ── 总线基本面 ── */

test('订阅后能收到事件，退订后收不到（且退订幂等）', () => {
  const bus = createEventBus();
  const seen = [];
  const off = bus.on('demo:evt', (p) => seen.push(p.n));

  bus.emit('demo:evt', { n: 1 });
  off();
  bus.emit('demo:evt', { n: 2 });
  off(); // 幂等
  assert.deepStrictEqual(seen, [1]);
});

test('每个订阅者拿到独立副本（互不影响）', () => {
  const bus = createEventBus();
  let second = null;
  bus.on('x', (p) => { p.n = 999; });
  bus.on('x', (p) => { second = p.n; });
  bus.emit('x', { n: 1 });
  assert.strictEqual(second, 1);
});

test('payload 必须是纯数据：函数被拒（DTO_IMPURE）', () => {
  const bus = createEventBus();
  let called = 0;
  bus.on('x', () => { called += 1; });
  const r = bus.emit('x', { fn: () => 1 });
  assert.strictEqual(called, 0);
  assert.match(r.errors[0].message, /纯数据/);
});

test('单个订阅者抛错不影响其他订阅者和发送方', () => {
  const bus = createEventBus();
  const got = [];
  bus.on('x', () => { throw new Error('boom'); });
  bus.on('x', (p) => got.push(p.n));
  const r = bus.emit('x', { n: 7 });
  assert.deepStrictEqual(got, [7]);
  assert.strictEqual(r.delivered, 1);
  assert.strictEqual(r.errors.length, 1);
});

test('clearPlugin 只摘掉该插件的订阅', () => {
  const bus = createEventBus();
  let a = 0;
  let b = 0;
  bus.on('x', () => { a += 1; }, 'plugin-a');
  bus.on('x', () => { b += 1; }, 'plugin-b');
  const removed = bus.clearPlugin('plugin-a');
  bus.emit('x', {});
  assert.strictEqual(removed, 1);
  assert.strictEqual(a, 0);
  assert.strictEqual(b, 1);
});

test('stats 按插件统计订阅数', () => {
  const bus = createEventBus();
  bus.on('a', () => {}, 'p1');
  bus.on('b', () => {}, 'p1');
  bus.on('c', () => {});
  const s = bus.stats();
  assert.strictEqual(s.subscriptions, 3);
  assert.strictEqual(s.byPlugin.p1, 2);
  assert.strictEqual(s.byPlugin['(host)'], 1);
});

/* ── 能力令牌 ── */

test('没声明 event 能力 → ctx.on / ctx.emit 不存在', async () => {
  const host = new Host({ logger: () => {} });
  let hasOn = 'unset';
  host.register({ id: 'no-event', name: 'x', version: '1.0.0', activate(ctx) { hasOn = typeof ctx.on; } });
  await host.activate('no-event');
  assert.strictEqual(hasOn, 'undefined');
});

test('声明了 event → 插件之间能互发事件', async () => {
  const host = new Host({ logger: () => {} });
  const received = [];

  host.register({
    id: 'listener', name: 'l', version: '1.0.0', capabilities: ['event'],
    activate(ctx) { ctx.on('demo:ping', (p) => received.push(p.n)); },
  });
  await host.activate('listener');

  host.register({
    id: 'emitter', name: 'e', version: '1.0.0', capabilities: ['event'],
    activate(ctx) { ctx.emit('demo:ping', { n: 42 }); },
  });
  await host.activate('emitter');

  assert.deepStrictEqual(received, [42]);
});

/* ── 宿主生命周期事件 ── */

test('宿主会吐 plugin:activated / plugin:deactivated', async () => {
  const host = new Host({ logger: () => {} });
  const seen = [];
  host.bus.on('plugin:*', (p, name) => seen.push(name + ':' + p.pluginId));

  host.register({ id: 'life', name: 'l', version: '1.0.0', activate() {} });
  await host.activate('life');
  await host.deactivate('life');

  assert.ok(seen.includes('plugin:activated:life'));
  assert.ok(seen.includes('plugin:deactivated:life'));
});

test('依赖缺失会吐 plugin:skipped', async () => {
  const host = new Host({ logger: () => {} });
  const seen = [];
  host.bus.on('plugin:skipped', (p) => seen.push(p.reason));
  host.register({ id: 'dep', name: 'd', version: '1.0.0', requires: ['service:nope'], activate() {} });
  await host.activate('dep');
  assert.deepStrictEqual(seen, ['missing-required']);
});

test('激活失败会吐 plugin:failed', async () => {
  const host = new Host({ logger: () => {} });
  let code = null;
  host.bus.on('plugin:failed', (p) => { code = p.code; });
  host.register({ id: 'boom', name: 'b', version: '1.0.0', activate() { throw new Error('炸'); } });
  await host.activate('boom');
  assert.strictEqual(code, ERROR_CODES.PLUGIN_ACTIVATE_FAILED);
});

test('插件停用后订阅被摘掉（不变量 ③）', async () => {
  const host = new Host({ logger: () => {} });
  let count = 0;
  host.register({
    id: 'sub', name: 's', version: '1.0.0', capabilities: ['event'],
    activate(ctx) { ctx.on('demo:x', () => { count += 1; }); },
  });
  await host.activate('sub');
  host.emit('demo:x', {});
  assert.strictEqual(count, 1);

  await host.deactivate('sub');
  host.emit('demo:x', {});
  assert.strictEqual(count, 1, '停用后不该再收到事件');
  assert.strictEqual(host.snapshot().events.subscriptions, 0);
});

/* ── legacy 桥真接线 ── */

test('legacy 桥的 ctx.on 现在真能收到事件', async () => {
  const host = new Host({ logger: () => {} });
  const got = [];
  const fakeCtx = {
    pluginId: 'legacy-x',
    config: {},
    log: () => {},
    resource: { any() {} },
    on: (pattern, fn) => host.bus.on(pattern, fn, 'legacy-x'),
  };
  const bridge = createLegacyBridge(fakeCtx);
  bridge.on('plugin:*', (p, name) => got.push(name));
  host.emit('plugin:activated', { pluginId: 'whatever' });
  assert.deepStrictEqual(got, ['plugin:activated']);
});

test('legacy 桥在插件没声明 event 能力时给出明确日志，而不是静默', () => {
  const logs = [];
  const fakeCtx = { pluginId: 'p', config: {}, log: (m) => logs.push(m), resource: { any() {} } };
  const bridge = createLegacyBridge(fakeCtx);
  const off = bridge.on('plugin:*', () => {});
  assert.strictEqual(typeof off, 'function');
  assert.ok(logs.some((l) => l.includes('没声明')));
});
