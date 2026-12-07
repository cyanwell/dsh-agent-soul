// HPA Host —— 生命周期 / 能力令牌 / 配额 / 声明校验 / 熔断 / 资源托管
// 运行方式：node test/hpa-host.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';

import { Host, BREAKER } from '../src/hpa/host.mjs';
import { Registry, STATE } from '../src/hpa/registry.mjs';
import { ERROR_CODES } from '../src/hpa/contract.mjs';

const base = (over = {}) => ({
  id: 'test-plugin',
  name: '测试插件',
  version: '1.0.0',
  description: '仅用于测试',
  category: 'test',
  activate() {},
  ...over,
});

const newHost = (opts = {}) => new Host({ logger: () => {}, ...opts });

/* ── 注册 ── */

test('register 拒绝非法 id', () => {
  const h = newHost();
  const r = h.register(base({ id: 'Bad ID' }));
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.PLUGIN_ID_INVALID);
});

test('register 成功后可查到记录，状态 registered', () => {
  const h = newHost();
  const r = h.register(base());
  assert.strictEqual(r.ok, true);
  assert.strictEqual(h.registry.get('test-plugin').state, STATE.REGISTERED);
});

test('同 id 重复注册报 PLUGIN_ID_DUPLICATE', () => {
  const h = newHost();
  h.register(base());
  const r = h.register(base());
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.PLUGIN_ID_DUPLICATE);
});

/* ── 激活 ── */

test('activate 成功 → active，ctx 带宿主信息', async () => {
  const h = newHost();
  let seen = null;
  h.register(base({ activate(ctx) { seen = ctx; } }));
  const r = await h.activate('test-plugin');
  assert.strictEqual(r.ok, true);
  assert.strictEqual(r.state, STATE.ACTIVE);
  assert.strictEqual(seen.pluginId, 'test-plugin');
  assert.strictEqual(seen.host.id, 'agentsoul-desktop');
  assert.ok(Array.isArray(seen.host.capabilities));
});

test('能力令牌 = 方法不存在：没声明 tool 就调不到 registerTool', async () => {
  const h = newHost();
  let hasTool = 'unset';
  let hasRoute = 'unset';
  h.register(base({
    capabilities: ['route'],
    activate(ctx) {
      hasTool = typeof ctx.registerTool;
      hasRoute = typeof ctx.registerRoute;
      ctx.registerRoute({ path: '/api/p/test/ping', handler: () => ({ ok: true }) });
    },
  }));
  const r = await h.activate('test-plugin');
  assert.strictEqual(r.ok, true);
  assert.strictEqual(hasTool, 'undefined');
  assert.strictEqual(hasRoute, 'function');
});

test('声明了 tool 却没注册 → degraded + CAPABILITY_UNUSED', async () => {
  const h = newHost();
  h.register(base({ capabilities: ['tool'], activate() {} }));
  const r = await h.activate('test-plugin');
  assert.strictEqual(r.state, STATE.DEGRADED);
  assert.ok(r.warnings.some((w) => w.code === ERROR_CODES.CAPABILITY_UNUSED));
});

test('注册了工具却没声明 tool → 拿不到方法，注册不了（令牌先拦住）', async () => {
  const h = newHost();
  h.register(base({ capabilities: [], activate(ctx) { ctx.registerTool({ name: 'x', handler: () => 1 }); } }));
  const r = await h.activate('test-plugin');
  assert.strictEqual(r.ok, false); // activate 里抛 TypeError → 激活失败
  assert.strictEqual(r.code, ERROR_CODES.PLUGIN_ACTIVATE_FAILED);
});

test('activate 抛错 → failed + PLUGIN_ACTIVATE_FAILED', async () => {
  const h = newHost();
  h.register(base({ activate() { throw new Error('boom'); } }));
  const r = await h.activate('test-plugin');
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.PLUGIN_ACTIVATE_FAILED);
  assert.strictEqual(h.registry.get('test-plugin').state, STATE.FAILED);
});

