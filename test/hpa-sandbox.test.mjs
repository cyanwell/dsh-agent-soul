// HPA 沙箱 —— worker / process / inline，含崩溃隔离与 DTO 边界
// 运行方式：node test/hpa-sandbox.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';

import { WorkerSandbox } from '../src/hpa/sandbox/worker.mjs';
import { ProcessSandbox } from '../src/hpa/sandbox/process.mjs';
import { INLINE_PROFILE, isInlineIsolation, createInlineSandbox } from '../src/hpa/sandbox/inline.mjs';
import { Host } from '../src/hpa/host.mjs';
import { ERROR_CODES } from '../src/hpa/contract.mjs';

const PLUGIN = fileURLToPath(new URL('./fixtures/sandbox-plugin.mjs', import.meta.url));
const CRASHER = fileURLToPath(new URL('./fixtures/sandbox-crasher.mjs', import.meta.url));

/** 起一个沙箱并把登记请求收集起来 */
async function boot(Sandbox, entry, extra = {}) {
  const registered = { tools: [], routes: [], services: [] };
  const sandbox = new Sandbox({
    pluginId: 'sandbox-demo',
    entry,
    timeoutMs: 8000,
    onRegister: (kind, def) => {
      if (kind === 'tool') registered.tools.push(def.name);
      if (kind === 'route') registered.routes.push(def.path);
      if (kind === 'service') registered.services.push(def.name);
      return { ok: true };
    },
    onLog: () => {},
    ...extra,
  });
  await sandbox.start();
  await sandbox.load();
  await sandbox.activate({});
  return { sandbox, registered };
}

/* ── inline 档位 ── */

test('inline 档位明确声明自己不隔离', () => {
  assert.strictEqual(INLINE_PROFILE.isolated, false);
  assert.strictEqual(INLINE_PROFILE.crashesHost, true);
  assert.strictEqual(isInlineIsolation('inline'), true);
  assert.strictEqual(isInlineIsolation(undefined), true);
  assert.strictEqual(isInlineIsolation('worker'), false);
  assert.strictEqual(createInlineSandbox(), null);
});

/* ── worker 沙箱 ── */

test('worker：加载 + 激活 + 登记资源', async () => {
  const { sandbox, registered } = await boot(WorkerSandbox, PLUGIN);
  assert.deepStrictEqual(registered.tools.sort(), ['sb_async', 'sb_dirty', 'sb_echo']);
  assert.deepStrictEqual(registered.routes, ['/api/p/sb/status']);
  assert.deepStrictEqual(registered.services, ['sb-service']);
  await sandbox.terminate();
});

test('worker：调工具拿到纯数据', async () => {
  const { sandbox } = await boot(WorkerSandbox, PLUGIN);
  assert.deepStrictEqual(await sandbox.callTool('sb_echo', { text: 'hi' }), { echo: 'hi' });
  assert.deepStrictEqual(await sandbox.callTool('sb_async', { n: 3 }), { doubled: 6 });
  await sandbox.terminate();
});

test('worker：调 route 也走同一条通道', async () => {
  const { sandbox } = await boot(WorkerSandbox, PLUGIN);
  const r = await sandbox.callRoute('/api/p/sb/status', {});
  assert.deepStrictEqual(r, { ok: true, where: 'sandbox' });
  await sandbox.terminate();
});

test('worker：返回值不纯（含函数）→ DTO_IMPURE 拦在边界上', async () => {
  const { sandbox } = await boot(WorkerSandbox, PLUGIN);
  await assert.rejects(
    () => sandbox.callTool('sb_dirty'),
    (e) => e.hpaCode === 'DTO_IMPURE'
  );
  await sandbox.terminate();
});

test('worker：不存在的工具 → TOOL_NOT_FOUND', async () => {
  const { sandbox } = await boot(WorkerSandbox, PLUGIN);
  await assert.rejects(() => sandbox.callTool('nope'), (e) => e.hpaCode === 'TOOL_NOT_FOUND');
  await sandbox.terminate();
});

test('worker：宿主拒绝登记时，沙箱拿到 error 而不是静默成功', async () => {
  let asked = 0;
  const sandbox = new WorkerSandbox({
    pluginId: 'sandbox-demo',
    entry: PLUGIN,
    timeoutMs: 8000,
    onRegister: () => { asked += 1; return { ok: false, code: 'QUOTA_EXCEEDED', message: '满了' }; },
  });
  await sandbox.start();
  await sandbox.load();
  // 插件内部 await 了 register*，全部被拒 → 没有工具可调
  await sandbox.activate({});
  assert.ok(asked >= 3);
  await assert.rejects(() => sandbox.callTool('sb_echo'), (e) => e.hpaCode === 'TOOL_NOT_FOUND');
  await sandbox.terminate();
});

test('worker：deactivate 之后沙箱内资源清零', async (t) => {
  const { sandbox } = await boot(WorkerSandbox, PLUGIN);
  t.after(() => sandbox.terminate());
  assert.deepStrictEqual(await sandbox.deactivate(), { ok: true });
  const ping = await sandbox.ping();
  assert.deepStrictEqual(ping.tools, []);
  await sandbox.terminate();
});

test('worker：插件把自己弄死 → 调用失败但宿主活着（崩溃隔离）', async () => {
  const registered = [];
  const sandbox = new WorkerSandbox({
    pluginId: 'sandbox-crasher',
    entry: CRASHER,
    timeoutMs: 8000,
    onRegister: (kind, def) => { registered.push(def.name); return { ok: true }; },
  });
  await sandbox.start();
  await sandbox.load();
  await sandbox.activate({});
  assert.deepStrictEqual(registered, ['crash_now']);

  await assert.rejects(
    () => sandbox.callTool('crash_now'),
    (e) => ['SANDBOX_CRASHED', 'SANDBOX_TERMINATED'].includes(e.hpaCode)
  );
  assert.strictEqual(sandbox.alive, false);
  // 宿主这边还在正常跑
  assert.strictEqual(1 + 1, 2);
});

