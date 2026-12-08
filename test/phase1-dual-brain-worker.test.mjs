import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import {
  COMPANION_BRAIN_MODES,
  COMPANION_TOOL_POLICIES,
  DELEGATE_TOOL_NAME,
  DELEGATE_EMOTIONS,
  DEFAULT_DELEGATE_TOOL_DESCRIPTION,
  buildDelegateOnlyToolSpec,
  buildCompanionToolView,
  loadCompanionPrefs,
  saveCompanionPrefs,
  normalizeBrainMode,
  normalizeToolPolicy,
  mapDelegateEmotionToAction,
  resolveCompanionLlmParams,
  resolveCompanionTurnProfile,
} from '../src/companion/profile.mjs';
import {
  DELEGATION_TIMEOUT_REASON,
  createDelegationWorkerManager,
  getGlobalDelegationWorker,
  configureGlobalDelegationWorker,
  buildDelegatedTaskEnvelope,
} from '../src/companion/delegation-worker.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import {
  prepareHarnessContext,
  computePrefixFingerprint,
  analyzePrefixCacheStability,
  selectActiveWindowFrames,
  SUMMARY_FRAME_TYPE,
} from '../src/agent/context-manager.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import {
  LlmClient,
  toGeminiRequest,
} from '../src/llm/client.mjs';

