// HPA Gateway —— 统一入口 / 限流 / 鉴权 / 错误 humanize / MCP 面 / 性能
// 运行方式：node test/hpa-gateway.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';

import { Host } from '../src/hpa/host.mjs';
import { Gateway, humanizeError, HUMAN } from '../src/hpa/gateway.mjs';
import { ERROR_CODES, DEFAULT_QUOTA, PLUGIN_ERROR_CODES, REGISTRY_ERROR_CODES, SANDBOX_ERROR_CODES, GATEWAY_ERROR_CODES } from '../src/hpa/contract.mjs';

/** 造一个声明了 tool + route 的插件 */
async function setup(opts = {}) {
  const host = new Host({ logger: () => {}, ...(opts.host || {}) });
  host.register({
    id: 'gw-plugin',
    name: '网关测试插件',
    version: '1.0.0',
    capabilities: ['tool', 'route'],
    activate(ctx) {
      ctx.registerTool({
        name: 'gw_echo',
        description: '回声工具',
        inputSchema: { type: 'object', properties: { text: { type: 'string' } } },
        handler: (a) => ({ echo: a.text }),
      });
      ctx.registerTool({ name: 'gw_fail', handler: () => { throw new Error('故意失败'); } });
      ctx.registerRoute({ path: '/api/p/gw/status', handler: () => ({ ok: true, at: 1 }) });
      ctx.registerRoute({ path: '/api/p/gw/registered-only' });
    },
  });
  await host.activate('gw-plugin');
  const gateway = new Gateway({ host, ...(opts.gateway || {}) });
  return { host, gateway };
}

/* ── humanize ── */

test('契约里每一个错误码（所有层合并）都有人话，不漏', () => {
  for (const code of Object.values(ERROR_CODES)) {
    assert.ok(HUMAN[code], '缺少人话：' + code);
    const h = humanizeError({ code, message: 'x' });
    assert.strictEqual(h.code, code);
    assert.ok(h.title && h.hint, code + ' 的 title/hint 不能为空');
    assert.strictEqual(typeof h.retryable, 'boolean');
  }
});

test('错误码四层合并成一处真相，且层与层之间不重叠', () => {
  const layers = {
    plugin: PLUGIN_ERROR_CODES,
    registry: REGISTRY_ERROR_CODES,
    sandbox: SANDBOX_ERROR_CODES,
    gateway: GATEWAY_ERROR_CODES,
  };
  const seen = new Map();
  for (const [layer, table] of Object.entries(layers)) {
    for (const code of Object.values(table)) {
      assert.ok(!seen.has(code), `${code} 同时出现在 ${seen.get(code)} 与 ${layer}`);
      seen.set(code, layer);
      assert.strictEqual(ERROR_CODES[code], code, `${code} 没进合并视图`);
    }
  }
  assert.strictEqual(Object.keys(ERROR_CODES).length, seen.size);
});

test('网关不自己造码：用到的每个码都能在契约里查到', async () => {
  const { gateway } = await setup({ gateway: { rateLimit: { maxCalls: 1, windowMs: 60000 } } });
  await gateway.callTool('gw_echo', { text: 'x' });
  const limited = await gateway.callTool('gw_echo', { text: 'y' });
  assert.strictEqual(limited.code, GATEWAY_ERROR_CODES.RATE_LIMITED);
  assert.strictEqual(ERROR_CODES[limited.code], limited.code);

  gateway.resetRateLimit(); // 不然下面这条也会被限流挡住
  const noRoute = await gateway.dispatchRoute('/definitely/missing');
  assert.strictEqual(noRoute.code, GATEWAY_ERROR_CODES.ROUTE_NOT_FOUND);
  assert.strictEqual(ERROR_CODES[noRoute.code], noRoute.code);
});

test('未知错误码走兜底，不抛', () => {
  const h = humanizeError({ code: 'SOMETHING_NEW', message: 'x' });
  assert.strictEqual(h.title, '插件系统错误');
  assert.strictEqual(h.retryable, false);
});

test('humanize 对 null / 字符串 / undefined 都不抛', () => {
  assert.doesNotThrow(() => humanizeError(null));
  assert.doesNotThrow(() => humanizeError('boom'));
  assert.doesNotThrow(() => humanizeError(undefined));
});

test('可重试与不可重试分得清', () => {
  assert.strictEqual(humanizeError({ code: ERROR_CODES.CIRCUIT_OPEN }).retryable, true);
  assert.strictEqual(humanizeError({ code: ERROR_CODES.PLUGIN_ID_INVALID }).retryable, false);
});

/* ── 工具面 ── */

test('listTools 列出宿主全部工具', async () => {
  const { gateway } = await setup();
  const names = gateway.listTools().map((t) => t.name).sort();
  assert.deepStrictEqual(names, ['gw_echo', 'gw_fail']);
});

test('listTools 可按插件过滤', async () => {
  const { gateway } = await setup();
  assert.strictEqual(gateway.listTools({ pluginId: 'gw-plugin' }).length, 2);
  assert.strictEqual(gateway.listTools({ pluginId: 'nobody' }).length, 0);
});

