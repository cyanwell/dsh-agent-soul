import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { ToolRegistry } from '../src/tools/registry.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { createAurabotCtx } from '../src/aurabot/adapter/ctx.mjs';
import {
  createGlobalAurabotToolsAdapter,
  createNativeWorkspaceRegistry,
  createNativeSessionController,
} from '../src/aurabot/adapter/native-runtime.mjs';
import { mountAurabot, disposeHalfMounted } from '../src/aurabot/adapter/mount.mjs';
import { createBridge } from '../src/aurabot/src/core/bridge.js';
import { TOOLS, getAllTools, callTool, setAurabotGlobalTools } from '../src/adapters/mcp-tools.mjs';
import { classifyMcpCall } from '../src/security/write-manifest.mjs';

test('ctx.provide registers services retrievable via ctx.get / ab.getService and clears on dispose', () => {
  const ab = createAurabotCtx({ bridgeEvents: false, log: () => {} });
  const fakeSvc = { send: async () => ({ ok: true }) };
  ab.ctx.provide('aurabot', fakeSvc);
  assert.equal(ab.ctx.get('aurabot'), fakeSvc);
  assert.equal(ab.getService('aurabot'), fakeSvc);
  ab.ctx.dispose();
  assert.equal(ab.ctx.get('aurabot'), undefined);
  assert.equal(ab.getService('aurabot'), undefined);
});

