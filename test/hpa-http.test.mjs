// HPA HTTP 桥 —— 路径判定 / 路由匹配 / 状态码翻译 / 限流透传
// 运行方式：node test/hpa-http.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';

import { Host } from '../src/hpa/host.mjs';
import { Gateway } from '../src/hpa/gateway.mjs';
import { createHttpBridge, DEFAULT_PREFIX } from '../src/hpa/http.mjs';
import { ERROR_CODES } from '../src/hpa/contract.mjs';

/* ── 假的 req / res ── */

function fakeReq({ url = '/', method = 'GET', body = null } = {}) {
  const handlers = {};
  return {
    url,
    method,
    headers: {},
    on(evt, fn) {
      (handlers[evt] = handlers[evt] || []).push(fn);
      if (evt === 'data' && body !== null) {
        fn(Buffer.from(typeof body === 'string' ? body : JSON.stringify(body)));
      }
      if (evt === 'end') setImmediate(() => handlers.end.forEach((f) => f()));
      return this;
    },
  };
}

function fakeRes() {
  return {
    status: null,
    headers: {},
    body: null,
    writeHead(status, headers) { this.status = status; this.headers = headers || {}; },
    setHeader(k, v) { this.headers[k] = v; },
    end(text) { this.body = text; },
    json() { try { return JSON.parse(this.body); } catch { return null; } },
  };
}

/** 造一个带路由的宿主 + 网关 + 桥 */
async function setup(opts = {}) {
  const host = new Host({ logger: () => {} });
  host.register({
    id: 'http-demo',
    name: 'HTTP 演示插件',
    version: '1.0.0',
    capabilities: ['route'],
    activate(ctx) {
      ctx.registerRoute({
        path: '/api/p/demo/ping',
        handler: (payload) => ({ pong: true, method: payload.method, query: payload.query }),
      });
      ctx.registerRoute({
        path: '/api/p/demo/items',
        handler: (payload) => ({ rest: payload.params.rest || null, body: payload.body }),
      });
      ctx.registerRoute({
        path: '/api/p/demo/boom',
        handler: () => { throw new Error('故意失败'); },
      });
    },
  });
  await host.activate('http-demo');

  const gateway = new Gateway({ host, rateLimit: opts.rateLimit });
  const bridge = createHttpBridge({ gateway, ...(opts.bridge || {}) });
  return { host, gateway, bridge };
}

/* ── 基础 ── */

test('默认前缀是 /api/p/', () => {
  assert.strictEqual(DEFAULT_PREFIX, '/api/p/');
});

test('isPluginPath 只认 /api/p 区', async () => {
  const { bridge } = await setup();
  assert.strictEqual(bridge.isPluginPath('/api/p/demo/ping'), true);
  assert.strictEqual(bridge.isPluginPath('/api/p'), true);
  assert.strictEqual(bridge.isPluginPath('/api/health'), false);
  assert.strictEqual(bridge.isPluginPath('/'), false);
});

test('matchRoute：精确优先，其次最长前缀', async () => {
  const { bridge } = await setup();
  assert.deepStrictEqual(bridge.matchRoute('/api/p/demo/ping'), { key: '/api/p/demo/ping', params: {} });
  assert.deepStrictEqual(bridge.matchRoute('/api/p/demo/items/42'), {
    key: '/api/p/demo/items',
    params: { rest: '42' },
  });
  assert.strictEqual(bridge.matchRoute('/api/p/nope'), null);
});

/* ── 端到端 ── */

test('命中路由 → 200 + 插件返回值', async () => {
  const { bridge } = await setup();
  const res = fakeRes();
  await bridge.dispatch(fakeReq({ url: '/api/p/demo/ping?x=1', method: 'GET' }), res);

  assert.strictEqual(res.status, 200);
  assert.strictEqual(res.json().pong, true);
  assert.strictEqual(res.json().method, 'GET');
  assert.deepStrictEqual(res.json().query, { x: '1' });
});

test('前缀匹配把剩余段作为 params.rest，并把 body 传进去', async () => {
  const { bridge } = await setup();
  const res = fakeRes();
  await bridge.dispatch(fakeReq({ url: '/api/p/demo/items/42', method: 'POST', body: { a: 1 } }), res);

  assert.strictEqual(res.status, 200);
  assert.strictEqual(res.json().rest, '42');
  assert.deepStrictEqual(res.json().body, { a: 1 });
});

