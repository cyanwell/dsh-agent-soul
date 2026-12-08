import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { hasRuntimeTailResidue } from '../src/agent/runtime-tail.mjs';
import {
  createNativeWorkspaceRegistry,
  createNativeSessionController,
  createNativeAttachments,
} from '../src/aurabot/adapter/native-runtime.mjs';
import { createBridgeSessionController } from '../src/aurabot/adapter/bridge-session-controller.mjs';

test('native WorkspaceRegistry persists workspaces, sessions and archiveSession without DSH', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ab-native-ws-'));
  try {
    const reg = createNativeWorkspaceRegistry({ dataDir: dir });
    const ws1 = await reg.create(path.join(dir, 'qq-chats'), 'Aurabot · QQ');
    const ws2 = await reg.create(path.join(dir, 'qq-chats') + '/', 'Aurabot · QQ');
    assert.equal(ws1.id, ws2.id);
    assert.equal(reg.archivedFresh, true);
    assert.deepEqual(reg.archivedSessionIds, []);

    reg.bindSession(ws1.id, 'ab-test-1', { title: '私聊' });
    const list = await reg.list();
    assert.equal(list.length, 1);
    assert.ok(list[0].sessionIds.includes('ab-test-1'));

    await reg.archiveSession('ab-test-1');
    assert.ok(reg.archivedSessionIds.includes('ab-test-1'));

    const reloaded = createNativeWorkspaceRegistry({ dataDir: dir });
    assert.ok(reloaded.archivedSessionIds.includes('ab-test-1'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('native SessionController executes Aurabot tools, context and per-chat model selection on AgentLoop', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ab-native-loop-'));
  try {
    const store = new SessionStore(dir);
    const baseTools = new ToolRegistry();
    baseTools.register({
      name: 'denied_tool_example',
      description: 'should be blocked by restrict',
      parameters: { type: 'object', properties: {} },
      digest: { kind: 'text', targetArgs: [], foldPolicy: 'turn-end' },
      handler: async () => 'forbidden',
    });

    const seenCalls = [];
    let round = 0;
    const fakeLlm = {
      ready: () => true,
      async chatRetry(messages, specs, _onDelta, _tries, callOpts) {
        round++;
        seenCalls.push({ messages, specs, callOpts });
        if (round === 1) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [{ id: 'tc1', name: 'qq_ping', args: { who: '开发者' } }],
          };
        }
        return {
          text: '收到啦～',
          reasoning: '',
          toolCalls: [],
        };
      },
    };

    const config = {
      context: { maxFrames: 40, maxTokens: 64000, keepTailFrames: 8, windowTokens: 128000 },
      huanqi: { processGuard: false },
      persona: { files: [] },
    };
    const loop = new AgentLoop({ store, llm: fakeLlm, tools: baseTools, config });
    const wsReg = createNativeWorkspaceRegistry({ dataDir: dir });
    const ws = await wsReg.create(path.join(dir, 'qq'), 'Aurabot · QQ');

    const events = [];
    const ctrl = createNativeSessionController({
      store,
      loop,
      baseTools,
      workspaceRegistry: wsReg,
      emitSessionEvent: (session, ev) => events.push({ sessionId: session.id, ev }),
    });

    const created = await ctrl.create({ workspaceId: ws.id, agentPreset: 'social' });
    assert.ok(created.sessionId.startsWith('ab-'));
    await ctrl.rename({ sessionId: created.sessionId, title: 'QQ · 测试' });

    const { agent } = await ctrl.resolveAgent(created.sessionId);
    assert.equal(ctrl.agents.get(created.sessionId), agent);

    agent.ctx.tools.restrict({ deny: ['denied_tool_example'] });
    agent.ctx.tools.register({
      name: 'qq_ping',
      description: 'ping back',
      parameters: { type: 'object', properties: { who: { type: 'string' } }, required: ['who'] },
      execute: async (args) => ({ pong: args.who }),
    });
    agent.ctx.systemPrompt.context({
      name: 'qq-ctx',
      order: 905,
      text: () => '【群聊背景】今天天气晴',
    });
    // 写死的文字（不是每轮现算的函数）= 跨请求稳定的规则，留在 system 正文里
    agent.ctx.systemPrompt.context({
      name: 'qq-rules',
      order: 100,
      text: '【群规】不要刷屏',
    });

    ctrl.agents.selectForNextRequest(agent, { provider: 'gemini', model: 'gemini-2.5-flash', reasoningEffort: 'low' });

    const att = createNativeAttachments();
    const admitted = await att.admitPromptContent([
      { type: 'text', text: '在吗' },
      { type: 'image', data: 'QUJDRA==', mediaType: 'image/png' },
    ]);
    assert.equal(admitted.length, 2);

    const res = await agent.followup({ content: admitted, source: { kind: 'aurabot' } });
    assert.equal(res.ok, true);
    assert.equal(res.text, '收到啦～');

    // Verify tool filtering & per-chat model selection reached LlmClient
    const firstCall = seenCalls[0];
    assert.equal(firstCall.callOpts.provider, 'gemini');
    assert.equal(firstCall.callOpts.model, 'gemini-2.5-flash');
    assert.ok(firstCall.specs.some((s) => s.function.name === 'qq_ping'));
    assert.ok(!firstCall.specs.some((s) => s.function.name === 'denied_tool_example'));
    // Harness 包尾：每轮现算的模块上下文（text 是函数）进本次请求的包尾，不进 system（否则一变就打穿 QQ 会话前缀）；
    // 写死的规则文字留在 system 正文。两次请求的 system 逐字节相同，包尾每次重新生成。
    assert.match(firstCall.callOpts.runtimeTail.text, /今天天气晴/);
    assert.doesNotMatch(firstCall.messages[0].content, /今天天气晴/);
    assert.match(firstCall.messages[0].content, /不要刷屏/);
    assert.doesNotMatch(firstCall.callOpts.runtimeTail.text, /不要刷屏/);
    assert.equal(seenCalls.length, 2);
    assert.equal(seenCalls[1].messages[0].content, firstCall.messages[0].content);
    assert.match(seenCalls[1].callOpts.runtimeTail.text, /今天天气晴/);
    assert.equal(hasRuntimeTailResidue(seenCalls[1].messages), false, '正文里没有包尾');
    assert.equal(hasRuntimeTailResidue(store.load(created.sessionId).frames), false, 'QQ 会话落盘帧无包尾残留');
    assert.ok(Array.isArray(firstCall.messages[1].content));
    assert.equal(firstCall.messages[1].content[1].type, 'image');

    // Verify session events emitted for hub.onSessionEvent
    assert.deepEqual(events.map((x) => x.ev.type), ['user/message', 'turn/start', 'assistant/message', 'turn/end']);
    assert.equal(events[2].ev.data.message.content[0].text, '收到啦～');
    assert.equal(events[3].ev.data.reason.kind, 'completed');

    // Verify archived session cannot resolve
    await wsReg.archiveSession(created.sessionId);
    const archivedRes = await ctrl.resolveAgent(created.sessionId);
    assert.equal(archivedRes.error.code, 'archived');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Aurabot 记忆模块：记忆召回作为 ephemeral 块放在交给她的内容最前面', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ab-memory-hint-'));
  const prevDataDir = process.env.AURABOT_DATA_DIR;
  process.env.AURABOT_DATA_DIR = dir;
  try {
    const { default: memoryModule } = await import('../src/aurabot/src/modules/memory/index.js');
    const hooks = {};
    const noop = () => {};
    const memory = memoryModule.setup({
      core: { hub: null, http: { query: () => ({}), body: async () => ({}) } },
      dsh: {},
      config: () => ({ memory: { enabled: true, recallCount: 6 } }),
      log: { info: noop, warn: noop, error: noop, debug: noop },
      context: noop,
      on: (name, fn) => { hooks[name] = fn; },
      every: noop,
      tool: noop,
      route: noop,
    });
    assert.ok(memory.add({ text: '小明喜欢吃辣', about: '10001', importance: 0.8 }).id);
    memory.add({ text: '小红上周说过想去海边', importance: 0.5 });
    const chat = { kind: 'private', userId: '10001', chatId: 'qq:10001' };
    const out = hooks.prompt([{ type: 'text', text: '小明喜欢吃辣吗' }], { chat, queryText: '小明喜欢吃辣吗' });
    assert.equal(out.length, 2);
    assert.equal(out[0].type, 'text');
    assert.equal(out[0].ephemeral, true, '记忆召回标成 ephemeral（原生接管会把它分流进包尾）');
    assert.match(out[0].text, /你记得这些事/);
    assert.match(out[0].text, /小明喜欢吃辣/);
    assert.deepEqual(out[1], { type: 'text', text: '小明喜欢吃辣吗' }, '人说的话原样，不带标记');
    // 没想起什么 / 后台会话：内容原样返回
    const none = [{ type: 'text', text: '今天天气' }];
    assert.equal(hooks.prompt(none, { chat: { kind: 'system', chatId: 'system:x' }, queryText: '小明' }), none);
  } finally {
    if (prevDataDir === undefined) delete process.env.AURABOT_DATA_DIR;
    else process.env.AURABOT_DATA_DIR = prevDataDir;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('native SessionController：ephemeral 记忆召回进包尾（每步都带），不并进用户消息、不落盘；插话自带的召回进之后各步的包尾；下一回合不残留', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ab-native-ephemeral-'));
  try {
    const store = new SessionStore(dir);
    const seen = [];
    let round = 0;
    let agentRef = null;
    const fakeLlm = {
      ready: () => true,
      async chatRetry(messages, _specs, _onDelta, _tries, callOpts) {
        round++;
        seen.push({ messages: structuredClone(messages), tail: callOpts && callOpts.runtimeTail ? callOpts.runtimeTail.text : '' });
        if (round === 1) {
          // 第一步生成期间来了一句插话，hub 照样给它附上了这句相关的记忆召回
          const r = await agentRef.steer({ content: [
            { type: 'text', text: '（你记得这些事：小红上周说过想去海边）', ephemeral: true },
            { type: 'text', text: '小红也来了' },
          ] });
          assert.equal(r.steered, true);
          return { text: '', reasoning: '', toolCalls: [{ id: 'tc1', name: 'qq_ping', args: {} }] };
        }
        return { text: '好呀～', reasoning: '', toolCalls: [] };
      },
    };
    const config = { context: { maxFrames: 40, maxTokens: 64000, keepTailFrames: 8, windowTokens: 128000 }, huanqi: { processGuard: false }, persona: { files: [] } };
    const loop = new AgentLoop({ store, llm: fakeLlm, tools: new ToolRegistry(), config });
    const wsReg = createNativeWorkspaceRegistry({ dataDir: dir });
    const ws = await wsReg.create(path.join(dir, 'qq'), 'Aurabot · QQ');
    const ctrl = createNativeSessionController({ store, loop, baseTools: new ToolRegistry(), workspaceRegistry: wsReg });
    const created = await ctrl.create({ workspaceId: ws.id, agentPreset: 'social' });
    const { agent } = await ctrl.resolveAgent(created.sessionId);
    agentRef = agent;
    agent.ctx.tools.register({ name: 'qq_ping', description: 'ping', parameters: { type: 'object', properties: {} }, execute: async () => ({ ok: true }) });

    const admitted = await createNativeAttachments().admitPromptContent([
      { type: 'text', text: '（你记得这些事：小明喜欢吃辣）', ephemeral: true },
      { type: 'text', text: '晚上吃什么' },
      { type: 'image', data: 'QUJDRA==', mediaType: 'image/png' },
    ]);
    assert.equal(admitted[0].ephemeral, true, '附件准入保留 ephemeral 标记');
    assert.equal(admitted[1].ephemeral, undefined);
    const res = await agent.followup({ content: admitted, source: { kind: 'aurabot' } });
    assert.equal(res.ok, true);
    assert.equal(seen.length, 2);

    const users = store.load(created.sessionId).frames.filter((f) => f.type === FRAME.USER);
    assert.deepEqual(users.map((f) => f.text), ['晚上吃什么', '小红也来了'], '落盘的只有人说的话（含插话）');
    assert.match(seen[0].tail, /小明喜欢吃辣/, '记忆召回在第 1 步的包尾');
    assert.doesNotMatch(seen[0].tail, /海边/);
    assert.match(seen[1].tail, /小明喜欢吃辣/, '本回合每一步都带着');
    assert.match(seen[1].tail, /海边/, '插话自带的召回进之后各步的包尾');
    for (const c of seen) {
      assert.equal(JSON.stringify(c.messages).includes('你记得这些事'), false, '正文里没有记忆召回');
      assert.equal(hasRuntimeTailResidue(c.messages), false);
    }
    assert.equal(seen[1].messages[0].content, seen[0].messages[0].content, 'system 不变');
    assert.equal(JSON.stringify(store.load(created.sessionId).frames).includes('你记得这些事'), false, '不落盘');

    // 下一回合：没有新的召回 → 包尾里也没有上一回合的
    const res2 = await agent.followup({ content: [{ type: 'text', text: '那就火锅' }] });
    assert.equal(res2.ok, true);
    assert.doesNotMatch(seen[2].tail, /你记得这些事/);

    // 只有 ephemeral、没有正文也没有图：照旧当正文，不因为分流变成空消息被丢掉
    const res3 = await agent.followup({ content: [{ type: 'text', text: '（你记得这些事：只有这一块）', ephemeral: true }] });
    assert.equal(res3.ok, true);
    const lastUser = store.load(created.sessionId).frames.filter((f) => f.type === FRAME.USER).pop();
    assert.equal(lastUser.text, '（你记得这些事：只有这一块）');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('bridge 模式：ephemeral 标记不跨进程交给 DSH，块照旧是一块普通文字', async () => {
  const execCalls = [];
  const control = {
    whoHas: () => [{ id: 'host-1', host: 'fake-host' }],
    exec: async (_hostId, cap, action, args) => {
      execCalls.push({ cap, action, args });
      if (action === 'attach') return { handleId: 'h-' + args.sessionId, session: { id: args.sessionId } };
      return { delivered: true, sessionId: args.sessionId };
    },
    subscribe: () => () => {},
  };
  const ctrl = createBridgeSessionController(control, { revalidateMs: 60000 });
  const { agent } = await ctrl.attach('s1');
  await agent.followup({ content: [{ type: 'text', text: '（你记得这些事：x）', ephemeral: true }, { type: 'text', text: '在吗' }] });
  await agent.steer({ content: [{ type: 'text', text: '（你记得这些事：y）', ephemeral: true }, { type: 'text', text: '还有' }] });
  const sent = execCalls.filter((c) => c.action === 'followup' || c.action === 'steer').map((c) => c.args.content);
  assert.deepEqual(sent, [
    [{ type: 'text', text: '（你记得这些事：x）' }, { type: 'text', text: '在吗' }],
    [{ type: 'text', text: '（你记得这些事：y）' }, { type: 'text', text: '还有' }],
  ]);
});
