// always-on-intent v2.6 审计修复回归（生命周期 / 外挂探针 / 子进程容错）：
//   H1  插件页停用后运行时必须整体释放：HPA 影子借用不占引用计数、周期任务停手、宿主服务取不到
//   M1  HPA 影子不再二次激活；没有数据目录时拒绝激活，绝不回退到系统临时目录
//   M2  已停用的外挂 .mjs 探针不 import、不跑 probe()
//   L2  Rust 引擎 / 桌面探针子进程拉不起来时只降级，不把 Core 打崩
// 运行方式：node --test test/always-on-intent-lifecycle.test.mjs

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { createFirstClassRepoPluginDescriptors } from '../src/plugins/index.mjs';
import { PluginHost } from '../src/kernel/plugin-host.mjs';
import { createHpaRuntime, loadBuiltins, bootShadowRuntime } from '../src/kernel/hpa-bootstrap.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { scanDropInSensors, createEnvProbe } from '../plugins/always-on-intent/lib/env-probe.mjs';
import { createDropInSensorRunner } from '../plugins/always-on-intent/lib/sensor-runner.mjs';
import { createRustEngineClient } from '../plugins/always-on-intent/lib/rust-client.mjs';
import { createDesktopSensor } from '../plugins/always-on-intent/lib/desktop-sensor.mjs';

const POOL = () => globalThis[Symbol.for('agentsoul.alwaysOnIntent.runtimePool.v2')] || new Map();
const AO_TIMER_MS = new Set([15_000, 5 * 60_000, 6 * 3600_000]);

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  // 后台环境探针可能还在往里写缓存，多给几次重试
  fs.rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
}

function makeFakeLlm(counter) {
  return {
    provider: 'openai',
    listProviders: () => [{ id: 'openai', name: 'OpenAI', protocol: 'openai', defaultModel: 'gpt-4o-mini', configured: true, active: true }],
    listModels: () => [{ provider: 'openai', providerName: 'OpenAI', protocol: 'openai', model: 'gpt-4o-mini', label: 'GPT-4o mini', configured: true }],
    chat: async () => {
      counter.chat += 1;
      return { text: JSON.stringify({ outreach: 'OUT_AMBIENT', tonePreset: 'gentle_short', shortMessage: '在吗' }), usage: {} };
    },
  };
}

function aoDescriptor() {
  const [desc] = createFirstClassRepoPluginDescriptors({ ids: ['always-on-intent'] });
  assert.ok(desc, 'always-on-intent 描述符必须存在');
  return desc;
}

/* ── H1：旧接线（PluginHost + HPA 影子都激活）下，插件页停用也必须真正停下来 ── */

