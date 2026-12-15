import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import {
  normalizeModelOverrideEntry,
  extractUpstreamModelProfile,
  mergeModelProfile,
  listSelectableModels,
} from '../src/llm/providers.mjs';
import {
  LlmClient,
  toOpenAIMessages,
  toAnthropicMessages,
  toGeminiRequest,
  fromAnthropicMessage,
} from '../src/llm/client.mjs';
import { estimateTokens, frameTokens } from '../src/agent/context-budget.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { createServer } from '../src/web/server.mjs';
import { DEFAULTS } from '../src/config.mjs';

test('providers: normalizeModelOverrideEntry + extractUpstreamModelProfile + conservative vision default', () => {
  const s = normalizeModelOverrideEntry('my-custom-llm');
  assert.equal(s.id, 'my-custom-llm');
  assert.equal(s.hasCustomOverride, false);

  const obj = normalizeModelOverrideEntry({
    id: 'my-vision-llm',
    label: 'My Vision Model',
    supportsVision: true,
    contextWindow: 262144,
    maxTokens: 32768,
    supportsReasoning: true,
    reasoningEfforts: ['low', 'medium', 'high', 'xhigh'],
    defaultReasoningEffort: 'high',
    disableThinkingCompat: true,
  });
  assert.equal(obj.hasCustomOverride, true);
  assert.deepEqual(obj.inputModalities, ['text', 'image']);
  assert.equal(obj.contextWindow, 262144);
  assert.equal(obj.maxTokens, 32768);
  assert.deepEqual(obj.reasoningEfforts, ['low', 'medium', 'high', 'xhigh']);
  assert.equal(obj.defaultReasoningEffort, 'high');
  assert.equal(obj.disableThinkingCompat, true);

  // Unknown upstream model without modalities must conservatively default to ['text']
  const upUnknown = extractUpstreamModelProfile({
    id: 'acme/text-only-v1',
    context_length: 131072,
    max_output_tokens: 16384,
  });
  assert.equal(upUnknown.id, 'acme/text-only-v1');
  assert.equal(upUnknown.contextWindow, 131072);
  assert.equal(upUnknown.contextWindowSource, 'upstream');
  assert.equal(upUnknown.maxTokens, 16384);
  assert.deepEqual(upUnknown.inputModalities, ['text']);
  assert.equal(upUnknown.supportsVision, false);

  // Upstream declaring vision modality should preserve it
  const upVision = extractUpstreamModelProfile({
    id: 'openrouter/demo-vl',
    context_length: 200000,
    architecture: { input_modalities: ['text', 'image'] },
    supported_parameters: ['reasoning_effort'],
  });
  assert.equal(upVision.supportsVision, true);
  assert.equal(upVision.supportsReasoning, true);

  // User override wins over upstream & preset
  const merged = mergeModelProfile({ id: 'acme/text-only-v1', contextWindow: 1048576, maxTokens: 4096 }, obj, upUnknown);
  assert.equal(merged.contextWindow, 262144);
  assert.equal(merged.contextWindowSource, 'user');
  assert.equal(merged.maxTokens, 32768);
  assert.equal(merged.supportsVision, true);
  assert.equal(merged.defaultReasoningEffort, 'high');
  assert.equal(merged.hasCustomOverride, true);
});

test('providers: listSelectableModels merges per-model structured overrides', () => {
  const models = listSelectableModels({
    llm: {
      provider: 'custom-gw',
      protocol: 'openai',
      baseUrl: 'https://example.invalid/v1',
      apiKey: 'sk-test-dummy',
      model: 'gw-pro',
      models: [
        {
          id: 'gw-pro',
          label: 'GW Pro Vision',
          inputModalities: ['text', 'image'],
          contextWindow: 524288,
          maxTokens: 24576,
          supportsReasoning: true,
          reasoningEfforts: ['low', 'high'],
          defaultReasoningEffort: 'high',
        },
        'gw-lite',
      ],
    },
  }, { includeUnconfigured: false });

  const pro = models.find((m) => m.model === 'gw-pro');
  assert.ok(pro);
  assert.equal(pro.supportsVision, true);
  assert.equal(pro.contextWindow, 524288);
  assert.equal(pro.maxTokens, 24576);
  assert.equal(pro.defaultReasoningEffort, 'high');
  assert.deepEqual(pro.reasoningEfforts, ['off', 'low', 'high']);
  assert.equal(pro.hasCustomOverride, true);

  const lite = models.find((m) => m.model === 'gw-lite');
  assert.ok(lite);
  assert.equal(lite.supportsVision, false);
  assert.equal(lite.hasCustomOverride, false);
});

