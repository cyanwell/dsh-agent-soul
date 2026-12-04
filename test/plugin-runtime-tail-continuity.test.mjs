// 插件双通道适配测试（基于 PR #39 <runtime_tail> 包尾架构）：
//   1. 新会话记忆初始化（dejavuContinuity / summary kind='dejavu-continuity'）属于常驻正文前缀，绝不进 <runtime_tail>；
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

test('AgentLoop + PluginHost: 新会话初始化常驻正文、认识卡主动推送进 <runtime_tail> 且零破缓存', async () => {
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
          text: llmCalls.length === 2 ? '薄荷状态已确认。' : '收到，继续下一项。',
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
              text: `【会话接续 · 既视感 3.0 真实记忆初始化】(${h}/${sessionId}) 上次我们聊到阳台薄荷补光支架。`,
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
      // 1) 新会话初始化在常驻正文里，绝不进包尾
      assert.match(bodyStr, /既视感 3\.0 真实记忆初始化/, `step ${i + 1} 正文必须包含常驻会话初始化`);
      assert.equal(call.messages[1].role, 'system', '初始化帧应置顶于历史头部作为常驻 system 段');
      assert.doesNotMatch(tailText, /既视感 3\.0 真实记忆初始化/, '会话初始化绝不得进入 <runtime_tail>');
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

    // 5) 落盘帧：包含常驻初始化 summary 帧，绝不包含认识卡推送或包尾信封
    const framesAfterTurn1 = store.load(sessionId).frames;
    assert.equal(framesAfterTurn1.some((f) => f.type === 'summary' && f.kind === 'dejavu-continuity'), true);
    assert.equal(JSON.stringify(framesAfterTurn1).includes('[既视感] 0.91'), false, '认识卡推送绝不落盘');
    assert.equal(hasRuntimeTailResidue(framesAfterTurn1), false, '落盘帧无包尾残留');

    // 6) 第 2 回合（不触发认识卡）：常驻初始化仍在正文头部且前缀只追加，上回合的认识卡已自动从包尾消失
    store.append(sessionId, FRAME.USER, { text: '好的，接下来顺便看看今天的日程安排吧。' });
    const r2 = await loop.turn(sessionId, (ev) => events.push(ev));
    assert.equal(r2.steps, 1);
    assert.equal(continuityCalls, 1, '老会话绝不重复消费初始化');
    assert.equal(recallCalls, 2, '新回合重新触发一次认识卡检索');
    assert.equal(llmCalls.length, 3);

    const turn2 = llmCalls[2];
    const turn2BodyStr = JSON.stringify(turn2.messages);
    const turn2TailText = turn2.runtimeTail ? turn2.runtimeTail.text : '';
    assert.match(turn2BodyStr, /既视感 3\.0 真实记忆初始化/, '第 2 回合常驻初始化仍在正文中');
    assert.deepEqual(
      turn2.messages.slice(0, llmCalls[1].messages.length),
      llmCalls[1].messages,
      '跨回合正文前缀严格只追加',
    );
    assert.doesNotMatch(turn2TailText, /\[既视感\] 0\.91/, '上一回合的认识卡推送不得残留到下一回合包尾');
    const telemetries2 = events.filter((e) => e && e.type === 'cache_telemetry');
    assert.equal(telemetries2[2].prefixStable, true, '跨回合正文前缀缓存保持稳定');

    await host.disposeAll();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
