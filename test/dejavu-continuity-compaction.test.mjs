import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { AgentLoop } from '../src/agent/loop.mjs';
import {
  prepareHarnessContext,
  compactNativeSession,
  assembleSixSlotMessages,
  selectActiveWindowFrames,
  framesToDialogWithMeta,
} from '../src/agent/context-manager.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { toAnthropicMessages, toGeminiRequest } from '../src/llm/client.mjs';

function makeTmpDir(tag) {
  return fs.mkdtempSync(path.join(os.tmpdir(), `agentsoul-dev-${tag}-`));
}

test('dejavu-continuity: injects once into Turn 1 user history, stays out of OpenAI/Anthropic/Gemini system, trims under budget, and compacts cleanly', async () => {
  const dir = makeTmpDir('continuity');
  try {
    const store = new SessionStore(dir);
    const sid = 's_dev_continuity_check';
    store.create(dir, 'test', { id: sid });

    const INIT_SENTINEL = 'DEV_CONTINUITY_SENTINEL_776655';
    const INIT_TEXT = [
      '【会话接续 · 既视感3.0初始化】',
      '上一次协作开发与模块联调的背景回顾，用于验证超过摘要截断窗口后的检查点压缩行为。',
      '补充上下文段落：这里包含若干轮历史讨论要点、架构边界结论与待办清单，确保总长度远超一百二十字符。',
      `唯一锚点标记：${INIT_SENTINEL}`,
    ].join('\n');

    let continuityCalls = 0;
    const fakeContinuity = {
      consume: () => {
        continuityCalls += 1;
        return { ok: true, injected: true, text: INIT_TEXT };
      },
    };

    const recordedCalls = [];
    const fakeLlm = {
      async chatRetry(messages) {
        recordedCalls.push({ messages: JSON.parse(JSON.stringify(messages)) });
        return { text: `收到回复#${recordedCalls.length}`, toolCalls: [] };
      },
    };

    const fakeTools = { specs: () => [], run: async () => '' };
    const loop = new AgentLoop({
      store,
      llm: fakeLlm,
      tools: fakeTools,
      config: {
        context: {
          maxTokens: 32000,
          keepTailFrames: 6,
          compactWatermarkRatio: 0.9,
          prefixCacheMode: 'sticky-epoch',
        },
        huanqi: { processGuard: false },
      },
    });
    loop.__dejavuContinuity = fakeContinuity;

    // Turn 1: triggers one-shot continuity injection
    store.append(sid, FRAME.USER, { text: '你好，我们开始今天的协作任务' });
    await loop.turn(sid, { maxSteps: 2, autoCompact: false });

    assert.equal(continuityCalls, 1, 'continuity.consume 应仅被调用一次');
    const framesAfterTurn1 = store.load(sid).frames;
    const initFrame = framesAfterTurn1.find((f) => f && f.kind === 'dejavu-continuity');
    assert.ok(initFrame, '应落盘 dejavu-continuity 帧');
    assert.equal(initFrame.type, FRAME.SYSTEM, '落盘帧类型应为 FRAME.SYSTEM 而非 summary');

    // OpenAI / Anthropic / Gemini: never hoisted into top-level system
    const call1 = recordedCalls[0].messages;
    assert.equal(call1[0].role, 'system');
    assert.ok(!String(call1[0].content).includes(INIT_SENTINEL), 'OpenAI 顶层 system 不得包含初始化记忆');
    assert.equal(call1[1].role, 'user');
    assert.ok(String(call1[1].content).includes(INIT_SENTINEL), '首轮 user 消息应合并包含初始化记忆');
    assert.ok(String(call1[1].content).includes('你好，我们开始今天的协作任务'), '首轮 user 消息应保留用户原文');

    const anth = toAnthropicMessages(call1);
    const anthSystemStr = typeof anth.system === 'string' ? anth.system : JSON.stringify(anth.system || '');
    assert.ok(!anthSystemStr.includes(INIT_SENTINEL), 'Anthropic 顶层 system 不得抬升初始化记忆');
    assert.equal(anth.messages[0].role, 'user');
    assert.ok(JSON.stringify(anth.messages[0]).includes(INIT_SENTINEL), 'Anthropic 首条消息应包含初始化记忆');

    const gem = toGeminiRequest(call1, []);
    const gemSysStr = JSON.stringify(gem.systemInstruction || '');
    assert.ok(!gemSysStr.includes(INIT_SENTINEL), 'Gemini systemInstruction 不得抬升初始化记忆');
    assert.ok(JSON.stringify(gem.contents[0]).includes(INIT_SENTINEL), 'Gemini 首条对话 contents 应包含初始化记忆');

    // Turn 2: no duplicate injection; Turn 1 + continuity stays in ordinary history
    store.append(sid, FRAME.USER, { text: '继续推进第二步' });
    await loop.turn(sid, { maxSteps: 2, autoCompact: false });
    assert.equal(continuityCalls, 1, '第二轮不得重复触发 continuity 注入');
    const call2 = recordedCalls[1].messages;
    assert.equal(call2[1].role, 'user');
    assert.ok(String(call2[1].content).includes(INIT_SENTINEL), '未压缩前第二轮仍正常保留首轮初始化内容');

    // Add more turns to exercise tight budget trimming & checkpoint compaction
    for (let i = 3; i <= 6; i++) {
      store.append(sid, FRAME.USER, { text: `第${i}轮讨论内容：` + '研发细节记录'.repeat(25) });
      store.append(sid, FRAME.ASSISTANT, { text: `第${i}轮助手回复：` + '实现结果说明'.repeat(25) });
    }

    // Tight budget trimming drops Turn 1 (including continuity) like ordinary history
    const activeBeforeCompact = selectActiveWindowFrames(store.load(sid).frames).frames;
    const dialogBeforeCompact = framesToDialogWithMeta(activeBeforeCompact).messages;
    const trimmed = assembleSixSlotMessages({
      persona: '测试人格',
      manual: '',
      index: '',
      historyMessages: dialogBeforeCompact,
      maxTokens: 220,
      minHistoryTurns: 1,
    });
    assert.ok(trimmed.droppedHistoryMessages >= 2, '紧预算下应正常裁剪早期轮次');
    assert.ok(!JSON.stringify(trimmed.messages).includes(INIT_SENTINEL), '紧预算下初始化记忆不得被锁进 leadingCheckpoints');

    // Checkpoint compaction covers initFrame.seq and removes raw continuity body
    const compactRes = compactNativeSession({
      store,
      sessionId: sid,
      reason: 'test-checkpoint',
      keepTailFrames: 4,
      ratio: 0.6,
      force: true,
    });
    assert.equal(compactRes.compacted, true, 'compactNativeSession 应成功压缩');
    assert.ok(
      compactRes.coveredFromSeq <= initFrame.seq && initFrame.seq <= compactRes.coveredToSeq,
      `压缩范围 (${compactRes.coveredFromSeq}-${compactRes.coveredToSeq}) 应覆盖 initFrame.seq (${initFrame.seq})`,
    );

    const prepAfter = prepareHarnessContext({
      store,
      sessionId: sid,
      persona: '测试人格',
      autoCompact: false,
    });
    assert.ok(!JSON.stringify(prepAfter.messages).includes(INIT_SENTINEL), '压缩后原始初始化长正文不应再残留');
    assert.ok(JSON.stringify(prepAfter.messages).includes('会话接续'), '检查点摘要应正常提取首轮背景概要');

    store.append(sid, FRAME.USER, { text: '压缩后的新一轮提问' });
    await loop.turn(sid, { maxSteps: 2, autoCompact: false });
    assert.equal(continuityCalls, 1, '压缩后绝不得重新触发 continuity 注入');
    const callAfterCompact = recordedCalls[recordedCalls.length - 1].messages;
    assert.ok(!JSON.stringify(callAfterCompact).includes(INIT_SENTINEL), '压缩后模型请求不得再残留未压缩原文');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('dejavu-continuity: legacy summary-typed frames remain backward-compatible and compact cleanly', () => {
  const dir = makeTmpDir('legacy');
  try {
    const store = new SessionStore(dir);
    const sid = 's_dev_legacy_continuity';
    store.create(dir, 'test', { id: sid });

    const LEGACY_SENTINEL = 'LEGACY_SUMMARY_CONTINUITY_SENTINEL_99';
    store.append(sid, FRAME.USER, { text: '老会话第一句' });
    const legacyInit = store.append(sid, 'summary', {
      kind: 'dejavu-continuity',
      text: '【会话接续 · 旧版落盘】' + '历史详情填充文本'.repeat(20) + LEGACY_SENTINEL,
    });
    store.append(sid, FRAME.ASSISTANT, { text: '老会话第一轮回复' });
    for (let i = 2; i <= 5; i++) {
      store.append(sid, FRAME.USER, { text: `老会话第${i}轮提问` });
      store.append(sid, FRAME.ASSISTANT, { text: `老会话第${i}轮回复` });
    }

    const active = selectActiveWindowFrames(store.load(sid).frames).frames;
    assert.equal(active[0].type, FRAME.USER, '旧版 dejavu-continuity 帧不得截断首条 USER 帧');
    const dialog = framesToDialogWithMeta(active).messages;
    assert.equal(dialog[0].role, 'user', '旧版 dejavu-continuity 帧同样并入首轮 user 消息');
    assert.ok(String(dialog[0].content).includes(LEGACY_SENTINEL));
    assert.ok(String(dialog[0].content).includes('老会话第一句'));

    const res = compactNativeSession({
      store,
      sessionId: sid,
      keepTailFrames: 4,
      ratio: 0.6,
      force: true,
    });
    assert.equal(res.compacted, true);
    assert.ok(res.coveredFromSeq <= legacyInit.seq && legacyInit.seq <= res.coveredToSeq);
    const activeAfter = selectActiveWindowFrames(store.load(sid).frames).frames;
    assert.ok(!JSON.stringify(activeAfter).includes(LEGACY_SENTINEL), '旧版初始化帧在检查点压缩后同样被清理');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