test('H1: 主实例停用后运行时整体释放 —— HPA 借用不占引用计数、周期任务停手、取不到 llm', async () => {
  assert.equal(POOL().size, 0, '前置条件：进程内不应残留 always-on-intent 运行时');
  const tmpDataDir = makeTempDir('soul-ao-h1-');
  const counter = { chat: 0 };
  const host = new PluginHost({
    dataDir: tmpDataDir,
    config: { dataDir: tmpDataDir },
    services: { llm: makeFakeLlm(counter), store: new SessionStore(tmpDataDir) },
  });
  const desc = aoDescriptor();
  host.registerBuiltin(desc);
  // Do not let the real 15-second runtime interval race this lifecycle assertion
  // when the full gate is under load. The HPA shadow timers below are invoked manually.
  const mainIntervals = [];
  const realMainSetInterval = globalThis.setInterval;
  globalThis.setInterval = (fn, ms) => {
    const timer = { fn, ms, unref() {} };
    mainIntervals.push(timer);
    return timer;
  };
  try { await host.startAll(); }
  finally { globalThis.setInterval = realMainSetInterval; }
  assert.equal(mainIntervals.length, 3, '主实例应注册三条受管理周期任务');

  // 记下 HPA 影子登记的周期任务（HPA 的 resource.interval 直接走全局 setInterval）
  const captured = [];
  const realSetInterval = globalThis.setInterval;
  globalThis.setInterval = function patchedSetInterval(fn, ms, ...rest) {
    captured.push({ fn, ms });
    return realSetInterval(fn, ms, ...rest);
  };
  const hpa = createHpaRuntime({ sandbox: false });
  let hpaLoad;
  try {
    hpaLoad = await loadBuiltins(hpa, [desc]); // 模拟旧接线：HPA 也去激活
  } finally {
    globalThis.setInterval = realSetInterval;
  }

  try {
    assert.deepEqual(hpaLoad.failed, []);
    assert.equal(hpaLoad.loaded[0].state, 'active');
    // Allow the single non-periodic startup warm-up to finish before counting timers.
    await new Promise((r) => setTimeout(r, 2000));

    const svc = host.getService('alwaysOnIntent');
    const entry = [...POOL().values()].find((e) => e.runtime.orchestrator === svc.orchestrator);
    assert.ok(entry, '主实例运行时应在池里');
    assert.equal(entry.refCount, 1, 'HPA 借用不能占引用计数（以前这里是 2，停用只减到 1）');
    assert.ok(svc.orchestrator.getModelCatalog().models.length > 0, '主实例活着时能取到 llm');
    assert.equal(host.getPluginView('always-on-intent').counts.timers, 3);

    const hpaTimers = captured.filter((c) => AO_TIMER_MS.has(c.ms));
    assert.equal(hpaTimers.length, 3, '应捕获到 HPA 影子登记的 3 个周期任务');

    // 给周期任务真正会调的入口装计数器
    const calls = { rpc: 0, audit: 0, refresh: 0 };
    const origRpc = svc.rust.rpc;
    svc.rust.rpc = (...a) => { calls.rpc += 1; return origRpc(...a); };
    const origAudit = svc.orchestrator.runAuditIfDue;
    svc.orchestrator.runAuditIfDue = (...a) => { calls.audit += 1; return origAudit(...a); };
    const origRefresh = svc.profileSync.refresh;
    svc.profileSync.refresh = (...a) => { calls.refresh += 1; return origRefresh(...a); };

    // 借用方的周期任务由主实例负责：即便主实例还活着，影子这份也不干活（不再双份 tick）
    for (const t of hpaTimers) t.fn();
    await new Promise((r) => setImmediate(r));
    assert.deepEqual(calls, { rpc: 0, audit: 0, refresh: 0 });

    // 用户在插件页停用
    const dis = await host.disable('always-on-intent');
    assert.equal(dis.ok, true);

    assert.equal(entry.runtime.isDisposed(), true, '运行时必须被 dispose');
    assert.equal([...POOL().values()].includes(entry), false, '运行时必须移出进程池');
    assert.equal(host.getPluginView('always-on-intent').counts.timers, 0);
    await assert.rejects(() => origRpc({ cmd: 'tick_runtime', nowMs: Date.now() }), /disposed/);
    assert.equal(svc.orchestrator.getModelCatalog().models.length, 0, '停用后不能再取到 llm（不再花 token）');

    // HPA 影子那 3 个周期任务此时被触发也不能再干活
    for (const t of hpaTimers) t.fn();
    await new Promise((r) => setImmediate(r));
    assert.deepEqual(calls, { rpc: 0, audit: 0, refresh: 0 });

    // 停用后再走一遍主动信号：不能调模型
    await svc.orchestrator.handleSignal({
      triggerKind: 'stuck_bounce',
      appName: 'code.exe',
      appCategory: 'ide',
      rhythm: 'low_input_high_switch',
      dwellSec: 300,
      timeBucket: 'evening',
      untrustedTitle: 'E0502',
      nowMs: Date.now(),
    }).catch(() => {});
    assert.equal(counter.chat, 0, '停用后不能再调模型');
  } finally {
    await hpa.host.deactivate('always-on-intent').catch(() => {});
    await host.disposeAll();
    assert.equal(POOL().size, 0, 'HPA 借用方解除时不能误减/残留');
    rmDir(tmpDataDir);
  }
});

test('H1: 共同持有者（同一数据目录的两个宿主）先卸载一个时，服务改从仍活着的 ctx 取，不抓着已卸载的 ctx', async () => {
  assert.equal(POOL().size, 0, '前置条件：进程内不应残留 always-on-intent 运行时');
  const tmpDataDir = makeTempDir('soul-ao-co-');
  const mkLlm = (model) => ({
    listProviders: () => [{ id: 'p', name: 'P', protocol: 'openai', defaultModel: model, configured: true, active: true }],
    listModels: () => [{ provider: 'p', providerName: 'P', protocol: 'openai', model, label: model, configured: true }],
  });
  const desc = aoDescriptor();
  const host1 = new PluginHost({ dataDir: tmpDataDir, config: { dataDir: tmpDataDir }, services: { llm: mkLlm('m-one') } });
  const host2 = new PluginHost({ dataDir: tmpDataDir, config: { dataDir: tmpDataDir }, services: { llm: mkLlm('m-two') } });
  host1.registerBuiltin(desc);
  host2.registerBuiltin(desc);
  await host1.startAll();
  await host2.startAll();
  try {
    const svc = host1.getService('alwaysOnIntent');
    const entry = [...POOL().values()].find((e) => e.runtime.orchestrator === svc.orchestrator);
    assert.equal(entry.refCount, 2);
    const models = () => svc.orchestrator.getModelCatalog().models.map((m) => m.model);

    await host1.disable('always-on-intent');
    assert.equal(entry.refCount, 1);
    assert.equal(entry.runtime.isDisposed(), false, '还有持有者时运行时不能被释放');
    assert.deepEqual(models(), ['m-two'], '应改从仍活着的宿主取 llm');

    await host2.disable('always-on-intent');
    assert.equal(entry.runtime.isDisposed(), true);
    assert.equal(POOL().size, 0);
    assert.deepEqual(models(), []);
  } finally {
    await host1.disposeAll();
    await host2.disposeAll();
    rmDir(tmpDataDir);
  }
});

