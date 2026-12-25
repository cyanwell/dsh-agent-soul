import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { AgentLoop } from '../src/agent/loop.mjs';
import { compactNativeSession } from '../src/agent/context-manager.mjs';
import { handleHuanqiRoutes, formatHuanqiCompactMessage } from '../src/web/routes/huanqi-routes.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { stripPromptWrappers } from '../src/db/echo-injection-guard.mjs';
import { openDatabase, configureConnection } from '../src/db/engine.mjs';
import { migrate } from '../src/db/migrate.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { syncNativeSessionToEcho } from '../src/memory/v4-self-echo-sync.mjs';

function makeTmpDir(prefix = 'v462-p0fix-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDirSafe(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

test('1. cache_telemetry syncs providerInputTokens into sixSlots.reconciliation and top-level (null when missing)', async () => {
  const dir = makeTmpDir('v462-prov-in-');
  try {
    const store = new SessionStore(dir);
    const sid = 's_prov_in';
    store.create(dir, 'prov-in-test', { id: sid });
    let callIdx = 0;
    const mockLlm = {
      model: 'mock-m',
      provider: 'mock',
      protocol: 'openai',
      reasoningEffort: 'off',
      stat: { callSeq: 0, usageSeq: 0, usage: null },
      async chatRetry() {
        callIdx += 1;
        if (callIdx === 1) {
          return {
            text: 'hello with usage',
            toolCalls: [],
            usage: { inputTokens: 1234, outputTokens: 20, cacheReadTokens: 1000, cacheHitRatio: 0.810373 },
          };
        }
        return { text: 'hello without usage', toolCalls: [], usage: null };
      },
    };
    const loop = new AgentLoop({
      store,
      llm: mockLlm,
      tools: [],
      config: { dataDir: dir, echoLive: { nativeSelfSync: false }, organs: { huanqi: { enabled: false } } },
    });

    const events1 = [];
    store.append(sid, FRAME.USER, { text: 'first' });
    await loop.turn(sid, (e) => events1.push(e), { maxSteps: 2 });
    const tel1 = events1.find((e) => e.kind === 'cache_telemetry');
    assert.ok(tel1, 'should emit cache_telemetry');
    assert.equal(tel1.reconciliation?.providerInputTokens, 1234);
    assert.equal(tel1.sixSlots?.reconciliation?.providerInputTokens, 1234);
    assert.equal(tel1.providerInputTokens, 1234);

    const events2 = [];
    store.append(sid, FRAME.USER, { text: 'second' });
    await loop.turn(sid, (e) => events2.push(e), { maxSteps: 2 });
    const tel2 = events2.find((e) => e.kind === 'cache_telemetry');
    assert.ok(tel2, 'should emit cache_telemetry on second turn');
    assert.equal(tel2.reconciliation?.providerInputTokens, null);
    assert.equal(tel2.sixSlots?.reconciliation?.providerInputTokens, null);
    assert.equal(tel2.providerInputTokens, null);
    loop.dispose();
  } finally {
    rmDirSafe(dir);
  }
});

test('2. stripPromptWrappers(forQuery:true) strips meta-instruction brackets but preserves real entity brackets', () => {
  const rpWrapped = '【潮汐酒馆RP测试·请自然扮演老板娘苏晚，简洁生动中文回复(80字以内)，不要调用任何文件/shell工具】今晚海上的云层真厚，连半颗星星都看不见。';
  assert.equal(
    stripPromptWrappers(rpWrapped, { forQuery: true }),
    '今晚海上的云层真厚，连半颗星星都看不见。',
  );

  const timeWrapped = '【又过了七天·新会话】晚饭别加那种从松果里剥出来的小果仁哈';
  assert.equal(
    stripPromptWrappers(timeWrapped, { forQuery: true }),
    '晚饭别加那种从松果里剥出来的小果仁哈',
  );

  const multiWrapped = '【第10轮日常闲聊】【潮汐酒馆RP测试】这碗热肉桂奶闻着好香';
  assert.equal(
    stripPromptWrappers(multiWrapped, { forQuery: true }),
    '这碗热肉桂奶闻着好香',
  );

  // Real entity brackets MUST be preserved!
  assert.equal(stripPromptWrappers('【旧盐仓】在哪里？', { forQuery: true }), '【旧盐仓】在哪里？');
  assert.equal(stripPromptWrappers('【AgentSoul】怎么配置？', { forQuery: true }), '【AgentSoul】怎么配置？');
  assert.equal(stripPromptWrappers('【测试】', { forQuery: true }), '【测试】');
});

test('3. v4-self-echo-sync incrementally indexes native dialogue idempotently and enables immediate echoHybridSearch', async () => {
  const dir = makeTmpDir('v462-v4sync-');
  try {
    const dbPath = path.join(dir, 'meta.sqlite');
    const db = openDatabase(dbPath, { readOnly: false });
    configureConnection(db, { readOnly: false, timeoutMs: 3000 });
    migrate(db);
    db.close();

    const store = new SessionStore(dir);
    const sid = 's_native_sync';
    store.create(dir, 'native-sync-test', { id: sid });
    store.append(sid, FRAME.USER, { text: '蓝宝石胸针放在酒窖最里面第三个木桶旁边。' });
    store.append(sid, FRAME.ASSISTANT, { text: '记下了，我对松子严重过敏，绝不碰。' });
    store.append(sid, FRAME.REASONING, { text: '内部思考绝不能入库' });

    const r1 = await syncNativeSessionToEcho({ dbPath, sessionsRoot: store.root, sessionId: sid, store });
    assert.equal(r1.ok, true);
    assert.equal(r1.inserted, 2);

    // Idempotent second call
    const r2 = await syncNativeSessionToEcho({ dbPath, sessionsRoot: store.root, sessionId: sid, store });
    assert.equal(r2.ok, true);
    assert.equal(r2.inserted, 0);

    // Add one more turn and verify incremental sync
    store.append(sid, FRAME.USER, { text: '后巷暗门暗号是三长两短。' });
    store.append(sid, FRAME.ASSISTANT, { text: '明白，敲两短三长会拉警铃。' });
    const r3 = await syncNativeSessionToEcho({ dbPath, sessionsRoot: store.root, sessionId: sid, store });
    assert.equal(r3.ok, true);
    assert.equal(r3.inserted, 2);

    const rdb = openDatabase(dbPath, { readOnly: true });
    configureConnection(rdb, { readOnly: true, timeoutMs: 3000 });
    const wCount = rdb.prepare('SELECT COUNT(*) AS n FROM echo_words').get().n;
    const fCount = rdb.prepare('SELECT COUNT(*) AS n FROM echo_words_fts').get().n;
    assert.equal(wCount, 4);
    assert.equal(fCount, 4);

    const hits = await echoHybridSearch(rdb, '蓝宝石胸针', { limit: 5, enableVector: false });
    rdb.close();
    assert.ok(Array.isArray(hits.results) && hits.results.length >= 1, 'newly synced turn must be searchable immediately');
    assert.ok(
      hits.results.some((x) => String(x.text || x.snippet || x.rawText || JSON.stringify(x)).includes('蓝宝石胸针')),
      'hit must contain 蓝宝石胸针, got: ' + JSON.stringify(hits.results[0]).slice(0, 240),
    );
  } finally {
    rmDirSafe(dir);
  }
});

test('4. HuanQi rejects non-positive savings compaction with no-net-savings while allowing profitable compaction', async () => {
  const dir = makeTmpDir('v462-hq-neg-');
  try {
    const store = new SessionStore(dir);
    const sidSmall = 's_compact_small';
    store.create(dir, 'compact-small', { id: sidSmall });
    for (let i = 1; i <= 6; i += 1) {
      store.append(sidSmall, FRAME.USER, { text: `短聊${i}` });
      store.append(sidSmall, FRAME.ASSISTANT, { text: `回应${i}` });
    }

    const blocked = compactNativeSession({
      store,
      sessionId: sidSmall,
      reason: 'manual-lung-huanqi',
      keepTailFrames: 4,
      ratio: 0.5,
      force: true,
      rejectNonPositiveSavings: true,
    });
    assert.equal(blocked.ok, true);
    assert.equal(blocked.compacted, false);
    assert.equal(blocked.skippedReason, 'no-net-savings');
    assert.equal(blocked.savedTokens, 0);
    assert.ok(Number(blocked.proposedSavedTokens) <= 0);
    assert.ok(formatHuanqiCompactMessage(blocked).includes('避免上下文倒涨'));

    // Route-level check: POST /api/context/huanqi blocks negative savings by default
    let routeStatus = 0;
    let routeBody = null;
    await handleHuanqiRoutes(
      { method: 'POST', headers: {} },
      {},
      new URL('http://127.0.0.1/api/context/huanqi'),
      {
        config: { dataDir: dir },
        store,
        tools: [],
        loop: null,
        readBody: async () => ({ sessionId: sidSmall, force: true, keepTailFrames: 4, ratio: 0.5 }),
        json: (_res, code, body) => { routeStatus = code; routeBody = body; },
        isLoopbackReq: () => true,
        readonlyEnabled: () => false,
        writeAuthorized: () => true,
        rejection: (_k, d) => ({ ok: false, ...d }),
      },
    );
    assert.equal(routeStatus, 200);
    assert.equal(routeBody.compacted, false);
    assert.equal(routeBody.skippedReason, 'no-net-savings');
    assert.equal(routeBody.nextTurnNetFreedTokens, 0);

    // Profitable large session still compacts cleanly
    const sidLarge = 's_compact_large';
    store.create(dir, 'compact-large', { id: sidLarge });
    for (let i = 1; i <= 18; i += 1) {
      store.append(sidLarge, FRAME.USER, { text: `第${i}轮详细日志记录：` + '重复背景说明内容。'.repeat(28) });
      store.append(sidLarge, FRAME.ASSISTANT, { text: `第${i}轮确认回复：` + '常规处理步骤已完成。'.repeat(28) });
    }
    const okRes = compactNativeSession({
      store,
      sessionId: sidLarge,
      reason: 'manual-lung-huanqi',
      keepTailFrames: 4,
      ratio: 0.7,
      force: true,
      rejectNonPositiveSavings: true,
    });
    assert.equal(okRes.ok, true);
    assert.equal(okRes.compacted, true);
    assert.ok(okRes.savedTokens > 0);
  } finally {
    rmDirSafe(dir);
  }
});

test('5. maxSteps exhaustion triggers tool-free finalize call and never returns empty text (with fallback on error)', async () => {
  const dir = makeTmpDir('v462-maxsteps-');
  try {
    const store = new SessionStore(dir);
    const sid = 's_maxsteps_fin';
    store.create(dir, 'maxsteps-finalize', { id: sid });
    let seenFinalizeTools = null;
    let callCount = 0;

    const tools = new ToolRegistry();
    tools.register({
      name: 'ping_tool',
      effect: 'read',
      description: 'returns pong',
      parameters: { type: 'object', properties: {} },
      handler: async () => 'pong',
    });

    const mockLlm = {
      model: 'mock-m',
      provider: 'mock',
      protocol: 'openai',
      reasoningEffort: 'off',
      stat: { callSeq: 0, usageSeq: 0, usage: null },
      async chatRetry(messages, toolSpecs) {
        callCount += 1;
        if (callCount <= 2) {
          return {
            text: '',
            toolCalls: [{ id: `tc_${callCount}`, name: 'ping_tool', args: {} }],
            usage: { inputTokens: 100, outputTokens: 10 },
          };
        }
        seenFinalizeTools = toolSpecs;
        return {
          text: '基于已查到的 pong 结果，这是收尾总结。',
          toolCalls: [],
          usage: { inputTokens: 120, outputTokens: 18 },
        };
      },
    };

    const loop = new AgentLoop({
      store,
      llm: mockLlm,
      tools,
      config: { dataDir: dir, echoLive: { nativeSelfSync: false }, organs: { huanqi: { enabled: false } } },
    });

    store.append(sid, FRAME.USER, { text: '测试触顶收尾' });
    const res = await loop.turn(sid, () => {}, { maxSteps: 2 });
    assert.equal(res.maxStepsReached, true, 'expected maxStepsReached=true, got: ' + JSON.stringify(res));
    assert.equal(res.stepLimitFinalized, true, 'expected stepLimitFinalized=true, got: ' + JSON.stringify(res));
    assert.deepEqual(seenFinalizeTools, [], 'finalize call must disable all tools');
    assert.ok(res.text.includes('收尾总结'), `unexpected reply: ${res.text}`);
    loop.dispose();

    // Fallback when finalize throws: still non-empty limitMessage
    const sid2 = 's_maxsteps_fb';
    store.create(dir, 'maxsteps-fallback', { id: sid2 });
    let c2 = 0;
    const mockFailLlm = {
      model: 'mock-m',
      provider: 'mock',
      protocol: 'openai',
      reasoningEffort: 'off',
      stat: { callSeq: 0, usageSeq: 0, usage: null },
      async chatRetry() {
        c2 += 1;
        if (c2 <= 1) {
          return { text: '', toolCalls: [{ id: 'tc_f1', name: 'ping_tool', args: {} }], usage: null };
        }
        throw new Error('finalize boom');
      },
    };
    const loop2 = new AgentLoop({
      store,
      llm: mockFailLlm,
      tools,
      config: { dataDir: dir, echoLive: { nativeSelfSync: false }, organs: { huanqi: { enabled: false } } },
    });
    store.append(sid2, FRAME.USER, { text: '测试异常兜底' });
    const res2 = await loop2.turn(sid2, () => {}, { maxSteps: 1 });
    assert.equal(res2.maxStepsReached, true);
    assert.ok(res2.text && res2.text.includes('步数上限'), `must fallback to limitMessage, got: ${res2.text}`);
    loop2.dispose();
  } finally {
    rmDirSafe(dir);
  }
});