function makeTmpDir(tag) {
  return fs.mkdtempSync(path.join(os.tmpdir(), `phase1-dual-brain-${tag}-`));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function makeDeferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makeSampleAttachment(idSuffix = '0123456789abcdef', filename = 'shot.png') {
  return {
    id: `att_${idSuffix}`,
    sha256: 'a'.repeat(64),
    mime: 'image/png',
    bytes: 2048,
    kind: 'image',
    filename,
  };
}

// ─── 1. src/companion/profile.mjs ────────────────────────────────────────────

test('1a. profile.mjs: delegate-only tool schema (no task_description, 10 emotions, gentle description), tool isolation, compact maxTokens>=220 & maxSteps=1', async () => {
  assert.deepEqual([...COMPANION_BRAIN_MODES], ['route_a', 'route_b']);
  assert.deepEqual([...COMPANION_TOOL_POLICIES], ['none', 'memory-readonly', 'delegate-only']);
  assert.equal(DELEGATE_TOOL_NAME, 'delegate_to_backend');
  assert.deepEqual([...DELEGATE_EMOTIONS], [
    'neutral', 'happy', 'tease', 'warm', 'think', 'curious', 'shock', 'shy', 'pout', 'sleepy',
  ]);

  assert.equal(normalizeBrainMode('route_b'), 'route_b');
  assert.equal(normalizeBrainMode('focus'), 'route_b');
  assert.equal(normalizeBrainMode('ATTACH'), 'route_b');
  assert.equal(normalizeBrainMode('route_a'), 'route_a');
  assert.equal(normalizeBrainMode('anything-else'), 'route_a');
  assert.equal(normalizeBrainMode(null), 'route_a');

  assert.equal(normalizeToolPolicy('delegate-only'), 'delegate-only');
  assert.equal(normalizeToolPolicy('delegate'), 'delegate-only');
  assert.equal(normalizeToolPolicy('memory-readonly'), 'memory-readonly');
  assert.equal(normalizeToolPolicy('other'), 'none');

  const spec = buildDelegateOnlyToolSpec();
  assert.equal(spec.type, 'function');
  assert.equal(spec.function.name, 'delegate_to_backend');
  assert.equal(spec.function.description, DEFAULT_DELEGATE_TOOL_DESCRIPTION);
  assert.ok(spec.function.description.includes('【必须调用的场景】'));
  assert.ok(spec.function.description.includes('【严禁调用的场景】'));

  const params = spec.function.parameters;
  assert.equal(params.type, 'object');
  assert.equal(params.additionalProperties, false);
  assert.deepEqual(Object.keys(params.properties).sort(), ['emotion', 'reply_to_user']);
  assert.equal(params.properties.task_description, undefined, '严禁包含 task_description 字段');
  assert.deepEqual(params.required, ['reply_to_user', 'emotion']);
  assert.deepEqual(params.properties.emotion.enum, [...DELEGATE_EMOTIONS]);

  // 全部 10 类情绪到 StageDirector / 桌宠动作映射校验
  const expectedMap = {
    neutral: { action: 'idle', shy: false },
    happy: { action: 'happy', shy: false },
    tease: { action: 'happy', shy: false },
    warm: { action: 'happy', shy: false },
    think: { action: 'think', shy: false },
    curious: { action: 'focus', shy: false },
    shock: { action: 'alert', shy: false },
    shy: { action: 'shy', shy: true },
    pout: { action: 'alert', shy: false },
    sleepy: { action: 'sleepy', shy: false },
  };
  for (const [emo, exp] of Object.entries(expectedMap)) {
    const mapped = mapDelegateEmotionToAction(emo);
    assert.deepEqual(mapped, { emotion: emo, action: exp.action, shy: exp.shy });
  }
  assert.deepEqual(mapDelegateEmotionToAction('invalid_emotion'), {
    emotion: 'think',
    action: 'think',
    shy: false,
  });

  // 工具视图隔离全部工程工具，只暴露唯一 delegate_to_backend
  const reg = new ToolRegistry();
  reg.register({ name: 'run_shell', description: 'shell', parameters: {}, digest: { kind: 'command', targetArgs: ['command'], foldPolicy: 'turn-end' }, handler: async () => 'nope' });
  reg.register({ name: 'write_file', description: 'write', parameters: {}, digest: { kind: 'file-edit', targetArgs: ['path'], foldPolicy: 'turn-end' }, handler: async () => 'nope' });
  reg.register({ name: 'soul_echo_search', description: 'echo', parameters: {}, digest: { kind: 'search', targetArgs: ['query'], foldPolicy: 'turn-end' }, handler: async () => 'nope' });

  const view = buildCompanionToolView(reg, 'delegate-only');
  const specs = view.specs();
  assert.equal(specs.length, 1);
  assert.equal(specs[0].function.name, 'delegate_to_backend');
  assert.deepEqual([...view.tools.keys()], ['delegate_to_backend']);

  const shellBlocked = await view.execute('run_shell', {});
  assert.equal(shellBlocked.ok, false);
  assert.equal(shellBlocked.code, 'TOOL_DISABLED_IN_COMPANION');

  const delegateDirect = await view.execute('delegate_to_backend', { reply_to_user: 'hi', emotion: 'think' });
  assert.equal(delegateDirect.ok, false);
  assert.equal(delegateDirect.code, 'DELEGATE_TOOL_LOOP_INTERCEPTED');

  // compact + delegate-only 强制 maxTokens >= 220；none 档保持 160 零回归
  const compactDelegate = resolveCompanionLlmParams(
    { id: 'deepseek-official', model: 'deepseek-v4.1-flash' },
    { lengthPreset: 'compact', toolPolicy: 'delegate-only' }
  );
  assert.equal(compactDelegate.maxTokens, 220);
  assert.equal(compactDelegate.reasoningEffort, 'off');

  const compactDelegateLowExplicit = resolveCompanionLlmParams(
    { id: 'deepseek-official', model: 'deepseek-v4.1-flash' },
    { lengthPreset: 'compact', toolPolicy: 'delegate-only', explicitMaxOutputTokens: 120 }
  );
  assert.equal(compactDelegateLowExplicit.maxTokens, 220);

  const compactNone = resolveCompanionLlmParams(
    { id: 'deepseek-official', model: 'deepseek-v4.1-flash' },
    { lengthPreset: 'compact', toolPolicy: 'none' }
  );
  assert.equal(compactNone.maxTokens, 160);

  // resolveCompanionTurnProfile：delegate-only 下 maxSteps 恒为 1，compact 保底 >= 220
  const dir = makeTmpDir('profile-turn');
  try {
    const turnProf = resolveCompanionTurnProfile({
      config: { dataDir: dir },
      baseTools: reg,
      effectiveProfile: { id: 'deepseek-official', model: 'deepseek-v4.1-flash' },
      turnOpts: {
        toolPolicy: 'delegate-only',
        maxSteps: 5,
        companionOptions: { lengthPreset: 'compact' },
      },
    });
    assert.equal(turnProf.toolPolicy, 'delegate-only');
    assert.equal(turnProf.maxSteps, 1);
    assert.ok(turnProf.llmParams.maxTokens >= 220);
    assert.equal(turnProf.tools.specs().length, 1);
    assert.equal(turnProf.tools.specs()[0].function.name, 'delegate_to_backend');
  } finally {
    rmDir(dir);
  }
});

test('1b. profile.mjs: brainMode and boundSessionId load/save persistence & 120-char sanitization', () => {
  const dir = makeTmpDir('prefs-brain');
  try {
    const cfg = { dataDir: dir };
    const init = loadCompanionPrefs(cfg);
    assert.equal(init.brainMode, 'route_a');
    assert.equal(init.boundSessionId, null);

    const saved = saveCompanionPrefs(cfg, {
      brainMode: 'focus',
      boundSessionId: '  s_bound_' + 'x'.repeat(150) + '\r\n',
      toolPolicy: 'delegate',
    });
    assert.equal(saved.brainMode, 'route_b');
    assert.equal(saved.toolPolicy, 'delegate-only');
    assert.equal(saved.boundSessionId.length, 120);
    assert.ok(saved.boundSessionId.startsWith('s_bound_'));

    const reloaded = loadCompanionPrefs(cfg);
    assert.equal(reloaded.brainMode, 'route_b');
    assert.equal(reloaded.toolPolicy, 'delegate-only');
    assert.equal(reloaded.boundSessionId, saved.boundSessionId);

    const cleared = saveCompanionPrefs(cfg, { brainMode: 'unknown', boundSessionId: '   ' });
    assert.equal(cleared.brainMode, 'route_a');
    assert.equal(cleared.boundSessionId, null);
    assert.equal(loadCompanionPrefs(cfg).boundSessionId, null);
  } finally {
    rmDir(dir);
  }
});

// ─── 2. src/agent/loop.mjs (Route A C1 single-turn canonical persistence) ────

test('2a. loop.mjs: delegate_to_backend suppresses duplicate result.text, writes 1 ASSISTANT + 1 text-free EVENT, 0 TOOL_CALL/RESULT, 1 LLM call, and preserves prefixStable', async () => {
  const dir = makeTmpDir('loop-route-a');
  try {
    const store = new SessionStore(dir);
    const fgSid = store.create(dir, 'companion-pet', { id: 's_fg_route_a' }).id;
    const reg = new ToolRegistry();
    reg.register({ name: 'run_shell', description: 'shell', parameters: {}, digest: { kind: 'command', targetArgs: ['command'], foldPolicy: 'turn-end' }, handler: async () => 'boom' });

    // 先写 2 轮前台闲聊历史
    store.append(fgSid, FRAME.USER, { text: '晚上好呀' });
    store.append(fgSid, FRAME.ASSISTANT, { text: '晚上好！今天忙完啦？' });
    store.append(fgSid, FRAME.USER, { text: '刚改完一点代码' });
    store.append(fgSid, FRAME.ASSISTANT, { text: '辛苦啦～' });

    // 本轮用户发出重活请求并附带图片附件引用
    const attRef = makeSampleAttachment('1122334455667788', 'error_shot.png');
    store.append(fgSid, FRAME.USER, {
      text: '帮我查一下 src/agent/loop.mjs 第 1290 行怎么落帧的',
      attachments: [attRef],
    });

    const llmCalls = [];
    const mockLlm = {
      provider: 'deepseek-official',
      protocol: 'openai',
      model: 'deepseek-v4.1-flash',
      resolveProfile(opts = {}) {
        return {
          id: opts.provider || 'deepseek-official',
          protocol: 'openai',
          model: opts.model || 'deepseek-v4.1-flash',
          reasoningEffort: opts.reasoningEffort || 'off',
        };
      },
      async chatRetry(messages, specs, _onDelta, _retries, callOpts) {
        llmCalls.push({ messages, specs, callOpts });
        if (llmCalls.length === 1) {
          // 模拟底模在同轮同时吐出重复 result.text 与 delegate_to_backend toolCall
          return {
            text: '重复吐出的前缀废话_MUST_BE_SUPPRESSED',
            reasoning: '',
            toolCalls: [
              {
                id: 'call_delegate_1',
                name: DELEGATE_TOOL_NAME,
                args: {
                  reply_to_user: '好嘞，我这就去后台帮你翻 loop.mjs！',
                  emotion: 'curious',
                },
              },
            ],
            usage: { protocol: 'openai', inputTokens: 300, outputTokens: 28, cacheReadTokens: 0, cacheHitRatio: 0 },
          };
        }
        // 后续普通闲聊轮次
        return {
          text: '[act:happy]嗯嗯，后台跑着呢，咱们先聊！',
          reasoning: '',
          toolCalls: [],
          usage: { protocol: 'openai', inputTokens: 360, outputTokens: 20, cacheReadTokens: 300, cacheHitRatio: 0.83 },
        };
      },
    };

    const loop = new AgentLoop({
      store,
      llm: mockLlm,
      tools: reg,
      config: { dataDir: dir },
    });

    const callbackPayloads = [];
    const events1 = [];
    const res1 = await loop.turn(fgSid, (ev) => events1.push(ev), {
      profile: 'companion',
      toolPolicy: 'delegate-only',
      companionOptions: { lengthPreset: 'compact' },
      onDelegateToBackend: async (payload) => {
        callbackPayloads.push(payload);
        return {
          taskId: 'dt_custom_001',
          workerSid: 's_worker_fixed',
          queueStatus: 'running',
          queueState: { queueLimit: 2, runningCount: 1, queuedCount: 0, occupiedCount: 1, isFull: false },
          accepted: true,
        };
      },
    });

    // 1. 仅调用 1 次 LLM（单轮截断，绝不跑第 2 步），且传入唯一工具与保底 >= 220 tokens
    assert.equal(llmCalls.length, 1);
    assert.equal(llmCalls[0].specs.length, 1);
    assert.equal(llmCalls[0].specs[0].function.name, 'delegate_to_backend');
    assert.ok(llmCalls[0].callOpts.maxTokens >= 220);

    // 2. onDelegateToBackend 拿到完整原始用户输入、附件引用与最近 2~3 轮前台对话
    assert.equal(callbackPayloads.length, 1);
    assert.equal(callbackPayloads[0].foregroundSid, fgSid);
    assert.equal(callbackPayloads[0].rawUserInput, '帮我查一下 src/agent/loop.mjs 第 1290 行怎么落帧的');
    assert.equal(callbackPayloads[0].emotion, 'curious');
    assert.equal(callbackPayloads[0].replyToUser, '好嘞，我这就去后台帮你翻 loop.mjs！');
    assert.equal(callbackPayloads[0].attachments.length, 1);
    assert.equal(callbackPayloads[0].attachments[0].id, attRef.id);
    assert.equal(callbackPayloads[0].recentTurns.length, 4);
    assert.equal(callbackPayloads[0].recentTurns[0].text, '晚上好呀');
    assert.equal(callbackPayloads[0].recentTurns[3].text, '辛苦啦～');

    // 3. 唯一落帧形态断言：仅 1 条新 FRAME.ASSISTANT + 1 条无 text 的 FRAME.EVENT，0 条 TOOL_CALL / TOOL_RESULT
    const frames = store.load(fgSid).frames;
    assert.equal(frames.filter((f) => f.type === FRAME.TOOL_CALL).length, 0);
    assert.equal(frames.filter((f) => f.type === FRAME.TOOL_RESULT).length, 0);

    const assistants = frames.filter((f) => f.type === FRAME.ASSISTANT);
    assert.equal(assistants.length, 3, '原有 2 条 + 本轮 1 条，绝不因 result.text 双写');
    const latestAssistant = assistants[assistants.length - 1];
    assert.equal(latestAssistant.text, '好嘞，我这就去后台帮你翻 loop.mjs！');
    assert.equal(latestAssistant.delegatedTaskId, 'dt_custom_001');
    assert.deepEqual(latestAssistant.companionAction, {
      action: 'focus',
      emotion: 'curious',
      shy: false,
      source: 'delegate_tool',
    });
    assert.equal(JSON.stringify(frames).includes('MUST_BE_SUPPRESSED'), false);

    const eventsInStore = frames.filter((f) => f.type === FRAME.EVENT);
    assert.equal(eventsInStore.length, 1);
    const openedEv = eventsInStore[0];
    assert.equal(openedEv.eventType, 'delegated_task_opened');
    assert.equal(openedEv.delegatedTaskId, 'dt_custom_001');
    assert.equal(openedEv.emotion, 'curious');
    assert.equal(openedEv.workerSid, 's_worker_fixed');
    assert.equal(openedEv.queueStatus, 'running');
    assert.equal(Object.prototype.hasOwnProperty.call(openedEv, 'text'), false, '审计 EVENT 绝不可设 text 字段');

    const indexRaw = fs.readFileSync(path.join(store.dir(fgSid), 'index.jsonl'), 'utf8');
    assert.ok(indexRaw.includes('[事件] delegated_task_opened'));
    assert.equal(indexRaw.includes('MUST_BE_SUPPRESSED'), false);

    // 4. SSE 事件按严格顺序发送：companion_action -> text（仅 1 次）-> delegated_task_opened
    const orderedKinds = events1
      .filter((e) => e.kind === 'companion_action' || e.kind === 'text' || e.kind === 'delegated_task_opened')
      .map((e) => e.kind);
    assert.deepEqual(orderedKinds, ['companion_action', 'text', 'delegated_task_opened']);

    const textEvs = events1.filter((e) => e.kind === 'text');
    assert.equal(textEvs.length, 1);
    assert.equal(textEvs[0].text, '好嘞，我这就去后台帮你翻 loop.mjs！');

    const openedSse = events1.find((e) => e.kind === 'delegated_task_opened');
    assert.equal(openedSse.sessionId, fgSid);
    assert.equal(openedSse.taskId, 'dt_custom_001');
    assert.equal(openedSse.workerSid, 's_worker_fixed');
    assert.equal(openedSse.emotion, 'curious');
    assert.equal(openedSse.replyToUser, '好嘞，我这就去后台帮你翻 loop.mjs！');
    assert.equal(openedSse.queueStatus, 'running');
    assert.deepEqual(openedSse.queueState, {
      queueLimit: 2,
      runningCount: 1,
      queuedCount: 0,
      occupiedCount: 1,
      isFull: false,
    });

    // 5. 返回值结构校验
    assert.equal(res1.text, '好嘞，我这就去后台帮你翻 loop.mjs！');
    assert.equal(res1.steps, 1);
    assert.equal(res1.maxSteps, 1);
    assert.equal(res1.delegated.taskId, 'dt_custom_001');
    assert.equal(res1.delegated.workerSid, 's_worker_fixed');
    assert.equal(res1.delegated.emotion, 'curious');
    assert.equal(res1.delegated.queueStatus, 'running');

    // 6. 后续轮次经 prepareHarnessContext + LlmClient 验证 prefixStable === true 且四协议无 tool 残骸
    const fpBeforeNext = computePrefixFingerprint(llmCalls[0].messages, llmCalls[0].specs);
    store.append(fgSid, FRAME.USER, { text: '顺便陪我聊两句' });
    const events2 = [];
    const res2 = await loop.turn(fgSid, (ev) => events2.push(ev), {
      profile: 'companion',
      toolPolicy: 'delegate-only',
      companionOptions: { lengthPreset: 'compact' },
    });
    assert.equal(llmCalls.length, 2);
    assert.equal(res2.text, '嗯嗯，后台跑着呢，咱们先聊！');

    const telemetry2 = events2.find((e) => e.kind === 'cache_telemetry');
    assert.equal(telemetry2?.prefixStable, true, '委派回合后继续聊天必须保持 prefixStable === true');

    const fpAfterNext = computePrefixFingerprint(llmCalls[1].messages, llmCalls[1].specs);
    assert.equal(analyzePrefixCacheStability(fpBeforeNext, fpAfterNext).prefixStable, true);

    // 验证经 LlmClient 转换为 OpenAI / Anthropic / Gemini 请求体无任何 tool_calls / tool 角色残骸
    const cli = new LlmClient({
      provider: 'deepseek-official',
      protocol: 'openai',
      baseUrl: 'https://api.deepseek.com/v1',
      apiKey: 'mock-offline-only',
      model: 'deepseek-v4.1-flash',
      stream: false,
    });
    const oaiBody = cli.buildOpenAIBody(llmCalls[1].messages, llmCalls[1].specs, cli.resolveProfile({ reasoningEffort: 'off', maxTokens: 220 }));
    assert.equal(oaiBody.messages.some((m) => m.role === 'tool' || (Array.isArray(m.tool_calls) && m.tool_calls.length > 0)), false);
    const antBody = cli.body(llmCalls[1].messages, llmCalls[1].specs, { protocol: 'anthropic', model: 'claude-sonnet-4-5', reasoningEffort: 'off', maxTokens: 220 });
    assert.equal(antBody.messages.some((m) => Array.isArray(m.content) && m.content.some((b) => b.type === 'tool_use' || b.type === 'tool_result')), false);
    const gemBody = toGeminiRequest(llmCalls[1].messages, llmCalls[1].specs, { reasoningEffort: 'off', maxTokens: 220 });
    assert.equal(gemBody.contents.some((c) => Array.isArray(c.parts) && c.parts.some((p) => p.functionCall || p.functionResponse)), false);
  } finally {
    rmDir(dir);
  }
});

test('2b. loop.mjs: truncated args (__raw), empty reply_to_user, invalid emotion fallback & auto dt_* taskId without callback', async () => {
  const dir = makeTmpDir('loop-route-a-fallback');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, 'companion-pet', { id: 's_fg_fallback' }).id;
    store.append(sid, FRAME.USER, { text: '帮我跑个测试' });

    let callCount = 0;
    const mockLlm = {
      provider: 'deepseek-official',
      protocol: 'openai',
      model: 'deepseek-v4.1-flash',
      resolveProfile: () => ({ id: 'deepseek-official', protocol: 'openai', model: 'deepseek-v4.1-flash', reasoningEffort: 'off' }),
      async chatRetry() {
        callCount += 1;
        if (callCount === 1) {
          return {
            text: '',
            toolCalls: [{
              id: 'tc_trunc',
              name: DELEGATE_TOOL_NAME,
              args: { __raw: '{"reply_to_user":"被截断的JSON' },
            }],
          };
        }
        return {
          text: '',
          toolCalls: [{
            id: 'tc_empty',
            name: DELEGATE_TOOL_NAME,
            args: { reply_to_user: '   ', emotion: 'bogus_mood' },
          }],
        };
      },
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools: new ToolRegistry(), config: { dataDir: dir } });

    const evs1 = [];
    const r1 = await loop.turn(sid, (e) => evs1.push(e), {
      profile: 'companion',
      toolPolicy: 'delegate-only',
    });
    assert.equal(callCount, 1);
    assert.ok(r1.delegated.taskId.startsWith('dt_'));
    assert.equal(r1.delegated.emotion, 'think');
    assert.ok(r1.text.length > 0 && !r1.text.includes('__raw'));
    const frames1 = store.load(sid).frames;
    assert.equal(frames1.filter((f) => f.type === FRAME.TOOL_CALL).length, 0);
    assert.equal(frames1.filter((f) => f.type === FRAME.TOOL_RESULT).length, 0);
    const evFrame1 = frames1.find((f) => f.type === FRAME.EVENT && f.eventType === 'delegated_task_opened');
    assert.equal(evFrame1.argsTruncated, true);
    assert.equal(evFrame1.warning, 'delegate_args_truncated');
    assert.equal(Object.prototype.hasOwnProperty.call(evFrame1, 'text'), false);

    store.append(sid, FRAME.USER, { text: '再帮我看个日志' });
    const r2 = await loop.turn(sid, () => {}, {
      profile: 'companion',
      toolPolicy: 'delegate-only',
    });
    assert.equal(callCount, 2);
    assert.ok(r2.delegated.taskId.startsWith('dt_'));
    assert.equal(r2.delegated.emotion, 'think');
    assert.ok(r2.text.length > 0);
    const frames2 = store.load(sid).frames;
    assert.equal(frames2.filter((f) => f.type === FRAME.TOOL_CALL).length, 0);
    assert.equal(frames2.filter((f) => f.type === FRAME.TOOL_RESULT).length, 0);
  } finally {
    rmDir(dir);
  }
});

