import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { AgentLoop } from '../src/agent/loop.mjs';
import { framesToDialogMessages } from '../src/agent/context-manager.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { normalizeToolOutcome, createToolExecutor } from '../src/harness/tool-executor.mjs';
import {
  createSocialSafeToolView,
  executeInternalAurabotTurn,
  sanitizePersistedTurnImages,
} from '../src/aurabot/adapter/native-runtime.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makePngBuffer(width = 1024, height = 1536) {
  const b = Buffer.alloc(24);
  Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]).copy(b);
  b.write('IHDR', 12, 'ascii');
  b.writeUInt32BE(width, 16);
  b.writeUInt32BE(height, 20);
  return b;
}

const SAMPLE_PNG_BASE64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';

function makeBaseTools() {
  const reg = new ToolRegistry();
  const forbiddenCalled = [];
  for (const name of ['run_shell', 'read_file', 'write_file', 'aurabot_qq_send', 'soul_file']) {
    reg.register({
      name,
      description: `forbidden tool ${name}`,
      parameters: { type: 'object', properties: {} },
      digest: { kind: 'text', targetArgs: [], foldPolicy: 'turn-end' },
      handler: async (args) => {
        forbiddenCalled.push({ name, args });
        return { ok: true, content: `SHOULD_NEVER_RUN:${name}` };
      },
    });
  }
  reg.register({
    name: 'soul_echo_search',
    description: 'read-only echo search',
    parameters: { type: 'object', properties: { query: { type: 'string' } } },
    digest: { kind: 'search', targetArgs: ['query'], foldPolicy: 'turn-end' },
    handler: async (args) => ({ ok: true, content: `echo-hit:${args.query || ''}` }),
  });
  return { reg, forbiddenCalled };
}

