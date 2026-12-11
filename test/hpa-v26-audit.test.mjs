// HPA v2.6 审计修复回归：
//   M7  沙箱协议错误路径（SANDBOX_CODES 本地绑定）—— 普通异常要回真实错误，而不是等到 SANDBOX_TIMEOUT
//   L1  商店 install / upgrade 返回无效结果时错误码有定义（契约里没有 INTERNAL_ERROR）
//   M1  A 档影子运行时守旧 host 的开关：plugins.enabled=false 不建、停用的不 import、已托管的只登记不激活
// 运行方式：node --test test/hpa-v26-audit.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { toErrorPayload, ackErr, SANDBOX_CODES } from '../src/hpa/sandbox/protocol.mjs';
import { createRuntime } from '../src/hpa/sandbox/runtime.mjs';
import { WorkerSandbox } from '../src/hpa/sandbox/worker.mjs';
import { Host } from '../src/hpa/host.mjs';
import { ERROR_CODES } from '../src/hpa/contract.mjs';
import { bootShadowRuntime, loadBuiltins, createHpaRuntime } from '../src/kernel/hpa-bootstrap.mjs';
import { PluginHost } from '../src/kernel/plugin-host.mjs';

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

/* ── M7：沙箱协议错误路径 ── */

test('M7: toErrorPayload / ackErr 对没有错误码的普通异常给出 SANDBOX_OP_FAILED（不再 ReferenceError）', () => {
  assert.equal(SANDBOX_CODES.SANDBOX_OP_FAILED, 'SANDBOX_OP_FAILED');
  assert.deepEqual(toErrorPayload(new Error('boom')), { code: 'SANDBOX_OP_FAILED', message: 'boom' });
  assert.deepEqual(toErrorPayload('plain'), { code: 'SANDBOX_OP_FAILED', message: 'plain' });
  assert.deepEqual(toErrorPayload(new Error('x'), 'SANDBOX_CRASHED'), { code: 'SANDBOX_CRASHED', message: 'x' });
  assert.equal(ackErr(1).error.code, 'SANDBOX_OP_FAILED');
});

test('M7: 沙箱运行时遇到普通异常时照常回 ack（错误路径不再自己炸掉）', async () => {
  const posted = [];
  const rt = createRuntime({ post: (m) => posted.push(m) });
  await rt.handle({ t: 'op', id: 7, op: 'no-such-op' });
  assert.equal(posted.length, 1);
  assert.equal(posted[0].id, 7);
  assert.equal(posted[0].ok, false);
  assert.equal(posted[0].error.code, 'SANDBOX_OP_FAILED');
  assert.match(posted[0].error.message, /未知操作/);
});