test('callTool 正常返回', async () => {
  const { gateway } = await setup();
  const r = await gateway.callTool('gw_echo', { text: 'hi' });
  assert.strictEqual(r.ok, true);
  assert.deepStrictEqual(r.value, { echo: 'hi' });
});

test('callTool 失败时附带人话', async () => {
  const { gateway } = await setup();
  const r = await gateway.callTool('gw_fail');
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, ERROR_CODES.TOOL_EXEC_FAILED);
  assert.strictEqual(r.human.title, '工具执行失败');
  assert.strictEqual(r.human.retryable, true);
});

test('callTool 不存在的工具 → TOOL_NOT_FOUND + 人话', async () => {
  const { gateway } = await setup();
  const r = await gateway.callTool('nope');
  assert.strictEqual(r.code, ERROR_CODES.TOOL_NOT_FOUND);
  assert.ok(r.human.title.length > 0);
});

/* ── 限流 ── */

test('超过限流阈值 → RATE_LIMITED，并给出重试等待', async () => {
  const { gateway } = await setup({ gateway: { rateLimit: { maxCalls: 2, windowMs: 1000 } } });
  assert.strictEqual((await gateway.callTool('gw_echo', { text: '1' })).ok, true);
  assert.strictEqual((await gateway.callTool('gw_echo', { text: '2' })).ok, true);
  const third = await gateway.callTool('gw_echo', { text: '3' });
  assert.strictEqual(third.ok, false);
  assert.strictEqual(third.code, 'RATE_LIMITED');
  assert.ok(third.retryAfterMs > 0);
  assert.strictEqual(third.human.retryable, true);
});

test('限流窗口滑过后自动恢复', async () => {
  let t = 0;
  const host = new Host({ logger: () => {}, now: () => t });
  host.register({
    id: 'w', name: 'w', version: '1.0.0', capabilities: ['tool'],
    activate(ctx) { ctx.registerTool({ name: 'w_t', handler: () => 1 }); },
  });
  await host.activate('w');
  const gateway = new Gateway({ host, now: () => t, rateLimit: { maxCalls: 1, windowMs: 100 } });

  assert.strictEqual((await gateway.callTool('w_t')).ok, true);
  assert.strictEqual((await gateway.callTool('w_t')).code, 'RATE_LIMITED');
  t = 200;
  assert.strictEqual((await gateway.callTool('w_t')).ok, true);
});

test('resetRateLimit 立刻放行', async () => {
  const { gateway } = await setup({ gateway: { rateLimit: { maxCalls: 1, windowMs: 60000 } } });
  await gateway.callTool('gw_echo', { text: '1' });
  assert.strictEqual((await gateway.callTool('gw_echo', { text: '2' })).code, 'RATE_LIMITED');
  gateway.resetRateLimit();
  assert.strictEqual((await gateway.callTool('gw_echo', { text: '3' })).ok, true);
});

/* ── 鉴权 ── */

test('authorize 拒绝 → AUTH_DENIED', async () => {
  const { gateway } = await setup({
    gateway: { authorize: ({ target }) => (target === 'gw_echo' ? { ok: true } : { ok: false, code: 'AUTH_DENIED', message: '不许调' }) },
  });
  assert.strictEqual((await gateway.callTool('gw_echo')).ok, true);
  const r = await gateway.callTool('gw_fail');
  assert.strictEqual(r.code, 'AUTH_DENIED');
});

test('authorize 自己抛错 → AUTH_FAILED（不当成放行）', async () => {
  const { gateway } = await setup({ gateway: { authorize: () => { throw new Error('炸了'); } } });
  const r = await gateway.callTool('gw_echo');
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.code, 'AUTH_FAILED');
});

/* ── 路由面 ── */

test('listRoutes 报出登记过的路由', async () => {
  const { gateway } = await setup();
  const keys = gateway.listRoutes().map((r) => r.key).sort();
  assert.deepStrictEqual(keys, ['/api/p/gw/registered-only', '/api/p/gw/status']);
});

test('dispatchRoute 正常派发', async () => {
  const { gateway } = await setup();
  const r = await gateway.dispatchRoute('/api/p/gw/status');
  assert.strictEqual(r.ok, true);
  assert.deepStrictEqual(r.value, { ok: true, at: 1 });
});

test('登记了但没 handler 的路由 → ROUTE_NO_HANDLER', async () => {
  const { gateway } = await setup();
  const r = await gateway.dispatchRoute('/api/p/gw/registered-only');
  assert.strictEqual(r.code, 'ROUTE_NO_HANDLER');
});

test('不存在的路由 → ROUTE_NOT_FOUND', async () => {
  const { gateway } = await setup();
  assert.strictEqual((await gateway.dispatchRoute('/nope')).code, 'ROUTE_NOT_FOUND');
});

test('提供方停用后路由随之注销 → ROUTE_NOT_FOUND', async () => {
  const { host, gateway } = await setup();
  await host.deactivate('gw-plugin');
  const r = await gateway.dispatchRoute('/api/p/gw/status');
  assert.strictEqual(r.code, 'ROUTE_NOT_FOUND');
});

