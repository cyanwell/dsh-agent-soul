import assert from 'node:assert/strict';
import test from 'node:test';
import {
  estimateContextTokens, framesToDialogWithMeta, prepareHarnessContext, repairToolMessageProtocol,
} from '../src/agent/context-manager.mjs';
import { toOpenAIMessages } from '../src/llm/client.mjs';
import { FRAME } from '../src/session/frame.mjs';

const user = (text) => ({ type: FRAME.USER, text });
const assistant = (text, fields = {}) => ({ type: FRAME.ASSISTANT, turnId: 'turn', text, ...fields });
const call = (callId, fields = {}) => ({
  type: FRAME.TOOL_CALL, turnId: 'turn', callId, name: 'read_file', args: { path: 'fixture.mjs' }, ...fields,
});
const result = (callId, content, fields = {}) => ({
  type: FRAME.TOOL_RESULT, turnId: 'turn', callId, content, batchSize: 1, ...fields,
});

test('缺失旧批次结果时保留下一批的助手正文、调用和各自推理', () => {
  const turnThinkingMap = new Map([
    ['first', { protocol: 'openai', reasoningContent: 'first thought' }],
    ['second', { protocol: 'openai', reasoningContent: 'second thought' }],
  ]);
  const { messages } = framesToDialogWithMeta([
    user('排查文件'), assistant('读取入口'), call('first'),
    assistant('现在读取配置'), call('second'), result('second', '配置真实输出'),
  ], { turnThinkingMap });
  const wire = toOpenAIMessages(repairToolMessageProtocol(messages));
  assert.deepEqual(wire.filter((m) => m.role === 'assistant').map((m) => ({
    content: m.content, reasoning: m.reasoning_content, ids: m.tool_calls?.map((tc) => tc.id),
  })), [
    { content: '读取入口', reasoning: 'first thought', ids: ['first'] },
    { content: '现在读取配置', reasoning: 'second thought', ids: ['second'] },
  ]);
  assert.deepEqual(wire.filter((m) => m.role === 'tool').map((m) => m.content), [
    '[tool result unavailable]', '配置真实输出',
  ]);
});

test('跨步骤复用调用 ID 时按帧步骤匹配真实结果与折叠指针', () => {
  const { messages } = framesToDialogWithMeta([
    user('比较两个输出'), assistant('步骤一', { step: 1 }), call('reused', { step: 1 }),
    assistant('步骤二', { step: 2 }), call('reused', { step: 2 }),
    result('reused', '步骤一结果', { step: 1, __projectedContent: '[TOOL_REF v4log:fixture#seq=3]' }),
    result('reused', '步骤二结果', { step: 2 }),
  ]);
  repairToolMessageProtocol(messages);
  assert.deepEqual(messages.filter((m) => m.role === 'tool').map((m) => m.content), [
    '[TOOL_REF v4log:fixture#seq=3]', '步骤二结果',
  ]);
});

test('工具修复须计入可裁剪历史的发送预算', () => {
  const frames = [
    user('旧请求的材料。'.repeat(800)), assistant('读取旧文件'), call('missing-result'),
    user('请回答新问题'),
  ];
  const options = { store: { recent: () => frames }, sessionId: 'budget-fixture', autoCompact: false };
  const maxTokens = prepareHarnessContext({ ...options, maxTokens: 100_000 }).totalTokens;
  assert.ok(maxTokens > 2000, '夹具应超过准备阶段的预算下限');
  const prepared = prepareHarnessContext({ ...options, maxTokens });
  const wire = toOpenAIMessages(repairToolMessageProtocol(prepared.messages));
  const outgoingTokens = estimateContextTokens(wire);
  assert.ok(outgoingTokens <= maxTokens, `发送 ${outgoingTokens} token，预算 ${maxTokens} token，旧轮可整轮裁剪`);
});