test('2c. loop.mjs: non-delegate-only companion mode (memory-readonly) preserves normal multi-step tool loop (zero regression)', async () => {
  const dir = makeTmpDir('loop-mem-readonly-reg');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, 'companion-pet', { id: 's_fg_mem_ro' }).id;
    store.append(sid, FRAME.USER, { text: '你还记得上次我们聊的暗号吗？' });

    const reg = new ToolRegistry();
    reg.register({
      name: 'soul_echo_search',
      description: 'search echo',
      parameters: { type: 'object', properties: { query: { type: 'string' } } },
      digest: { kind: 'search', targetArgs: ['query'], foldPolicy: 'turn-end' },
      handler: async () => '找到暗号：星枢一号',
    });

    let calls = 0;
    const mockLlm = {
      provider: 'deepseek-official',
      protocol: 'openai',
      model: 'deepseek-chat',
      resolveProfile: () => ({ id: 'deepseek-official', protocol: 'openai', model: 'deepseek-chat', reasoningEffort: 'off' }),
      async chatRetry() {
        calls += 1;
        if (calls === 1) {
          return {
            text: '',
            toolCalls: [{ id: 'tc_echo_1', name: 'soul_echo_search', args: { query: '暗号' } }],
          };
        }
        return { text: '[act:happy]记得呀，是星枢一号！', toolCalls: [] };
      },
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools: reg, config: { dataDir: dir } });
    const res = await loop.turn(sid, () => {}, {
      profile: 'companion',
      toolPolicy: 'memory-readonly',
    });
    assert.equal(calls, 2);
    assert.equal(res.text, '记得呀，是星枢一号！');
    const frames = store.load(sid).frames;
    assert.equal(frames.filter((f) => f.type === FRAME.TOOL_CALL).length, 1);
    assert.equal(frames.filter((f) => f.type === FRAME.TOOL_RESULT).length, 1);
  } finally {
    rmDir(dir);
  }
});

