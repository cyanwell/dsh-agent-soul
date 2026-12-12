import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { framesToDialogWithMeta, repairToolMessageProtocol } from '../src/agent/context-manager.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';

const user = (text = '继续') => ({ type: FRAME.USER, text });
const assistant = (text, step) => ({ type: FRAME.ASSISTANT, text, turnId: 'turn', step });
const call = (callId, step, extra) => ({
  type: FRAME.TOOL_CALL, turnId: 'turn', step, callId, name: 'read_file', args: { path: 'demo.mjs' }, ...extra,
});
const result = (callId, step, extra) => ({
  type: FRAME.TOOL_RESULT, turnId: 'turn', step, callId, content: 'output for ' + callId, ...extra,
});

function assertProtocol(messages, expected) {
  const groups = [];
  for (let i = 0; i < messages.length; i += 1) {
    const msg = messages[i];
    assert.notEqual(msg.role, 'tool', '每条结果都必须紧随所属助手消息');
    if (!msg.tool_calls) continue;
    assert.equal(msg.role, 'assistant');
    const ids = msg.tool_calls.map((tc) => tc.id);
    assert.equal(new Set(ids).size, ids.length);
    groups.push(ids);
    for (const tc of msg.tool_calls) {
      assert.equal(tc.type, 'function');
      assert.equal(tc.function.name, 'read_file');
      assert.equal(typeof JSON.parse(tc.function.arguments), 'object');
      const response = messages[++i];
      assert.equal(response?.role, 'tool');
      assert.equal(response.tool_call_id, tc.id);
      assert.equal(typeof response.content, 'string');
    }
  }
  assert.deepEqual(groups, expected);
}

function replay(frames, expected) {
  const anchor = { ...user(), seq: 100 };
  const projected = framesToDialogWithMeta([user('开始'), ...frames, anchor], { anchorUserSeq: 100 });
  assert.equal(projected.messages[projected.anchorUserIndex].content, anchor.text);
  const messages = repairToolMessageProtocol(projected.messages);
  assert.equal(messages, projected.messages, '发送前修复须就地完成');
  assertProtocol(messages, expected);
  const copy = structuredClone(messages);
  repairToolMessageProtocol(messages);
  assert.deepEqual(messages, copy, '二次校验必须幂等');
  return messages;
}

test('串行调用保留独立步骤', () => {
  replay([assistant('读取', 1), call('a', 1), result('a', 1), call('b', 2), result('b', 2)], [['a'], ['b']]);
});

test('并行双调用保持帧内调用次序，按 ID 重排逆序结果', () => {
  replay([call('a', 1), call('b', 1), result('b', 1), result('a', 1)], [['a', 'b']]);
});

test('并行三调用保留全部结果', () => {
  replay([call('a', 1), call('b', 1), call('c', 1), result('b', 1), result('c', 1), result('a', 1)], [['a', 'b', 'c']]);
});

test('同一步的 assistant 文本帧插在调用之间', () => {
  const messages = replay([call('a', 1), assistant('补充说明', 1), call('b', 1), result('a', 1), result('b', 1)], [['a', 'b']]);
  assert.equal(messages[1].content, '补充说明');
});

test('老帧无 step，按结果的 batchSize 还原夹在调用间的结果', () => {
  const messages = replay([
    call('a'), result('a', undefined, { batchSize: 2 }),
    assistant('旧版插入的文本'), call('b'), result('b', undefined, { batchSize: 2 }),
    call('c'), result('c'),
  ], [['a', 'b'], ['c']]);
  assert.ok(messages.some((m) => m.content === '旧版插入的文本'));
});

test('折叠参数与 TOOL_REF 保留 call ID 和函数名', () => {
  const args = { path: 'demo.mjs', content: '[FOLDED_ARG: content]' };
  const pointer = '[TOOL_REF v4log:fixture#seq=2]';
  const messages = replay([
    call('a', 1, { __projectedArgs: args }), result('a', 1, { __projectedContent: pointer }),
  ], [['a']]);
  assert.deepEqual(JSON.parse(messages[1].tool_calls[0].function.arguments), args);
  assert.equal(messages[2].content, pointer);
});

test('缺结果补一条合成结果', () => {
  const messages = replay([call('a', 1), call('b', 1), result('b', 1)], [['a', 'b']]);
  assert.equal(messages[2].content, '[tool result unavailable]');
  assert.equal(messages[3].content, 'output for b');
});

test('发送前删除孤儿、重复和跨回合的 tool 结果', (t) => {
  const warnings = t.mock.method(console, 'warn', () => {});
  const messages = replay([
    result('orphan', 1), call('a', 1), result('a', 1), result('a', 1), user(), result('a', 1),
  ], [['a']]);
  assert.equal(messages.filter((m) => m.role === 'tool').length, 1);
  assert.match(warnings.mock.calls[0].arguments[0], /orphaned=3/);
});