test('activate 超时 → PLUGIN_ACTIVATE_TIMEOUT', async () => {
  const h = newHost({ activateTimeoutMs: 10 });
  h.register(base({ activate() { return new Promise(() => {}); } }));
  const r = await h.activate('test-plugin');
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.PLUGIN_ACTIVATE_TIMEOUT);
  assert.strictEqual(h.registry.get('test-plugin').state, STATE.FAILED);
});

test('required 依赖缺失 → skipped + PLUGIN_DEP_MISSING', async () => {
  const h = newHost();
  h.register(base({ requires: ['service:nope'], activate() { throw new Error('不该被调用'); } }));
  const r = await h.activate('test-plugin');
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.PLUGIN_DEP_MISSING);
  assert.strictEqual(h.registry.get('test-plugin').state, STATE.SKIPPED);
});

test('optional 依赖缺失 → 仍加载但 degraded', async () => {
  const h = newHost();
  h.register(base({ optional: ['service:tts'] }));
  const r = await h.activate('test-plugin');
  assert.strictEqual(r.ok, true);
  assert.strictEqual(r.state, STATE.DEGRADED);
  assert.ok(r.warnings.some((w) => w.code === 'CAPABILITY_OPTIONAL_MISSING'));
});

test('worker 隔离在 Stage D 前按 inline 执行并显式警告', async () => {
  const h = newHost();
  h.register(base({ isolation: 'worker' }));
  const r = await h.activate('test-plugin');
  assert.ok(r.warnings.some((w) => w.code === 'ISOLATION_FALLBACK'));
});

/* ── 契约一致性：register* 一律返回 Promise（HPA §9.2 v1.2 增补） ── */

test('inline 档位的 register* 也返回 Promise（与沙箱档位同一语义）', async () => {
  const h = newHost();
  let sawThenable = false;
  let ack = null;
  h.register(base({
    capabilities: ['tool'],
    async activate(ctx) {
      const r = ctx.registerTool({ name: 'p1', handler: () => 1 });
      sawThenable = typeof r.then === 'function';
      ack = await r;
    },
  }));
  const r = await h.activate('test-plugin');
  assert.strictEqual(sawThenable, true, 'inline 档位的 registerTool 必须返回 Promise');
  assert.deepStrictEqual(ack, { ok: true });
  assert.strictEqual(r.state, STATE.ACTIVE);
});

test('插件不 await 登记时，宿主也会等登记落定再做声明校验（不撞竞态）', async () => {
  const h = newHost();
  h.register(base({
    capabilities: ['tool'],
    async activate(ctx) {
      // 故意不 await：宿主必须靠 drain 兜住
      ctx.registerTool({ name: 'fire_and_forget', handler: () => 1 });
      await new Promise((r) => setTimeout(r, 5));
    },
  }));
  const r = await h.activate('test-plugin');
  assert.strictEqual(r.state, STATE.ACTIVE, '声明了 tool 且实际注册了，不该被判失真');
  assert.ok(h.snapshot().tools.includes('fire_and_forget'));
});

/* ── 配额 ── */

test('工具数超配额 → QUOTA_EXCEEDED，不静默截断', async () => {
  const h = newHost({ quota: { maxTools: 2 } });
  const results = [];
  h.register(base({
    capabilities: ['tool'],
    async activate(ctx) {
      for (let i = 0; i < 3; i++) {
        results.push(await ctx.registerTool({ name: 'tool_' + i, handler: () => i }));
      }
    },
  }));
  await h.activate('test-plugin');
  assert.strictEqual(results[0].ok, true);
  assert.strictEqual(results[1].ok, true);
  assert.strictEqual(results[2].ok, false);
  assert.strictEqual(results[2].code, ERROR_CODES.QUOTA_EXCEEDED);
});