/* ── process 沙箱 ── */

test('process：完整往返（真子进程 + IPC）', async () => {
  const { sandbox, registered } = await boot(ProcessSandbox, PLUGIN);
  assert.deepStrictEqual(registered.tools.sort(), ['sb_async', 'sb_dirty', 'sb_echo']);
  assert.deepStrictEqual(await sandbox.callTool('sb_echo', { text: 'x' }), { echo: 'x' });
  await sandbox.terminate();
});

test('process：崩溃不带走宿主', async () => {
  const sandbox = new ProcessSandbox({
    pluginId: 'sandbox-crasher',
    entry: CRASHER,
    timeoutMs: 8000,
    onRegister: () => ({ ok: true }),
  });
  await sandbox.start();
  await sandbox.load();
  await sandbox.activate({});
  await assert.rejects(
    () => sandbox.callTool('crash_now'),
    (e) => ['SANDBOX_CRASHED', 'SANDBOX_TERMINATED'].includes(e.hpaCode)
  );
  assert.strictEqual(sandbox.alive, false);
});

/* ── host 集成 ── */

const workerFactory = (isolation, opts) => new WorkerSandbox(opts);

const sandboxedDescriptor = (entry, id = 'sandbox-demo') => ({
  id,
  name: '沙箱演示插件',
  version: '1.0.0',
  description: '在 worker 里跑',
  category: 'test',
  isolation: 'worker',
  capabilities: ['tool', 'route', 'service'],
  meta: { entry },
  activate() {}, // 沙箱档位下宿主不会调它（入口文件里的 activate 才会被调）
});

test('host 集成：worker 插件注册的工具能被 invokeTool 调到', async (t) => {
  const host = new Host({ logger: () => {}, sandboxFactory: workerFactory });
  t.after(() => host.deactivate('sandbox-demo'));
  const r = host.register(sandboxedDescriptor(PLUGIN));
  assert.strictEqual(r.ok, true);

  const act = await host.activate('sandbox-demo');
  assert.strictEqual(act.ok, true, JSON.stringify(act));
  assert.strictEqual(act.isolation, 'worker');
  assert.strictEqual(act.state, 'active');
  assert.ok(!act.warnings.some((w) => w.code === 'ISOLATION_FALLBACK'));

  const out = await host.invokeTool('sb_echo', { text: '跨线程' });
  assert.strictEqual(out.ok, true);
  assert.deepStrictEqual(out.value, { echo: '跨线程' });
});

test('host 集成：沙箱插件 deactivate 后工具消失、沙箱关闭', async (t) => {
  const host = new Host({ logger: () => {}, sandboxFactory: workerFactory });
  t.after(() => host.deactivate('sandbox-demo'));
  host.register(sandboxedDescriptor(PLUGIN));
  await host.activate('sandbox-demo');
  assert.ok(host.snapshot().tools.includes('sb_echo'));

  await host.deactivate('sandbox-demo');
  assert.ok(!host.snapshot().tools.includes('sb_echo'));
  assert.strictEqual(host.registry.get('sandbox-demo').state, 'registered');
});

test('host 集成：沙箱插件崩溃 → 该插件失败，宿主与别的工具都还在', async (t) => {
  const host = new Host({ logger: () => {}, sandboxFactory: workerFactory });
  t.after(async () => {
    await host.deactivate('sandbox-crasher');
    await host.deactivate('inline-ok');
  });

  // 一个同进程的可信插件，用来证明宿主没被带走
  host.register({
    id: 'inline-ok', name: '同进程插件', version: '1.0.0', capabilities: ['tool'],
    activate(ctx) { ctx.registerTool({ name: 'inline_echo', handler: () => 'alive' }); },
  });
  await host.activate('inline-ok');

  host.register(sandboxedDescriptor(CRASHER, 'sandbox-crasher'));
  const act = await host.activate('sandbox-crasher');
  assert.strictEqual(act.ok, true);

  const crash = await host.invokeTool('crash_now');
  assert.strictEqual(crash.ok, false);

  // 宿主仍然可用
  const alive = await host.invokeTool('inline_echo');
  assert.strictEqual(alive.ok, true);
  assert.strictEqual(alive.value, 'alive');
});

test('host 集成：没有沙箱工厂时仍按 inline 执行并警告（不外溢到 Stage D 之外）', async (t) => {
  const host = new Host({ logger: () => {} });
  t.after(() => host.deactivate('sandbox-demo'));
  host.register(sandboxedDescriptor(PLUGIN));
  const act = await host.activate('sandbox-demo');
  assert.ok(act.warnings.some((w) => w.code === 'ISOLATION_FALLBACK'));
});

test('host 集成：沙箱里 DTO 不纯 → invokeTool 报错而不是把函数送回宿主', async (t) => {
  const host = new Host({ logger: () => {}, sandboxFactory: workerFactory });
  t.after(() => host.deactivate('sandbox-demo'));
  host.register(sandboxedDescriptor(PLUGIN));
  await host.activate('sandbox-demo');
  const out = await host.invokeTool('sb_dirty');
  assert.strictEqual(out.ok, false);
  assert.strictEqual(out.code, ERROR_CODES.TOOL_EXEC_FAILED);
  // 边界上的具体原因在 message 里（DTO_IMPURE 由沙箱抛出后包装成工具执行失败）
  assert.match(out.message, /不能跨沙箱边界|DTO_IMPURE/);
  assert.ok(!('value' in out));
});