test('插件还在但状态失败 → SERVICE_UNAVAILABLE（路由仍登记着）', async () => {
  const { host, gateway } = await setup();
  host.registry.markFailed('gw-plugin', { code: 'X', message: '模拟故障' });
  const r = await gateway.dispatchRoute('/api/p/gw/status');
  assert.strictEqual(r.code, ERROR_CODES.SERVICE_UNAVAILABLE);
});

/* ── MCP 面 ── */

test('listMcpTools 是 MCP descriptor 形状', async () => {
  const { gateway } = await setup();
  const tools = gateway.listMcpTools();
  const echo = tools.find((t) => t.name === 'gw_echo');
  assert.ok(echo);
  assert.strictEqual(echo.description, '回声工具');
  assert.deepStrictEqual(echo.inputSchema.properties.text, { type: 'string' });
  // 没给 schema 的工具要有兜底
  const fail = tools.find((t) => t.name === 'gw_fail');
  assert.deepStrictEqual(fail.inputSchema, { type: 'object', properties: {} });
});

test('callMcpTool 成功 → content 文本', async () => {
  const { gateway } = await setup();
  const r = await gateway.callMcpTool('gw_echo', { text: 'hi' });
  assert.strictEqual(r.ok, true);
  assert.strictEqual(r.content[0].type, 'text');
  assert.match(r.content[0].text, /hi/);
});

test('callMcpTool 失败 → isError + 人话', async () => {
  const { gateway } = await setup();
  const r = await gateway.callMcpTool('gw_fail');
  assert.strictEqual(r.ok, false);
  assert.strictEqual(r.isError, true);
  assert.match(r.content[0].text, /TOOL_EXEC_FAILED/);
});

/* ── 观测与性能 ── */

test('snapshot 含限流状态', async () => {
  const { gateway } = await setup();
  await gateway.callTool('gw_echo', { text: 'x' });
  const s = gateway.snapshot();
  assert.strictEqual(s.rateLimit.used, 1);
  assert.strictEqual(s.stats.active >= 1, true);
});

test('性能：1000 次同步工具调用 < 100ms（inline，HPA §11 P 指标）', async () => {
  const { gateway } = await setup();
  // 预热，避免把首次 JIT 算进去
  for (let i = 0; i < 50; i++) assert.equal((await gateway.callTool('gw_echo', { text: 'warm' })).ok, true);
  // Warmup consumes the real guard too. Check actual successes, not just
  // resolved promises that may include rate-limit denials.
  gateway.resetRateLimit();
  let successes = 0;
  const t0 = process.hrtime.bigint();
  for (let i = 0; i < 1000; i++) {
    const r = await gateway.callTool('gw_echo', { text: 'x' });
    if (r.ok && r.value?.echo === 'x') successes++;
  }
  const ms = Number(process.hrtime.bigint() - t0) / 1e6;
  assert.equal(successes, 1000);
  assert.ok(ms < 100, `1000 次调用用了 ${ms.toFixed(1)}ms，超过 100ms 门槛`);
  const excess = await gateway.callTool('gw_echo', { text: 'over' });
  assert.equal(excess.code, ERROR_CODES.RATE_LIMITED);
});

test('滑动窗口在部分过期、整批过期、重置后与逐次计数完全相同', async () => {
  let now = 10;
  const maxCalls = 151, windowMs = 190;
  const { gateway } = await setup({ gateway: { now: () => now, rateLimit: { maxCalls, windowMs } } });
  let times = [];
  for (let i=0; i<3200; i++) {
    now += i%701===0 ? 220 : i%17===0 ? 3 : i%2;
    if (i%1031 === 1030) { gateway.resetRateLimit(); times=[]; }
    times = times.filter(t=>t>now-windowMs);
    const allowed = times.length < maxCalls;
    const result = await gateway.callTool('gw_echo', {text:'x'});
    assert.equal(result.ok, allowed);
    if(allowed) times.push(now);
    else {
      assert.equal(result.code, ERROR_CODES.RATE_LIMITED);
      assert.equal(result.retryAfterMs, times[0]+windowMs-now);
    }
    assert.equal(gateway.limiter.snapshot().used,times.length);
  }
});

test('网关不吞掉 host 的配额与熔断错误码', async () => {
  const host = new Host({ logger: () => {}, quota: { maxTools: 1 } });
  host.register({
    id: 'q', name: 'q', version: '1.0.0', capabilities: ['tool'],
    activate(ctx) {
      ctx.registerTool({ name: 'q_a', handler: () => 1 });
      ctx.registerTool({ name: 'q_b', handler: () => 2 }); // 超配额
    },
  });
  const act = await host.activate('q');
  assert.strictEqual(act.ok, true);

  const gateway = new Gateway({ host });
  // 超配额被拦下的那个工具根本没进网关
  assert.deepStrictEqual(gateway.listTools().map((t) => t.name), ['q_a']);
  const r = await gateway.callTool('q_b');
  assert.strictEqual(r.code, ERROR_CODES.TOOL_NOT_FOUND);
});