/* ── 调用与熔断 ── */

test('invokeTool 正常返回', async () => {
  const h = newHost();
  h.register(base({
    capabilities: ['tool'],
    activate(ctx) { ctx.registerTool({ name: 'echo', handler: (a) => ({ echo: a.text }) }); },
  }));
  await h.activate('test-plugin');
  const r = await h.invokeTool('echo', { text: '你好' });
  assert.strictEqual(r.ok, true);
  assert.deepEqual(r.value, { echo: '你好' });
});

test('调用不存在的工具 → TOOL_NOT_FOUND', async () => {
  const h = newHost();
  const r = await h.invokeTool('nope');
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.TOOL_NOT_FOUND);
});

test('连续失败 ' + BREAKER.threshold + ' 次后熔断 → CIRCUIT_OPEN', async () => {
  const h = newHost();
  h.register(base({
    capabilities: ['tool'],
    activate(ctx) { ctx.registerTool({ name: 'bad', handler: () => { throw new Error('nope'); } }); },
  }));
  await h.activate('test-plugin');

  for (let i = 0; i < BREAKER.threshold; i++) {
    const r = await h.invokeTool('bad');
    assert.strictEqual(r.code, ERROR_CODES.TOOL_EXEC_FAILED);
  }
  const after = await h.invokeTool('bad');
  assert.strictEqual(after.ok, false);
  assert.strictEqual(after.code, ERROR_CODES.CIRCUIT_OPEN);
});

test('成功后失败计数清零', async () => {
  const h = newHost();
  let fail = true;
  h.register(base({
    capabilities: ['tool'],
    activate(ctx) {
      ctx.registerTool({ name: 'flaky', handler: () => { if (fail) throw new Error('x'); return 'ok'; } });
    },
  }));
  await h.activate('test-plugin');
  await h.invokeTool('flaky');
  await h.invokeTool('flaky');
  fail = false;
  const ok = await h.invokeTool('flaky');
  assert.strictEqual(ok.ok, true);
  assert.strictEqual(h.snapshot().breakers['test-plugin'].failures, 0);
});

/* ── 资源托管 ── */

test('deactivate 释放资源：工具消失、状态回 registered', async () => {
  const h = newHost();
  let cleaned = 0;
  h.register(base({
    capabilities: ['tool'],
    activate(ctx) {
      ctx.registerTool({ name: 'temp', handler: () => 1 });
      ctx.resource.any(() => { cleaned += 1; });
    },
  }));
  await h.activate('test-plugin');
  assert.ok(h.snapshot().tools.includes('temp'));

  const off = await h.deactivate('test-plugin');
  assert.strictEqual(off.ok, true);
  assert.strictEqual(cleaned, 1);
  assert.ok(!h.snapshot().tools.includes('temp'));
  assert.strictEqual(h.registry.get('test-plugin').state, STATE.REGISTERED);
  assert.strictEqual(h.registry.get('test-plugin').registered.tools.length, 0);
});

test('resource.interval 低于最小间隔直接抛错', async () => {
  const h = newHost({ quota: { maxIntervalMs: 100 } });
  let err = null;
  h.register(base({
    capabilities: ['timer'],
    activate(ctx) {
      try { ctx.resource.interval(() => {}, 10); } catch (e) { err = e; }
    },
  }));
  await h.activate('test-plugin');
  assert.ok(err && /最小间隔/.test(err.message));
});

test('注册的服务名在 deactivate 后可被别的插件占用', async () => {
  const registry = new Registry();
  const h = newHost({ registry });
  h.register(base({ id: 'a-svc', capabilities: ['service'], activate(ctx) { ctx.registerService({ name: 'tts' }); } }));
  await h.activate('a-svc');
  assert.strictEqual(registry.serviceProvider('tts'), 'a-svc');
  await h.deactivate('a-svc');
  assert.strictEqual(registry.serviceProvider('tts'), null);
});