test('2d. loop.mjs [MEDIUM-5]: delegate-only buffers streaming onDelta text & action tags to eliminate flicker/double-action on delegation while preserving casual chat delivery', async () => {
  const dir = makeTmpDir('loop-stream-dedup');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, 'companion-pet', { id: 's_fg_stream_dedup' }).id;

    let turnIdx = 0;
    const mockLlm = {
      provider: 'deepseek-official',
      protocol: 'openai',
      model: 'deepseek-v4.1-flash',
      resolveProfile: () => ({ id: 'deepseek-official', protocol: 'openai', model: 'deepseek-v4.1-flash', reasoningEffort: 'off' }),
      async chatRetry(_messages, _specs, onDelta) {
        turnIdx += 1;
        if (turnIdx === 1) {
          // 模拟真实流式返回：模型先通过 onDelta 吐出 [act:happy] + 前置文本，再在同一响应发出 delegate_to_backend
          onDelta && onDelta({ type: 'text', delta: '[act:hap' });
          onDelta && onDelta({ type: 'text', delta: 'py]前置闪烁废话' });
          onDelta && onDelta({ type: 'text', delta: '绝不应露出' });
          return {
            text: '[act:happy]前置闪烁废话绝不应露出',
            reasoning: '',
            toolCalls: [{
              id: 'tc_stream_del',
              name: DELEGATE_TOOL_NAME,
              args: { reply_to_user: '好呀，我这就去后台帮你查日志！', emotion: 'curious' },
            }],
          };
        }
        // 第 2 轮：纯闲聊直出（不命中 delegate_to_backend），流式缓冲应原样释放且动作只发一次
        onDelta && onDelta({ type: 'text', delta: '[act:sh' });
        onDelta && onDelta({ type: 'text', delta: 'y] 哼 突然' });
        onDelta && onDelta({ type: 'text', delta: '夸人干嘛啦' });
        return {
          text: '[act:shy] 哼 突然夸人干嘛啦',
          reasoning: '',
          toolCalls: [],
        };
      },
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools: new ToolRegistry(), config: { dataDir: dir } });

    // 回合 1：命中 delegate_to_backend -> 零 text delta 泄漏，零重复 companion_action
    store.append(sid, FRAME.USER, { text: '帮我查下错误日志' });
    const evs1 = [];
    const r1 = await loop.turn(sid, (e) => evs1.push(e), {
      profile: 'companion',
      toolPolicy: 'delegate-only',
    });
    assert.equal(r1.text, '好呀，我这就去后台帮你查日志！');
    const textDeltas1 = evs1.filter((e) => e.kind === 'delta' && e.type === 'text');
    assert.equal(textDeltas1.length, 0, '委派命中时前置流式 text delta 必须彻底丢弃防闪烁');
    const actEvs1 = evs1.filter((e) => e.kind === 'companion_action');
    assert.equal(actEvs1.length, 1, '委派命中时 companion_action 仅允许发射 1 次');
    assert.equal(actEvs1[0].action, 'focus');
    assert.equal(actEvs1[0].emotion, 'curious');
    assert.equal(actEvs1[0].source, 'delegate_tool');
    const textEvs1 = evs1.filter((e) => e.kind === 'text');
    assert.equal(textEvs1.length, 1);
    assert.equal(textEvs1[0].text, '好呀，我这就去后台帮你查日志！');

    // 回合 2：纯闲聊直接回复 -> 缓冲的 action 与 clean text delta 全部完整释放，无重复动作
    store.append(sid, FRAME.USER, { text: '你今天真好看' });
    const evs2 = [];
    const r2 = await loop.turn(sid, (e) => evs2.push(e), {
      profile: 'companion',
      toolPolicy: 'delegate-only',
    });
    assert.equal(r2.text, '哼 突然夸人干嘛啦');
    const joinedDeltas2 = evs2.filter((e) => e.kind === 'delta' && e.type === 'text').map((e) => e.delta).join('');
    assert.equal(joinedDeltas2, '哼 突然夸人干嘛啦');
    const actEvs2 = evs2.filter((e) => e.kind === 'companion_action');
    assert.equal(actEvs2.length, 1, '纯闲聊释放缓冲动作后不得再次补发重复动作');
    assert.equal(actEvs2[0].action, 'happy');
    assert.equal(actEvs2[0].shy, true);
    assert.equal(actEvs2[0].source, 'tag');
  } finally {
    rmDir(dir);
  }
});

// ─── 3. src/companion/delegation-worker.mjs ──────────────────────────────────

test('3a. delegation-worker.mjs: fixed workerSid persistence, reuse across restarts, and auto-recreate when deleted on disk', async () => {
  const dir = makeTmpDir('worker-persist');
  try {
    const store = new SessionStore(dir);
    const runCalls = [];
    const mockRuntime = {
      async runTurn(sid, input, opts) {
        runCalls.push({ sid, input, opts });
        store.append(sid, FRAME.USER, { text: input.text, attachments: input.attachments });
        store.append(sid, FRAME.ASSISTANT, { text: '已完成：' + opts.subtaskId });
        return { ok: true, text: '已完成：' + opts.subtaskId, steps: 2 };
      },
      abort() { return { ok: true }; },
    };

    const mgr1 = createDelegationWorkerManager({
      config: { dataDir: dir },
      store,
      harnessRuntime: mockRuntime,
    });

    const r1 = mgr1.enqueue({ foregroundSid: 'fg_1', rawUserInput: '第一次委派' });
    assert.equal(r1.ok, true);
    assert.equal(r1.queueStatus, 'running');
    const firstWorkerSid = r1.workerSid;
    assert.ok(firstWorkerSid);

    await sleep(20);
    const r2 = mgr1.enqueue({ foregroundSid: 'fg_1', rawUserInput: '第二次委派' });
    assert.equal(r2.workerSid, firstWorkerSid, '必须复用同一个固定 workerSid 以吃满 KV 前缀缓存');
    await sleep(20);
    mgr1.dispose();

    // 验证状态文件落盘且无密钥字段
    const stateFile = path.join(dir, 'companion-worker-state.json');
    assert.equal(fs.existsSync(stateFile), true);
    const stateRaw = fs.readFileSync(stateFile, 'utf8');
    const stateObj = JSON.parse(stateRaw);
    assert.equal(stateObj.workerSid, firstWorkerSid);
    assert.equal(/apiKey|token|secret/i.test(stateRaw), false);

    // 模拟重启新实例：从磁盘恢复同一 workerSid 并继续复用
    const mgr2 = createDelegationWorkerManager({
      config: { dataDir: dir },
      store,
      harnessRuntime: mockRuntime,
    });
    assert.equal(mgr2.getStatus().workerSid, firstWorkerSid);
    const r3 = mgr2.enqueue({ foregroundSid: 'fg_1', rawUserInput: '重启后第三次委派' });
    assert.equal(r3.workerSid, firstWorkerSid);
    await sleep(20);

    // 删除磁盘上的 worker 会话目录：下次委派自动重建新 workerSid
    rmDir(store.dir(firstWorkerSid));
    store.cache.delete(firstWorkerSid);
    const r4 = mgr2.enqueue({ foregroundSid: 'fg_1', rawUserInput: '会话丢失后自动重建' });
    assert.equal(r4.ok, true);
    assert.notEqual(r4.workerSid, firstWorkerSid, '磁盘会话丢失时必须自动重建新 workerSid');
    assert.ok(store.load(r4.workerSid));
    await sleep(20);
    mgr2.dispose();
  } finally {
    rmDir(dir);
  }
});