test('发送前修复已拆开的历史 assistant/tool 序列', () => {
  const toolCall = (id) => ({ id, type: 'function', function: { name: 'read_file', arguments: '{}' } });
  const msgs = [
    { role: 'assistant', tool_calls: [toolCall('a')] },
    { role: 'assistant', tool_calls: [toolCall('b')] },
    { role: 'tool', tool_call_id: 'a', content: 'output for a' },
    { role: 'tool', tool_call_id: 'b', content: 'output for b' },
  ];
  assertProtocol(repairToolMessageProtocol(msgs), [['a'], ['b']]);
  assert.equal(msgs[1].content, 'output for a');
  assert.equal(msgs[3].content, 'output for b');
});

test('回放连续十轮并行双调用，每次追加后都能发送旧历史', () => {
  const frames = [];
  const expected = [];
  for (let i = 1; i <= 10; i += 1) {
    const a = 'a' + i;
    const b = 'b' + i;
    frames.push(user('轮次 ' + i), call(a), assistant('工作中'), call(b), result(a), result(b), assistant('结束'));
    expected.push([a, b]);
    const messages = replay(frames, expected);
    assert.equal(messages.filter((m) => m.role === 'tool').length, 2 * i);
  }
});

test('续聊已有错位和缺失结果的会话时，AgentLoop 发出的首个请求已修复', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wave0-tools-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new SessionStore(dir);
  const sid = store.create(dir, null, { id: 'wave0-replay' }).id;
  for (const { type, ...payload } of [
    user('旧请求'), call('a'), assistant('旧版插入的文本'), call('b'), result('b'),
    result('orphan'), user('新请求'),
  ]) store.append(sid, type, payload);
  const warnings = t.mock.method(console, 'warn', () => {});
  let requests = 0;
  const loop = new AgentLoop({
    store,
    config: { huanqi: { processGuard: false }, persona: { files: [] } },
    llm: {
      protocol: 'openai',
      async chatRetry(messages) {
        requests += 1;
        assertProtocol(messages, [['a', 'b']]);
        assert.equal(messages.find((m) => m.tool_call_id === 'a').content, '[tool result unavailable]');
        assert.equal(messages.find((m) => m.tool_call_id === 'b').content, 'output for b');
        return { text: '继续执行', toolCalls: [] };
      },
    },
    tools: [],
  });
  const out = await loop.turn(sid, () => {});
  assert.equal(requests, 1);
  assert.equal(out.text, '继续执行');
  assert.ok(warnings.mock.calls.some((c) => /missing=1, orphaned=1/.test(c.arguments[0])));
  const history = store.recent(sid, 30);
  assert.equal(history.some((f) => f.type === FRAME.TOOL_RESULT && f.callId === 'a'), false);
  assert.equal(history.some((f) => f.type === FRAME.TOOL_RESULT && f.callId === 'orphan'), true);
});

test('新帧持久化稳定步号，复用 call ID 的两步保留各自结果、参数和推理', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wave0-tool-steps-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const store = new SessionStore(dir);
  const sid = store.create(dir, null, { id: 'wave0-steps' }).id;
  store.append(sid, FRAME.USER, { text: '读取两份夹具' });
  const tools = new ToolRegistry();
  tools.register({ name: 'read_file', handler: ({ path: file }) => 'fixture output for ' + file });
  const seen = [];
  const loop = new AgentLoop({
    store,
    tools,
    config: { huanqi: { processGuard: false }, persona: { files: [] } },
    llm: {
      protocol: 'openai',
      async chatRetry(messages) {
        seen.push(structuredClone(messages));
        const ordinal = seen.length;
        return ordinal >= 3
          ? { text: '已读取', toolCalls: [] }
          : { text: '读取 ' + ordinal, reasoning: '推理 ' + ordinal, toolCalls: [
            { id: 'reused', name: 'read_file', args: { path: 'fixture' + ordinal + '.mjs' } },
          ] };
      },
    },
  });
  assert.equal((await loop.turn(sid, () => {})).text, '已读取');
  const wire = seen[2];
  assertProtocol(wire, [['reused'], ['reused']]);
  assert.deepEqual(wire.filter((m) => m.tool_calls).map((m) => [
    m.__thinking.reasoningContent, JSON.parse(m.tool_calls[0].function.arguments).path,
  ]), [['推理 1', 'fixture1.mjs'], ['推理 2', 'fixture2.mjs']]);
  assert.deepEqual(wire.filter((m) => m.role === 'tool').map((m) => m.content),
    ['fixture output for fixture1.mjs', 'fixture output for fixture2.mjs']);
  const frames = store.recent(sid, 50).filter((f) => [FRAME.ASSISTANT, FRAME.TOOL_CALL, FRAME.TOOL_RESULT].includes(f.type));
  assert.deepEqual(frames.map(({ step }) => step), [1, 1, 1, 2, 2, 2, 3]);
  assert.equal(new Set(frames.map(({ turnId }) => turnId)).size, 1);
});