test('H1: PluginHost 上下文卸载后 ctx.getService 不再交出宿主服务', async () => {
  const fakeLlm = { marker: 'llm' };
  let captured = null;
  const host = new PluginHost({
    services: { llm: fakeLlm },
    builtinPlugins: [{
      id: 'ctx-probe',
      name: 'ctx-probe',
      version: '1.0.0',
      capabilities: [],
      activate(ctx) { captured = ctx; },
    }],
  });
  await host.startAll();
  assert.equal(captured.getService('llm'), fakeLlm);
  await host.disable('ctx-probe');
  assert.equal(captured.getService('llm'), undefined, '卸载后的 ctx 不能再取到 llm');
  assert.equal(host.getService('llm'), fakeLlm, '宿主级 getService 不受影响');
  await host.disposeAll();
});

/* ── M1：core-entry 新接线下 HPA 不再二次激活 ── */

test('M1: bootShadowRuntime 接线下 HPA 只登记 always-on-intent，不借用、不加计数，停用即释放', async () => {
  assert.equal(POOL().size, 0, '前置条件：进程内不应残留 always-on-intent 运行时');
  const tmpDataDir = makeTempDir('soul-ao-m1-');
  const host = new PluginHost({
    dataDir: tmpDataDir,
    config: { dataDir: tmpDataDir },
    services: { llm: makeFakeLlm({ chat: 0 }), store: new SessionStore(tmpDataDir) },
  });
  const desc = aoDescriptor();
  host.registerBuiltin(desc);
  await host.startAll();

  const shadow = await bootShadowRuntime({ config: { dataDir: tmpDataDir }, env: {}, pluginHost: host, builtinPlugins: [desc] });
  try {
    assert.ok(shadow);
    assert.deepEqual(shadow.load.failed, []);
    assert.deepEqual(shadow.load.loaded.map((p) => [p.id, p.state]), [['always-on-intent', 'registered']]);
    const entries = [...POOL().values()];
    assert.equal(entries.length, 1);
    assert.equal(entries[0].refCount, 1);
    assert.equal(shadow.rt.host.registry.get('always-on-intent').registered.timers, 0);

    await host.disable('always-on-intent');
    assert.equal(POOL().size, 0, '停用后运行时立即释放');
    assert.equal(entries[0].runtime.isDisposed(), true);
  } finally {
    await host.disposeAll();
    rmDir(tmpDataDir);
  }
});

test('M1: HPA 独立激活、既无数据目录也无主实例可借 → 拒绝激活，不回退系统临时目录', async () => {
  assert.equal(POOL().size, 0, '前置条件：进程内不应残留 always-on-intent 运行时');
  const eph = path.join(os.tmpdir(), 'agentsoul-always-on-intent-ephemeral');
  const existedBefore = fs.existsSync(eph);

  const rt = createHpaRuntime({ sandbox: false });
  try {
    const res = await loadBuiltins(rt, [aoDescriptor()]);
    assert.equal(res.loaded.length, 0);
    assert.equal(res.failed.length, 1);
    assert.equal(res.failed[0].id, 'always-on-intent');
    assert.equal(res.failed[0].code, 'PLUGIN_ACTIVATE_FAILED');
    assert.match(res.failed[0].message, /缺少数据目录/);
    assert.equal(POOL().size, 0, '失败时不能留下运行时');
    if (!existedBefore) assert.equal(fs.existsSync(eph), false, '不能在系统临时目录建 ephemeral 数据目录');
  } finally {
    // 万一被激活了（回归），也要收掉，别让后台运行时拖住测试进程
    for (const rec of rt.host.registry.all()) await rt.host.deactivate(rec.id).catch(() => {});
    if (!existedBefore) rmDir(eph);
  }
});