test('3b. delegation-worker.mjs: bounded FIFO limit=2 (1 running + 1 queued), hard reject 3rd (WORKER_QUEUE_FULL), replaceQueued, abortRunning promotion, envelope & attachments passthrough, watcher sync', async () => {
  const dir = makeTmpDir('worker-queue');
  try {
    const store = new SessionStore(dir);
    const runCalls = [];
    const abortCalls = [];
    const deferredByIndex = [];
    const arbitrationUpdates = [];

    const mockWatcher = {
      setCompanionFocusArbitration(state) {
        arbitrationUpdates.push({ ...state });
      },
    };

    const mockRuntime = {
      runTurn(sid, input, opts) {
        const d = makeDeferred();
        deferredByIndex.push(d);
        runCalls.push({ sid, input, opts });
        return d.promise;
      },
      abort(sid, reason) {
        abortCalls.push({ sid, reason });
        const cur = deferredByIndex[deferredByIndex.length - 1];
        if (cur) cur.resolve({ ok: false, aborted: true, reason, text: '' });
        return { ok: true };
      },
    };

    const mgr = createDelegationWorkerManager({
      config: { dataDir: dir },
      store,
      harnessRuntime: mockRuntime,
      watcher: mockWatcher,
    });

    const att = makeSampleAttachment('abcdef0123456789', 'stacktrace.png');
    const t1 = mgr.enqueue({
      foregroundSid: 'fg_main',
      rawUserInput: '任务一：排查 500 报错',
      recentTurns: [
        { role: 'user', text: '刚才接口崩了' },
        { role: 'assistant', text: '别急我看看' },
      ],
      attachments: [att],
      emotion: 'shock',
      replyToUser: '我去后台排查 500！',
    });
    assert.equal(t1.ok, true);
    assert.equal(t1.accepted, true);
    assert.equal(t1.queueStatus, 'running');
    assert.equal(runCalls.length, 1);

    // 校验 <delegated_task> 边界信封与 attachments 原样透传与 maxSteps=40
    const call1 = runCalls[0];
    assert.equal(call1.opts.maxSteps, 40);
    assert.ok(call1.input.text.startsWith(`<delegated_task id="${t1.taskId}" status="open" foreground_sid="fg_main">`));
    assert.ok(call1.input.text.endsWith('</delegated_task>'));
    assert.ok(call1.input.text.includes('刚才接口崩了'));
    assert.ok(call1.input.text.includes('别急我看看'));
    assert.ok(call1.input.text.includes('任务一：排查 500 报错'));
    assert.equal(call1.input.attachments.length, 1);
    assert.equal(call1.input.attachments[0].id, att.id);
    assert.equal(call1.input.attachments[0].filename, 'stacktrace.png');

    // 第 2 个任务进入排队槽位
    const t2 = mgr.enqueue({
      foregroundSid: 'fg_main',
      rawUserInput: '任务二：顺便跑单测',
    });
    assert.equal(t2.ok, true);
    assert.equal(t2.accepted, true);
    assert.equal(t2.queueStatus, 'queued');
    assert.equal(runCalls.length, 1, '队列第 2 项在运行中任务未结束前不得并发启动');

    // 第 3 个任务硬拒绝 WORKER_QUEUE_FULL，严禁覆盖运行中任务
    const t3 = mgr.enqueue({
      foregroundSid: 'fg_main',
      rawUserInput: '任务三：应该被硬拒绝',
    });
    assert.equal(t3.ok, false);
    assert.equal(t3.accepted, false);
    assert.equal(t3.code, 'WORKER_QUEUE_FULL');
    assert.equal(t3.queueStatus, 'rejected_full');
    assert.equal(t3.runningTask.id, t1.taskId);
    assert.equal(t3.queuedTask.id, t2.taskId);

    // replaceQueued 仅替换排队槽位，绝不动运行中的 t1
    const t4 = mgr.replaceQueued({
      foregroundSid: 'fg_main',
      rawUserInput: '任务四：替换排队项的新任务',
    });
    assert.equal(t4.ok, true);
    assert.equal(t4.queueStatus, 'queued');
    assert.equal(t4.replacedTaskId, t2.taskId);
    assert.equal(t4.runningTask.id, t1.taskId);
    assert.equal(t4.queuedTask.id, t4.taskId);

    // setModalExpanded 通知 watcher
    const modalOn = mgr.setModalExpanded(true, { taskId: t1.taskId });
    assert.equal(modalOn.modalExpanded, true);
    assert.equal(arbitrationUpdates[arbitrationUpdates.length - 1].workerModalExpanded, true);
    assert.equal(arbitrationUpdates[arbitrationUpdates.length - 1].workerRunning, true);

    // abortRunning 真实中止 t1 并自动拉起排队中的 t4
    const ab = mgr.abortRunning({ taskId: t1.taskId, runQueuedNext: true });
    assert.equal(ab.ok, true);
    assert.equal(ab.aborted, true);
    assert.equal(ab.promotedTaskId, t4.taskId);
    assert.equal(abortCalls.length, 1);
    assert.equal(abortCalls[0].reason, 'user_abort_delegated');
    assert.equal(mgr.getStatus().runningTask.id, t4.taskId);
    assert.equal(mgr.getStatus().queuedTask, null);

    // 等待 t1 退出微任务后 t4 启动 runTurn
    await sleep(30);
    assert.equal(runCalls.length, 2);
    assert.ok(runCalls[1].input.text.includes('任务四：替换排队项的新任务'));

    // 完成 t4 后队列归零且 watcher 收到 workerRunning: false
    deferredByIndex[1].resolve({ ok: true, text: '任务四完成', steps: 3 });
    await sleep(20);
    const finalStatus = mgr.getStatus();
    assert.equal(finalStatus.runningTask, null);
    assert.equal(finalStatus.queuedTask, null);
    assert.equal(finalStatus.queueLimit, 2);
    assert.equal(finalStatus.recentTasks.find((t) => t.id === t1.taskId)?.status, 'aborted');
    assert.equal(finalStatus.recentTasks.find((t) => t.id === t4.taskId)?.status, 'completed');
    assert.equal(arbitrationUpdates[arbitrationUpdates.length - 1].workerRunning, false);

    mgr.dispose();
  } finally {
    rmDir(dir);
  }
});

test('3c. delegation-worker.mjs: timeout circuit breaker aborts hung task, marks timed_out, and advances queue', async () => {
  const dir = makeTmpDir('worker-timeout');
  try {
    const store = new SessionStore(dir);
    const abortCalls = [];
    const runCalls = [];
    const deferreds = [];
    const secondStarted = makeDeferred();

    const mockRuntime = {
      runTurn(sid, input, opts) {
        const d = makeDeferred();
        deferreds.push(d);
        runCalls.push({ sid, input, opts });
        if (runCalls.length === 2) secondStarted.resolve();
        return d.promise;
      },
      abort(sid, reason) {
        abortCalls.push({ sid, reason });
        const cur = deferreds[0];
        if (cur) cur.resolve({ ok: false, aborted: true, reason });
        return { ok: true };
      },
    };

    const mgr = createDelegationWorkerManager({
      config: { dataDir: dir },
      store,
      harnessRuntime: mockRuntime,
      maxDurationMs: 80,
    });

    const t1 = mgr.enqueue({ foregroundSid: 'fg_to', rawUserInput: '会超时的卡死任务' });
    const t2 = mgr.enqueue({ foregroundSid: 'fg_to', rawUserInput: '超时后接力的下一项' });
    assert.equal(t1.queueStatus, 'running');
    assert.equal(t2.queueStatus, 'queued');

    // 确定性等待超时触发并拉起第 2 项任务，避免固定 sleep 导致第 2 项也超时
    await Promise.race([
      secondStarted.promise,
      sleep(1000).then(() => { throw new Error('等待超时推进队列超时'); }),
    ]);
    assert.equal(abortCalls.length, 1);
    assert.equal(abortCalls[0].reason, DELEGATION_TIMEOUT_REASON);
    assert.equal(abortCalls[0].reason, 'turn_timeout:delegated');
    assert.equal(runCalls.length, 2, '超时熔断后必须自动拉起排队任务');
    assert.ok(runCalls[1].input.text.includes('超时后接力的下一项'));

    const midStatus = mgr.getStatus();
    assert.equal(midStatus.recentTasks.find((t) => t.id === t1.taskId)?.status, 'timed_out');
    assert.equal(midStatus.runningTask?.id, t2.taskId);

    deferreds[1].resolve({ ok: true, text: '接力成功', steps: 1 });
    await sleep(20);
    assert.equal(mgr.getStatus().runningTask, null);
    assert.equal(mgr.getStatus().recentTasks.find((t) => t.id === t2.taskId)?.status, 'completed');
    mgr.dispose();
  } finally {
    rmDir(dir);
  }
});