test('bridge.js + createGlobalAurabotToolsAdapter wires aurabot_qq_send into baseTools, enforces whitelist & guards, and stays locked out of social sessions', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ab-bridge-tools-'));
  try {
    const baseTools = new ToolRegistry();
    baseTools.register({
      name: 'host_keep_me',
      description: 'pre-existing host tool',
      parameters: { type: 'object', properties: {} },
      handler: async () => 'alive',
    });

    const adapter = createGlobalAurabotToolsAdapter(baseTools);
    assert.ok(adapter);

    const ab = createAurabotCtx({
      bridgeEvents: false,
      log: () => {},
      services: { tools: adapter },
    });

    let cfg = {
      enabled: true,
      dryRun: false,
      ownerQQ: '10001',
      allow: { private: ['10002'], groups: ['90001'] },
      bridge: { dshTools: true, http: false, token: '', allowTargets: 'whitelist' },
    };
    const delivered = [];
    const bridge = createBridge({
      ctx: ab.ctx,
      getConfig: () => cfg,
      setConfig: (next) => { cfg = next; },
      hub: {
        deliver: async (target, text) => {
          delivered.push({ target, text });
          return { ok: true };
        },
        runSystemTurn: async () => 'ok',
      },
      mods: {
        status: () => [],
        dshTools: () => [],
        use: () => null,
        listen: () => () => {},
      },
      log: { info: () => {}, warn: () => {}, debug: () => {} },
      version: 'test',
      apiVersion: 1,
      overview: async () => ({ onebot: { state: 'connected', login: { user_id: '10000' } }, config: cfg, mood: { label: '平静' } }),
    });

    // 1) ctx.provide('aurabot', service) 生效
    assert.equal(ab.getService('aurabot'), bridge.service);

    // 2) bridge.refresh() 将 aurabot_qq_send / aurabot_status / aurabot_call 挂进 baseTools（支持幂等刷新）
    bridge.refresh();
    bridge.refresh();
    assert.ok(baseTools.tools.has('aurabot_qq_send'));
    assert.ok(baseTools.tools.has('aurabot_status'));
    assert.ok(baseTools.tools.has('aurabot_call'));
    assert.equal(adapter.size, 3);

    // 3) 白名单校验：非白名单群拒绝，白名单群放行并落到 hub.deliver
    const blockedRes = await baseTools.execute('aurabot_qq_send', { target: 'group:99999', text: 'nope' });
    assert.equal(blockedRes.ok, true);
    assert.equal(JSON.parse(blockedRes.content).ok, false);
    assert.match(JSON.parse(blockedRes.content).message, /白名单/);
    assert.equal(delivered.length, 0);

    const okRes = await baseTools.execute('aurabot_qq_send', { target: 'group:90001', text: 'hello group' });
    assert.equal(okRes.ok, true);
    assert.equal(JSON.parse(okRes.content).ok, true);
    assert.deepEqual(delivered, [{ target: 'group:90001', text: 'hello group' }]);

    // 4) 动态 MCP 暴露：静态 TOOLS 严格 42 个不变，getAllTools() 包含联动工具，callTool 可直接调用
    assert.equal(TOOLS.length, 42);
    setAurabotGlobalTools(adapter);
    const allNames = getAllTools().map((t) => t.name);
    assert.ok(allNames.includes('aurabot_qq_send'));
    assert.ok(allNames.includes('aurabot_status'));
    assert.ok(allNames.includes('aurabot_call'));

    const mcpSendRaw = await callTool('aurabot_qq_send', { target: 'group:90001', text: 'via mcp' });
    assert.equal(JSON.parse(mcpSendRaw).ok, true);
    assert.equal(delivered.length, 2);
    assert.equal(delivered[1].text, 'via mcp');

    // 5) 单调守卫必须同样拦截通过 MCP 调用的 aurabot_qq_send
    const unguard = baseTools.guard((exec) => (exec.name === 'aurabot_qq_send' && String(exec.args?.text || '').includes('BLOCK_ME') ? 'guard-blocked' : undefined));
    const guardedRaw = await callTool('aurabot_qq_send', { target: 'group:90001', text: 'BLOCK_ME' });
    const guarded = JSON.parse(guardedRaw);
    assert.equal(guarded.ok, false);
    assert.equal(guarded.denied, true);
    assert.match(guarded.error, /guard-blocked/);
    unguard();

    // 6) 纵深防御：群聊/社交隔离会话绝看不到也绝调不到 aurabot_qq_send
    const store = new SessionStore(dir);
    const seenSpecs = [];
    const fakeLlm = {
      ready: () => true,
      async chatRetry(_messages, specs) {
        seenSpecs.push(specs.map((s) => s.function.name));
        return { text: 'ok', reasoning: '', toolCalls: [{ id: 'tc1', name: 'aurabot_qq_send', args: { target: 'group:90001', text: 'inject' } }] };
      },
    };
    let round = 0;
    const twoRoundLlm = {
      ready: () => true,
      async chatRetry(messages, specs) {
        round++;
        seenSpecs.push(specs.map((s) => s.function.name));
        if (round === 1) return fakeLlm.chatRetry(messages, specs);
        return { text: 'blocked-handled', reasoning: '', toolCalls: [] };
      },
    };
    const loop = new AgentLoop({
      store,
      llm: twoRoundLlm,
      tools: baseTools,
      config: { context: { maxFrames: 40, maxTokens: 64000, keepTailFrames: 8, windowTokens: 128000 }, huanqi: { processGuard: false }, persona: { files: [] } },
    });
    const wsReg = createNativeWorkspaceRegistry({ dataDir: dir });
    const ws = await wsReg.create(path.join(dir, 'qq'), 'Aurabot · QQ');
    const ctrl = createNativeSessionController({ store, loop, baseTools, workspaceRegistry: wsReg });
    const created = await ctrl.create({ workspaceId: ws.id, agentPreset: 'social' });
    const { agent } = await ctrl.resolveAgent(created.sessionId);
    await agent.followup({ content: [{ type: 'text', text: '发一条群消息' }], source: { kind: 'aurabot' } });
    assert.ok(!seenSpecs[0].includes('aurabot_qq_send'), 'social 会话 specs 绝不能暴露 aurabot_qq_send');
    assert.ok(!seenSpecs[0].includes('aurabot_call'), 'social 会话 specs 绝不能暴露 aurabot_call');
    assert.ok(!seenSpecs[0].includes('aurabot_status'), 'social 会话 specs 绝不能暴露 aurabot_status');
    assert.equal(delivered.length, 2, 'social 会话强行调 aurabot_qq_send 必须被拒绝且不能发出消息');

    // 7) 热关闭 dshTools=false → 自动从 baseTools 与 getAllTools() 卸载，宿主原有工具不受影响
    cfg = { ...cfg, bridge: { ...cfg.bridge, dshTools: false } };
    bridge.refresh();
    assert.equal(adapter.size, 0);
    assert.equal(baseTools.tools.has('aurabot_qq_send'), false);
    assert.equal(baseTools.tools.has('host_keep_me'), true);
    assert.equal(getAllTools().some((t) => t.name === 'aurabot_qq_send'), false);
  } finally {
    setAurabotGlobalTools(null);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('mountAurabot wires services.tools into native host, cleans up on dispose, and write-manifest classifies aurabot_* explicitly', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ab-mount-tools-'));
  try {
    // write-manifest 逐条分类校验
    assert.equal(classifyMcpCall('aurabot_status', {}).verdict, 'read');
    assert.equal(classifyMcpCall('aurabot_qq_send', { target: 'group:1', text: 'hi' }).verdict, 'write');
    assert.equal(classifyMcpCall('aurabot_call', { module: 'memory', method: 'add' }).verdict, 'write');

    const baseTools = new ToolRegistry();
    const store = new SessionStore(dir);
    const loop = new AgentLoop({ store, llm: { ready: () => false }, tools: baseTools, config: { persona: { files: [] } } });

    let capturedCtx = null;
    const mounted = await mountAurabot({
      config: { dataDir: dir, quiet: true, aurabot: { runtime: 'native' } },
      llm: { ready: () => false },
      egressMode: 'off',
      store,
      loop,
      tools: baseTools,
      importHost: async () => ({
        async apply(ctx) {
          capturedCtx = ctx;
          const toolsSvc = ctx.get('tools');
          assert.ok(toolsSvc && typeof toolsSvc.register === 'function', 'mountAurabot 必须向 native services 注入 tools 适配器');
          toolsSvc.register({
            name: 'aurabot_qq_send',
            description: 'stub send',
            properties: { target: { type: 'string' }, text: { type: 'string' } },
            required: ['text'],
            execute: async (args) => ({ ok: true, echoed: args.text }),
          });
          ctx.provide('aurabot', { marker: 'mounted-svc' });
          return { receiveCoreIngressEvent: () => true };
        },
      }),
    });

    assert.ok(capturedCtx);
    assert.ok(mounted.globalTools);
    assert.equal(mounted.getService().marker, 'mounted-svc');
    assert.equal(baseTools.tools.has('aurabot_qq_send'), true);

    // AGENT_SOUL_READONLY=1 时 getAllTools 严格不暴露动态 aurabot 工具
    setAurabotGlobalTools(mounted.globalTools);
    const prevRo = process.env.AGENT_SOUL_READONLY;
    try {
      process.env.AGENT_SOUL_READONLY = '1';
      assert.equal(getAllTools().length, 42);
      assert.equal(getAllTools().some((t) => t.name === 'aurabot_qq_send'), false);
    } finally {
      if (prevRo === undefined) delete process.env.AGENT_SOUL_READONLY;
      else process.env.AGENT_SOUL_READONLY = prevRo;
      setAurabotGlobalTools(null);
    }

    // dispose 后全局工具彻底回收，零残留
    mounted.aurabot.ctx.dispose();
    assert.equal(baseTools.tools.has('aurabot_qq_send'), false);
    assert.equal(mounted.globalTools.size, 0);

    // disposeHalfMounted 也能清理 globalTools
    const adapter2 = createGlobalAurabotToolsAdapter(baseTools);
    adapter2.register({ name: 'aurabot_temp_half', description: 'tmp', execute: async () => 'x' });
    assert.equal(baseTools.tools.has('aurabot_temp_half'), true);
    disposeHalfMounted({ globalTools: adapter2 });
    assert.equal(baseTools.tools.has('aurabot_temp_half'), false);
  } finally {
    setAurabotGlobalTools(null);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