test('不存在的路由 → 404 + ROUTE_NOT_FOUND', async () => {
  const { bridge } = await setup();
  const res = fakeRes();
  await bridge.dispatch(fakeReq({ url: '/api/p/demo/nope' }), res);
  assert.strictEqual(res.status, 404);
  assert.strictEqual(res.json().code, ERROR_CODES.ROUTE_NOT_FOUND);
});

test('handler 抛错 → 500', async () => {
  const { bridge } = await setup();
  const res = fakeRes();
  await bridge.dispatch(fakeReq({ url: '/api/p/demo/boom' }), res);
  assert.strictEqual(res.status, 500);
  assert.strictEqual(res.json().code, ERROR_CODES.TOOL_EXEC_FAILED);
});

test('非法 JSON body → 400', async () => {
  const { bridge } = await setup();
  const res = fakeRes();
  await bridge.dispatch(fakeReq({ url: '/api/p/demo/items', method: 'POST', body: '{不是json' }), res);
  assert.strictEqual(res.status, 400);
  assert.strictEqual(res.json().code, 'BAD_JSON');
});

test('插件停用后路由 404（路由随资源释放）', async () => {
  const { host, bridge } = await setup();
  await host.deactivate('http-demo');
  const res = fakeRes();
  await bridge.dispatch(fakeReq({ url: '/api/p/demo/ping' }), res);
  assert.strictEqual(res.status, 404);
});

/* ── 限流与鉴权（网关层的闸，HTTP 只翻译状态码） ── */

test('被限流 → 429 + retry-after 头', async () => {
  const { bridge } = await setup({ rateLimit: { maxCalls: 1, windowMs: 60000 } });

  const first = fakeRes();
  await bridge.dispatch(fakeReq({ url: '/api/p/demo/ping' }), first);
  assert.strictEqual(first.status, 200);

  const second = fakeRes();
  await bridge.dispatch(fakeReq({ url: '/api/p/demo/ping' }), second);
  assert.strictEqual(second.status, 429);
  assert.strictEqual(second.json().code, ERROR_CODES.RATE_LIMITED);
  assert.ok(second.headers['retry-after'] >= 1);
});

test('鉴权拒绝 → 403', async () => {
  const host = new Host({ logger: () => {} });
  host.register({
    id: 'secured', name: 's', version: '1.0.0', capabilities: ['route'],
    activate(ctx) { ctx.registerRoute({ path: '/api/p/sec/status', handler: () => ({ ok: true }) }); },
  });
  await host.activate('secured');

  const gateway = new Gateway({
    host,
    authorize: () => ({ ok: false, code: ERROR_CODES.AUTH_DENIED, message: '不许' }),
  });
  const bridge = createHttpBridge({ gateway });
  const res = fakeRes();
  await bridge.dispatch(fakeReq({ url: '/api/p/sec/status' }), res);
  assert.strictEqual(res.status, 403);
});

/* ── 自省端点 ── */

test('自省端点返回宿主快照', async () => {
  const { bridge } = await setup();
  const res = fakeRes();
  await bridge.dispatch(fakeReq({ url: '/api/p/_hpa' }), res);
  assert.strictEqual(res.status, 200);
  const body = res.json();
  assert.strictEqual(body.ok, true);
  assert.ok(body.value.stats.total >= 1);
  assert.ok(body.value.events && typeof body.value.events.subscriptions === 'number');
});

test('关闭自省端点后该路径按普通路由处理（404）', async () => {
  const { bridge } = await setup({ bridge: { introspection: false } });
  const res = fakeRes();
  await bridge.dispatch(fakeReq({ url: '/api/p/_hpa' }), res);
  assert.strictEqual(res.status, 404);
});

/* ── handle：不属于插件区就交回去 ── */

test('handle 对非插件路径返回 null（交给宿主自己的路由）', async () => {
  const { bridge } = await setup();
  const res = fakeRes();
  const out = await bridge.handle(fakeReq({ url: '/api/health' }), res);
  assert.strictEqual(out, null);
  assert.strictEqual(res.status, null, '不该写响应');
});

test('handle 对插件路径直接响应', async () => {
  const { bridge } = await setup();
  const res = fakeRes();
  await bridge.handle(fakeReq({ url: '/api/p/demo/ping' }), res);
  assert.strictEqual(res.status, 200);
});
