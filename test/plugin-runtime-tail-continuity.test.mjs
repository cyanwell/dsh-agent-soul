// 插件双通道适配测试（基于 PR #39 <runtime_tail> 包尾架构）：
//   1. 新会话记忆初始化（dejavuContinuity）仅首轮一次性注入，作为普通对话上下文并入首轮 user 轮次
//      （不进 <runtime_tail>，不升格为常驻 system / leadingCheckpoint），与其余历史等同，
//      在触发检查点压缩（compactNativeSession）或预算裁剪时被正常压缩/淘汰；
//   2. 认识卡主动推送等临时记忆通过 PluginHost.registerTailProvider 进 <runtime_tail>，绝不落盘、不破坏前缀缓存；
//   3. 插件卸载/停用时 tailProvider 100% 清理，异常与超时严格 fail-open。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { createPluginHost } from '../src/kernel/plugin-host.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import {
  assembleSixSlotMessages,
  compactNativeSession,
  prepareHarnessContext,
} from '../src/agent/context-manager.mjs';
import { toAnthropicMessages } from '../src/llm/client.mjs';
import {
  RUNTIME_TAIL_OPEN,
  RUNTIME_TAIL_CLOSE,
  hasRuntimeTailResidue,
} from '../src/agent/runtime-tail.mjs';