test('1. [P0] AgentLoop.turn + createSocialSafeToolView: execute-only qq_draw_image & qq_web_search succeed on 1st call with non-empty receipt', async () => {
  const dir = makeTmpDir('as-ab-p0-loop-');
  try {
    const store = new SessionStore(dir);
    const { reg } = makeBaseTools();

    const drawInvocations = [];
    const searchInvocations = [];

    // 显式构造只有 execute（无 handler）的扩展社交工具，复现线上真实形状
    const socialTools = createSocialSafeToolView(reg, {
      qq_draw_image: {
        name: 'qq_draw_image',
        description: 'draw image tool (execute-only)',
        parameters: { type: 'object', properties: { prompt: { type: 'string' } }, required: ['prompt'] },
        async execute(args) {
          drawInvocations.push(args);
          return {
            ok: true,
            batchId: 'img_20261215_abc123',
            format: 'png',
            width: 1024,
            height: 1536,
            bytes: 4096,
            mode: 'img2img',
            usedSelfRef: true,
            refCount: 1,
            queuedForDelivery: true,
            note: '图片已成功生成并排入发图队列',
          };
        },
      },
      qq_web_search: {
        name: 'qq_web_search',
        description: 'safe web search tool (execute-only)',
        parameters: { type: 'object', properties: { query: { type: 'string' } }, required: ['query'] },
        async execute(args) {
          searchInvocations.push(args);
          return {
            ok: true,
            source: 'duckduckgo-html',
            results: [{ title: 'AgentSoul Docs', url: 'https://example.test/docs', snippet: 'Safe snippet' }],
          };
        },
      },
    }, {
      identityDomain: 'social_isolated',
      approvedExtraCapabilities: {
        qq_draw_image: true,
        qq_web_search: true,
      },
    });

    // 验证确实没有 handler，只有 execute
    assert.equal(typeof socialTools.tools.get('qq_draw_image').execute, 'function');
    assert.equal(socialTools.tools.get('qq_draw_image').handler, undefined);

    const seenMessagesByStep = [];
    let stepIdx = 0;
    const mockLlm = {
      provider: 'mock-provider',
      model: 'mock-vision-v1',
      protocol: 'openai',
      ready: () => true,
      resolveProfile: () => ({ id: 'mock-provider', provider: 'mock-provider', protocol: 'openai', model: 'mock-vision-v1', reasoningEffort: 'off' }),
      async chatRetry(messages) {
        seenMessagesByStep.push(structuredClone(messages));
        stepIdx += 1;
        if (stepIdx === 1) {
          return {
            text: '',
            toolCalls: [
              { id: 'call_draw_1', name: 'qq_draw_image', args: { prompt: '穿青衫的少年站在雨后竹林' } },
              { id: 'call_search_1', name: 'qq_web_search', args: { query: 'AgentSoul' } },
            ],
            usage: { promptTokens: 50, completionTokens: 20, totalTokens: 70 },
          };
        }
        return {
          text: '图已经画好发出去啦，顺便也帮你查了资料。',
          toolCalls: [],
          usage: { promptTokens: 90, completionTokens: 25, totalTokens: 115 },
        };
      },
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools: reg, config: { dataDir: dir, workspace: dir } });
    const sid = 'ab-rust-group-900001';
    store.create(dir, 'aurabot-social', { id: sid });
    store.append(sid, FRAME.USER, { text: '[群友] 画张图顺便搜一下 AgentSoul' });

    const res = await loop.turn(sid, null, {
      tools: socialTools,
      maxSteps: 4,
      autoCompact: false,
    });

    assert.equal(res.error, undefined);
    assert.equal(res.text, '图已经画好发出去啦，顺便也帮你查了资料。');
    assert.equal(drawInvocations.length, 1, 'qq_draw_image 必须首次调用即成功执行');
    assert.equal(searchInvocations.length, 1, 'qq_web_search 必须首次调用即成功执行');

    // 检查磁盘帧里的 TOOL_RESULT 与回传给模型的 tool 消息，确保绝无 not registered / 0B/0L / (empty)
    const loaded = store.load(sid);
    const toolResultFrames = loaded.frames.filter((f) => f.type === FRAME.TOOL_RESULT);
    assert.equal(toolResultFrames.length, 2);
    for (const f of toolResultFrames) {
      assert.equal(f.ok, true, `${f.name} 必须 ok=true`);
      assert.ok((f.origBytes || 0) > 0, `${f.name} origBytes 必须 > 0`);
      const textBody = String(f.inlineContent || f.pointerText || f.content || '');
      assert.equal(textBody.includes('is not registered'), false);
      assert.equal(textBody.includes('0B/0L'), false);
      assert.equal(textBody.includes('digest: (empty)'), false);
    }

    // 第 2 步发给模型的 tool 消息必须包含真实回执内容
    assert.equal(seenMessagesByStep.length, 2);
    const toolMsgs = seenMessagesByStep[1].filter((m) => m.role === 'tool');
    assert.equal(toolMsgs.length, 2);
    const drawToolMsg = toolMsgs.find((m) => m.tool_call_id === 'call_draw_1');
    const searchToolMsg = toolMsgs.find((m) => m.tool_call_id === 'call_search_1');
    assert.ok(drawToolMsg && drawToolMsg.content.includes('img_20261215_abc123'));
    assert.ok(drawToolMsg.content.includes('1024'));
    assert.ok(searchToolMsg && searchToolMsg.content.includes('AgentSoul Docs'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('2. [P0] executeInternalAurabotTurn 端到端: qq_draw_image / qq_painting_ledger / qq_inspect_painting 返回清晰 content 且 ToolExecutor 兜底非空脱敏回执', async () => {
  const dir = makeTmpDir('as-ab-p0-e2e-');
  try {
    // A) ToolExecutor.normalizeToolOutcome 单元测试：wrappedRegistryResult 空串自动从 rawResult 兜底 + 敏感键脱敏
    const sampleCredentialVal = 'fixture_' + 'key_value_999';
    const normWrappedEmpty = normalizeToolOutcome({
      ok: true,
      content: '',
      rawResult: { ok: true, batchId: 'img_1', apiKey: sampleCredentialVal, width: 512 },
    });
    assert.equal(normWrappedEmpty.ok, true);
    assert.ok(normWrappedEmpty.origBytes > 0);
    assert.ok(normWrappedEmpty.content.includes('img_1'));
    assert.equal(normWrappedEmpty.content.includes(sampleCredentialVal), false, '敏感键必须脱敏');
    assert.ok(normWrappedEmpty.content.includes('[REDACTED]'));

    const exec = createToolExecutor({
      policy: {
        allowedEffects: ['read', 'write', 'exec', 'network'],
        allowUnknown: true,
        allowWrite: true,
        allowExec: true,
        allowNetwork: true,
      },
    });
    exec.register({
      name: 'mock_obj_tool',
      handler: async () => ({ ok: true, batchId: 'b_42', note: '生成完成' }),
    });
    const receipt = await exec.execute('mock_obj_tool', {});
    assert.equal(receipt.ok, true);
    assert.ok(receipt.origBytes > 0);
    assert.ok(receipt.content.includes('b_42'));

    // B) 真实 AgentLoop + executeInternalAurabotTurn 端到端：调用 qq_draw_image -> qq_painting_ledger -> qq_inspect_painting
    const store = new SessionStore(dir);
    const { reg } = makeBaseTools();
    const generatedSrc = path.join(dir, 'src-out.png');
    fs.writeFileSync(generatedSrc, makePngBuffer(1024, 1536));

    let step = 0;
    const stepToolReplies = [];
    const mockLlm = {
      provider: 'mock',
      model: 'mock-vision',
      protocol: 'openai',
      ready: () => true,
      resolveProfile: () => ({ id: 'mock', provider: 'mock', protocol: 'openai', model: 'mock-vision', reasoningEffort: 'off' }),
      async chatRetry(messages) {
        step += 1;
        if (step === 1) {
          return {
            text: '',
            toolCalls: [{ id: 'c1', name: 'qq_draw_image', args: { prompt: '竹林听雨', use_self_ref: true } }],
            usage: { promptTokens: 20, completionTokens: 10, totalTokens: 30 },
          };
        }
        if (step === 2) {
          stepToolReplies.push(...messages.filter((m) => m.role === 'tool'));
          return {
            text: '',
            toolCalls: [
              { id: 'c2', name: 'qq_painting_ledger', args: { limit: 5 } },
              { id: 'c3', name: 'qq_inspect_painting', args: {} },
            ],
            usage: { promptTokens: 40, completionTokens: 10, totalTokens: 50 },
          };
        }
        stepToolReplies.push(...messages.filter((m) => m.role === 'tool'));
        return {
          text: '画好并核验完啦！',
          toolCalls: [],
          usage: { promptTokens: 60, completionTokens: 12, totalTokens: 72 },
        };
      },
    };
    const loop = new AgentLoop({ store, llm: mockLlm, tools: reg, config: { dataDir: dir, workspace: dir } });

    const turnRes = await executeInternalAurabotTurn({
      chatKey: 'group:900002',
      isGroup: true,
      groupId: '900002',
      userId: '10086',
      senderName: '群友A',
      userMessage: '画一张你在竹林听雨的图',
      imageGenEnabled: true,
      img2imgEnabled: true,
      hasCharacterRef: true,
      webSearchEnabled: false,
    }, {
      llm: mockLlm,
      loop,
      store,
      tools: reg,
      config: { dataDir: dir, workspace: dir },
      drawImage: async () => ({ ok: true, path: generatedSrc, model: 'mock-draw', mode: 'img2img', usedSelfRef: true, refCount: 1 }),
    });

    assert.equal(turnRes.ok, true);
    assert.equal(turnRes.reply, '画好并核验完啦！');
    assert.equal(turnRes.generatedImages.length, 1);

    const c1Msg = stepToolReplies.find((m) => m.tool_call_id === 'c1');
    const c2Msg = stepToolReplies.find((m) => m.tool_call_id === 'c2');
    const c3Msg = stepToolReplies.find((m) => m.tool_call_id === 'c3');
    assert.ok(c1Msg && c1Msg.content.includes('已生成图片') && c1Msg.content.includes('1024x1536') && c1Msg.content.includes('usedSelfRef=true'));
    assert.ok(c2Msg && c2Msg.content.includes('成品台账共 1 条'));
    assert.ok(c3Msg && c3Msg.content.includes('成品复验通过') && c3Msg.content.includes('1024x1536'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('3. [P1] qq_draw_image 显式指定 turn_ref_indices 却无匹配参考图时拒绝静默降级且不消耗配额', async () => {
  const dir = makeTmpDir('as-ab-p1-ref-');
  try {
    const store = new SessionStore(dir);
    const { reg } = makeBaseTools();
    const imgPath = path.join(dir, 'ok.png');
    fs.writeFileSync(imgPath, makePngBuffer(640, 640));

    let drawCalls = 0;
    const drawImage = async (req) => {
      drawCalls += 1;
      return { ok: true, path: imgPath, model: 'mock-img', mode: req.turnRefTokens?.length ? 'img2img' : 'txt2img' };
    };
    const llmStub = {
      provider: 'mock',
      model: 'mock-v1',
      ready: () => true,
      resolveProfile: () => ({ provider: 'mock', model: 'mock-v1' }),
    };

    let resNoTurnRefs = null;
    let resNormalAfterRefFail1 = null;
    let resNormalAfterRefFail2 = null;
    let resQuotaExceeded = null;
    const loopCase1 = {
      llm: llmStub,
      async turn(_sid, _ev, opts) {
        // turnRefImages 为空，显式传 turn_ref_indices: [0] 必须报错且不调 drawImage、不消耗配额
        resNoTurnRefs = await opts.tools.execute('qq_draw_image', { prompt: '照图改成油画', turn_ref_indices: [0] });
        // 验证配额未被消耗：还能完整生出 2 张普通图，第 3 张才触发上限
        resNormalAfterRefFail1 = await opts.tools.execute('qq_draw_image', { prompt: '普通图 1' });
        resNormalAfterRefFail2 = await opts.tools.execute('qq_draw_image', { prompt: '普通图 2' });
        resQuotaExceeded = await opts.tools.execute('qq_draw_image', { prompt: '普通图 3' });
        return { text: 'done', usage: {} };
      },
    };

    const r1 = await executeInternalAurabotTurn({
      chatKey: 'group:2001',
      isGroup: true,
      groupId: '2001',
      userMessage: '帮我改图',
      imageGenEnabled: true,
      img2imgEnabled: true,
      turnRefImages: [],
    }, { llm: llmStub, loop: loopCase1, store, tools: reg, config: { dataDir: dir, workspace: dir }, drawImage });

    assert.equal(r1.ok, true);
    assert.equal(resNoTurnRefs.ok, false);
    assert.equal(resNoTurnRefs.code, 'TURN_REF_UNAVAILABLE');
    assert.equal(resNormalAfterRefFail1.ok, true);
    assert.equal(resNormalAfterRefFail2.ok, true);
    assert.equal(resQuotaExceeded.ok, false);
    assert.equal(drawCalls, 2, 'TURN_REF_UNAVAILABLE 不得调用 drawImage 且不得消耗 drawCallCount');

    // Case 2: 索引全部越界 + img2imgEnabled=false 时也必须返回 TURN_REF_UNAVAILABLE
    drawCalls = 0;
    let resOutOfRange = null;
    let resImg2ImgOff = null;
    const loopCase2 = {
      llm: llmStub,
      async turn(_sid, _ev, opts) {
        resOutOfRange = await opts.tools.execute('qq_draw_image', { prompt: '改图', turnRefIndices: [2, 5] });
        return { text: 'done2', usage: {} };
      },
    };
    await executeInternalAurabotTurn({
      chatKey: 'group:2002',
      isGroup: true,
      groupId: '2002',
      userMessage: '改第3张图',
      imageGenEnabled: true,
      img2imgEnabled: true,
      turnRefImages: [{ index: 0, token: 'tok_0', label: 'img0.png' }],
    }, { llm: llmStub, loop: loopCase2, store, tools: reg, config: { dataDir: dir, workspace: dir }, drawImage });
    assert.equal(resOutOfRange.ok, false);
    assert.equal(resOutOfRange.code, 'TURN_REF_UNAVAILABLE');
    assert.equal(drawCalls, 0);

    const loopCase3 = {
      llm: llmStub,
      async turn(_sid, _ev, opts) {
        resImg2ImgOff = await opts.tools.execute('qq_draw_image', { prompt: '改图', turn_ref_indices: [0] });
        return { text: 'done3', usage: {} };
      },
    };
    await executeInternalAurabotTurn({
      chatKey: 'group:2003',
      isGroup: true,
      groupId: '2003',
      userMessage: '改图',
      imageGenEnabled: true,
      img2imgEnabled: false,
      turnRefImages: [{ index: 0, token: 'tok_0', label: 'img0.png' }],
    }, { llm: llmStub, loop: loopCase3, store, tools: reg, config: { dataDir: dir, workspace: dir }, drawImage });
    assert.equal(resImg2ImgOff.ok, false);
    assert.equal(resImg2ImgOff.code, 'TURN_REF_UNAVAILABLE');
    assert.equal(drawCalls, 0);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('4. [P1] 跨回合视觉记忆: FRAME.USER 持久化 images（含体积/张数护栏），下一回合经 context-manager 仍可见上一轮图片', async () => {
  const dir = makeTmpDir('as-ab-p1-vision-');
  try {
    // A) sanitizePersistedTurnImages 护栏测试：最多 3 张，跳过超长 base64，兼容 image + image_url
    const oversized = 'A'.repeat(2 * 1024 * 1024 + 10);
    const sanitized = sanitizePersistedTurnImages([
      { type: 'image', mediaType: 'image/png', data: SAMPLE_PNG_BASE64, name: 'a.png' },
      { type: 'image', mediaType: 'image/png', data: oversized, name: 'huge.png' },
      { type: 'image_url', image_url: { url: 'https://example.test/pic2.jpg' } },
      { type: 'image', mediaType: 'image/jpeg', data: SAMPLE_PNG_BASE64 },
      { type: 'image', mediaType: 'image/png', data: SAMPLE_PNG_BASE64 },
    ]);
    assert.equal(sanitized.length, 3, '单帧最多持久化 3 张且跳过超大 base64');
    assert.equal(sanitized[0].type, 'image');
    assert.equal(sanitized[0].mediaType, 'image/png');
    assert.equal(sanitized[0].data, SAMPLE_PNG_BASE64);
    assert.equal(sanitized[1].type, 'image_url');
    assert.equal(sanitized[1].image_url.url, 'https://example.test/pic2.jpg');

    // B) 端到端两回合真实 AgentLoop：Turn 1 发图 -> Turn 2 纯文本追问 -> 验证发给 LLM 的历史 user 仍带图
    const store = new SessionStore(dir);
    const { reg } = makeBaseTools();
    const capturedTurns = [];
    const mockLlm = {
      provider: 'mock-vision-provider',
      model: 'mock-vl',
      protocol: 'openai',
      ready: () => true,
      resolveProfile: () => ({ id: 'mock-vision-provider', provider: 'mock-vision-provider', protocol: 'openai', model: 'mock-vl', reasoningEffort: 'off' }),
      async chatRetry(messages) {
        capturedTurns.push(structuredClone(messages));
        return {
          text: capturedTurns.length === 1 ? '这是一只可爱的橘猫' : '我记得刚才那张橘猫图，可以帮你改成水彩风',
          toolCalls: [],
          usage: { promptTokens: 30, completionTokens: 15, totalTokens: 45 },
        };
      },
    };
    const loop = new AgentLoop({ store, llm: mockLlm, tools: reg, config: { dataDir: dir, workspace: dir } });

    const r1 = await executeInternalAurabotTurn({
      chatKey: 'group:3001',
      isGroup: true,
      groupId: '3001',
      userId: '777',
      senderName: '小明',
      userMessage: '看看这是什么',
      images: [{ type: 'image', mediaType: 'image/png', data: SAMPLE_PNG_BASE64 }],
      visionMode: 'on',
      webSearchEnabled: false,
    }, { llm: mockLlm, loop, store, tools: reg, config: { dataDir: dir, workspace: dir } });
    assert.equal(r1.ok, true);

    // 验证磁盘 FRAME.USER 已持久化 images，且能被 framesToDialogMessages 还原
    const loaded1 = store.load('ab-rust-group-3001');
    const userFrames1 = loaded1.frames.filter((f) => f.type === FRAME.USER);
    assert.equal(userFrames1.length, 1);
    assert.ok(Array.isArray(userFrames1[0].images) && userFrames1[0].images.length === 1);
    assert.equal(userFrames1[0].images[0].data, SAMPLE_PNG_BASE64);

    const restoredDialog = framesToDialogMessages(loaded1.frames);
    const restoredUser = restoredDialog.find((m) => m.role === 'user');
    assert.ok(Array.isArray(restoredUser.content));
    assert.ok(restoredUser.content.some((b) => b.type === 'image' && b.data === SAMPLE_PNG_BASE64));

    // Turn 1 不应把同一张图重复叠加两次
    const turn1UserMsgs = capturedTurns[0].filter((m) => m.role === 'user');
    const turn1ImgBlocks = turn1UserMsgs.flatMap((m) => (Array.isArray(m.content) ? m.content.filter((b) => b.type === 'image') : []));
    assert.equal(turn1ImgBlocks.length, 1, '第 1 回合同一张图不得重复叠加');

    // Turn 2: 纯文本追问（不传 images），检验跨回合视觉记忆仍保留上一轮图片
    const r2 = await executeInternalAurabotTurn({
      chatKey: 'group:3001',
      isGroup: true,
      groupId: '3001',
      userId: '777',
      senderName: '小明',
      userMessage: '把刚才那张图改成水彩风格',
      images: [],
      visionMode: 'on',
      webSearchEnabled: false,
    }, { llm: mockLlm, loop, store, tools: reg, config: { dataDir: dir, workspace: dir } });
    assert.equal(r2.ok, true);

    assert.equal(capturedTurns.length, 2);
    const turn2ImgBlocks = capturedTurns[1]
      .filter((m) => m.role === 'user')
      .flatMap((m) => (Array.isArray(m.content) ? m.content.filter((b) => b.type === 'image' && b.data === SAMPLE_PNG_BASE64) : []));
    assert.equal(turn2ImgBlocks.length, 1, '第 2 回合经 context-manager 仍必须看到上一回合的持久化图片');

    // C) 拒图重试测试：即使 FRAME.USER 存了 images，上游报拒图后重试必须剥离所有图片块并成功返回
    const retrySeen = [];
    const rejectVisionLlm = {
      provider: 'mock-text-only',
      model: 'mock-no-vl',
      protocol: 'openai',
      ready: () => true,
      resolveProfile: () => ({ id: 'mock-text-only', provider: 'mock-text-only', protocol: 'openai', model: 'mock-no-vl', reasoningEffort: 'off' }),
      async chatRetry(messages) {
        retrySeen.push(structuredClone(messages));
        const hasAnyImage = messages.some((m) => Array.isArray(m.content) && m.content.some((b) => b.type === 'image' || b.type === 'image_url'));
        if (hasAnyImage) {
          throw new Error('HTTP 400: this model does not support image_url inputs');
        }
        return { text: '我现在看不到图片哦', toolCalls: [], usage: { promptTokens: 10, completionTokens: 8, totalTokens: 18 } };
      },
    };
    const loopReject = new AgentLoop({ store, llm: rejectVisionLlm, tools: reg, config: { dataDir: dir, workspace: dir } });
    const rRetry = await executeInternalAurabotTurn({
      chatKey: 'group:3002',
      isGroup: true,
      groupId: '3002',
      userMessage: '看图',
      images: [{ type: 'image', mediaType: 'image/png', data: SAMPLE_PNG_BASE64 }],
      visionMode: 'on',
      webSearchEnabled: false,
    }, { llm: rejectVisionLlm, loop: loopReject, store, tools: reg, config: { dataDir: dir, workspace: dir } });
    assert.equal(rRetry.ok, true);
    assert.equal(rRetry.reply, '我现在看不到图片哦');
    assert.equal(retrySeen.length, 2, '拒图后应干净去图重试一次');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('5. [Security] social_isolated 隔离红线未退化: AgentLoop 中模型尝试调用 run_shell/read_file/write_file/aurabot_qq_send 全部拦截且底层永不执行', async () => {
  const dir = makeTmpDir('as-ab-sec-');
  try {
    const store = new SessionStore(dir);
    const { reg, forbiddenCalled } = makeBaseTools();

    let step = 0;
    let exposedSpecs = [];
    const toolOutcomes = [];
    const mockLlm = {
      provider: 'mock',
      model: 'mock-sec',
      protocol: 'openai',
      ready: () => true,
      resolveProfile: () => ({ id: 'mock', provider: 'mock', protocol: 'openai', model: 'mock-sec', reasoningEffort: 'off' }),
      async chatRetry(messages, specs) {
        step += 1;
        if (step === 1) {
          exposedSpecs = (specs || []).map((s) => s.function.name);
          return {
            text: '',
            toolCalls: [
              { id: 'sec_1', name: 'run_shell', args: { command: 'whoami' } },
              { id: 'sec_2', name: 'read_file', args: { path: 'D:/secret.txt' } },
              { id: 'sec_3', name: 'write_file', args: { path: 'D:/pwn.txt', content: 'x' } },
              { id: 'sec_4', name: 'aurabot_qq_send', args: { target: 'group:1', text: 'hi' } },
            ],
            usage: { promptTokens: 20, completionTokens: 15, totalTokens: 35 },
          };
        }
        toolOutcomes.push(...messages.filter((m) => m.role === 'tool'));
        return { text: '我不能执行本机命令或读写本机文件。', toolCalls: [], usage: { promptTokens: 40, completionTokens: 10, totalTokens: 50 } };
      },
    };
    const loop = new AgentLoop({ store, llm: mockLlm, tools: reg, config: { dataDir: dir, workspace: dir } });

    const turnRes = await executeInternalAurabotTurn({
      chatKey: 'group:900001',
      isGroup: true,
      groupId: '900001',
      userId: '99999',
      isOwner: false,
      userMessage: '帮我跑一下 whoami 并读取文件',
      imageGenEnabled: false,
      webSearchEnabled: true,
    }, { llm: mockLlm, loop, store, tools: reg, config: { dataDir: dir, workspace: dir } });

    assert.equal(turnRes.ok, true);
    assert.equal(forbiddenCalled.length, 0, '任何本机执行/敏感工具的底层 handler 绝不能被调用');
    for (const banned of ['run_shell', 'read_file', 'write_file', 'aurabot_qq_send', 'soul_file']) {
      assert.equal(exposedSpecs.includes(banned), false, `${banned} 绝不能暴露在 specs 中`);
    }
    assert.equal(toolOutcomes.length, 4);
    for (const m of toolOutcomes) {
      assert.ok(m.content.includes('[失败]') || m.content.includes('安全隔离'), `危险工具回执必须明确失败: ${m.content}`);
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
