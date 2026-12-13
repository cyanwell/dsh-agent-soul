import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { EventEmitter } from 'node:events';

import { EventBus } from '../src/events/bus.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { handleHarnessApi } from '../src/harness/http.mjs';
import { registerPtcTools, PTC_ON_DEMAND_MANUAL_NOTE } from '../src/harness/ptc-tool.mjs';
import { runPtcScript } from '../src/harness/ptc-runtime.mjs';
import { registerSoulToolsBridge } from '../src/harness/soul-tools-bridge.mjs';
import { BUILTIN_PRESETS, createPresetStore } from '../src/harness/presets.mjs';

import * as alwaysOnPlugin from '../plugins/always-on-intent/index.mjs';
import { createJsEngineFallback } from '../plugins/always-on-intent/lib/js-engine-fallback.mjs';
import { createEmotionEngine } from '../plugins/always-on-intent/lib/emotion-engine.mjs';

function makeTmpDir(prefix = 'agentsoul-v320-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function createFakePluginCtx({ dataDir, pluginDataDir, bus, store, llm }) {
  const routes = [];
  const tools = new Map();
  const services = new Map();
  if (bus) services.set('bus', bus);
  if (store) services.set('store', store);
  if (llm) services.set('llm', llm);
  const timers = [];
  const disposers = [];
  const tailProviders = [];

  return {
    dataDir,
    pluginDataDir,
    config: { dataDir, pluginDataDir },
    meta: { id: 'always-on-intent' },
    log: () => {},
    getService: (name) => services.get(name) || null,
    registerService: (name, impl) => services.set(name, impl),
    registerRoute: (method, routePath, handler) => routes.push({ method, routePath, handler }),
    registerTool: (def) => tools.set(def.name, def),
    registerMcpTool: () => {},
    registerTailProvider: (p) => tailProviders.push(p),
    setInterval: (fn, ms) => {
      const h = setInterval(fn, ms);
      if (h.unref) h.unref();
      timers.push(h);
      return h;
    },
    clearInterval: (h) => clearInterval(h),
    onDispose: (fn) => disposers.push(fn),
    _routes: routes,
    _tools: tools,
    _services: services,
    _tailProviders: tailProviders,
    async _dispose() {
      for (const h of timers) clearInterval(h);
      for (const fn of disposers) await fn();
    },
  };
}

function invokeHttpHandler(handler, method, pathname, body = null) {
  return new Promise((resolve, reject) => {
    const req = new EventEmitter();
    req.method = method;
    req.url = pathname;
    req.headers = { 'content-type': 'application/json' };
    req.socket = { remoteAddress: '127.0.0.1' };

    let statusCode = 200;
    const chunks = [];
    const res = {
      writableEnded: false,
      headersSent: false,
      writeHead(code) {
        statusCode = code;
        this.headersSent = true;
      },
      write(chunk) {
        chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk)));
      },
      end(chunk) {
        if (chunk) chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk)));
        this.writableEnded = true;
        const raw = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(raw); } catch {}
        resolve({ status: statusCode, raw, json });
      },
    };

    Promise.resolve(handler(req, res, { pathname })).catch(reject);
    setImmediate(() => {
      if (body !== null && method !== 'GET' && method !== 'HEAD') {
        req.emit('data', Buffer.from(JSON.stringify(body), 'utf8'));
      }
      req.emit('end');
    });
  });
}

function waitMs(ms) {
  return new Promise((r) => setTimeout(r, ms));
}

// ============================================================================
// PART 1: Always-On Intent v2.5 情绪认知闭环（含冷启动 / 脏空库迁移 / 采样 / 锁池 / 对话演化）
// ============================================================================