test('3d. delegation-worker.mjs: 0-LLM closeTaskModal projects into next USER via context-manager & auto-folds worker after >=3 closed tasks without breaking active run', async () => {
  const dir = makeTmpDir('worker-close-fold');
  try {
    const store = new SessionStore(dir);
    const fgSid = store.create(dir, 'companion-pet', { id: 's_fg_close' }).id;
    store.append(fgSid, FRAME.USER, { text: '帮我查下端口与只读开关' });
    store.append(fgSid, FRAME.ASSISTANT, { text: '好，我去后台查！', delegatedTaskId: 'dt_1' });

    const activeDeferreds = [];
    const mockRuntime = {
      runTurn(sid, input, opts) {
        store.append(sid, FRAME.USER, { text: input.text });
        if (opts.subtaskId === 'dt_active_4') {
          const d = makeDeferred();
          activeDeferreds.push({ sid, d });
          return d.promise;
        }
        const reply = `后台结果_${opts.subtaskId}`;
        store.append(sid, FRAME.ASSISTANT, { text: reply });
        return Promise.resolve({ ok: true, text: reply, steps: 2 });
      },
      abort() { return { ok: true }; },
    };

    const watcherEvents = [];
    const mgr = createDelegationWorkerManager({
      config: { dataDir: dir },
      store,
      harnessRuntime: mockRuntime,
      watcher: {
        setCompanionFocusArbitration(st) { watcherEvents.push({ ...st }); },
      },
    });

    // 完成前 3 个后台任务（在 workerSid 内产生 6 帧：3 组 USER+ASSISTANT）
    const t1 = mgr.enqueue({ taskId: 'dt_1', foregroundSid: fgSid, rawUserInput: '查任务 1' });
    await sleep(20);
    const t2 = mgr.enqueue({ taskId: 'dt_2', foregroundSid: fgSid, rawUserInput: '查任务 2' });
    await sleep(20);
    const t3 = mgr.enqueue({ taskId: 'dt_3', foregroundSid: fgSid, rawUserInput: '查任务 3' });
    await sleep(20);
    const workerSid = t1.workerSid;
    assert.equal(t2.workerSid, workerSid);
    assert.equal(t3.workerSid, workerSid);

    // 关闭第 1 个任务弹窗（0-LLM 回灌）
    mgr.setModalExpanded(true, { taskId: 'dt_1' });
    const c1 = mgr.closeTaskModal({
      taskId: 'dt_1',
      foregroundSid: fgSid,
      summaryNote: '端口为 7310，只读模式已关闭',
    });
    assert.equal(c1.ok, true);
    assert.equal(c1.compacted, false);
    assert.equal(c1.closedTasksSinceCompact, 1);
    assert.ok(Number.isFinite(c1.eventSeq));
    assert.equal(mgr.getStatus().modalExpanded, false);
    assert.equal(watcherEvents[watcherEvents.length - 1].workerModalExpanded, false);

    // 校验前台绝无 summary / SYSTEM 帧，且 FRAME.EVENT 无 text 字段（不污染 index.jsonl）
    const fgFramesAfterC1 = store.load(fgSid).frames;
    assert.equal(fgFramesAfterC1.some((f) => f.type === SUMMARY_FRAME_TYPE || f.type === FRAME.SYSTEM), false);
    const closedEv = fgFramesAfterC1.find((f) => f.type === FRAME.EVENT && f.eventType === 'delegated_task_closed');
    assert.ok(closedEv);
    assert.equal(closedEv.delegatedTaskId, 'dt_1');
    assert.equal(closedEv.workerSid, workerSid);
    assert.equal(closedEv.projectedIntoNextUser, true);
    assert.equal(closedEv.projectedNote, '[后台任务已结案：端口为 7310，只读模式已关闭]');
    assert.equal(Object.prototype.hasOwnProperty.call(closedEv, 'text'), false);
    const fgIndex = fs.readFileSync(path.join(store.dir(fgSid), 'index.jsonl'), 'utf8');
    assert.equal(fgIndex.includes('端口为 7310'), false, '结案摘要绝不可污染 index.jsonl');

    // 下一轮用户发言经 context-manager.mjs 完整读到后台结论，且再下一轮保持 prefixStable
    store.append(fgSid, FRAME.USER, { text: '查完啦？告诉我结果吧' });
    const prep1 = prepareHarnessContext({
      store,
      sessionId: fgSid,
      persona: '桌宠',
      manual: '口语短答',
      runtimeTail: true,
      tools: [],
    });
    const lastUser1 = prep1.messages[prep1.messages.length - 1];
    assert.equal(lastUser1.role, 'user');
    assert.ok(lastUser1.content.includes('[后台任务已结案：端口为 7310，只读模式已关闭]'));
    assert.ok(lastUser1.content.includes('查完啦？告诉我结果吧'));

    const fp1 = computePrefixFingerprint(prep1.messages, []);
    store.append(fgSid, FRAME.ASSISTANT, { text: '查好啦，端口 7310，只读关着呢！' });
    store.append(fgSid, FRAME.USER, { text: '太好了' });
    const prep2 = prepareHarnessContext({
      store,
      sessionId: fgSid,
      persona: '桌宠',
      manual: '口语短答',
      runtimeTail: true,
      tools: [],
    });
    const fp2 = computePrefixFingerprint(prep2.messages, []);
    assert.equal(analyzePrefixCacheStability(fp1, fp2).prefixStable, true);

    // 关闭第 2 个任务
    const c2 = mgr.closeTaskModal({ taskId: 'dt_2', foregroundSid: fgSid, summaryNote: '任务 2 结论' });
    assert.equal(c2.closedTasksSinceCompact, 2);
    assert.equal(c2.compacted, false);

    // 启动第 4 个活跃任务期间关闭第 3 个任务：累计达 3 但 runningTask 活跃 -> 绝不破坏活跃态（暂不压缩）
    const t4 = mgr.enqueue({ taskId: 'dt_active_4', foregroundSid: fgSid, rawUserInput: '运行中的任务 4' });
    assert.equal(t4.queueStatus, 'running');
    const c3WhileRunning = mgr.closeTaskModal({ taskId: 'dt_3', foregroundSid: fgSid, summaryNote: '任务 3 结论' });
    assert.equal(c3WhileRunning.closedTasksSinceCompact, 3);
    assert.equal(c3WhileRunning.compacted, false, '存在运行中任务时不得压缩破坏活跃态');
    assert.equal(mgr.getStatus().runningTask.id, 'dt_active_4');

    // 第 4 个任务执行完毕后关窗（此时后台空闲且累计 >= 3）-> 自动触发 compactNativeSession 折叠并归零计数
    store.append(workerSid, FRAME.ASSISTANT, { text: '后台结果_dt_active_4' });
    activeDeferreds[0].d.resolve({ ok: true, text: '后台结果_dt_active_4', steps: 2 });
    await sleep(20);
    assert.equal(mgr.getStatus().runningTask, null);

    const c4 = mgr.closeTaskModal({ taskId: 'dt_active_4', foregroundSid: fgSid, summaryNote: '任务 4 结论' });
    assert.equal(c4.ok, true);
    assert.equal(c4.compacted, true, '累计 >= 3 且后台空闲时应自动触发 compactNativeSession');
    assert.equal(c4.closedTasksSinceCompact, 0);

    const workerFrames = store.load(workerSid).frames;
    const summaryFrame = workerFrames.find((f) => f.type === SUMMARY_FRAME_TYPE && f.reason === 'delegated_tasks_folded');
    assert.ok(summaryFrame, 'workerSid 必须落盘 delegated_tasks_folded 检查点摘要帧');
    const win = selectActiveWindowFrames(workerFrames);
    assert.equal(win.checkpoint.seq, summaryFrame.seq);
    assert.ok(win.skippedBeforeCheckpoint >= 2);

    // 验证进程级单例桥接与自定义 compactFn
    const customCompacts = [];
    const g = configureGlobalDelegationWorker({
      config: { dataDir: dir },
      store,
      harnessRuntime: mockRuntime,
      compactFn: (args) => {
        customCompacts.push(args);
        return { ok: true, compacted: true };
      },
    });
    assert.equal(g, getGlobalDelegationWorker());
    assert.equal(typeof buildDelegatedTaskEnvelope, 'function');

    mgr.dispose();
  } finally {
    rmDir(dir);
  }
});

