import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

import { ToolRegistry } from '../src/tools/registry.mjs';
import { EventBus } from '../src/events/bus.mjs';
import { createPluginHost } from '../src/kernel/plugin-host.mjs';
import {
  isPluginsPath,
  handlePluginsApi,
  dispatchPluginRoute,
  hasPluginRoute,
  bindPluginHost,
} from '../src/kernel/plugins-http.mjs';
import { createBuiltinPluginDescriptors } from '../src/plugins/index.mjs';

function makeTmpDir(prefix = 'agent-soul-plugin-test-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function writePluginFiles(pluginsDir, id, manifest, indexSource) {
  const dir = path.join(pluginsDir, id);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'plugin.json'), JSON.stringify(manifest, null, 2) + '\n', 'utf8');
  if (indexSource != null) {
    fs.writeFileSync(path.join(dir, manifest.main || 'index.mjs'), indexSource, 'utf8');
  }
  return dir;
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

async function startTestServer(pluginHost) {
  const server = http.createServer((req, res) => {
    const pathname = new URL(req.url, 'http://127.0.0.1').pathname;
    if (isPluginsPath(pathname)) {
      handlePluginsApi(req, res, pathname, { pluginHost }).catch((err) => {
        if (!res.writableEnded) {
          res.writeHead(500, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, error: String(err && err.message) }));
        }
      });
      return;
    }
    if (hasPluginRoute(req, pathname, { pluginHost })) {
      dispatchPluginRoute(req, res, pathname, { pluginHost }).catch((err) => {
        if (!res.writableEnded) {
          res.writeHead(500, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, error: String(err && err.message) }));
        }
      });
      return;
    }
    res.writeHead(404, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ ok: false, error: 'not-found', pathname }));
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const addr = server.address();
  const baseUrl = `http://127.0.0.1:${addr.port}`;
  return {
    baseUrl,
    async request(method, reqPath, body) {
      const res = await fetch(baseUrl + reqPath, {
        method,
        headers: body !== undefined ? { 'Content-Type': 'application/json' } : {},
        body: body !== undefined ? JSON.stringify(body) : undefined,
      });
      const text = await res.text();
      let json = null;
      try { json = JSON.parse(text); } catch {}
      return { status: res.status, text, json };
    },
    async close() {
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

test('1. 磁盘插件发现、全能力激活、路径穿越拦截与 LIFO 零泄漏清理', async () => {
  const dataDir = makeTmpDir();
  const pluginsDir = path.join(dataDir, 'plugins');
  const tickKey = '__ps_test1_ticks_' + Date.now();
  const disposeOrderKey = '__ps_test1_dispose_' + Date.now();
  const eventKey = '__ps_test1_events_' + Date.now();
  globalThis[tickKey] = 0;
  globalThis[disposeOrderKey] = [];
  globalThis[eventKey] = 0;

  try {
    // 合法磁盘插件
    writePluginFiles(
      pluginsDir,
      'disk-demo',
      {
        id: 'disk-demo',
        name: '磁盘全能力示例',
        version: '1.0.0',
        description: '验证 tool / guard / mcp / route / organ / event / timer / LIFO',
        category: 'test',
        main: 'index.mjs',
        capabilities: ['tool', 'guard', 'mcp', 'route', 'organ', 'timer'],
      },
      `
export function activate(ctx) {
  ctx.registerTool({
    name: 'demo_add',
    description: '两数相加',
    parameters: { type: 'object', properties: { a: { type: 'number' }, b: { type: 'number' } } },
    digest: { kind: 'json', targetArgs: ['a', 'b'], foldPolicy: 'turn-end' },
    handler: async ({ a = 0, b = 0 }) => ({ sum: a + b, plugin: ctx.id }),
  });

  ctx.registerGuard((exec) => {
    if (exec.name === 'demo_add' && exec.args && exec.args.forbidden) {
      return '禁止参数被守卫拦截';
    }
    return undefined;
  });

  ctx.registerMcpTool({
    name: 'demo_mcp_echo',
    description: '动态 MCP 回显',
    readOnly: true,
    inputSchema: { type: 'object', properties: { text: { type: 'string' } } },
    handler: async (args) => ({ echoed: args.text || '', from: ctx.id }),
  });

  ctx.registerRoute('GET', '/api/p/disk-demo/items/:itemId', (req) => ({
    ok: true,
    itemId: req.params.itemId,
    q: req.query.q || null,
  }));

  ctx.registerRoute('GET', /^\\/api\\/p\\/disk-demo\\/re\\/(\\d+)$/, () => ({
    ok: true,
    matched: 'regex',
  }));

  ctx.registerOrgan({
    name: 'demo-organ',
    beforeCall() {},
  });

  ctx.on('custom:ping', () => {
    globalThis[${JSON.stringify(eventKey)}] += 1;
  });

  ctx.setInterval(() => {
    globalThis[${JSON.stringify(tickKey)}] += 1;
  }, 20);

  ctx.onDispose(() => {
    globalThis[${JSON.stringify(disposeOrderKey)}].push('first-registered');
  });
  ctx.effect(() => {
    globalThis[${JSON.stringify(disposeOrderKey)}].push('second-throws');
    throw new Error('intentional dispose failure');
  });
  ctx.onDispose(() => {
    globalThis[${JSON.stringify(disposeOrderKey)}].push('third-registered');
  });

  ctx.log('disk-demo 激活完成');
}
`,
    );

    // 恶意插件 1：路径穿越（应被拦截）
    fs.writeFileSync(path.join(dataDir, 'evil.mjs'), 'export function activate() {}\n', 'utf8');
    writePluginFiles(
      pluginsDir,
      'evil-escape',
      { id: 'evil-escape', name: 'Escape', version: '0.1.0', main: '../../evil.mjs' },
      null,
    );

    // 恶意插件 2：非法目录名
    writePluginFiles(
      pluginsDir,
      'Bad_Dir_Name!',
      { id: 'Bad_Dir_Name!', name: 'Bad', version: '0.1.0', main: 'index.mjs' },
      'export function activate() {}\n',
    );

    const tools = new ToolRegistry();
    const bus = new EventBus();
    const loop = { organs: [] };
    const host = createPluginHost({ dataDir, tools, bus, loop });

    const boot = await host.startAll();
    assert.deepEqual(boot.activated, ['disk-demo']);
    assert.ok(boot.scan.errors.some((e) => e.id === 'evil-escape' && e.error.includes('穿越')));
    assert.ok(boot.scan.errors.some((e) => e.error.includes('规范')));

    // 验证 Tool + Guard
    const rOk = await tools.execute('demo_add', { a: 3, b: 4 });
    assert.equal(rOk.ok, true);
    assert.deepEqual(JSON.parse(rOk.content), { sum: 7, plugin: 'disk-demo' });

    const rDenied = await tools.execute('demo_add', { a: 1, b: 2, forbidden: true });
    assert.equal(rDenied.ok, false);
    assert.equal(rDenied.denied, true);
    assert.match(rDenied.reason, /守卫拦截/);

    // 验证 MCP 工具
    const mcpList = host.listMcpTools();
    assert.equal(mcpList.length, 1);
    assert.equal(mcpList[0].name, 'demo_mcp_echo');
    const mcpRes = await host.callMcpTool('demo_mcp_echo', { text: 'hello' });
    assert.deepEqual(mcpRes, { echoed: 'hello', from: 'disk-demo' });

    // 验证器官挂载
    assert.equal(loop.organs.length, 1);
    assert.equal(loop.organs[0].name, 'demo-organ');

    // 验证动态路由（参数路由 + 正则路由）
    const srv = await startTestServer(host);
    try {
      const rParam = await srv.request('GET', '/api/p/disk-demo/items/42?q=ok');
      assert.equal(rParam.status, 200);
      assert.deepEqual(rParam.json, { ok: true, itemId: '42', q: 'ok' });

      const rRegex = await srv.request('GET', '/api/p/disk-demo/re/999');
      assert.equal(rRegex.status, 200);
      assert.deepEqual(rRegex.json, { ok: true, matched: 'regex' });
    } finally {
      await srv.close();
    }

    // 验证事件与定时器生效
    await bus.emit('custom:ping', {});
    assert.equal(globalThis[eventKey], 1);
    await sleep(75);
    assert.ok(globalThis[tickKey] >= 1, '定时器应当已触发');

    // 卸载并验证 100% 清理 + LIFO 顺序（中间抛错不阻断剩余清理）
    await host.deactivate('disk-demo');
    assert.deepEqual(globalThis[disposeOrderKey], ['third-registered', 'second-throws', 'first-registered']);
    assert.equal(tools.tools.size, 0);
    assert.equal(tools.guards.length, 0);
    assert.equal(host.listMcpTools().length, 0);
    assert.equal(loop.organs.length, 0);
    assert.equal(host.matchRoute('GET', '/api/p/disk-demo/items/42'), null);

    const ticksAfterStop = globalThis[tickKey];
    await sleep(70);
    assert.equal(globalThis[tickKey], ticksAfterStop, '卸载后定时器必须彻底停止');

    await bus.emit('custom:ping', {});
    assert.equal(globalThis[eventKey], 1, '卸载后事件监听必须彻底退订');

    await host.disposeAll();
  } finally {
    delete globalThis[tickKey];
    delete globalThis[disposeOrderKey];
    delete globalThis[eventKey];
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('2. 真·ESM 热重载：修改磁盘代码 v1 → v2 零重启切换，旧定时器/路由/事件 0 泄漏', async () => {
  const dataDir = makeTmpDir();
  const pluginsDir = path.join(dataDir, 'plugins');
  const k1 = '__ps_hot_v1_ticks_' + Date.now();
  const k2 = '__ps_hot_v2_ticks_' + Date.now();
  const e1 = '__ps_hot_v1_ev_' + Date.now();
  const e2 = '__ps_hot_v2_ev_' + Date.now();
  globalThis[k1] = 0;
  globalThis[k2] = 0;
  globalThis[e1] = 0;
  globalThis[e2] = 0;

  try {
    const pluginDir = writePluginFiles(
      pluginsDir,
      'hot-swap',
      { id: 'hot-swap', name: '热重载测试插件', version: '1.0.0', main: 'index.mjs' },
      `
export function activate(ctx) {
  ctx.registerTool({
    name: 'hot_ver',
    description: '返回当前版本',
    digest: { kind: 'json', targetArgs: [], foldPolicy: 'turn-end' },
    handler: async () => ({ ver: 'v1' }),
  });
  ctx.registerMcpTool({
    name: 'hot_mcp_ver',
    description: 'MCP 版本',
    readOnly: true,
    handler: async () => ({ ver: 'v1' }),
  });
  ctx.registerRoute('GET', '/api/p/hot-swap/ver', () => ({ ver: 'v1' }));
  ctx.registerRoute('GET', '/api/p/hot-swap/only-v1', () => ({ only: 'v1' }));
  ctx.on('hot:event', () => { globalThis[${JSON.stringify(e1)}] += 1; });
  ctx.setInterval(() => { globalThis[${JSON.stringify(k1)}] += 1; }, 20);
}
`,
    );

    const tools = new ToolRegistry();
    const bus = new EventBus();
    const host = createPluginHost({ dataDir, tools, bus });
    const srv = await startTestServer(host);

    try {
      await host.startAll();

      // 验证 v1 生效
      assert.deepEqual(JSON.parse((await tools.execute('hot_ver', {})).content), { ver: 'v1' });
      assert.deepEqual(await host.callMcpTool('hot_mcp_ver', {}), { ver: 'v1' });
      assert.deepEqual((await srv.request('GET', '/api/p/hot-swap/ver')).json, { ver: 'v1' });
      assert.equal((await srv.request('GET', '/api/p/hot-swap/only-v1')).status, 200);
      await bus.emit('hot:event', {});
      assert.equal(globalThis[e1], 1);
      await sleep(70);
      assert.ok(globalThis[k1] >= 1);

      // 磁盘原地改写为 v2（不重启进程！）
      fs.writeFileSync(
        path.join(pluginDir, 'plugin.json'),
        JSON.stringify({ id: 'hot-swap', name: '热重载测试插件', version: '2.0.0', main: 'index.mjs' }, null, 2) + '\n',
        'utf8',
      );
      fs.writeFileSync(
        path.join(pluginDir, 'index.mjs'),
        `
export function activate(ctx) {
  ctx.registerTool({
    name: 'hot_ver',
    description: '返回当前版本 v2',
    digest: { kind: 'json', targetArgs: [], foldPolicy: 'turn-end' },
    handler: async () => ({ ver: 'v2' }),
  });
  ctx.registerMcpTool({
    name: 'hot_mcp_ver',
    description: 'MCP 版本 v2',
    readOnly: true,
    handler: async () => ({ ver: 'v2' }),
  });
  ctx.registerRoute('GET', '/api/p/hot-swap/ver', () => ({ ver: 'v2' }));
  ctx.on('hot:event', () => { globalThis[${JSON.stringify(e2)}] += 1; });
  ctx.setInterval(() => { globalThis[${JSON.stringify(k2)}] += 1; }, 20);
}
`,
        'utf8',
      );

      const rel = await host.reload('hot-swap');
      assert.equal(rel.ok, true);
      assert.equal(rel.version, '2.0.0');
      assert.ok(rel.snapshotId, '热重载前必须自动拍摄时光机快照');

      // 工具/MCP/路由立即变为 v2，且旧路由已彻底摘除
      assert.deepEqual(JSON.parse((await tools.execute('hot_ver', {})).content), { ver: 'v2' });
      assert.deepEqual(await host.callMcpTool('hot_mcp_ver', {}), { ver: 'v2' });
      assert.deepEqual((await srv.request('GET', '/api/p/hot-swap/ver')).json, { ver: 'v2' });
      assert.equal((await srv.request('GET', '/api/p/hot-swap/only-v1')).status, 404);

      // 旧定时器与旧监听 0 泄漏
      const frozenK1 = globalThis[k1];
      await sleep(80);
      assert.equal(globalThis[k1], frozenK1, 'v1 旧定时器必须 0 泄漏');
      assert.ok(globalThis[k2] >= 1, 'v2 新定时器应当正常运转');

      await bus.emit('hot:event', {});
      assert.equal(globalThis[e1], 1, 'v1 旧事件订阅必须已退订');
      assert.equal(globalThis[e2], 1, 'v2 新事件订阅应当收到事件');
    } finally {
      await srv.close();
      await host.disposeAll();
    }
  } finally {
    delete globalThis[k1];
    delete globalThis[k2];
    delete globalThis[e1];
    delete globalThis[e2];
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('3. 故障隔离与自动回滚：activate 抛错与语法错误均不崩宿主，半激活资源 100% 回收', async () => {
  const dataDir = makeTmpDir();
  const pluginsDir = path.join(dataDir, 'plugins');
  const badTicksKey = '__ps_fault_half_ticks_' + Date.now();
  globalThis[badTicksKey] = 0;

  try {
    const pluginDir = writePluginFiles(
      pluginsDir,
      'fault-guard',
      { id: 'fault-guard', name: '故障熔断测试', version: '1.0.0', main: 'index.mjs' },
      `
export function activate(ctx) {
  ctx.registerTool({ name: 'fg_ping', digest: { kind: 'json', targetArgs: [], foldPolicy: 'turn-end' }, handler: async () => ({ ver: 'healthy-v1' }) });
  ctx.registerRoute('GET', '/api/p/fault-guard/status', () => ({ ok: true, ver: 'healthy-v1' }));
}
`,
    );

    const tools = new ToolRegistry();
    const host = createPluginHost({ dataDir, tools });
    const srv = await startTestServer(host);

    try {
      await host.startAll();
      assert.deepEqual(JSON.parse((await tools.execute('fg_ping', {})).content), { ver: 'healthy-v1' });

      // 场景 A：新代码注册了半激活工具/MCP/路由/定时器后抛错
      const fakeSecret = 'sk-' + 'live-TestSecretValue99887766';
      fs.writeFileSync(
        path.join(pluginDir, 'index.mjs'),
        `
export function activate(ctx) {
  ctx.registerTool({ name: 'half_baked_tool', digest: { kind: 'text', targetArgs: [], foldPolicy: 'turn-end' }, handler: async () => 'bad' });
  ctx.registerMcpTool({ name: 'half_baked_mcp', handler: async () => 'bad' });
  ctx.registerRoute('GET', '/api/p/fault-guard/half', () => ({ half: true }));
  ctx.setInterval(() => { globalThis[${JSON.stringify(badTicksKey)}] += 1; }, 15);
  throw new Error('activate exploded near ${fakeSecret}');
}
`,
        'utf8',
      );

      const r1 = await host.reload('fault-guard');
      assert.equal(r1.ok, false);
      assert.equal(r1.status, 'active');
      assert.equal(r1.recoveredFromFault, true);
      assert.equal(r1.rolledBack, true);
      assert.match(r1.error, /activate exploded/);
      assert.ok(!r1.error.includes(fakeSecret), '错误信息中不得泄露密钥原值');

      // 半激活资源 100% 回收
      assert.equal(tools.tools.has('half_baked_tool'), false);
      assert.equal(host.hasMcpTool('half_baked_mcp'), false);
      assert.equal((await srv.request('GET', '/api/p/fault-guard/half')).status, 404);
      const frozenBad = globalThis[badTicksKey];
      await sleep(70);
      assert.equal(globalThis[badTicksKey], frozenBad, '半激活定时器必须 100% 回收');

      // 上一健康版本仍完整可用
      assert.deepEqual(JSON.parse((await tools.execute('fg_ping', {})).content), { ver: 'healthy-v1' });
      assert.deepEqual((await srv.request('GET', '/api/p/fault-guard/status')).json, { ok: true, ver: 'healthy-v1' });

      const pv = host.getPluginView('fault-guard');
      assert.equal(pv.recoveredFromFault, true);
      assert.match(pv.lastError, /activate exploded/);

      // 场景 B：磁盘写入语法错误代码 → 零中断保留健康实例
      fs.writeFileSync(path.join(pluginDir, 'index.mjs'), 'export function activate( { syntax broken\n', 'utf8');
      const r2 = await host.reload('fault-guard');
      assert.equal(r2.ok, false);
      assert.equal(r2.status, 'active');
      assert.equal(r2.recoveredFromFault, true);
      assert.deepEqual((await srv.request('GET', '/api/p/fault-guard/status')).json, { ok: true, ver: 'healthy-v1' });

      // 场景 C：显式关闭自动回滚 → 进入 faulted 且旧资源释放
      const r3 = await host.reload('fault-guard', { rollbackOnError: false });
      assert.equal(r3.ok, false);
      assert.equal(r3.status, 'faulted');
      assert.equal(r3.recoveredFromFault, false);
      assert.equal(tools.tools.has('fg_ping'), false);
      assert.equal((await srv.request('GET', '/api/p/fault-guard/status')).status, 404);
    } finally {
      await srv.close();
      await host.disposeAll();
    }
  } finally {
    delete globalThis[badTicksKey];
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('4. 插件间服务注入（registerService / getService）与 enable/disable 重启持久化', async () => {
  const dataDir = makeTmpDir();
  const pluginsDir = path.join(dataDir, 'plugins');

  try {
    writePluginFiles(
      pluginsDir,
      'svc-provider',
      { id: 'svc-provider', name: '服务提供方', version: '1.0.0', main: 'index.mjs' },
      `
export function activate(ctx) {
  const map = new Map([['answer', 42]]);
  ctx.registerService('kv-store', {
    get: (k) => map.get(k),
    set: (k, v) => map.set(k, v),
  });
}
`,
    );

    writePluginFiles(
      pluginsDir,
      'svc-consumer',
      { id: 'svc-consumer', name: '服务消费方', version: '1.0.0', main: 'index.mjs', requires: ['svc-provider'] },
      `
export function activate(ctx) {
  ctx.registerTool({
    name: 'read_shared_kv',
    digest: { kind: 'json', targetArgs: ['key'], foldPolicy: 'turn-end' },
    handler: async ({ key = 'answer' }) => {
      const kv = ctx.getService('kv-store');
      const hostTag = ctx.services.hostBanner ? ctx.services.hostBanner() : null;
      return { value: kv ? kv.get(key) : null, hasKv: Boolean(kv), hostTag };
    },
  });
}
`,
    );

    // 第一次运行
    const host1 = createPluginHost({
      dataDir,
      services: { hostBanner: () => 'v4-microkernel' },
    });
    await host1.startAll();

    const r1 = JSON.parse((await host1.tools.execute('read_shared_kv', {})).content);
    assert.deepEqual(r1, { value: 42, hasKv: true, hostTag: 'v4-microkernel' });

    // 禁用提供方：共享服务应立即摘除并持久化到 state.json
    const dis = await host1.disable('svc-provider');
    assert.equal(dis.ok, true);
    assert.equal(host1.getService('kv-store'), undefined);
    const r2 = JSON.parse((await host1.tools.execute('read_shared_kv', {})).content);
    assert.equal(r2.hasKv, false);

    await host1.disposeAll();

    // 模拟进程重启：新建 PluginHost 读取同一 dataDir
    const host2 = createPluginHost({
      dataDir,
      services: { hostBanner: () => 'v4-microkernel' },
    });
    const boot2 = await host2.startAll();
    assert.deepEqual(boot2.disabled, ['svc-provider']);
    assert.deepEqual(boot2.activated, ['svc-consumer']);
    assert.equal(host2.getPluginView('svc-provider').status, 'disabled');

    // 重新启用并确认服务恢复
    const en = await host2.enable('svc-provider');
    assert.equal(en.ok, true);
    const r3 = JSON.parse((await host2.tools.execute('read_shared_kv', {})).content);
    assert.deepEqual(r3, { value: 42, hasKv: true, hostTag: 'v4-microkernel' });

    await host2.disposeAll();
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('5. 一键脚手架 scaffoldPlugin：生成后立即可发现、激活并调通 /api/p/<id>/ping', async () => {
  const dataDir = makeTmpDir();
  const host = createPluginHost({ dataDir });
  const srv = await startTestServer(host);

  try {
    const created = await host.scaffoldPlugin({
      id: 'hello-craft',
      name: '工坊演示插件',
      description: '零配置脚手架测试',
      template: 'mcp',
      activate: true,
    });
    assert.equal(created.ok, true);
    assert.equal(created.discovered, true);
    assert.equal(created.activated, true);
    assert.equal(created.routeHint, '/api/p/hello-craft/ping');

    // 文件落盘核验
    assert.ok(fs.existsSync(path.join(dataDir, 'plugins', 'hello-craft', 'plugin.json')));
    assert.ok(fs.existsSync(path.join(dataDir, 'plugins', 'hello-craft', 'index.mjs')));

    // 工具、MCP 工具、动态 HTTP 路由全部立即可用
    const toolRes = await host.tools.execute('plugin_hello_craft_ping', { echo: 'hi' });
    assert.equal(toolRes.ok, true);
    assert.equal(JSON.parse(toolRes.content).echo, 'hi');

    const mcpRes = await host.callMcpTool('plugin_hello_craft_info', {});
    assert.equal(mcpRes.ok, true);
    assert.equal(mcpRes.plugin, 'hello-craft');

    const httpRes = await srv.request('GET', '/api/p/hello-craft/ping');
    assert.equal(httpRes.status, 200);
    assert.equal(httpRes.json.ok, true);
    assert.equal(httpRes.json.plugin, 'hello-craft');

    // 重复与非法 id 防护
    const dup = await host.scaffoldPlugin({ id: 'hello-craft' });
    assert.equal(dup.ok, false);
    assert.equal(dup.code, 'ALREADY_EXISTS');

    const bad = await host.scaffoldPlugin({ id: '../evil' });
    assert.equal(bad.ok, false);
    assert.equal(bad.code, 'INVALID_ID');
  } finally {
    await srv.close();
    await host.disposeAll();
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('6. 时光机快照与回滚 + handlePluginsApi + 内置 soul-echo-telemetry HTTP 端到端', async () => {
  const dataDir = makeTmpDir();
  const builtins = createBuiltinPluginDescriptors({});
  const host = createPluginHost({
    dataDir,
    builtinPlugins: builtins,
    services: { store: { kind: 'mock-store' } },
  });
  bindPluginHost(host);
  await host.startAll();

  const srv = await startTestServer(host);
  try {
    // 1. 内置示范插件开箱即用
    const tel1 = await srv.request('GET', '/api/p/soul-echo-telemetry/status');
    assert.equal(tel1.status, 200);
    assert.equal(tel1.json.ok, true);
    assert.equal(tel1.json.plugin, 'soul-echo-telemetry');
    assert.equal(tel1.json.generation, 1);

    // 2. GET /api/plugins 脱敏视图验证（绝不含本机用户目录）
    const listRes = await srv.request('GET', '/api/plugins');
    assert.equal(listRes.status, 200);
    assert.equal(listRes.json.ok, true);
    assert.equal(listRes.json.active, builtins.length);
    assert.ok(builtins.length >= 2);
    assert.ok(listRes.json.plugins.some((p) => p.id === 'soul-echo-telemetry' && p.status === 'active'));
    assert.ok(listRes.json.plugins.some((p) => p.id === 'companion-what-to-eat' && p.status === 'active'));
    assert.ok(listRes.json.dynamicTools >= 1);
    assert.ok(listRes.json.dynamicMcpTools >= 1);
    assert.ok(listRes.json.dynamicRoutes >= 1);
    const homeDir = os.homedir();
    if (homeDir && homeDir.length > 3) {
      assert.equal(listRes.text.includes(homeDir), false, 'view() 响应中绝不允许包含本机用户主目录');
    }

    // 3. 热重载内置示范插件：generation 1 -> 2
    const relRes = await srv.request('POST', '/api/plugins/soul-echo-telemetry/reload', { reason: 'e2e-test' });
    assert.equal(relRes.status, 200);
    assert.equal(relRes.json.ok, true);
    const tel2 = await srv.request('GET', '/api/p/soul-echo-telemetry/status');
    assert.equal(tel2.json.generation, 2);

    // 4. 拍摄基线时光机快照（此时仅 soul-echo-telemetry 处于激活状态）
    const snapRes = await srv.request('POST', '/api/plugins/snapshots', { reason: 'healthy-baseline' });
    assert.equal(snapRes.status, 200);
    assert.equal(snapRes.json.ok, true);
    const baselineSnapId = snapRes.json.snapshot.id;
    assert.ok(fs.existsSync(path.join(dataDir, 'plugins', 'snapshots.json')));

    // 5. 通过 HTTP 脚手架创建并激活新插件 + 停用遥测插件
    const scafRes = await srv.request('POST', '/api/plugins/scaffold', {
      id: 'craft-e2e',
      name: '端到端插件',
      activate: true,
    });
    assert.equal(scafRes.status, 200);
    assert.equal(scafRes.json.activated, true);
    assert.equal((await srv.request('GET', '/api/p/craft-e2e/ping')).status, 200);

    const disRes = await srv.request('POST', '/api/plugins/soul-echo-telemetry/disable');
    assert.equal(disRes.status, 200);
    assert.equal(disRes.json.status, 'disabled');
    assert.equal((await srv.request('GET', '/api/p/soul-echo-telemetry/status')).status, 404);

    // 6. 查询快照列表并通过 HTTP 回滚至基线快照
    const snapsList = await srv.request('GET', '/api/plugins/snapshots');
    assert.equal(snapsList.status, 200);
    assert.ok(snapsList.json.snapshots.some((s) => s.id === baselineSnapId));

    const rbRes = await srv.request('POST', '/api/plugins/rollback', { snapshotId: baselineSnapId });
    assert.equal(rbRes.status, 200);
    assert.equal(rbRes.json.ok, true);
    assert.ok(rbRes.json.enabled.includes('soul-echo-telemetry'));
    assert.ok(rbRes.json.disabled.includes('craft-e2e'));

    // 回滚后验证：遥测恢复 200，快照后新增插件已停用返回 404
    assert.equal((await srv.request('GET', '/api/p/soul-echo-telemetry/status')).status, 200);
    assert.equal((await srv.request('GET', '/api/p/craft-e2e/ping')).status, 404);

    // 7. 单插件日志、discover、enable 及错误码验证
    const logsRes = await srv.request('GET', '/api/plugins/soul-echo-telemetry/logs');
    assert.equal(logsRes.status, 200);
    assert.equal(logsRes.json.ok, true);
    assert.ok(logsRes.json.logs.length >= 1);

    const discRes = await srv.request('POST', '/api/plugins/discover');
    assert.equal(discRes.status, 200);
    assert.equal(discRes.json.ok, true);

    const enCraft = await srv.request('POST', '/api/plugins/craft-e2e/enable');
    assert.equal(enCraft.status, 200);
    assert.equal((await srv.request('GET', '/api/p/craft-e2e/ping')).status, 200);

    assert.equal((await srv.request('GET', '/api/plugins/nonexistent/logs')).status, 404);
    assert.equal((await srv.request('POST', '/api/plugins/rollback', { snapshotId: 'snap-missing' })).status, 404);
    assert.equal((await srv.request('DELETE', '/api/plugins')).status, 405);
  } finally {
    bindPluginHost(null);
    await srv.close();
    await host.disposeAll();
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

test('7. 边界回归：内置插件 entryPath 热重载、前缀路由、50 条日志上限、20 条快照上限与三参 dispatchPluginRoute', async () => {
  const dataDir = makeTmpDir();
  const builtinEntry = path.join(dataDir, 'builtin-hot.mjs');
  fs.writeFileSync(
    builtinEntry,
    `
export function activate(ctx) {
  ctx.registerRoute('GET', '/api/p/bhot/*', (req) => ({ ok: true, rev: 'b1', tail: req.params['*'] }));
  for (let i = 1; i <= 65; i++) ctx.log('log-line-' + i);
}
`,
    'utf8',
  );

  const host = createPluginHost({
    dataDir,
    builtinPlugins: [{
      id: 'builtin-hot',
      name: '可热载内置插件',
      version: '1.0.0',
      category: 'core',
      entryPath: builtinEntry,
    }],
  });
  bindPluginHost(host);

  const server = http.createServer((req, res) => {
    const pathname = new URL(req.url, 'http://127.0.0.1').pathname;
    dispatchPluginRoute(req, res, pathname).then((handled) => {
      if (!handled && !res.writableEnded) {
        res.writeHead(404, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: false }));
      }
    });
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const baseUrl = `http://127.0.0.1:${server.address().port}`;

  try {
    await host.startAll();

    // 验证前缀路由 + 三参 dispatchPluginRoute
    const r1 = await (await fetch(baseUrl + '/api/p/bhot/sub/path')).json();
    assert.deepEqual(r1, { ok: true, rev: 'b1', tail: 'sub/path' });

    // 验证环形日志上限 50 条
    const logs = host.getLogs('builtin-hot').logs;
    assert.equal(logs.length, 50);
    assert.equal(logs[0].message, 'log-line-16');
    assert.equal(logs[49].message, 'log-line-65');

    // 验证带 entryPath 的内置插件同样支持磁盘热重载
    fs.writeFileSync(
      builtinEntry,
      `
export function activate(ctx) {
  ctx.registerRoute('GET', '/api/p/bhot/*', (req) => ({ ok: true, rev: 'b2', tail: req.params['*'] }));
}
`,
      'utf8',
    );
    const rel = await host.reload('builtin-hot');
    assert.equal(rel.ok, true);
    const r2 = await (await fetch(baseUrl + '/api/p/bhot/a/b')).json();
    assert.deepEqual(r2, { ok: true, rev: 'b2', tail: 'a/b' });

    // 验证时光机快照保留最近 20 条并可重启恢复
    for (let i = 1; i <= 25; i++) host.createSnapshot('bulk-' + i);
    const snaps = host.listSnapshots();
    assert.equal(snaps.length, 20);
    assert.equal(snaps[0].reason, 'bulk-25');
    assert.equal(snaps[19].reason, 'bulk-6');

    const hostReloaded = createPluginHost({ dataDir });
    assert.equal(hostReloaded.listSnapshots().length, 20);
    assert.equal(hostReloaded.listSnapshots()[0].reason, 'bulk-25');
    await hostReloaded.disposeAll();
  } finally {
    bindPluginHost(null);
    await new Promise((resolve) => server.close(resolve));
    await host.disposeAll();
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
});