test('M7: worker 沙箱里工具抛普通异常 → 宿主拿到真实错误，而不是 SANDBOX_TIMEOUT', async (t) => {
  const dir = makeTempDir('hpa-m7-');
  const entry = path.join(dir, 'm7-thrower.mjs');
  fs.writeFileSync(entry, [
    'export default {',
    "  id: 'm7-thrower',",
    "  capabilities: ['tool'],",
    '  async activate(ctx) {',
    "    await ctx.registerTool({ name: 'm7_throw', handler: () => { throw new Error('m7 真实错误'); } });",
    '  },',
    '};',
    '',
  ].join('\n'), 'utf8');

  const sandbox = new WorkerSandbox({
    pluginId: 'm7-thrower',
    entry,
    timeoutMs: 4000,
    onRegister: () => ({ ok: true }),
    onLog: () => {},
  });
  t.after(async () => {
    await sandbox.terminate();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  await sandbox.start();
  await sandbox.load();
  await sandbox.activate({});

  const t0 = Date.now();
  await assert.rejects(
    () => sandbox.callTool('m7_throw', {}),
    (e) => {
      assert.equal(e.hpaCode, 'SANDBOX_OP_FAILED', `应拿到真实错误码，实际 ${e.hpaCode}：${e.message}`);
      assert.match(e.message, /m7 真实错误/);
      return true;
    }
  );
  assert.ok(Date.now() - t0 < 3000, '应立即失败，而不是等到超时');
  assert.equal(sandbox.alive, true, '一次工具异常不该把沙箱弄死');
});

/* ── L1：商店钩子错误码 ── */

test('L1: 商店 install / upgrade 返回无效结果时，错误码是契约里有定义的 SERVICE_UNAVAILABLE', async () => {
  const host = new Host({ logger: () => {} });
  host.register({
    id: 'l1-demo',
    name: 'L1 Demo',
    version: '1.0.0',
    capabilities: ['tool'],
    activate(ctx) { ctx.registerTool({ name: 'l1.ping', handler: () => 'pong' }); },
  });
  await host.activate('l1-demo');
  host.registerStoreProvider({
    async install() { return {}; },
    async upgrade() { return null; },
  });

  const inst = await host.installPlugin({ pkg: 'whatever' });
  assert.equal(inst.ok, false);
  assert.ok(inst.code, '错误码不能是 undefined');
  assert.equal(inst.code, ERROR_CODES.SERVICE_UNAVAILABLE);

  const up = await host.upgradePlugin('l1-demo', { version: '2.0.0' });
  assert.equal(up.ok, false);
  assert.ok(up.code, '错误码不能是 undefined');
  assert.equal(up.code, ERROR_CODES.SERVICE_UNAVAILABLE);
  assert.equal(up.pluginId, 'l1-demo');

  // 失败的升级不影响原插件
  assert.equal((await host.invokeTool('l1.ping')).value, 'pong');
  await host.deactivate('l1-demo');
});

/* ── M1：A 档影子运行时守开关、只观测 ── */

function makeTimerPlugin(id, counter) {
  return {
    id,
    name: id,
    version: '1.0.0',
    capabilities: ['timer'],
    activate(ctx) {
      counter.activations += 1;
      ctx.setInterval(() => { counter.ticks += 1; }, 60_000);
    },
  };
}

test('M1: loadBuiltins 默认行为不变（不传策略时照常激活）', async (t) => {
  const counter = { activations: 0, ticks: 0 };
  const rt = createHpaRuntime({ logger: () => {} });
  t.after(() => rt.host.deactivate('m1-default'));
  const res = await loadBuiltins(rt, [makeTimerPlugin('m1-default', counter)]);
  assert.deepEqual(res.failed, []);
  assert.deepEqual(res.skipped, []);
  assert.equal(res.loaded[0].state, 'active');
  assert.equal(counter.activations, 1);
});

test('M1: plugins.enabled=false 或 AGENTSOUL_HPA=off 时影子运行时整个不建', async () => {
  const counter = { activations: 0, ticks: 0 };
  const desc = makeTimerPlugin('m1-off', counter);

  const off1 = await bootShadowRuntime({ config: { plugins: { enabled: false } }, builtinPlugins: [desc], env: {} });
  assert.equal(off1, null);
  const off2 = await bootShadowRuntime({ config: {}, builtinPlugins: [desc], env: { AGENTSOUL_HPA: 'OFF' } });
  assert.equal(off2, null);
  assert.equal(counter.activations, 0, '总开关关着时 HPA 不能激活任何插件');
});

test('M1: 旧 host 已托管的只登记不激活、被停用的连模块都不 import、旧 host 不认识的照常激活', async (t) => {
  const dir = makeTempDir('hpa-m1-');
  const importFlag = `__hpaM1Imported_${process.pid}_${Date.now()}`;
  const disabledEntry = path.join(dir, 'm1-disabled-entry.mjs');
  fs.writeFileSync(disabledEntry, [
    `globalThis[${JSON.stringify(importFlag)}] = true;`,
    'export function activate() {}',
    '',
  ].join('\n'), 'utf8');

  const managed = { activations: 0, ticks: 0 };
  const unmanaged = { activations: 0, ticks: 0 };
  const managedDesc = makeTimerPlugin('m1-managed', managed);
  const unmanagedDesc = makeTimerPlugin('m1-unmanaged', unmanaged);
  const disabledDesc = {
    id: 'm1-disabled',
    name: 'm1-disabled',
    version: '1.0.0',
    capabilities: ['tool'],
    entryPath: disabledEntry,
  };

  const views = {
    'm1-managed': { id: 'm1-managed', enabled: true, status: 'active' },
    'm1-disabled': { id: 'm1-disabled', enabled: false, status: 'disabled' },
  };
  const pluginHost = { getPluginView: (id) => views[id] || null };

  const shadow = await bootShadowRuntime({
    config: {},
    env: {},
    pluginHost,
    builtinPlugins: [managedDesc, disabledDesc, unmanagedDesc],
  });
  t.after(async () => {
    for (const rec of shadow.rt.host.registry.all()) await shadow.rt.host.deactivate(rec.id);
    delete globalThis[importFlag];
    fs.rmSync(dir, { recursive: true, force: true });
  });

  assert.ok(shadow && shadow.rt && shadow.load);
  assert.deepEqual(shadow.load.failed, []);
  assert.deepEqual(shadow.load.skipped, [{ id: 'm1-disabled', reason: 'disabled' }]);

  // 停用的：不登记、不 import
  assert.equal(shadow.rt.host.registry.get('m1-disabled'), null);
  assert.equal(globalThis[importFlag], undefined, '停用插件的入口模块不该被 import');

  // 已托管的：只登记，不激活、不起定时器
  const managedRec = shadow.rt.host.registry.get('m1-managed');
  assert.equal(managedRec.state, 'registered');
  assert.equal(managedRec.registered.timers, 0);
  assert.equal(managed.activations, 0, '旧 host 已托管的插件不能在 HPA 里再激活一次');

  // 旧 host 不认识的：照常激活
  const byId = Object.fromEntries(shadow.load.loaded.map((p) => [p.id, p.state]));
  assert.deepEqual(byId, { 'm1-managed': 'registered', 'm1-unmanaged': 'active' });
  assert.equal(unmanaged.activations, 1);
});

test('M1: 接真 PluginHost —— 每个内置插件只被激活一次，插件页停用的 HPA 也不装', async (t) => {
  const a = { activations: 0, ticks: 0 };
  const b = { activations: 0, ticks: 0 };
  const descA = makeTimerPlugin('m1-real-a', a);
  const descB = makeTimerPlugin('m1-real-b', b);
  const pluginHost = new PluginHost({ builtinPlugins: [descA, descB] });
  await pluginHost.startAll();
  await pluginHost.disable('m1-real-b');
  assert.equal(a.activations, 1);
  assert.equal(b.activations, 1);

  const shadow = await bootShadowRuntime({ config: {}, env: {}, pluginHost, builtinPlugins: [descA, descB] });
  t.after(async () => {
    for (const rec of shadow.rt.host.registry.all()) await shadow.rt.host.deactivate(rec.id);
    await pluginHost.disposeAll();
  });

  assert.equal(a.activations, 1, '影子运行时不能把旧 host 已激活的插件再激活一遍');
  assert.equal(b.activations, 1, '插件页停用的插件 HPA 也不能激活');
  assert.deepEqual(shadow.load.loaded.map((p) => [p.id, p.state]), [['m1-real-a', 'registered']]);
  assert.deepEqual(shadow.load.skipped.map((s) => s.id), ['m1-real-b']);
  assert.equal(pluginHost.getPluginView('m1-real-a').counts.timers, 1, '定时器只有旧 host 那一份');
});