test('3e. delegation-worker.mjs [HIGH-5]: closeTaskModal idempotency, active/missing task rejection, and no stale worker reply leak on aborted/failed/timed_out tasks', async () => {
  const dir = makeTmpDir('worker-close-guards');
  try {
    const store = new SessionStore(dir);
    const fgSid = store.create(dir, 'companion-pet', { id: 's_fg_guards' }).id;
    const deferreds = [];
    const watcherUpdates = [];

    const mockRuntime = {
      runTurn(sid, input, opts) {
        store.append(sid, FRAME.USER, { text: input.text });
        if (opts.subtaskId === 'dt_ok_1') {
          const msg = '上一条成功任务的机密结果_DO_NOT_LEAK';
          store.append(sid, FRAME.ASSISTANT, { text: msg });
          return Promise.resolve({ ok: true, text: msg, steps: 1 });
        }
        if (opts.subtaskId === 'dt_fail_3') {
          return Promise.resolve({ ok: false, error: '命令退出码 1', text: '' });
        }
        const d = makeDeferred();
        deferreds.push({ id: opts.subtaskId, d });
        return d.promise;
      },
      abort(_sid, reason) {
        const cur = deferreds.find((x) => !x.settled);
        if (cur) {
          cur.settled = true;
          cur.d.resolve({ ok: false, aborted: true, reason, text: '' });
        }
        return { ok: true };
      },
    };

    const mgr = createDelegationWorkerManager({
      config: { dataDir: dir },
      store,
      harnessRuntime: mockRuntime,
      watcher: { setCompanionFocusArbitration(st) { watcherUpdates.push({ ...st }); } },
    });

    // 1. 先跑完一条成功任务，使 workerSid 磁盘存在一条旧 FRAME.ASSISTANT
    mgr.enqueue({ taskId: 'dt_ok_1', foregroundSid: fgSid, rawUserInput: '成功任务 1' });
    await sleep(20);

    // 2. 启动一条运行中任务 + 一条排队中任务
    mgr.enqueue({ taskId: 'dt_run_2', foregroundSid: fgSid, rawUserInput: '运行中任务 2' });
    mgr.enqueue({ taskId: 'dt_queue_2', foregroundSid: fgSid, rawUserInput: '排队中任务 2' });
    mgr.setModalExpanded(true, { taskId: 'dt_run_2' });

    // ② 运行中任务关窗：仅收起弹窗，严禁写结案帧或串读旧回复
    const closeRunning = mgr.closeTaskModal({ taskId: 'dt_run_2', foregroundSid: fgSid });
    assert.equal(closeRunning.ok, true);
    assert.equal(closeRunning.closed, false);
    assert.equal(closeRunning.reason, 'TASK_STILL_ACTIVE');
    assert.equal(mgr.getStatus().modalExpanded, false);
    assert.equal(watcherUpdates[watcherUpdates.length - 1].workerModalExpanded, false);
    assert.equal(store.load(fgSid).frames.filter((f) => f.type === FRAME.EVENT).length, 0);

    // ② 排队中任务关窗：同样拒写
    const closeQueued = mgr.closeTaskModal({ taskId: 'dt_queue_2', foregroundSid: fgSid });
    assert.equal(closeQueued.ok, true);
    assert.equal(closeQueued.closed, false);
    assert.equal(closeQueued.reason, 'TASK_STILL_ACTIVE');
    assert.equal(store.load(fgSid).frames.filter((f) => f.type === FRAME.EVENT).length, 0);

    // ③ 不存在的 taskId 或空 taskId：仅收起弹窗并返 TASK_NOT_FOUND，绝不写空 delegatedTaskId 伪事件
    mgr.setModalExpanded(true, { taskId: 'dt_run_2' });
    const closeMissing = mgr.closeTaskModal({ taskId: 'dt_ghost_999', foregroundSid: fgSid });
    assert.equal(closeMissing.ok, false);
    assert.equal(closeMissing.code, 'TASK_NOT_FOUND');
    assert.equal(mgr.getStatus().modalExpanded, false);
    const closeEmpty = mgr.closeTaskModal({ taskId: '', foregroundSid: fgSid });
    assert.equal(closeEmpty.ok, false);
    assert.equal(closeEmpty.code, 'TASK_NOT_FOUND');
    assert.equal(store.load(fgSid).frames.filter((f) => f.type === FRAME.EVENT).length, 0);

    // ① 双击关窗幂等保护：第一次结案写 1 条 FRAME.EVENT 且计数 +1，第二次仅收窗绝不重发或累加
    const firstClose = mgr.closeTaskModal({ taskId: 'dt_ok_1', foregroundSid: fgSid });
    assert.equal(firstClose.ok, true);
    assert.equal(firstClose.closed, true);
    assert.equal(firstClose.closedTasksSinceCompact, 1);
    assert.equal(store.load(fgSid).frames.filter((f) => f.eventType === 'delegated_task_closed').length, 1);

    mgr.setModalExpanded(true, { taskId: 'dt_ok_1' });
    const secondClose = mgr.closeTaskModal({ taskId: 'dt_ok_1', foregroundSid: fgSid });
    assert.equal(secondClose.ok, true);
    assert.equal(secondClose.alreadyClosed, true);
    assert.equal(secondClose.closed, false);
    assert.equal(secondClose.closedTasksSinceCompact, 1, '重复关窗绝不可再次累加 closedTasksSinceCompact');
    assert.equal(mgr.getStatus().modalExpanded, false);
    assert.equal(store.load(fgSid).frames.filter((f) => f.eventType === 'delegated_task_closed').length, 1, '绝不可重复写 FRAME.EVENT');

    // ④ aborted / failed 任务关窗不传 summaryNote 时，严禁串读 workerSid 中上一条成功任务的回复
    mgr.abortRunning({ taskId: 'dt_run_2', runQueuedNext: false });
    await sleep(20);
    const closeAborted = mgr.closeTaskModal({ taskId: 'dt_run_2', foregroundSid: fgSid });
    assert.equal(closeAborted.ok, true);
    assert.equal(closeAborted.closed, true);
    assert.equal(closeAborted.projectedNote.includes('DO_NOT_LEAK'), false, 'aborted 任务绝不可串读上一条成功任务回复');
    assert.ok(closeAborted.projectedNote.includes('中止'));

    // 清理排队项再测试 failed 任务不串读旧回复
    mgr.replaceQueued({ taskId: 'dt_fail_3', foregroundSid: fgSid, rawUserInput: '失败任务 3' });
    await sleep(20);
    const closeFailed = mgr.closeTaskModal({ taskId: 'dt_fail_3', foregroundSid: fgSid });
    assert.equal(closeFailed.ok, true);
    assert.equal(closeFailed.closed, true);
    assert.equal(closeFailed.projectedNote.includes('DO_NOT_LEAK'), false, 'failed 任务绝不可串读上一条成功任务回复');
    assert.ok(closeFailed.projectedNote.includes('命令退出码 1'));

    mgr.dispose();
  } finally {
    rmDir(dir);
  }
});