test('llm client: 3-protocol intra-turn thinking pass-through & per-model profile enforcement', () => {
  // OpenAI intra-turn reasoning_content & strip mode
  const oaiMsgs = [
    { role: 'user', content: 'hi' },
    { role: 'assistant', content: 'ok', __thinking: { protocol: 'openai', reasoningContent: 'step 1' } },
  ];
  const withRc = toOpenAIMessages(oaiMsgs, { stripReasoningContent: false });
  assert.equal(withRc[1].reasoning_content, 'step 1');
  assert.equal(withRc[1].__thinking, undefined);
  const stripped = toOpenAIMessages(oaiMsgs, { stripReasoningContent: true });
  assert.equal(stripped[1].reasoning_content, undefined);

  // Anthropic thinking signature + redacted_thinking preservation
  const anthRes = fromAnthropicMessage({
    content: [
      { type: 'thinking', thinking: 'chain', signature: 'sig_abc' },
      { type: 'redacted_thinking', data: 'enc_xyz' },
      { type: 'text', text: 'answer' },
    ],
  });
  assert.equal(anthRes.thinkingPayload.protocol, 'anthropic');
  assert.equal(anthRes.thinkingPayload.blocks.length, 2);
  const anthWire = toAnthropicMessages([
    { role: 'user', content: 'q' },
    { role: 'assistant', content: 'answer', __thinking: anthRes.thinkingPayload },
  ]);
  assert.equal(anthWire.messages[1].content[0].type, 'thinking');
  assert.equal(anthWire.messages[1].content[0].signature, 'sig_abc');
  assert.equal(anthWire.messages[1].content[1].type, 'redacted_thinking');

  // Gemini thoughtSignature preservation
  const gemReq = toGeminiRequest([
    { role: 'user', content: 'q' },
    {
      role: 'assistant',
      content: '',
      tool_calls: [{ id: 'gcall_1', function: { name: 'foo', arguments: '{}' } }],
      __thinking: {
        protocol: 'gemini',
        thoughtParts: [{ thought: true, text: 'ponder', thoughtSignature: 'gsig_1' }],
        callSignatures: { gcall_1: 'gsig_call_1' },
      },
    },
  ], [], { reasoningEffort: 'medium' });
  const modelParts = gemReq.contents[1].parts;
  assert.equal(modelParts[0].thoughtSignature, 'gsig_1');
  assert.equal(modelParts[1].thoughtSignature, 'gsig_call_1');

  // Per-model overrides in LlmClient
  const client = new LlmClient({
    protocol: 'openai',
    provider: 'custom-a',
    baseUrl: 'https://example.invalid/v1',
    apiKey: 'sk-dummy',
    model: 'm-fast',
    maxTokens: 4096,
    models: [
      {
        id: 'm-fast',
        contextWindow: 300000,
        maxTokens: 16384,
        inputModalities: ['text', 'image'],
        supportsReasoning: true,
        reasoningEfforts: ['low', 'medium'],
        defaultReasoningEffort: 'low',
        disableThinkingCompat: true,
      },
    ],
  });
  const prof = client.resolveProfile({ provider: 'custom-a', model: 'm-fast' });
  assert.equal(prof.maxTokens, 16384);
  assert.equal(prof.reasoningEffort, 'low');
  assert.equal(prof.strictNoThinking, true);

  const info = client.resolveModelInfo('custom-a', 'm-fast');
  assert.equal(info.contextWindow, 300000);
  assert.equal(info.contextWindowSource, 'user');
  assert.equal(info.supportsVision, true);
  assert.equal(info.maxTokens, 16384);

  // Segmented token estimate sanity
  assert.ok(estimateTokens('你好世界 hello world') > 0);
  assert.ok(frameTokens({ text: 'test frame', args: { a: 1 } }) > 0);
});