function makeTmpDir(prefix = 'soul-tail-plugin-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

test('PluginHost: registerTailProvider 收集、超时/异常 fail-open 与卸载 100% 清理', async () => {
  const host = createPluginHost();
  host.registerBuiltin({
    id: 'demo-tail',
    name: 'Demo Tail Plugin',
    version: '1.0.0',
    activate(ctx) {
      ctx.registerTailProvider({
        id: 'dejavu-card',
        timeoutMs: 300,
        handler: async ({ latestUserText }) => {
          if (!String(latestUserText || '').includes('薄荷')) return null;
          return {
            id: 'dejavu-card',
            title: '既视感认识卡',
            text: '[既视感] 0.88 · 阳台水培薄荷：已长出新芽',
          };
        },
      });
      ctx.registerTailProvider({
        id: 'broken-provider',
        timeoutMs: 120,
        handler: async () => {
          throw new Error('simulated provider failure');
        },
      });
      ctx.registerTailProvider({
        id: 'slow-provider',
        timeoutMs: 60,
        handler: () => new Promise((resolve) => {
          const t = setTimeout(() => resolve({ id: 'slow', text: 'too late' }), 500);
          t.unref?.();
        }),
      });
    },
  });

  const act = await host.activate('demo-tail');
  assert.equal(act.ok, true);
  assert.equal(host.getPluginView('demo-tail').counts.tailProviders, 3);
  assert.equal(host.view().dynamicTailProviders, 3);

  const hit = await host.collectRuntimeTailSections({
    sessionId: 's-1',
    step: 1,
    latestUserText: '阳台水培薄荷最近怎么样了？',
  });
  assert.equal(hit.length, 1);
  assert.equal(hit[0].id, 'dejavu-card');
  assert.equal(hit[0].title, '既视感认识卡');
  assert.match(hit[0].text, /阳台水培薄荷/);

  const miss = await host.collectRuntimeTailSections({
    sessionId: 's-1',
    step: 1,
    latestUserText: '今天天气不错',
  });
  assert.deepEqual(miss, []);

  // 停用插件后所有 tailProvider 必须 100% 清理
  await host.deactivate('demo-tail');
  assert.equal(host.view().dynamicTailProviders, 0);
  const afterDispose = await host.collectRuntimeTailSections({
    sessionId: 's-1',
    step: 1,
    latestUserText: '阳台水培薄荷最近怎么样了？',
  });
  assert.deepEqual(afterDispose, []);
});

test('AgentLoop + PluginHost: 初始化一次性注入并入普通历史、认识卡仅进 <runtime_tail> 且压缩检查点正常压缩初始化', async () => {
  const dir = makeTmpDir();
  try {
    const store = new SessionStore(dir);
    const tools = new ToolRegistry();
    tools.register({
      name: 'demo_ping',
      description: 'ping tool for multi-step turn test',
      parameters: { type: 'object', properties: {} },
      handler: async () => ({ ok: true, pong: true }),
    });

    const llmCalls = [];
    const fakeLlm = {
      async chatRetry(messages, _specs, _onDelta, _retries, callOpts) {
        llmCalls.push({
          messages: structuredClone(messages),
          runtimeTail: callOpts && callOpts.runtimeTail ? structuredClone(callOpts.runtimeTail) : null,
        });
        // 第 1 回合第 1 步触发一次工具调用，验证多步内包尾冻结且正文严格只追加
        if (llmCalls.length === 1) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [{ id: 'tc_1', name: 'demo_ping', args: {} }],
            usage: { inputTokens: 200, outputTokens: 20, cacheReadTokens: 0 },
          };
        }
        return {
          text: `第 ${llmCalls.length} 次回复：已收到并继续推进。`,
          reasoning: '',
          toolCalls: [],
          usage: { inputTokens: 260, outputTokens: 24, cacheReadTokens: 200 },
        };
      },
    };

    const loop = new AgentLoop({
      store,
      llm: fakeLlm,
      tools,
      config: {
        context: { maxFrames: 40, maxTokens: 32000, keepTailFrames: 8, windowTokens: 128000 },
        huanqi: { processGuard: false },
        persona: { files: [] },
      },
    });

    const INIT_UNIQUE_SENTINEL = 'UNIQUE_CONTINUITY_LONG_BODY_DETAIL_V3';
    const INIT_LONG_TEXT = '【会话接续 · 既视感 3.0 真实记忆初始化】上次我们详细讨论了阳台水培薄荷的补光支架方案与营养液配比，'
      + '并记录了连续多轮的历史原文细节用于无缝衔接上下文。'.repeat(4)
      + INIT_UNIQUE_SENTINEL + '。';
    let continuityCalls = 0;
    let recallCalls = 0;
    const host = createPluginHost({ loop });
    host.registerBuiltin({
      id: 'dejavu',
      name: '既视感 3.0 测试桩',
      version: '3.0.0',
      activate(ctx) {
        ctx.registerService('dejavuContinuity', {
          consume({ host: h, sessionId, isNewSession }) {
            continuityCalls += 1;
            if (!isNewSession || continuityCalls > 1) return { ok: true, injected: false };
            return {
              ok: true,
              injected: true,
              text: `${INIT_LONG_TEXT} (${h}/${sessionId})`,
            };
          },
        });
        ctx.registerTailProvider({
          id: 'dejavu-card',
          timeoutMs: 500,
          handler: async ({ latestUserText }) => {
            recallCalls += 1;
            if (!String(latestUserText || '').includes('水培薄荷')) return null;
            return {
              id: 'dejavu-card',
              title: '既视感认识卡',
              text: '[既视感] 0.91 · 阳台水培薄荷：已发芽并计划加装补光支架 [log:s0#seq=1]',
            };
          },
        });
      },
    });
    assert.equal((await host.activate('dejavu')).ok, true);

    const sessionId = store.create().id;
    const events = [];
    store.append(sessionId, FRAME.USER, { text: '今天继续看看我阳台的水培薄荷和补光支架方案。' });
    const r1 = await loop.turn(sessionId, (ev) => events.push(ev));
    assert.equal(r1.steps, 2);
    assert.equal(continuityCalls, 1, '新会话初始化只在首轮消费一次');
    assert.equal(recallCalls, 1, '认识卡主动推送在多步回合中只在 steps===1 查一次并整回合冻结');

    // 验证第 1 回合两步的报文划分
    assert.equal(llmCalls.length, 2);
    for (let i = 0; i < 2; i++) {
      const call = llmCalls[i];
      const bodyStr = JSON.stringify(call.messages);
      const tailText = call.runtimeTail ? call.runtimeTail.text : '';
      // 1) 新会话初始化并入首轮 user 消息（与普通历史等同），不进 system 也不进 <runtime_tail>
      assert.equal(call.messages[0].role, 'system');
      assert.doesNotMatch(String(call.messages[0].content), /既视感 3\.0 真实记忆初始化/, '初始化内容不得写进顶层 system');
      assert.equal(call.messages[1].role, 'user', '初始化应与首条用户消息合并为普通 user 轮次，绝不升格为 role=system');
      assert.match(String(call.messages[1].content), /既视感 3\.0 真实记忆初始化/, `step ${i + 1} 首轮 user 应包含一次性初始化内容`);
      assert.match(String(call.messages[1].content), /水培薄荷和补光支架方案/, `step ${i + 1} 首轮 user 保留人类原话`);
      assert.doesNotMatch(tailText, /既视感 3\.0 真实记忆初始化/, '会话初始化绝不得进入 <runtime_tail>');
      // Anthropic 协议转换也必须把初始化留在对话 messages[0] 而非顶层 system
      const anth = toAnthropicMessages(call.messages);
      assert.doesNotMatch(String(anth.system || ''), /既视感 3\.0 真实记忆初始化/, 'Anthropic 顶层 system 不得携带一次性初始化');
      assert.equal(anth.messages[0].role, 'user');
      assert.match(JSON.stringify(anth.messages[0]), /既视感 3\.0 真实记忆初始化/);

      // 2) 认识卡主动推送只在 <runtime_tail> 里，绝不污染正文
      assert.doesNotMatch(bodyStr, /\[既视感\] 0\.91/, `step ${i + 1} 正文绝不得包含临时认识卡推送`);
      assert.equal(hasRuntimeTailResidue(call.messages), false, '正文无包尾信封残留');
      assert.ok(tailText.startsWith(RUNTIME_TAIL_OPEN) && tailText.endsWith(RUNTIME_TAIL_CLOSE));
      assert.match(tailText, /===== 既视感认识卡 =====/);
      assert.match(tailText, /\[既视感\] 0\.91 · 阳台水培薄荷/);
      assert.ok(call.runtimeTail.sections.some((s) => s.id === 'dejavu-card'));
    }

    // 3) 多步正文前缀严格只追加（step 2 正文前 N 条与 step 1 完全一致）
    assert.deepEqual(
      llmCalls[1].messages.slice(0, llmCalls[0].messages.length),
      llmCalls[0].messages,
      '第 2 步正文前缀应与第 1 步逐字节一致',
    );

    // 4) 遥测与包尾排障留底都可观测到 dejavu-card
    const telemetries = events.filter((e) => e && e.type === 'cache_telemetry');
    assert.equal(telemetries.length, 2);
    assert.ok(telemetries[0].runtimeTail.sections.includes('dejavu-card'));
    assert.ok(telemetries[1].runtimeTail.sections.includes('dejavu-card'));
    assert.equal(telemetries[1].prefixStable, true, '第 2 步正文前缀缓存必须保持稳定');
    const lastTail1 = loop.lastRuntimeTail(sessionId);
    assert.ok(lastTail1 && lastTail1.sections.includes('dejavu-card'));

    // 5) 落盘帧：以 FRAME.SYSTEM(kind='dejavu-continuity') 留档（不是 summary 检查点），绝不包含认识卡推送或包尾信封
    const framesAfterTurn1 = store.load(sessionId).frames;
    const initFrame = framesAfterTurn1.find((f) => f.type === FRAME.SYSTEM && f.kind === 'dejavu-continuity');
    assert.ok(initFrame, '初始化应落盘为 FRAME.SYSTEM(kind=dejavu-continuity)');
    assert.equal(framesAfterTurn1.some((f) => f.type === 'summary' && f.kind === 'dejavu-continuity'), false);
    assert.equal(JSON.stringify(framesAfterTurn1).includes('[既视感] 0.91'), false, '认识卡推送绝不落盘');
    assert.equal(hasRuntimeTailResidue(framesAfterTurn1), false, '落盘帧无包尾残留');

    // 6) 第 2 回合（不触发认识卡）：初始化正常留在首轮历史中且前缀只追加，上回合认识卡从包尾消失
    store.append(sessionId, FRAME.USER, { text: '好的，接下来顺便看看今天的日程安排吧。' });
    const r2 = await loop.turn(sessionId, (ev) => events.push(ev));
    assert.equal(r2.steps, 1);
    assert.equal(continuityCalls, 1, '老会话绝不重复消费初始化');
    assert.equal(recallCalls, 2, '新回合重新触发一次认识卡检索');
    assert.equal(llmCalls.length, 3);

    const turn2 = llmCalls[2];
    const turn2BodyStr = JSON.stringify(turn2.messages);
    const turn2TailText = turn2.runtimeTail ? turn2.runtimeTail.text : '';
    assert.match(turn2BodyStr, /既视感 3\.0 真实记忆初始化/, '压缩前第 2 回合初始化正常留在普通历史中');
    assert.deepEqual(
      turn2.messages.slice(0, llmCalls[1].messages.length),
      llmCalls[1].messages,
      '跨回合正文前缀严格只追加',
    );
    assert.doesNotMatch(turn2TailText, /\[既视感\] 0\.91/, '上一回合的认识卡推送不得残留到下一回合包尾');
    const telemetries2 = events.filter((e) => e && e.type === 'cache_telemetry');
    assert.equal(telemetries2[2].prefixStable, true, '跨回合正文前缀缓存保持稳定');

    // 7) 预算裁剪验证：预算紧张时，首轮（含初始化上下文）按普通老轮次被正常裁剪，绝不被当成 leadingCheckpoint 钉死
    const trimmed = assembleSixSlotMessages({
      persona: '人设',
      manual: '说明',
      index: '',
      historyMessages: [
        { role: 'user', content: `【会话接续 · 既视感 3.0 真实记忆初始化】${'旧初始化背景细节'.repeat(80)}\n\n首轮问题` },
        { role: 'assistant', content: '首轮回复内容'.repeat(20) },
        { role: 'user', content: '最新一轮问题' },
        { role: 'assistant', content: '最新一轮回复' },
      ],
      runtimeTail: true,
      maxTokens: 200,
      minHistoryTurns: 1,
    });
    assert.ok(trimmed.droppedHistoryMessages >= 2, '预算紧张时包含初始化的首轮应像普通老轮次一样被裁剪');
    assert.equal(
      JSON.stringify(trimmed.messages).includes('旧初始化背景细节'),
      false,
      '被裁剪的初始化内容不得作为 leadingCheckpoint 永久滞留',
    );

    // 8) 压缩检查点验证：多轮后触发 compactNativeSession，初始化帧必须与其他早期上下文一起被正常压缩
    for (let t = 3; t <= 6; t++) {
      store.append(sessionId, FRAME.USER, { text: `第 ${t} 轮正常对话内容：推进项目模块 ${t} 的设计与验收。` });
      await loop.turn(sessionId, () => {});
    }
    const cmp = compactNativeSession({
      store,
      sessionId,
      reason: 'watermark-test',
      keepTailFrames: 4,
      ratio: 0.6,
      force: true,
    });
    assert.equal(cmp.ok, true);
    assert.equal(cmp.compacted, true, '应成功生成压缩检查点');
    assert.ok(
      cmp.coveredFromSeq <= initFrame.seq && initFrame.seq <= cmp.coveredToSeq,
      `初始化帧 seq=${initFrame.seq} 必须落入压缩覆盖区间 [${cmp.coveredFromSeq}, ${cmp.coveredToSeq}]`,
    );

    // 压缩后发起新一轮：活跃窗口应从新检查点开始，原始初始化全文已被正常压缩出活跃上下文（不再原文滞留）
    store.append(sessionId, FRAME.USER, { text: '压缩之后继续推进下一步吧。' });
    const preparedAfterCompact = prepareHarnessContext({
      store,
      sessionId,
      persona: '人设',
      manual: '说明',
      index: '',
      runtimeTail: true,
      autoCompact: false,
    });
    assert.equal(
      JSON.stringify(preparedAfterCompact.messages).includes(INIT_UNIQUE_SENTINEL),
      false,
      '触发压缩检查点后，原始初始化正文应已被正常压缩，不再常驻活跃上下文',
    );
    assert.match(
      JSON.stringify(preparedAfterCompact.messages),
      /内嵌 Harness 检查点摘要/,
      '压缩后活跃上下文应由标准检查点摘要承接',
    );

    await loop.turn(sessionId, () => {});
    const postCompactCall = llmCalls[llmCalls.length - 1];
    assert.equal(
      JSON.stringify(postCompactCall.messages).includes(INIT_UNIQUE_SENTINEL),
      false,
      '压缩后实际发往 LLM 的正文中也不得残留未压缩的初始化原文',
    );
    assert.equal(continuityCalls, 1, '压缩后仍是同一老会话，绝不重新触发初始化注入');

    await host.disposeAll();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
