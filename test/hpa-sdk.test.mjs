// HPA SDK —— definePlugin / defineAdapter / createMockCtx
// 运行方式：node test/hpa-sdk.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';

import { definePlugin, defineAdapter, CAPABILITIES, createMockCtx } from '../src/hpa/sdk/index.mjs';
import { hasCapabilityMethod } from '../src/hpa/sdk/test-kit.mjs';
import { validateDescriptor, HPA_VERSION, ERROR_CODES } from '../src/hpa/contract.mjs';

/* ── definePlugin ── */

test('definePlugin 补齐默认值并冻结', () => {
  const p = definePlugin({ id: 'my-plugin', activate() {} });
  assert.strictEqual(p.name, 'my-plugin');
  assert.strictEqual(p.version, '1.0.0');
  assert.strictEqual(p.ns, 'standard');
  assert.strictEqual(p.spc, HPA_VERSION);
  assert.strictEqual(p.isolation, 'inline');
  assert.strictEqual(Object.isFrozen(p), true);
});

test('definePlugin 产出的描述符能过契约校验', () => {
  const p = definePlugin({
    id: 'sdk-demo',
    capabilities: ['tool'],
    activate() {},
  });
  const r = validateDescriptor(p);
  assert.strictEqual(r.ok, true, JSON.stringify(r.errors));
});

test('写错就立刻抛：缺 activate', () => {
  assert.throws(() => definePlugin({ id: 'x' }), /activate/);
});

test('写错就立刻抛：id 非法', () => {
  assert.throws(() => definePlugin({ id: 'Bad ID', activate() {} }), /id 非法/);
});

test('写错就立刻抛：isolation 非法', () => {
  assert.throws(() => definePlugin({ id: 'x', activate() {}, isolation: 'vm' }), /isolation/);
});

test('CAPABILITIES 与契约同源', () => {
  assert.ok(CAPABILITIES.includes('tool'));
  assert.ok(CAPABILITIES.includes('ui.settings-schema'));
  assert.ok(Object.isFrozen(CAPABILITIES));
});

/* ── defineAdapter ── */

test('defineAdapter 要求 matches 与 toSpc', () => {
  assert.throws(() => defineAdapter({ id: 'a' }), /matches/);
  assert.throws(() => defineAdapter({ id: 'a', matches() {} }), /toSpc/);
});

test('defineAdapter 产出 adapter 描述符', () => {
  const a = defineAdapter({
    id: 'adapter-demo',
    matches: () => false,
    toSpc: () => ({}),
  });
  assert.deepStrictEqual(a.capabilities, ['adapter']);
  assert.strictEqual(a.category, 'adapter');
  assert.strictEqual(typeof a.adapter.matches, 'function');
  assert.strictEqual(validateDescriptor(a).ok, true);
});

/* ── createMockCtx：能力令牌 ── */

test('没声明能力 → 方法不存在（和真宿主同一语义）', () => {
  const ctx = createMockCtx();
  assert.strictEqual(ctx.registerTool, undefined);
  assert.strictEqual(ctx.registerRoute, undefined);
  assert.strictEqual(ctx.registerService, undefined);
});

test('声明了就有的用，且 hasCapabilityMethod 可断言', () => {
  const ctx = createMockCtx({ capabilities: ['tool', 'route'] });
  assert.strictEqual(hasCapabilityMethod(ctx, 'registerTool', 'tool'), true);
  assert.strictEqual(hasCapabilityMethod(ctx, 'registerService', 'service'), false);
});

/* ── createMockCtx：登记语义 ── */

test('register* 返回 Promise（与 §9.2.1 一致）', async () => {
  const ctx = createMockCtx({ capabilities: ['tool'] });
  const p = ctx.registerTool({ name: 't', handler: () => 1 });
  assert.strictEqual(typeof p.then, 'function');
  assert.deepStrictEqual(await p, { ok: true });
});

test('重复工具名 → SERVICE_DUPLICATE', async () => {
  const ctx = createMockCtx({ capabilities: ['tool'] });
  await ctx.registerTool({ name: 'dup', handler: () => 1 });
  const r = await ctx.registerTool({ name: 'dup', handler: () => 2 });
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.SERVICE_DUPLICATE);
});

test('登记结果可断言，工具可直接调用', async () => {
  const ctx = createMockCtx({ capabilities: ['tool', 'route', 'service'] });
  await ctx.registerTool({ name: 'word_count', handler: () => ({ chinese: 2, english: 1 }) });
  await ctx.registerRoute({ path: '/api/p/x/status' });
  await ctx.registerService({ name: 'svc' });

  assert.deepStrictEqual(ctx.registered.tools, ['word_count']);
  assert.deepStrictEqual(ctx.registered.routes, ['/api/p/x/status']);
  assert.deepStrictEqual(ctx.registered.services, ['svc']);
  assert.deepStrictEqual(await ctx.invokeTool('word_count', {}), { chinese: 2, english: 1 });
});

test('unregisterTool 能摘掉工具', async () => {
  const ctx = createMockCtx({ capabilities: ['tool'] });
  await ctx.registerTool({ name: 't1', handler: () => 1 });
  ctx.unregisterTool('t1');
  assert.deepStrictEqual(ctx.registered.tools, []);
  await assert.rejects(() => ctx.invokeTool('t1'), /工具不存在/);
});

/* ── createMockCtx：资源托管 ── */

test('资源清理被记录，disposeAll 后归零（对应 §9.4 的断言写法）', () => {
  const ctx = createMockCtx({ capabilities: ['timer'] });
  let cleaned = 0;
  ctx.resource.any(() => { cleaned += 1; });
  ctx.resource.setTimeout(() => {}, 5);
  ctx.resource.interval(() => {}, 1000);

  assert.strictEqual(ctx.registered.timers, 1);
  assert.strictEqual(ctx.cleanups.length, 3);
  const n = ctx.disposeAll();
  assert.strictEqual(n, 3);
  assert.strictEqual(ctx.cleanups.length, 0);
  assert.ok(cleaned >= 1);
});

test('log 被收集，便于断言插件说了什么', () => {
  const ctx = createMockCtx();
  ctx.log('hello', 42);
  assert.deepStrictEqual(ctx.logs, ['hello 42']);
});

test('未知能力名会被 hasCapabilityMethod 挡住', () => {
  const ctx = createMockCtx();
  assert.throws(() => hasCapabilityMethod(ctx, 'whatever', 'not-a-capability'), /未知能力/);
});

/* ── 典型用法：写插件测试 ── */

test('典型用法：mock ctx + 插件 activate 的能力断言', async () => {
  const plugin = definePlugin({
    id: 'word-counter',
    capabilities: ['tool'],
    async activate(ctx) {
      await ctx.registerTool({
        name: 'word_count',
        handler: (a) => ({
          chinese: (String(a.text).match(/[\u4e00-\u9fa5]/g) || []).length,
          english: (String(a.text).match(/[a-zA-Z]+/g) || []).length,
        }),
      });
      ctx.resource.any(() => {});
    },
  });

  const ctx = createMockCtx({ pluginId: plugin.id, capabilities: plugin.capabilities });
  await plugin.activate(ctx);

  assert.deepStrictEqual(ctx.registered.tools, ['word_count']);
  assert.deepStrictEqual(await ctx.invokeTool('word_count', { text: '你好 world' }), { chinese: 2, english: 1 });
  assert.strictEqual(ctx.cleanups.length, 1);
  ctx.disposeAll();
  assert.strictEqual(ctx.cleanups.length, 0);
});