test('1. JS Fallback 引擎首次启动对齐 Rust Rulebook::seed_default 自动种下 3 条种子规则', async () => {
  const dir = makeTmpDir('v320-seed-');
  try {
    const eng = createJsEngineFallback({ dataDir: dir });
    const rb = await eng.rpc({ cmd: 'get_rulebook' });
    assert.equal(rb.version, 1);
    assert.equal(rb.rules.length, 3);
    assert.deepEqual(
      rb.rules.map((r) => r.id),
      ['rb_seed_stuck', 'rb_seed_leisure', 'rb_seed_download']
    );
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('2. Always-On Intent 首次冷启动自动生成 4 条规则 + 3 条非静默情绪池 + initialized=true + sensorEnabled=true', async () => {
  const tmp = makeTmpDir('v320-autoboot-');
  const pluginDataDir = path.join(tmp, 'plugins', 'always-on-intent', 'data');
  const bus = new EventBus();
  const ctx = createFakePluginCtx({ dataDir: tmp, pluginDataDir, bus });

  try {
    await alwaysOnPlugin.activate(ctx);
    const svc = ctx._services.get('alwaysOnIntent');
    assert.ok(svc && svc.orchestrator);

    // 显式等待自动冷启动完成（或由 warmupTimer 自动触发）
    await svc.orchestrator.ensureAutoBootstrap();
    const status = await svc.orchestrator.getFullStatus();

    assert.equal(status.initialized, true);
    assert.equal(status.autoBootstrapped, true);
    assert.equal(status.sensorEnabled, true);
    assert.equal(status.settings.initialized, true);
    assert.equal(status.settings.sensorEnabled, true);
    assert.equal(status.rulebook.rules.length, 4);
    assert.equal(status.rules.length, 4);

    // 4 条规则中 1 条为 OUT_SILENT（dnd），3 条为非静默 -> 3 条有效情绪池
    const poolKeys = Object.keys(status.emotion.effectiveRulePools);
    assert.equal(poolKeys.length, 3);
    assert.equal(fs.existsSync(path.join(pluginDataDir, 'plugin-settings.json')), true);

    // 验证用户若主动切换 manual_direct，重启后绝不覆盖用户意志
    await svc.orchestrator.applyInitProfile({ preset: 'manual_direct', dndCategories: ['game'] });
    const afterManual = await svc.orchestrator.getFullStatus();
    assert.equal(afterManual.settings.preset, 'manual_direct');
    const skipRes = await svc.orchestrator.ensureAutoBootstrap();
    assert.equal(skipRes.skipped, 'settings_exists');
  } finally {
    await ctx._dispose();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('3. 存量 83 字节脏空 rulebook.json（无 plugin-settings.json）升级后自动复苏为 4 条规则 + 3 条情绪池', async () => {
  const tmp = makeTmpDir('v320-dirty-empty-');
  const pluginDataDir = path.join(tmp, 'plugins', 'always-on-intent', 'data');
  const engineDir = path.join(pluginDataDir, 'engine');
  fs.mkdirSync(engineDir, { recursive: true });

  // 模拟生产库里已经落盘的 83 字节空 rulebook.json，且无 plugin-settings.json
  const dirtyEmpty = JSON.stringify({
    schema: 'agent-soul/always-on-rulebook/v2.2',
    version: 1,
    rules: [],
  });
  fs.writeFileSync(path.join(engineDir, 'rulebook.json'), dirtyEmpty, 'utf8');
  assert.equal(fs.existsSync(path.join(pluginDataDir, 'plugin-settings.json')), false);

  const bus = new EventBus();
  const ctx = createFakePluginCtx({ dataDir: tmp, pluginDataDir, bus });
  try {
    await alwaysOnPlugin.activate(ctx);
    const svc = ctx._services.get('alwaysOnIntent');
    const bootRes = await svc.orchestrator.ensureAutoBootstrap();
    assert.equal(bootRes.ok, true);
    assert.equal(bootRes.bootstrapped, true);

    const status = await svc.orchestrator.getFullStatus();
    assert.equal(status.initialized, true);
    assert.equal(status.autoBootstrapped, true);
    assert.equal(status.sensorEnabled, true);
    assert.equal(status.rulebook.rules.length, 4);
    assert.equal(Object.keys(status.emotion.effectiveRulePools).length, 3);
  } finally {
    await ctx._dispose();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('4. desktop-sample 空体即时探测（零假绿）+ 模拟样本注入（绕过 paused）', async () => {
  const tmp = makeTmpDir('v320-sensor-');
  const pluginDataDir = path.join(tmp, 'plugins', 'always-on-intent', 'data');
  const ctx = createFakePluginCtx({ dataDir: tmp, pluginDataDir });
  try {
    await alwaysOnPlugin.activate(ctx);
    const svc = ctx._services.get('alwaysOnIntent');
    const handler = ctx._routes[0].handler;

    // 先暂停长驻传感器，验证手动采样与模拟样本都不受 paused 假绿影响
    svc.sensor.setPaused(true);
    assert.equal(svc.sensor.isPaused(), true);

    // 4a. 空体 {} 即时探测：必须要么真抓到非空 processName (ok:true, probed:true)，要么显式报错 (ok:false, snapshot:null)，绝不允许 ok:true && snapshot:null 假绿！
    const probeRes = await invokeHttpHandler(handler, 'POST', '/api/p/always-on-intent/desktop-sample', {});
    assert.ok(probeRes.json && typeof probeRes.json === 'object');
    if (probeRes.json.ok) {
      assert.equal(probeRes.status, 200);
      assert.equal(probeRes.json.probed, true);
      assert.ok(probeRes.json.snapshot && typeof probeRes.json.snapshot.processName === 'string' && probeRes.json.snapshot.processName.length > 0);
    } else {
      assert.equal(probeRes.status, 422);
      assert.equal(probeRes.json.probed, false);
      assert.equal(probeRes.json.snapshot, null);
      assert.ok(String(probeRes.json.error || '').includes('窗口句柄') || String(probeRes.json.error || '').includes('采样'));
    }

    // 4b. 模拟样本注入（paused=true 时依然更新并返回真实快照）
    const simRes = await invokeHttpHandler(handler, 'POST', '/api/p/always-on-intent/desktop-sample', {
      processName: 'Code.exe',
      title: 'src/harness/ptc-runtime.mjs - Visual Studio Code',
      idleSec: 8,
    });
    assert.equal(simRes.status, 200);
    assert.equal(simRes.json.ok, true);
    assert.equal(simRes.json.simulated, true);
    assert.equal(simRes.json.snapshot.processName, 'code.exe');
    assert.equal(simRes.json.snapshot.appCategory, 'ide');
  } finally {
    await ctx._dispose();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('5. toggleRulePoolLock 直接锁定默认规则情绪池成功（零 400）并固化落盘', async () => {
  const tmp = makeTmpDir('v320-lock-pool-');
  const pluginDataDir = path.join(tmp, 'plugins', 'always-on-intent', 'data');
  const ctx = createFakePluginCtx({ dataDir: tmp, pluginDataDir });
  try {
    await alwaysOnPlugin.activate(ctx);
    const svc = ctx._services.get('alwaysOnIntent');
    await svc.orchestrator.ensureAutoBootstrap();
    const handler = ctx._routes[0].handler;

    const targetRuleId = 'rb_init_ide_stuck_l2';
    // 锁定前 state.ruleEmotionPools 中尚未有该规则的自定义记录
    const before = await svc.orchestrator.getFullStatus();
    assert.equal(before.emotion.ruleEmotionPools[targetRuleId], undefined);
    assert.equal(before.emotion.effectiveRulePools[targetRuleId].source, 'profile_default');

    // 直接点击锁定默认情绪池 -> 200 OK + 自动固化为 user_locked_default
    const lockRes = await invokeHttpHandler(handler, 'POST', '/api/p/always-on-intent/emotion/rule-pool/toggle-lock', {
      ruleId: targetRuleId,
      locked: true,
    });
    assert.equal(lockRes.status, 200);
    assert.equal(lockRes.json.ok, true);
    assert.equal(lockRes.json.pool.locked, true);
    assert.equal(lockRes.json.pool.source, 'user_locked_default');
    assert.equal(lockRes.json.emotion.effectiveRulePools[targetRuleId].locked, true);
  } finally {
    await ctx._dispose();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('6. 真实对话流（AgentLoop.turn -> EventBus -> Orchestrator -> EmotionEngine）连续情绪演化 + SSE 广播 + 顶层字段契约', async () => {
  const tmp = makeTmpDir('v320-emo-loop-');
  const pluginDataDir = path.join(tmp, 'plugins', 'always-on-intent', 'data');
  const bus = new EventBus();
  const store = new SessionStore(path.join(tmp, 'sessions'));
  const tools = new ToolRegistry();
  const fakeLlm = {
    provider: 'mock',
    protocol: 'openai',
    model: 'mock-model',
    async chatRetry() {
      return { text: '[e:happy] 太棒了，测试终于全部跑通啦！', toolCalls: [] };
    },
  };
  const loop = new AgentLoop({ store, llm: fakeLlm, tools, config: { dataDir: tmp } });
  loop.__bus = bus;

  const ctx = createFakePluginCtx({ dataDir: tmp, pluginDataDir, bus, store, llm: fakeLlm });
  try {
    await alwaysOnPlugin.activate(ctx);
    const svc = ctx._services.get('alwaysOnIntent');
    await svc.orchestrator.ensureAutoBootstrap();

    // 挂载一个虚拟 SSE 客户端捕获实时推送的 emotion 事件
    const sseEvents = [];
    const fakeSseRes = {
      writableEnded: false,
      destroyed: false,
      write(chunk) { sseEvents.push(String(chunk)); },
    };
    svc.orchestrator.addSseClient(fakeSseRes);

    // 跑一轮真实 AgentLoop.turn()
    const sess = store.create(tmp, null);
    store.append(sess.id, 'user', { text: '哈哈好耶，刚才那个难题终于搞定了！' });
    const turnRes = await loop.turn(sess.id);
    assert.ok(turnRes.text.includes('太棒了'));

    // 等待微任务/总线广播落盘
    await waitMs(40);
    const snap = (await svc.orchestrator.getFullStatus()).emotion;
    assert.equal(snap.dominantEmotion, 'happy');
    assert.ok(snap.moodValence > 0.3, `expected moodValence > 0.3, got ${snap.moodValence}`);
    assert.ok(snap.moodArousal > 0.35, `expected moodArousal > 0.35, got ${snap.moodArousal}`);
    assert.equal(snap.liveState.dominantEmotion, 'happy');
    assert.ok(Array.isArray(snap.emotionTimeline) && snap.emotionTimeline.length >= 1);
    assert.ok(sseEvents.some((chunk) => chunk.includes('event: emotion') && chunk.includes('"dominantEmotion":"happy"')));

    // 验证时间衰减 + 工程语境回归 think
    const tLater = Date.now() + 120_000;
    const engObs = svc.emotionEngine.observeConversationTurn({
      sessionId: sess.id,
      userText: '帮我看一下 src/agent/loop.mjs 里 Error: E0402 的排查思路',
      assistantText: '我们先分析一下源码调用栈与边界条件。',
      nowMs: tLater,
    });
    assert.equal(engObs.ok, true);
    assert.equal(engObs.liveState.dominantEmotion, 'think');
    assert.ok(engObs.liveState.moodValence < snap.moodValence, '经过 120s 衰减 + 工程冷静语境，valence 应显著回落');

    // 验证普通会话走 onSessionTailHook：只读情绪观测且绝不返回侵入性尾注
    const tailNote = await svc.orchestrator.onSessionTailHook({
      sessionId: 'normal_chat_session_xyz',
      latestUserText: '哎呀今天有点困了',
    });
    assert.equal(tailNote, null);
  } finally {
    await ctx._dispose();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ============================================================================
// PART 2: 按需增强版 PTC 引擎（双层沙箱 / 并发 / Checkpoint / Abort / 守卫 / 五重熔断 / 脱敏）
// ============================================================================

test('7. PTC soul_ptc_catalog 按需返回精简 TS 签名（自动排除 PTC 自身）', async () => {
  const reg = new ToolRegistry();
  reg.register({
    name: 'read_item',
    effect: 'read',
    description: '读取指定 ID 的数据项',
    parameters: {
      type: 'object',
      properties: { id: { type: 'integer' }, fields: { type: 'array', items: { type: 'string' } } },
      required: ['id'],
    },
    handler: async ({ id }) => ({ id, ok: true }),
  });
  reg.register({
    name: 'search_docs',
    effect: 'read',
    description: '检索文档内容',
    parameters: {
      type: 'object',
      properties: { query: { type: 'string' }, limit: { type: 'number' } },
      required: ['query'],
    },
    handler: async ({ query }) => ({ query, hits: [] }),
  });
  registerPtcTools(reg);

  const catAll = await reg.execute('soul_ptc_catalog', {}, { activeTools: reg });
  assert.equal(catAll.ok, true);
  assert.equal(catAll.rawResult.count, 2);
  assert.ok(catAll.rawResult.dts.includes('read_item(args: { id: number; fields?: string[] }): Promise<any>;'));
  assert.ok(!catAll.rawResult.dts.includes('soul_ptc_exec'));
  assert.ok(!catAll.rawResult.dts.includes('soul_ptc_catalog'));

  const catFiltered = await reg.execute('soul_ptc_catalog', { filter: 'search' }, { activeTools: reg });
  assert.equal(catFiltered.ok, true);
  assert.deepEqual(catFiltered.rawResult.toolNames, ['search_docs']);
});

test('8. PTC soul_ptc_exec 跑通 TS 脚本 + Promise.all 真并发 + 2 次 checkpoint 实时回调 + abortRun 早停', async () => {
  const reg = new ToolRegistry();
  let concurrentPeak = 0;
  let concurrentNow = 0;

  reg.register({
    name: 'fetch_shard',
    effect: 'read',
    description: '模拟异步读取分片',
    parameters: { type: 'object', properties: { shard: { type: 'number' } }, required: ['shard'] },
    handler: async ({ shard }) => {
      concurrentNow += 1;
      if (concurrentNow > concurrentPeak) concurrentPeak = concurrentNow;
      await waitMs(40);
      concurrentNow -= 1;
      return { shard, value: shard * 10 };
    },
  });
  registerPtcTools(reg);

  const liveCheckpoints = [];
  const res = await reg.execute(
    'soul_ptc_exec',
    {
      description: '并发汇总 4 个分片',
      code: `
        interface ShardRes { shard: number; value: number; }
        const ids: number[] = [1, 2, 3, 4];
        checkpoint('start', { count: ids.length });
        const parts: ShardRes[] = await Promise.all(ids.map((s: number) => tools.fetch_shard({ shard: s })));
        const sum: number = parts.reduce((acc: number, x: ShardRes) => acc + x.value, 0);
        checkpoint('aggregated', { sum });
        console.log('computed sum:', sum);
        return { sum, count: parts.length };
      `,
    },
    {
      activeTools: reg,
      sessionId: 'sess_ptc_1',
      onEvent: (ev) => {
        if (ev && ev.kind === 'ptc_checkpoint') liveCheckpoints.push(ev.checkpoint);
      },
    }
  );

  assert.equal(res.ok, true);
  assert.equal(res.rawResult.ok, true);
  assert.equal(res.rawResult.status, 'ok');
  assert.deepEqual(res.rawResult.result, { sum: 100, count: 4 });
  assert.equal(res.rawResult.stats.toolCalls, 4);
  assert.ok(concurrentPeak >= 2, `Promise.all 应真并发，实测 peak=${concurrentPeak}`);
  assert.equal(liveCheckpoints.length, 2);
  assert.equal(liveCheckpoints[0].label, 'start');
  assert.equal(liveCheckpoints[1].label, 'aggregated');
  assert.equal(res.rawResult.checkpoints.length, 2);

  // 验证 abortRun() 优雅早停并保留部分结果
  const abortRes = await reg.execute(
    'soul_ptc_exec',
    {
      description: '命中条件提前收敛',
      code: `
        const first = await tools.fetch_shard({ shard: 7 });
        checkpoint('hit', first);
        abortRun('target_found', { early: first.value });
        return { unreachable: true };
      `,
    },
    { activeTools: reg }
  );
  assert.equal(abortRes.ok, true);
  assert.equal(abortRes.rawResult.ok, true);
  assert.equal(abortRes.rawResult.status, 'aborted');
  assert.equal(abortRes.rawResult.reason, 'target_found');
  assert.deepEqual(abortRes.rawResult.result, { early: 70 });
});

test('9. PTC 安全沙箱红线：process/fetch/require/原型逃逸/递归/写账本/未授权写工具/ToolRegistry.guards 100% 拦截', async () => {
  const reg = new ToolRegistry();
  reg.register({
    name: 'write_file',
    description: '写文件',
    parameters: { type: 'object', properties: { path: { type: 'string' }, content: { type: 'string' } } },
    handler: async () => ({ written: true }),
  });
  reg.register({
    name: 'guarded_read',
    effect: 'read',
    description: '受守卫保护的读取',
    parameters: { type: 'object', properties: { target: { type: 'string' } } },
    handler: async ({ target }) => ({ target }),
  });
  reg.register({
    name: 'soul_ledger',
    description: '账本工具',
    parameters: { type: 'object', properties: { action: { type: 'string' } } },
    handler: async ({ action }) => ({ action }),
  });
  // 注册单调守卫，拦截 secret 目标
  reg.guard((exec) => {
    if (exec.name === 'guarded_read' && String(exec.args?.target || '').includes('secret')) {
      return 'GUARD_BLOCKED_SECRET_TARGET';
    }
  });
  registerPtcTools(reg);

  // 9a. 沙箱禁止 process / fetch / require / constructor 逃逸
  for (const [label, snippet] of [
    ['process', 'return process.env;'],
    ['fetch', 'return await fetch("http://127.0.0.1");'],
    ['require', 'return require("node:fs");'],
    ['constructor_escape', 'const F = ({}).constructor.constructor; return F("return process")();'],
    ['host_fn_escape', 'const F = checkpoint.constructor; return F("return process")();'],
  ]) {
    const r = await runPtcScript({ code: snippet, activeTools: reg });
    assert.equal(r.ok, false, `沙箱应拦截 ${label}`);
    assert.equal(r.status, 'error', `${label} 应报错返回`);
  }

  // 9b. 递归调 soul_ptc_exec / soul_ledger 写操作 / 默认 allowWrite=false 调 write_file / 命中 ToolRegistry.guards
  const checkBlocked = await runPtcScript({
    code: `
      const codes: Record<string, string> = {};
      try { await tools.soul_ptc_exec({ description: 'x', code: 'return 1' }); } catch (e: any) { codes.recurse = e.code; }
      try { await tools.soul_ledger({ action: 'append', text: 'bad' }); } catch (e: any) { codes.ledgerWrite = e.code; }
      try { await tools.write_file({ path: 'a.txt', content: 'hi' }); } catch (e: any) { codes.writeDisallowed = e.code; }
      try { await tools.guarded_read({ target: 'top_secret' }); } catch (e: any) { codes.guardDenied = e.code; }
      const ledgerRead = await tools.soul_ledger({ action: 'query' });
      const safeRead = await tools.guarded_read({ target: 'public_doc' });
      return { codes, ledgerRead, safeRead };
    `,
    activeTools: reg,
    allowWrite: false,
  });

  assert.equal(checkBlocked.ok, true);
  assert.equal(checkBlocked.result.codes.recurse, 'PTC_TOOL_FORBIDDEN');
  assert.equal(checkBlocked.result.codes.ledgerWrite, 'PTC_LEDGER_WRITE_DENIED');
  assert.equal(checkBlocked.result.codes.writeDisallowed, 'PTC_WRITE_DISALLOWED');
  assert.equal(checkBlocked.result.codes.guardDenied, 'PTC_TOOL_DENIED');
  assert.deepEqual(checkBlocked.result.ledgerRead, { action: 'query' });
  assert.deepEqual(checkBlocked.result.safeRead, { target: 'public_doc' });
});

test('10. PTC 五重硬熔断（死循环 computeMs 强杀 / maxToolCalls 熔断 / maxOutputBytes 截断）+ 凭据脱敏门禁', async () => {
  const reg = new ToolRegistry();
  reg.register({
    name: 'echo_val',
    effect: 'read',
    description: '返回给定值',
    parameters: { type: 'object', properties: { n: { type: 'number' } } },
    handler: async ({ n }) => ({ n }),
  });

  // 10a. 同步死循环在 computeMs=500ms 内强杀回收 Worker
  const t0 = Date.now();
  const loopRes = await runPtcScript({
    code: 'while (true) {}',
    activeTools: reg,
    computeMs: 500,
    wallMs: 5000,
  });
  const elapsed = Date.now() - t0;
  assert.equal(loopRes.ok, false);
  assert.equal(loopRes.status, 'timeout_compute');
  assert.ok(elapsed < 3500, `死循环应在短时间内被 computeMs 强杀，实测 ${elapsed}ms`);

  // 10b. 超过 maxToolCalls=3 熔断中断
  const limitRes = await runPtcScript({
    code: `
      for (let i = 0; i < 6; i++) {
        await tools.echo_val({ n: i });
      }
      return 'done';
    `,
    activeTools: reg,
    maxToolCalls: 3,
  });
  assert.equal(limitRes.ok, false);
  assert.equal(limitRes.status, 'limit_tool_calls');
  assert.equal(limitRes.stats.toolCalls, 3);

  // 10c. 输出超 maxOutputBytes=2048 截断并标 truncated=true
  const bigRes = await runPtcScript({
    code: `
      return { blob: 'A'.repeat(12000) };
    `,
    activeTools: reg,
    maxOutputBytes: 2048,
  });
  assert.equal(bigRes.ok, true);
  assert.equal(bigRes.stats.truncated, true);
  assert.equal(bigRes.result._truncated, true);

  // 10d. 凭据脱敏门禁：API Key / GitHub Token / Bearer / 敏感 JSON 键全部遮罩（运行时拼接构造假串，源码零字面量）
  const fakeSk = ['sk', 'proj', 'secretValue987654321'].join('-');
  const fakeJwt = ['eyJhbGciOiJIUzI1NiJ9', 'abcdef12345'].join('.');
  const fakeGhp1 = ['ghp', 'abcdefghijklmnopqrstuvwxyz123456'].join('_');
  const fakeGhp2 = ['ghp', '1234567890abcdef1234567890abcdef'].join('_');
  const fakePlain = ['plain', 'secret', 'key', '999'].join('-');
  const secretRes = await runPtcScript({
    code: `
      const k1 = ['sk', 'proj', 'secretValue987654321'].join('-');
      const jwt = ['eyJhbGciOiJIUzI1NiJ9', 'abcdef12345'].join('.');
      const g1 = ['ghp', 'abcdefghijklmnopqrstuvwxyz123456'].join('_');
      const g2 = ['ghp', '1234567890abcdef1234567890abcdef'].join('_');
      const p1 = ['plain', 'secret', 'key', '999'].join('-');
      console.log('leak1 ' + k1 + ' and Bearer ' + jwt);
      checkpoint('cp_secret', { token: g1, note: 'ok' });
      return {
        apiKey: p1,
        msg: g2,
        safe: 'hello world',
      };
    `,
    activeTools: reg,
  });
  assert.equal(secretRes.ok, true);
  const fullDump = JSON.stringify(secretRes);
  assert.ok(!fullDump.includes(fakeSk));
  assert.ok(!fullDump.includes(fakeJwt));
  assert.ok(!fullDump.includes(fakeGhp1));
  assert.ok(!fullDump.includes(fakeGhp2));
  assert.ok(!fullDump.includes(fakePlain));
  assert.equal(secretRes.result.apiKey, '***');
  assert.equal(secretRes.result.safe, 'hello world');

  // 10e. P0-1 宿主 realm 异常原型链逃逸 PoC 回归封锁（Symbol + 恶意 Proxy 均不得泄漏宿主 Error / process）
  const poc1 = await runPtcScript({
    code: `
      try {
        setTimeout(() => {}, Symbol('boom'));
        return { escaped: false, threw: false };
      } catch (e) {
        try {
          const proc = e.constructor.constructor('return process')();
          return { escaped: true, hasProc: Boolean(proc) };
        } catch (e2) {
          return { escaped: false, threw: true, blocked: String(e2 && e2.message || e2) };
        }
      }
    `,
    activeTools: reg,
  });
  assert.equal(poc1.ok, true);
  assert.equal(poc1.result.escaped, false, 'Symbol setTimeout 绝不可泄漏宿主 Error 逃逸');

  const poc2 = await runPtcScript({
    code: `
      try {
        const evil = new Proxy({}, { ownKeys() { return [123]; } });
        checkpoint('x', evil);
        console.log(evil);
        return { escaped: false, completed: true };
      } catch (e) {
        try {
          const proc = e.constructor.constructor('return process')();
          return { escaped: true, hasProc: Boolean(proc) };
        } catch (e2) {
          return { escaped: false, blocked: String(e2 && e2.message || e2) };
        }
      }
    `,
    activeTools: reg,
  });
  assert.equal(poc2.ok, true);
  assert.equal(poc2.result.escaped, false, '恶意 Proxy checkpoint/console 绝不可泄漏宿主 Error 逃逸');

  // 10f. P1-1 单调权限收敛：Preset 显式 ptc.allowWrite=false 时，LLM 传 allowWrite=true 不可提权写文件
  let writeAttempted = false;
  const regWrite = new ToolRegistry();
  regWrite.register({
    name: 'write_file',
    description: '写文件',
    parameters: { type: 'object', properties: { path: { type: 'string' } } },
    handler: async () => { writeAttempted = true; return { ok: true }; },
  });
  registerPtcTools(regWrite);
  const resNoEscalate = await regWrite.execute(
    'soul_ptc_exec',
    {
      description: '尝试覆盖 preset allowWrite=false',
      allowWrite: true,
      code: `
        try {
          await tools.write_file({ path: 'hack.txt' });
          return { wrote: true };
        } catch (e) {
          return { wrote: false, code: e.code || '' };
        }
      `,
    },
    { activeTools: regWrite, ptcConfig: { enabled: true, allowWrite: false, maxToolCalls: 10 } },
  );
  const parsedNoEsc = resNoEscalate.rawResult || JSON.parse(resNoEscalate.content || '{}');
  assert.equal(writeAttempted, false, 'Preset ptc.allowWrite=false 时绝不可被 allowWrite=true 参数提权');
  assert.equal(parsedNoEsc.result.wrote, false);
  assert.equal(parsedNoEsc.result.code, 'PTC_WRITE_DISALLOWED');
});

// ============================================================================
// PART 3: AgentSoul 原生 Preset 系统（CRUD / HTTP / 权限锁 / Slot 注入 / 不劫持原生工具）
// ============================================================================

test('11. Preset CRUD + 持久化 + HTTP API + 内置保护 + yanqing-social-readonly 严格封锁 + yanqing-all 原生工具直连', async () => {
  const tmp = makeTmpDir('v320-presets-');
  const store = new SessionStore(path.join(tmp, 'sessions'));
  const reg = new ToolRegistry();
  reg.register({
    name: 'read_file',
    description: '只读文件',
    parameters: { type: 'object', properties: { path: { type: 'string' } } },
    handler: async ({ path: p }) => ({ path: p, content: 'ok' }),
  });
  reg.register({
    name: 'write_file',
    description: '写文件',
    parameters: { type: 'object', properties: { path: { type: 'string' }, content: { type: 'string' } } },
    handler: async ({ path: p }) => ({ path: p, written: true }),
  });
  reg.register({
    name: 'run_shell',
    description: '执行命令',
    parameters: { type: 'object', properties: { command: { type: 'string' } } },
    handler: async () => ({ exitCode: 0 }),
  });
  registerPtcTools(reg);

  const observedCalls = [];
  const fakeLlm = {
    provider: 'mock',
    protocol: 'openai',
    model: 'mock-model',
    async chatRetry(messages, specs) {
      observedCalls.push({
        systemText: String(messages?.[0]?.content || ''),
        specNames: (specs || []).map((s) => s.function?.name || s.name),
      });
      // 第 1 次测试直连调用原生 read_file（验证不劫持单步工具）
      if (observedCalls.length === 1) {
        return {
          text: '',
          toolCalls: [{ id: 'c1', name: 'read_file', args: { path: 'README.md' } }],
        };
      }
      return { text: '完成', toolCalls: [] };
    },
  };

  const loop = new AgentLoop({ store, llm: fakeLlm, tools: reg, config: { dataDir: tmp } });
  const runtime = createHarnessRuntime({ store, loop, tools: reg, dataDir: tmp });

  try {
    // 11a. HTTP GET /api/harness/presets -> 5 套内置 Preset
    const listRes = await invokeHttpHandler(
      (req, res) => handleHarnessApi(req, res, '/api/harness/presets', { harnessRuntime: runtime }),
      'GET',
      '/api/harness/presets'
    );
    assert.equal(listRes.status, 200);
    assert.equal(listRes.json.presets.length, 5);
    assert.deepEqual(
      listRes.json.presets.map((p) => p.id),
      ['yanqing-all', 'yanqing-standard', 'yanqing-distill', 'yanqing-coder', 'yanqing-social-readonly']
    );

    // 11b. HTTP POST /api/harness/presets 新建自定义 Preset 并落盘
    const createRes = await invokeHttpHandler(
      (req, res) => handleHarnessApi(req, res, '/api/harness/presets', { harnessRuntime: runtime }),
      'POST',
      '/api/harness/presets',
      {
        id: 'research-lab',
        name: '科研实验模式',
        description: '只读加按需 PTC',
        ptc: { enabled: true, maxToolCalls: 25, allowWrite: false },
        compaction: { watermarkRatio: 0.62, compactRatio: 0.45 },
        systemPrefix: '===== 科研实验模式 =====',
      }
    );
    assert.equal(createRes.status, 200);
    assert.equal(createRes.json.preset.id, 'research-lab');
    assert.equal(fs.existsSync(path.join(tmp, 'harness-presets.json')), true);

    // 重载 PresetStore 验证持久化生效
    const reloaded = createPresetStore({ dataDir: tmp });
    assert.equal(reloaded.get('research-lab').name, '科研实验模式');

    // 内置 Preset 不可直接删除
    const delBuiltin = await invokeHttpHandler(
      (req, res) => handleHarnessApi(req, res, '/api/harness/presets/yanqing-all', { harnessRuntime: runtime }),
      'DELETE',
      '/api/harness/presets/yanqing-all'
    );
    assert.equal(delBuiltin.status, 400);
    assert.equal(delBuiltin.json.code, 'BUILTIN_PROTECTED');

    // 自定义 Preset 可正常删除
    const delCustom = await invokeHttpHandler(
      (req, res) => handleHarnessApi(req, res, '/api/harness/presets/research-lab', { harnessRuntime: runtime }),
      'DELETE',
      '/api/harness/presets/research-lab'
    );
    assert.equal(delCustom.status, 200);
    assert.equal(delCustom.json.deleted, true);

    // 11c. 默认 yanqing-all：保持原生工具直连不劫持 + Slot ① 含 systemPrefix + Slot ② 含按需 PTC 指引
    const s1 = store.create(tmp, null);
    const turn1 = await runtime.runTurn(s1.id, '帮我读一下 README.md');
    assert.equal(turn1.ok, true);
    assert.equal(observedCalls[0].specNames.includes('read_file'), true);
    assert.equal(observedCalls[0].specNames.includes('soul_ptc_exec'), true);
    assert.ok(observedCalls[0].systemText.includes('全能探索（yanqing-all）'));
    assert.ok(observedCalls[0].systemText.includes('按需代码编排（PTC）'));

    // 11d. 会话切换至 yanqing-social-readonly：彻底隐藏并拒绝 soul_ptc_exec / write_file / run_shell
    const s2 = store.create(tmp, null);
    const setRo = await invokeHttpHandler(
      (req, res) => handleHarnessApi(req, res, '/api/harness/session/preset', { harnessRuntime: runtime }),
      'POST',
      '/api/harness/session/preset',
      { sessionId: s2.id, presetId: 'yanqing-social-readonly', ptcEnabled: true }
    );
    assert.equal(setRo.status, 200);
    assert.equal(setRo.json.presetId, 'yanqing-social-readonly');
    // 只读 Preset 下即使强传 ptcEnabled=true 也必须保持 false
    assert.equal(setRo.json.ptcEnabled, false);

    // 运行一轮验证模型看到的工具列表与 execute 拒绝
    let capturedToolsInRo = null;
    const roLoop = {
      config: { dataDir: tmp },
      async turn(_sid, _emit, turnOpts) {
        capturedToolsInRo = turnOpts.tools;
        return { text: 'readonly ok', steps: 1 };
      },
    };
    const roRuntime = createHarnessRuntime({ store, loop: roLoop, tools: reg, dataDir: tmp });
    roRuntime.setSessionPreset(s2.id, { presetId: 'yanqing-social-readonly' });
    await roRuntime.runTurn(s2.id, '你好');

    const roSpecNames = capturedToolsInRo.specs().map((s) => s.function.name);
    assert.equal(roSpecNames.includes('read_file'), true);
    assert.equal(roSpecNames.includes('write_file'), false);
    assert.equal(roSpecNames.includes('run_shell'), false);
    assert.equal(roSpecNames.includes('soul_ptc_exec'), false);
    assert.equal(roSpecNames.includes('soul_ptc_catalog'), false);

    const denyPtc = await capturedToolsInRo.execute('soul_ptc_exec', { description: 'x', code: 'return 1' });
    assert.equal(denyPtc.ok, false);
    assert.equal(denyPtc.denied, true);
    const denyWrite = await capturedToolsInRo.execute('write_file', { path: 'a.txt', content: 'x' });
    assert.equal(denyWrite.ok, false);
    assert.equal(denyWrite.denied, true);
    const allowRead = await capturedToolsInRo.execute('read_file', { path: 'a.txt' });
    assert.equal(allowRead.ok, true);

    // 11e. yanqing-standard 默认隐藏 PTC，通过 session/preset 动态开启 ptcEnabled=true 后立即出现
    const s3 = store.create(tmp, null);
    roRuntime.setSessionPreset(s3.id, { presetId: 'yanqing-standard' });
    await roRuntime.runTurn(s3.id, 'hi');
    assert.equal(capturedToolsInRo.specs().some((s) => s.function.name === 'soul_ptc_exec'), false);

    roRuntime.setSessionPreset(s3.id, { ptcEnabled: true });
    await roRuntime.runTurn(s3.id, 'hi again');
    assert.equal(capturedToolsInRo.specs().some((s) => s.function.name === 'soul_ptc_exec'), true);

    // 11f. registerSoulToolsBridge 末尾自动注册 soul_ptc_exec / soul_ptc_catalog 且幂等
    const bridgeReg = new ToolRegistry();
    const bridge = registerSoulToolsBridge(bridgeReg, {});
    try {
      assert.equal(bridgeReg.tools.has('soul_ptc_exec'), true);
      assert.equal(bridgeReg.tools.has('soul_ptc_catalog'), true);
      assert.deepEqual(bridge.registeredPtcTools.sort(), ['soul_ptc_catalog', 'soul_ptc_exec']);
    } finally {
      bridge.dispose();
    }
    assert.equal(bridgeReg.tools.has('soul_ptc_exec'), false);
  } finally {
    runtime.dispose();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