test('server HTTP: hot-reload huanqi/context config, structured provider-models, and Proposal C lung vitals + huanqi', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'agentsoul-w2-'));
  const dataDir = path.join(tmpDir, 'data');
  fs.mkdirSync(dataDir, { recursive: true });
  const cfgPath = path.join(tmpDir, 'config.json');
  fs.writeFileSync(cfgPath, JSON.stringify({ dataDir, llm: { provider: 'deepseek-official', model: 'deepseek-chat' } }, null, 2));

  const store = new SessionStore(dataDir);
  const sess = store.create(tmpDir);
  for (let i = 0; i < 20; i++) {
    store.append(sess.id, FRAME.USER, { text: '用户消息第 ' + i + ' 轮：讨论架构与换气阈值设定。'.repeat(6) });
    store.append(sess.id, FRAME.ASSISTANT, { text: '助手回复第 ' + i + ' 轮：给出具体实现建议与验证路径。'.repeat(6) });
  }

  const config = structuredClone(DEFAULTS);
  config.dataDir = dataDir;
  config.configPath = cfgPath;
  config.host = '127.0.0.1';
  config.port = 0;

  const llm = new LlmClient({
    protocol: 'openai',
    provider: 'deepseek-official',
    model: 'deepseek-chat',
    apiKey: '',
  });

  const srv = createServer({
    config,
    store,
    llm,
    loop: { organs: [], activeRuns: () => [] },
    tools: { specs: () => [], tools: new Map() },
  });

  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;
  const base = `http://127.0.0.1:${port}`;
  const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();
  const authHeaders = { 'Content-Type': 'application/json', 'x-soul-token': token };

  try {
    // 1. GET /api/config exposes all new huanqi / context / echoLive / hmm fields with hotReload flags
    const cfgRes = await fetch(`${base}/api/config`);
    assert.equal(cfgRes.status, 200);
    const cfgJson = await cfgRes.json();
    const allKeys = cfgJson.groups.flatMap((g) => g.fields.map((f) => f.key));
    for (const k of [
      'context.compactWatermarkRatio',
      'context.compactRatio',
      'context.keepTailFrames',
      'context.watermark.warn',
      'organs.huanqi.enabled',
      'organs.huanqi.containmentMin',
      'organs.huanqi.autoPatrolMinutes',
      'huanqi.processGuard',
      'autonomy.warmupMinutes',
      'echoLive.enabled',
      'hmm.milestoneDeltaThreshold',
    ]) {
      assert.ok(allKeys.includes(k), `missing config key: ${k}`);
    }

    // 2. POST /api/config hot-reloads context & organs.huanqi into live config object
    const patchRes = await fetch(`${base}/api/config`, {
      method: 'POST',
      headers: authHeaders,
      body: JSON.stringify({
        patch: {
          'context.compactWatermarkRatio': 0.68,
          'context.compactRatio': 0.45,
          'organs.huanqi.enabled': false,
        },
      }),
    });
    assert.equal(patchRes.status, 200);
    const patchJson = await patchRes.json();
    assert.equal(patchJson.ok, true);
    assert.equal(patchJson.restartRequired.length, 0);
    assert.equal(config.context.compactWatermarkRatio, 0.68);
    assert.equal(config.context.compactRatio, 0.45);
    assert.equal(config.organs.huanqi.enabled, false);

    // 3. POST /api/llm/provider-models persists structured model overrides & reflects in GET /api/llm/providers
    const pmRes = await fetch(`${base}/api/llm/provider-models`, {
      method: 'POST',
      headers: authHeaders,
      body: JSON.stringify({
        provider: 'deepseek-official',
        models: [
          {
            id: 'deepseek-chat',
            label: 'DeepSeek Custom Vision',
            inputModalities: ['text', 'image'],
            contextWindow: 262144,
            maxTokens: 16384,
            supportsReasoning: true,
            reasoningEfforts: ['low', 'medium', 'high'],
            defaultReasoningEffort: 'medium',
          },
        ],
      }),
    });
    assert.equal(pmRes.status, 200);
    const pmJson = await pmRes.json();
    assert.equal(pmJson.ok, true);
    assert.equal(pmJson.modelOverrides['deepseek-chat'].contextWindow, 262144);

    const provRes = await fetch(`${base}/api/llm/providers`);
    const provJson = await provRes.json();
    const ds = provJson.providers.find((x) => x.id === 'deepseek-official');
    assert.ok(ds);
    const dcProf = ds.modelProfiles.find((m) => m.id === 'deepseek-chat');
    assert.ok(dcProf);
    assert.equal(dcProf.contextWindow, 262144);
    assert.equal(dcProf.supportsVision, true);
    assert.equal(dcProf.maxTokens, 16384);
    assert.equal(dcProf.hasCustomOverride, true);

    // 4. Proposal C: GET /api/context/vitals & POST /api/context/huanqi
    const vitRes = await fetch(`${base}/api/context/vitals?session=${encodeURIComponent(sess.id)}`);
    assert.equal(vitRes.status, 200);
    const vitJson = await vitRes.json();
    assert.equal(vitJson.ok, true);
    assert.equal(vitJson.sessionId, sess.id);
    assert.ok(vitJson.estimatedTokens > 0);
    assert.equal(vitJson.windowTokens, 262144);
    assert.equal(vitJson.watermark.compact, 0.68);
    assert.equal(vitJson.frameCount, 41); // 1 header frame + 40 user/assistant frames

    const hqRes = await fetch(`${base}/api/context/huanqi`, {
      method: 'POST',
      headers: authHeaders,
      body: JSON.stringify({ sessionId: sess.id, keepTailFrames: 6, compactRatio: 0.5, force: true }),
    });
    assert.equal(hqRes.status, 200);
    const hqJson = await hqRes.json();
    assert.equal(hqJson.ok, true);
    assert.equal(hqJson.compacted, true);
  } finally {
    await new Promise((resolve) => srv.close(resolve));
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