/* ── M2：停用的外挂 .mjs 探针不 import、不跑 probe() ── */

function writeCountingSensor(file, counterKey, sensorKey) {
  fs.writeFileSync(file, [
    `const c = (globalThis[${JSON.stringify(counterKey)}] ||= { imports: 0, probes: 0 });`,
    'c.imports += 1;',
    `export const meta = { sensorKey: ${JSON.stringify(sensorKey)}, label: '计数探针', domain: 'task', supportedTriggerKinds: ['sensor:count_ping'], supportedTags: ['count'] };`,
    'export async function probe() { c.probes += 1; return { available: true, liveSample: "ok" }; }',
    '',
  ].join('\n'), 'utf8');
}

function bumpMtime(file, stepSec) {
  const t = new Date(Date.now() + stepSec * 1000);
  fs.utimesSync(file, t, t); // 换个 mtime → 换个 import URL，若再 import 必然重新执行顶层代码
}

test('M2: scanDropInSensors —— 已停用的脚本不 import、不 probe；旧状态没记文件名时补记，下次起不再 import', async () => {
  const dir = makeTempDir('soul-ao-m2-');
  const sensorsDir = path.join(dir, 'sensors');
  fs.mkdirSync(sensorsDir, { recursive: true });
  const counterKey = `__aoM2_${process.pid}_${Date.now()}`;
  const file = path.join(sensorsDir, 'my_probe.mjs');
  writeCountingSensor(file, counterKey, 'custom_count_key'); // sensorKey 故意和文件名不同
  try {
    // 启用：import 一次、probe 一次
    let r = await scanDropInSensors({ sensorsDir, registryState: {} });
    assert.deepEqual(globalThis[counterKey], { imports: 1, probes: 1 });
    assert.equal(r.loadedModules.length, 1);

    // 新格式状态（带文件名）：完全不碰脚本
    bumpMtime(file, 10);
    const stateNew = { custom_count_key: { enabled: false, fileName: 'my_probe.mjs' } };
    r = await scanDropInSensors({ sensorsDir, registryState: stateNew });
    assert.deepEqual(globalThis[counterKey], { imports: 1, probes: 1 }, '停用的脚本不能被 import / probe');
    assert.equal(r.loadedModules.length, 0);
    const d = r.descriptors.find((x) => x.sensorKey === 'custom_count_key');
    assert.ok(d, '停用的探针仍要出现在清单里，方便重新启用');
    assert.equal(d.enabled, false);
    assert.equal(d.available, false);
    assert.equal(d.fileName, 'my_probe.mjs');
    assert.equal(r.registryChanged, false);

    // 旧格式状态（只按 sensorKey 记、没记文件名）：这次只能 import 认出来，但不 probe，并补记文件名
    bumpMtime(file, 20);
    const stateOld = { custom_count_key: { enabled: false } };
    r = await scanDropInSensors({ sensorsDir, registryState: stateOld });
    assert.deepEqual(globalThis[counterKey], { imports: 2, probes: 1 }, '旧状态下不能再跑 probe()');
    assert.equal(r.loadedModules.length, 0);
    assert.equal(r.registryChanged, true);
    assert.equal(stateOld.custom_count_key.fileName, 'my_probe.mjs');

    // 补记之后：不再 import
    bumpMtime(file, 30);
    r = await scanDropInSensors({ sensorsDir, registryState: stateOld });
    assert.deepEqual(globalThis[counterKey], { imports: 2, probes: 1 });
    assert.equal(r.descriptors.find((x) => x.sensorKey === 'custom_count_key').label, '计数探针');
  } finally {
    delete globalThis[counterKey];
    rmDir(dir);
  }
});