test('3f. delegation-worker.mjs [MEDIUM-2]: bounded backoff wait avoids 409 busy failure on slow abort cleanup & concurrent soft-takeover follow-up', async () => {
  const dir = makeTmpDir('worker-busy-backoff');
  try {
    const store = new SessionStore(dir);
    const activeTurns = new Map();
    const runCalls = [];
    const deferreds = [];
    const secondRan = makeDeferred();

    const mockRuntime = {
      activeTurns,
      runTurn(sid, input, opts) {
        if (activeTurns.has(sid)) {
          return Promise.resolve({ ok: false, busy: true, error: '该会话已有正在运行的回合' });
        }
        activeTurns.set(sid, { sessionId: sid, subtaskId: opts.subtaskId });
        const d = makeDeferred();
        deferreds.push({ sid, d, subtaskId: opts.subtaskId });
        runCalls.push({ sid, input, opts });
        if (opts.subtaskId === 'dt_slow_next') secondRan.resolve();
        return d.promise.finally(() => {
          activeTurns.delete(sid);
        });
      },
      abort(sid, reason) {
        const cur = deferreds.find((x) => x.sid === sid && !x.aborted);
        if (cur) {
          cur.aborted = true;
          // 模拟真实底层中止清理耗时 110ms（远超旧 40ms 宽限）
          setTimeout(() => {
            cur.d.resolve({ ok: false, aborted: true, reason, text: '' });
          }, 110);
        }
        return { ok: true };
      },
    };

    const mgr = createDelegationWorkerManager({
      config: { dataDir: dir },
      store,
      harnessRuntime: mockRuntime,
      busyWaitTimeoutMs: 600,
      busyPollIntervalMs: 20,
    });

    // 场景 1：abort 后旧回合清理耗时 110ms，排队项必须等待其 settle 与 activeTurns 释放后成功启动，绝不撞 busy 失败
    const t1 = mgr.enqueue({ taskId: 'dt_slow_1', foregroundSid: 'fg_b', rawUserInput: '慢清理任务 1' });
    const t2 = mgr.enqueue({ taskId: 'dt_slow_next', foregroundSid: 'fg_b', rawUserInput: '接力任务 2' });
    assert.equal(t1.queueStatus, 'running');
    assert.equal(t2.queueStatus, 'queued');

    mgr.abortRunning({ taskId: 'dt_slow_1', runQueuedNext: true });
    await Promise.race([
      secondRan.promise,
      sleep(1000).then(() => { throw new Error('等待慢清理后拉起排队任务超时'); }),
    ]);
    assert.equal(runCalls.length, 2);
    assert.equal(mgr.getStatus().runningTask?.id, 'dt_slow_next');
    deferreds[1].d.resolve({ ok: true, text: '接力任务 2 顺利完成', steps: 1 });
    await sleep(30);
    assert.equal(mgr.getStatus().recentTasks.find((t) => t.id === 'dt_slow_next')?.status, 'completed');

    // 场景 2：弹窗柔接管追问临时占用 workerSid 120ms，新委派任务退避等待而非判 failed
    const workerSid = t1.workerSid;
    activeTurns.set(workerSid, { sessionId: workerSid, origin: 'soft_takeover_followup' });
    const followupCleared = setTimeout(() => { activeTurns.delete(workerSid); }, 120);
    if (followupCleared.unref) followupCleared.unref();

    const thirdRan = makeDeferred();
    const origRunTurn = mockRuntime.runTurn;
    mockRuntime.runTurn = (sid, input, opts) => {
      const p = origRunTurn(sid, input, opts);
      if (opts.subtaskId === 'dt_after_followup') thirdRan.resolve();
      return p;
    };

    const t3 = mgr.enqueue({ taskId: 'dt_after_followup', foregroundSid: 'fg_b', rawUserInput: '追问后的新委派' });
    assert.equal(t3.ok, true);
    assert.equal(t3.queueStatus, 'running');
    await Promise.race([
      thirdRan.promise,
      sleep(1000).then(() => { throw new Error('等待追问释放后启动任务超时'); }),
    ]);
    const d3 = deferreds.find((x) => x.subtaskId === 'dt_after_followup');
    assert.ok(d3, '等待追问释放后必须成功调用 runTurn 而非 busy 失败');
    d3.d.resolve({ ok: true, text: '追问后委派完成', steps: 1 });
    await sleep(30);
    assert.equal(mgr.getStatus().recentTasks.find((t) => t.id === 'dt_after_followup')?.status, 'completed');

    // 场景 3：持续忙超 busyWaitTimeoutMs 时优雅退回 queued 并在空闲后自动唤醒，不判 failed
    const mgrDefer = createDelegationWorkerManager({
      config: { dataDir: dir },
      store,
      harnessRuntime: mockRuntime,
      busyWaitTimeoutMs: 50,
      busyPollIntervalMs: 20,
    });
    activeTurns.set(workerSid, { sessionId: workerSid, origin: 'long_followup' });
    const deferRan = makeDeferred();
    mockRuntime.runTurn = (sid, input, opts) => {
      const p = origRunTurn(sid, input, opts);
      if (opts.subtaskId === 'dt_deferred_wake') deferRan.resolve();
      return p;
    };
    mgrDefer.enqueue({ taskId: 'dt_deferred_wake', foregroundSid: 'fg_b', rawUserInput: '持久忙后自动唤醒' });
    await sleep(90);
    assert.equal(mgrDefer.getStatus().runningTask, null);
    assert.equal(mgrDefer.getStatus().queuedTask?.id, 'dt_deferred_wake', '超退避窗后应优雅排入等待而非炸成 failed');

    activeTurns.delete(workerSid);
    await Promise.race([
      deferRan.promise,
      sleep(1000).then(() => { throw new Error('等待 busy 退避唤醒超时'); }),
    ]);
    const d4 = deferreds.find((x) => x.subtaskId === 'dt_deferred_wake');
    assert.ok(d4);
    d4.d.resolve({ ok: true, text: '延迟唤醒完成', steps: 1 });
    await sleep(30);
    assert.equal(mgrDefer.getStatus().recentTasks.find((t) => t.id === 'dt_deferred_wake')?.status, 'completed');

    mgr.dispose();
    mgrDefer.dispose();
  } finally {
    rmDir(dir);
  }
});

// ─── 4. End-to-End: Route A AgentLoop + DelegationWorker + Real HarnessRuntime ───

test('4. E2E: Route A AgentLoop -> DelegationWorker -> real HarnessRuntime -> 0-LLM closeTaskModal -> next foreground turn reads conclusion with prefixStable=true', async () => {
  const dir = makeTmpDir('e2e-route-a');
  try {
    const store = new SessionStore(dir);
    const fgSid = store.create(dir, 'companion-pet', { id: 's_e2e_fg' }).id;
    const reg = new ToolRegistry();
    reg.register({
      name: 'read_file',
      description: 'read local file',
      parameters: { type: 'object', properties: { path: { type: 'string' } } },
      digest: { kind: 'file-read', targetArgs: ['path'], foldPolicy: 'turn-end' },
      handler: async () => 'server_port=7310',
    });

    const capturedForeground = [];
    const capturedWorker = [];
    let workerTurnDone = makeDeferred();

    const mockLlm = {
      provider: 'deepseek-official',
      protocol: 'openai',
      model: 'deepseek-v4.1-flash',
      resolveProfile: (opts = {}) => ({
        id: opts.provider || 'deepseek-official',
        protocol: 'openai',
        model: opts.model || 'deepseek-v4.1-flash',
        reasoningEffort: opts.reasoningEffort || 'off',
      }),
      async chatRetry(messages, specs) {
        const isDelegateForeground = specs.length === 1 && specs[0]?.function?.name === DELEGATE_TOOL_NAME;
        if (isDelegateForeground) {
          capturedForeground.push({ messages, specs });
          if (capturedForeground.length === 1) {
            return {
              text: '不应出现的重复文本',
              toolCalls: [{
                id: 'call_e2e_1',
                name: DELEGATE_TOOL_NAME,
                args: { reply_to_user: '好嘞，我去后台帮你读配置文件！', emotion: 'warm' },
              }],
            };
          }
          // 第 2 轮前台回复：确认已经看到 0-LLM 关窗投影的结论
          const lastUser = messages[messages.length - 1];
          const sawConclusion = typeof lastUser.content === 'string' && lastUser.content.includes('端口确实是 7310');
          return {
            text: sawConclusion ? '[act:happy]已经确认是 7310 啦！' : '[act:think]还没看到结论',
            toolCalls: [],
          };
        }

        // 后台固定 workerSid 回合（具备真实 read_file 工具）
        capturedWorker.push({ messages, specs });
        if (capturedWorker.length === 1) {
          return {
            text: '',
            toolCalls: [{ id: 'w_call_1', name: 'read_file', args: { path: 'config.json' } }],
          };
        }
        return {
          text: '已读取 config.json，确认端口确实是 7310。',
          toolCalls: [],
        };
      },
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools: reg, config: { dataDir: dir } });
    const harnessRuntime = createHarnessRuntime({ store, loop, tools: reg });
    const worker = createDelegationWorkerManager({
      config: { dataDir: dir },
      store,
      harnessRuntime,
    });

    // 第 1 轮前台委派
    store.append(fgSid, FRAME.USER, { text: '帮我查一下 config.json 里的端口是多少' });
    const fgEvents1 = [];
    const fgRes1 = await loop.turn(fgSid, (e) => fgEvents1.push(e), {
      profile: 'companion',
      toolPolicy: 'delegate-only',
      companionOptions: { lengthPreset: 'compact' },
      onDelegateToBackend: (payload) => worker.enqueue(payload),
    });

    assert.equal(fgRes1.text, '好嘞，我去后台帮你读配置文件！');
    assert.equal(fgRes1.delegated.emotion, 'warm');
    assert.equal(fgRes1.delegated.queueStatus, 'running');
    assert.ok(fgRes1.delegated.workerSid);

    // 等待真实 HarnessRuntime 在 workerSid 内执行完成
    for (let i = 0; i < 50 && worker.getStatus().runningTask !== null; i++) {
      await sleep(15);
    }
    assert.equal(worker.getStatus().runningTask, null);
    assert.equal(capturedWorker.length, 2, '后台 worker 应完成 read_file 工具回环');
    const doneTask = worker.getStatus().recentTasks.find((t) => t.id === fgRes1.delegated.taskId);
    assert.equal(doneTask?.status, 'completed');
    assert.ok(doneTask?.resultText.includes('端口确实是 7310'));

    // 0-LLM 关窗回灌（不传 summaryNote，自动确定性提取 worker resultText）
    const closed = worker.closeTaskModal({ taskId: fgRes1.delegated.taskId, foregroundSid: fgSid });
    assert.equal(closed.ok, true);
    assert.ok(closed.projectedNote.includes('端口确实是 7310'));

    // 第 2 轮前台用户发言：应读到结案摘要并保持 prefixStable === true
    store.append(fgSid, FRAME.USER, { text: '好，那端口确认了吧？' });
    const fgEvents2 = [];
    const fgRes2 = await loop.turn(fgSid, (e) => fgEvents2.push(e), {
      profile: 'companion',
      toolPolicy: 'delegate-only',
      companionOptions: { lengthPreset: 'compact' },
    });
    assert.equal(fgRes2.text, '已经确认是 7310 啦！');
    assert.equal(fgEvents2.find((e) => e.kind === 'cache_telemetry')?.prefixStable, true);

    workerTurnDone.resolve();
    worker.dispose();
  } finally {
    rmDir(dir);
  }
});
