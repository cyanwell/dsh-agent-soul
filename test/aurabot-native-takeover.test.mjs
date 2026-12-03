import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { hasRuntimeTailResidue } from '../src/agent/runtime-tail.mjs';
import {
  createNativeWorkspaceRegistry,
  createNativeSessionController,
  createNativeAttachments,
} from '../src/aurabot/adapter/native-runtime.mjs';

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