test('M2: createEnvProbe.setSensorEnabled 停用时记下文件名，之后扫描不再执行脚本；重新启用恢复', async () => {
  const dir = makeTempDir('soul-ao-m2b-');
  const pluginDataDir = path.join(dir, 'data');
  const sensorsDir = path.join(pluginDataDir, 'sensors');
  fs.mkdirSync(sensorsDir, { recursive: true });
  const counterKey = `__aoM2b_${process.pid}_${Date.now()}`;
  const file = path.join(sensorsDir, 'probe_b.mjs');
  writeCountingSensor(file, counterKey, 'custom_b_key');
  try {
    const probe = createEnvProbe({ dataDir: '', pluginDataDir, builtinSensorsDir: '', log: () => {} });
    await probe.probe(true);
    assert.deepEqual(globalThis[counterKey], { imports: 1, probes: 1 });

    await probe.setSensorEnabled('custom_b_key', false);
    assert.deepEqual(globalThis[counterKey], { imports: 1, probes: 1 }, '停用那一刻也不能再 probe');
    const saved = JSON.parse(fs.readFileSync(path.join(pluginDataDir, 'sensor-registry-state.json'), 'utf8'));
    assert.equal(saved.custom_b_key.enabled, false);
    assert.equal(saved.custom_b_key.fileName, 'probe_b.mjs');

    bumpMtime(file, 10);
    const cat = await probe.rescan();
    assert.deepEqual(globalThis[counterKey], { imports: 1, probes: 1 }, '停用后改了文件也不能被 import');
    const d = cat.availableSensors.find((s) => s.sensorKey === 'custom_b_key');
    assert.equal(d.enabled, false);
    assert.equal(d.available, false);
    assert.equal(probe.getLoadedModules().length, 0);

    await probe.setSensorEnabled('custom_b_key', true);
    assert.deepEqual(globalThis[counterKey], { imports: 2, probes: 2 }, '重新启用后照常加载');
    assert.equal(probe.getLoadedModules().length, 1);
  } finally {
    delete globalThis[counterKey];
    rmDir(dir);
  }
});

test('H1: 外挂探针 runner dispose 之后 reload 不再拉起脚本', () => {
  let started = 0;
  const runner = createDropInSensorRunner({ sensorsDir: '', isPaused: () => false });
  const mods = [{
    desc: { sensorKey: 'x_probe', enabled: true, available: true, supportedTriggerKinds: ['sensor:x'], pollIntervalMs: 60_000 },
    mod: { start() { started += 1; }, poll() {} },
  }];
  assert.equal(runner.reload(mods), 1);
  runner.dispose();
  assert.equal(runner.reload(mods), 0);
  assert.equal(started, 1);
  assert.equal(runner.activeCount(), 0);
});

/* ── L2：子进程 error 事件 ── */

test('L2: Rust 引擎拉不起来（ENOENT）时不炸进程，自动降级到 JS 兼容引擎接手 RPC', async () => {
  const dir = makeTempDir('soul-ao-l2-');
  const savedEnv = process.env.ALWAYS_ON_ENGINE_BIN;
  delete process.env.ALWAYS_ON_ENGINE_BIN;
  const fakeBin = path.join(dir, process.platform === 'win32' ? 'fake-engine.exe' : 'fake-engine');
  fs.writeFileSync(fakeBin, 'not a binary');
  const logs = [];
  const client = createRustEngineClient({ binPath: fakeBin, dataDir: path.join(dir, 'engine'), log: (m) => logs.push(String(m)) });
  fs.rmSync(fakeBin); // 解析时还在、拉起时已不在 → spawn 以 'error' 事件报 ENOENT
  try {
    // 排队中的这次 RPC 由 JS 兼容引擎接手（成功与否取决于命令本身），关键是不炸进程
    await client.rpc({ cmd: 'status' }, 5000).catch(() => {});
    assert.equal(client.info().backend, 'js_fallback');
    assert.ok(logs.some((m) => m.includes('降级')), '应记一条降级日志');

    // 之后的 RPC 直接走兼容引擎
    const st = await client.rpc({ cmd: 'status' }, 5000);
    assert.ok(st && typeof st === 'object');
  } finally {
    await client.dispose();
    if (savedEnv === undefined) delete process.env.ALWAYS_ON_ENGINE_BIN;
    else process.env.ALWAYS_ON_ENGINE_BIN = savedEnv;
    rmDir(dir);
  }
});

test('L2: 桌面探针 powershell 拉不起来时不炸进程，只标记降级', { skip: process.platform !== 'win32' }, async () => {
  const savedPath = process.env.PATH;
  process.env.PATH = path.join(os.tmpdir(), 'agentsoul-no-such-bin-dir');
  let sensor = null;
  try {
    sensor = createDesktopSensor({ enabled: true, log: () => {} });
    for (let i = 0; i < 40 && !sensor.getHealth().degraded; i++) {
      await new Promise((r) => setTimeout(r, 50));
    }
    const h = sensor.getHealth();
    assert.equal(h.degraded, true);
    assert.equal(h.running, false);
    assert.match(String(h.lastError), /ENOENT|spawn/);
    assert.match(String(sensor.getNote()), /降级/);
  } finally {
    process.env.PATH = savedPath;
    if (sensor) sensor.dispose();
  }
});
