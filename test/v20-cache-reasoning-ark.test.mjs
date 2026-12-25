import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';

import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import {
  canonicalizeTools,
  computePrefixFingerprint,
  analyzePrefixCacheStability,
  projectStickyToolResultFrames,
} from '../src/agent/context-manager.mjs';
import {
  LlmClient,
  toGeminiRequest,
  ANTHROPIC_THINKING_BUDGETS,
  GEMINI_THINKING_BUDGETS,
} from '../src/llm/client.mjs';
import {
  PROVIDER_PRESETS,
  REASONING_EFFORT_LEVELS,
  listSelectableModels,
  resolveStaticModelInfo,
} from '../src/llm/providers.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { TOOLS as MCP_TOOLS, callTool, setMcpToolDeps } from '../src/adapters/mcp-tools.mjs';
import { probeQqGateway } from '../src/aurabot/qq-connect.mjs';
import {
  exportSoulArk,
  verifySoulArk,
  importSoulArk,
  sanitizeConfigForArk,
  scanArkContentForCredentials,
} from '../src/organs/soul-ark.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { ensureGraphSchema } from '../src/db/echo-graph.mjs';
import { createLedgerService, SYSTEM_SEED_SESSION_ID } from '../src/organs/ledger-service.mjs';

const execFileAsync = promisify(execFile);

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function startMockHttp(handler) {
  return new Promise((resolve, reject) => {
    const srv = http.createServer(handler);
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const port = srv.address().port;
      resolve({
        server: srv,
        port,
        url: `http://127.0.0.1:${port}`,
        close: () => {
          srv.closeAllConnections?.();
          return new Promise((r) => srv.close(() => r()));
        },
      });
    });
  });
}

async function getClosedPort() {
  const srv = net.createServer();
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const port = srv.address().port;
  await new Promise((r) => srv.close(r));
  return port;
}

test('1. DSH 级 95-99% Prompt Prefix Cache：连续 10 步多工具调用前后缀 SHA-256 逐字节匹配 >= 95%（零时钟/滑动窗/工具乱序破缓存）', async () => {
  const dir = makeTmpDir('as-v20-prefix-cache-');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_v20_cache_10steps' }).id;
    store.append(sid, FRAME.USER, { text: '请连续读取并分析 10 个模块文件，不要中断。' });

    // 1a. 验证 canonicalizeTools 对乱序工具数组与乱序 schema key 产出 100% 逐字节一致的 JSON
    const toolsA = [
      { type: 'function', function: { name: 'zeta_tool', description: 'Z', parameters: { properties: { b: { type: 'string' }, a: { type: 'number' } }, type: 'object' } } },
      { type: 'function', function: { name: 'alpha_tool', description: 'A', parameters: { type: 'object', properties: { y: { type: 'boolean' }, x: { type: 'string' } } } } },
    ];
    const toolsB = [
      { function: { parameters: { properties: { x: { type: 'string' }, y: { type: 'boolean' } }, type: 'object' }, description: 'A', name: 'alpha_tool' }, type: 'function' },
      { function: { parameters: { type: 'object', properties: { a: { type: 'number' }, b: { type: 'string' } } }, name: 'zeta_tool', description: 'Z' }, type: 'function' },
    ];
    const canonA = canonicalizeTools(toolsA);
    const canonB = canonicalizeTools(toolsB);
    assert.deepEqual(canonA.map((t) => t.function.name), ['alpha_tool', 'zeta_tool']);
    assert.equal(JSON.stringify(canonA), JSON.stringify(canonB), '乱序工具表规范化后必须 100% 逐字节一致');

    // 1b. 注册工具：每次产出 4200 字符的大输出（旧滑动窗口在 step>=7 时每步都会改写历史破缓存！）
    const tools = new ToolRegistry();
    tools.register({
      name: 'z_read_chunk',
      description: '读取较大模块日志',
      parameters: { type: 'object', properties: { step: { type: 'integer' }, tag: { type: 'string' } } },
      digest: { kind: 'text', targetArgs: ['step', 'tag'], foldPolicy: 'turn-end' },
      handler: ({ step }) => `CHUNK_${step}_BEGIN_` + 'X'.repeat(4200) + `_CHUNK_${step}_END`,
    });
    tools.register({
      name: 'a_meta_check',
      description: '只读检查元数据',
      parameters: { type: 'object', properties: { idx: { type: 'integer' } } },
      digest: { kind: 'text', targetArgs: ['idx'], foldPolicy: 'turn-end' },
      handler: ({ idx }) => `META_OK_${idx}`,
    });

    // 构造持续变化分钟时间戳与 gapMinutes 的 selfLayer 与 ctxMod，验证绝不污染 Slot ①②③ 或在单轮内破缓存！
    let clockTick = 0;
    const cfg = structuredClone(DEFAULTS);
    cfg.huanqi = { processGuard: false };
    cfg.context = { ...cfg.context, maxTokens: 120000, compactWatermarkRatio: 0.92 };

    const capturedCalls = [];
    let callN = 0;
    const mockLlm = {
      provider: 'deepseek-official',
      protocol: 'openai',
      model: 'deepseek-chat',
      async chatRetry(messages, specs) {
        callN += 1;
        capturedCalls.push({
          step: callN,
          messages: structuredClone(messages),
          specs: structuredClone(specs),
          fp: computePrefixFingerprint(messages, specs),
        });
        const estPrompt = Math.max(1000, callN * 1800);
        const estCached = callN === 1 ? 0 : Math.floor(estPrompt * 0.97);
        const usage = {
          protocol: 'openai',
          inputTokens: estPrompt,
          outputTokens: 60,
          promptTokens: estPrompt,
          completionTokens: 60,
          cacheReadTokens: estCached,
          cacheWriteTokens: 0,
          cacheMissTokens: estPrompt - estCached,
          cacheHitRatio: Number((estCached / estPrompt).toFixed(6)),
          totalTokens: estPrompt + 60,
        };
        if (callN <= 10) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [{ id: `call_${callN}`, name: 'z_read_chunk', args: { step: callN, tag: 'm' + callN } }],
            usage,
          };
        }
        return { text: '全部 10 步模块读取与分析完成', reasoning: '', toolCalls: [], usage };
      },
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools, config: cfg });
    loop.__selfLayer = {
      skeletonText: () => '【静态自我骨架】我是测试助手，身份锚定不变。',
      liveText: ({ at, gapMinutes }) => `【此刻】2026-12-03 10:${String((clockTick++) % 60).padStart(2, '0')}\n【距上次】${gapMinutes ?? clockTick} 分钟\n@ms=${at.getTime()}`,
      render: ({ at, gapMinutes }) => `【静态自我骨架】我是测试助手，身份锚定不变。\n## 活体（自动装配）\n【此刻】${at.toISOString()}\n【距上次】${gapMinutes}`,
    };
    loop.__ctxMod = {
      renderContext: ({ at }) => `动态时刻=2026-12-03 11:${String((clockTick++) % 60).padStart(2, '0')} 水位=${(clockTick * 7)}% ts=${at.getTime()}`,
    };

    const telemetryEvents = [];
    const res = await loop.turn(sid, (ev) => {
      if (ev && (ev.type === 'cache_telemetry' || ev.kind === 'cache_telemetry')) {
        telemetryEvents.push(ev);
      }
    }, { maxSteps: 20 });

    assert.equal(res.error, undefined);
    assert.equal(res.steps, 11);
    assert.equal(capturedCalls.length, 11);
    assert.equal(telemetryEvents.length, 11, '每步必须发射 cache_telemetry 事件');

    // 验证 Slot ①②③ system 消息在 11 步中 100% 逐字节一致，且绝不含动态时钟或水位
    const firstSys = capturedCalls[0].messages[0].content;
    const firstToolsJson = JSON.stringify(capturedCalls[0].specs);
    assert.ok(firstSys.includes('【静态自我骨架】'), 'Slot ① 必须保留静态自我骨架');
    assert.equal(firstSys.includes('【此刻】'), false, 'Slot ①②③ 严禁出现动态时钟【此刻】');
    assert.equal(firstSys.includes('动态时刻='), false, 'Slot ①②③ 严禁出现动态水位');
    assert.ok(firstSys.indexOf('a_meta_check') < firstSys.indexOf('z_read_chunk'), 'Slot ② 工具清单必须按字母序排序');

    for (let i = 1; i < capturedCalls.length; i++) {
      assert.equal(capturedCalls[i].messages[0].content, firstSys, `第 ${i + 1} 步 system 前缀必须逐字节不变`);
      assert.equal(JSON.stringify(capturedCalls[i].specs), firstToolsJson, `第 ${i + 1} 步 tools[] 必须逐字节不变`);
      const stab = analyzePrefixCacheStability(capturedCalls[i - 1].fp, capturedCalls[i].fp);
      assert.equal(stab.prefixStable, true, `第 ${i + 1} 步前缀必须 100% 稳定（breakReason=${stab.breakReason}）`);
      assert.equal(stab.breakReason, null);
      assert.ok(stab.prefixMatchRatio >= 0.99, `第 ${i + 1} 步相对上一步前缀逐字节匹配率应 >= 99%，实际 ${stab.prefixMatchRatio}`);
    }

    // 验证第 10 步累计上下文相对第 9 步的当前请求前缀命中率 >= 95%（实际应极高）
    const lastStab = analyzePrefixCacheStability(capturedCalls[9].fp, capturedCalls[10].fp);
    assert.ok(lastStab.prefixMatchRatio >= 0.95, `连续 10 步前缀 SHA-256 逐字节匹配率须 >= 95%，实际 ${lastStab.prefixMatchRatio}`);

    // 验证六槽位实时分布完整输出
    const lastTele = telemetryEvents[telemetryEvents.length - 1];
    for (const slot of ['persona', 'manual', 'index', 'history', 'material', 'input']) {
      assert.equal(typeof lastTele.sixSlotBreakdown[slot], 'number', `sixSlotBreakdown 缺少槽位 ${slot}`);
    }
    assert.ok(lastTele.sixSlotBreakdown.persona > 0);
    assert.ok(lastTele.sixSlotBreakdown.history > 0);

    // 1c. 验证 Sticky-Epoch 对超巨型（>32000 字符）TOOL_RESULT 仅做一次性确定性门牌截断，跨步永不变化
    const giantFrame = { type: FRAME.TOOL_RESULT, seq: 99, callId: 'c_giant', name: 'read_file', content: 'G_HEAD_' + 'Z'.repeat(40000) + '_G_TAIL' };
    const p1 = projectStickyToolResultFrames([giantFrame], { sessionId: sid });
    const p2 = projectStickyToolResultFrames([giantFrame, { type: FRAME.USER, seq: 100, text: '下一步' }], { sessionId: sid });
    assert.equal(p1.foldedCount, 1);
    assert.ok(p1.frames[0].content.includes(`v4log:${sid}#seq=99`));
    assert.equal(p1.frames[0].content, p2.frames[0].content, '超巨型工具帧一次性截断后跨步必须 100% 逐字节不变');
  } finally {
    rmDir(dir);
  }
});

test('2. Anthropic 3 处原生 cache_control 断点 + 三协议 5 档思考强度映射 + 优雅降级重试', async () => {
  const sampleMsgs = [
    { role: 'system', content: '你是长期存在的系统规则。' },
    { role: 'user', content: '第一轮问题' },
    { role: 'assistant', content: '第一轮回答' },
    { role: 'user', content: '第二轮最新问题' },
  ];
  const sampleTools = [
    { type: 'function', function: { name: 'tool_b', description: 'B', parameters: { type: 'object', properties: {} } } },
    { type: 'function', function: { name: 'tool_a', description: 'A', parameters: { type: 'object', properties: {} } } },
  ];

  // 2a. Anthropic 3 处 cache_control: { type: 'ephemeral' } 断点 + 5 档思考预算 & max_tokens 自动保护
  const antCli = new LlmClient({
    protocol: 'anthropic',
    apiKey: 'mock-ant-key',
    model: 'claude-sonnet-4-5',
    maxTokens: 4096,
    stream: true,
  });

  const bodyOff = antCli.body(sampleMsgs, sampleTools, { model: 'claude-sonnet-4-5', maxTokens: 4096, temperature: 0.7, reasoningEffort: 'off' });
  assert.equal(bodyOff.thinking, undefined, 'Anthropic off 不应传 thinking');
  // 断点 1: system block 数组
  assert.ok(Array.isArray(bodyOff.system) && bodyOff.system.length === 1);
  assert.deepEqual(bodyOff.system[0].cache_control, { type: 'ephemeral' });
  // 断点 2: 规范排序后最后一个 tool
  assert.equal(bodyOff.tools[0].name, 'tool_a');
  assert.equal(bodyOff.tools[1].name, 'tool_b');
  assert.deepEqual(bodyOff.tools[1].cache_control, { type: 'ephemeral' });
  assert.equal(bodyOff.tools[0].cache_control, undefined);
  // 断点 3: 倒数第二条稳定历史消息（assistant），绝不打在最后一条 user 上
  assert.equal(bodyOff.messages.length, 3);
  const penult = bodyOff.messages[bodyOff.messages.length - 2];
  const lastMsg = bodyOff.messages[bodyOff.messages.length - 1];
  assert.deepEqual(penult.content[penult.content.length - 1].cache_control, { type: 'ephemeral' });
  assert.equal(lastMsg.content[lastMsg.content.length - 1].cache_control, undefined);

  for (const [effort, expectedBudget] of Object.entries(ANTHROPIC_THINKING_BUDGETS)) {
    const b = antCli.body(sampleMsgs, sampleTools, { model: 'claude-sonnet-4-5', maxTokens: 4096, temperature: 0.7, reasoningEffort: effort });
    assert.deepEqual(b.thinking, { type: 'enabled', budget_tokens: expectedBudget }, `Anthropic ${effort} budget 错误`);
    assert.ok(b.max_tokens > expectedBudget, `Anthropic ${effort} 必须自动保障 max_tokens (${b.max_tokens}) > budget_tokens (${expectedBudget})`);
    assert.equal(b.temperature, 1, 'Anthropic 开启 thinking 时 temperature 应自动调整为 1');
  }

  // 2b. OpenAI 5 档思考强度 + stream_options + prompt_cache_key
  const oaiCli = new LlmClient({
    provider: 'openai',
    protocol: 'openai',
    baseUrl: 'https://api.openai.com/v1',
    apiKey: 'mock-oai-key',
    model: 'o3-mini',
    stream: true,
  });
  assert.equal(oaiCli.buildOpenAIBody(sampleMsgs, sampleTools, oaiCli.resolveProfile({ reasoningEffort: 'off' })).reasoning_effort, undefined);
  assert.equal(oaiCli.buildOpenAIBody(sampleMsgs, sampleTools, oaiCli.resolveProfile({ reasoningEffort: 'low' })).reasoning_effort, 'low');
  assert.equal(oaiCli.buildOpenAIBody(sampleMsgs, sampleTools, oaiCli.resolveProfile({ reasoningEffort: 'medium' })).reasoning_effort, 'medium');
  assert.equal(oaiCli.buildOpenAIBody(sampleMsgs, sampleTools, oaiCli.resolveProfile({ reasoningEffort: 'high' })).reasoning_effort, 'high');
  assert.equal(oaiCli.buildOpenAIBody(sampleMsgs, sampleTools, oaiCli.resolveProfile({ reasoningEffort: 'max' })).reasoning_effort, 'high');
  const oaiWithKey = oaiCli.buildOpenAIBody(sampleMsgs, sampleTools, oaiCli.resolveProfile({ promptCacheKey: 'soul:sess-1' }));
  assert.deepEqual(oaiWithKey.stream_options, { include_usage: true });
  assert.equal(oaiWithKey.prompt_cache_key, 'soul:sess-1');

  // 2c. DeepSeek 5 档思考强度（thinking.type = enabled / disabled）
  const dsCli = new LlmClient({
    provider: 'deepseek-official',
    protocol: 'openai',
    apiKey: 'mock-ds-key',
    model: 'deepseek-chat',
    stream: true,
  });
  assert.deepEqual(dsCli.buildOpenAIBody(sampleMsgs, sampleTools, dsCli.resolveProfile({ reasoningEffort: 'off' })).thinking, { type: 'disabled' });
  for (const eff of ['low', 'medium', 'high', 'max']) {
    assert.deepEqual(dsCli.buildOpenAIBody(sampleMsgs, sampleTools, dsCli.resolveProfile({ reasoningEffort: eff })).thinking, { type: 'enabled' });
  }

  // 2d. Gemini 5 档思考强度（generationConfig.thinkingConfig.thinkingBudget）
  for (const [effort, expectedBudget] of Object.entries(GEMINI_THINKING_BUDGETS)) {
    const gReq = toGeminiRequest(sampleMsgs, sampleTools, { reasoningEffort: effort });
    assert.equal(gReq.generationConfig.thinkingConfig.thinkingBudget, expectedBudget, `Gemini ${effort} budget 错误`);
    if (effort !== 'off') assert.equal(gReq.generationConfig.thinkingConfig.includeThoughts, true);
  }

  // 2e. OpenAI/DeepSeek 中转站拒绝 stream_options + thinking 报 400 时自动优雅降级重试一次
  const seenBodies = [];
  const srv = await startMockHttp(async (req, res) => {
    let raw = '';
    for await (const ch of req) raw += ch;
    const body = JSON.parse(raw || '{}');
    seenBodies.push(body);
    if (body.stream_options || body.thinking) {
      res.writeHead(400, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'unknown parameter: stream_options and thinking are not supported' } }));
      return;
    }
    res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
    res.write('data: {"choices":[{"delta":{"content":"降级重试成功"}}]}\n\n');
    res.write('data: [DONE]\n\n');
    res.end();
  });
  try {
    const fallbackCli = new LlmClient({
      provider: 'deepseek-official',
      protocol: 'openai',
      baseUrl: srv.url,
      apiKey: 'mock-relay-key',
      model: 'deepseek-chat',
      stream: true,
    });
    const out = await fallbackCli.chat(sampleMsgs, sampleTools, null, { reasoningEffort: 'high' });
    assert.equal(out.text, '降级重试成功');
    assert.equal(seenBodies.length, 2, '首次带 stream_options+thinking 400 后应优雅重试一次');
    assert.ok(seenBodies[0].stream_options && seenBodies[0].thinking);
    assert.equal(seenBodies[1].stream_options, undefined);
    assert.equal(seenBodies[1].thinking, undefined);
  } finally {
    await srv.close();
  }
});

test('3. 精确 Usage 观测：cacheReadTokens / cacheWriteTokens / cacheMissTokens / cacheHitRatio 绝不混淆', async () => {
  // 3a. Anthropic 流式（message_start 带 cache_read + cache_creation，message_delta 带 output_tokens）
  const antSrv = await startMockHttp((req, res) => {
    req.resume();
    res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
    res.write('event: message_start\ndata: {"type":"message_start","message":{"usage":{"input_tokens":200,"cache_read_input_tokens":9000,"cache_creation_input_tokens":800}}}\n\n');
    res.write('event: content_block_delta\ndata: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"ok"}}\n\n');
    res.write('event: message_delta\ndata: {"type":"message_delta","usage":{"output_tokens":150}}\n\n');
    res.write('event: message_stop\ndata: {"type":"message_stop"}\n\n');
    res.end();
  });

  // 3b. DeepSeek / OpenAI 流式带 prompt_cache_hit_tokens & prompt_cache_miss_tokens
  const dsSrv = await startMockHttp((req, res) => {
    req.resume();
    res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
    res.write('data: {"choices":[{"delta":{"content":"ds-ok"}}]}\n\n');
    res.write('data: {"choices":[],"usage":{"prompt_tokens":10000,"completion_tokens":100,"total_tokens":10100,"prompt_cache_hit_tokens":9800,"prompt_cache_miss_tokens":200}}\n\n');
    res.write('data: [DONE]\n\n');
    res.end();
  });

  // 3c. Gemini 非流式 usageMetadata.cachedContentTokenCount
  const gemSrv = await startMockHttp((req, res) => {
    req.resume();
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({
      candidates: [{ content: { parts: [{ text: 'gem-ok' }] } }],
      usageMetadata: { promptTokenCount: 10000, cachedContentTokenCount: 9500, candidatesTokenCount: 80, totalTokenCount: 10080 },
    }));
  });

  try {
    const antCli = new LlmClient({ protocol: 'anthropic', baseUrl: antSrv.url, apiKey: 'mock-k', model: 'claude-sonnet-4-5', stream: true });
    const antRes = await antCli.chat([{ role: 'user', content: 'hi' }]);
    assert.equal(antRes.usage.cacheReadTokens, 9000, 'Anthropic cacheReadTokens 绝不能混入 cache_creation_input_tokens');
    assert.equal(antRes.usage.cacheWriteTokens, 800);
    assert.equal(antRes.usage.inputTokens, 10000);
    assert.equal(antRes.usage.cacheMissTokens, 1000);
    assert.equal(antRes.usage.outputTokens, 150);
    assert.equal(antRes.usage.cacheHitRatio, 0.9);
    assert.equal(antCli.stats().usage.cacheWriteTokens, 800);
    assert.equal(antCli.stats().usage.cacheHitRatio, 0.9);

    const dsCli = new LlmClient({ protocol: 'openai', provider: 'deepseek-official', baseUrl: dsSrv.url, apiKey: 'mock-k', model: 'deepseek-chat', stream: true });
    const dsRes = await dsCli.chat([{ role: 'user', content: 'hi' }]);
    assert.equal(dsRes.usage.cacheReadTokens, 9800);
    assert.equal(dsRes.usage.cacheWriteTokens, 0);
    assert.equal(dsRes.usage.cacheMissTokens, 200);
    assert.equal(dsRes.usage.cacheHitRatio, 0.98);

    const gemCli = new LlmClient({ protocol: 'gemini', baseUrl: gemSrv.url, apiKey: 'mock-k', model: 'gemini-2.5-flash', stream: false });
    const gemRes = await gemCli.chat([{ role: 'user', content: 'hi' }]);
    assert.equal(gemRes.usage.cacheReadTokens, 9500);
    assert.equal(gemRes.usage.cacheMissTokens, 500);
    assert.equal(gemRes.usage.cacheHitRatio, 0.95);
  } finally {
    await antSrv.close();
    await dsSrv.close();
    await gemSrv.close();
  }
});

test('4. 动态模型目录 (providers.mjs) + SessionRuntime 会话级模型/思考强度透传与 getSessionEngineSnapshot', async () => {
  // 4a. 校验所有预设模型均补齐 supportsReasoning / supportsCache / contextWindow，且不破坏 deepseek-chat.reasoning===null
  for (const preset of PROVIDER_PRESETS) {
    for (const m of preset.models) {
      assert.equal(typeof m.supportsReasoning, 'boolean', `${preset.id}/${m.id} 缺少 supportsReasoning`);
      assert.equal(typeof m.supportsCache, 'boolean', `${preset.id}/${m.id} 缺少 supportsCache`);
      assert.ok(Number.isFinite(m.contextWindow) && m.contextWindow > 0, `${preset.id}/${m.id} 缺少 contextWindow`);
    }
  }
  assert.equal(resolveStaticModelInfo('deepseek-official', 'deepseek-chat').reasoning, null);
  assert.equal(resolveStaticModelInfo('deepseek-official', 'deepseek-chat').supportsReasoning, true);

  const secretDemo = 'demo-non-leaked-credential-string';
  const selectable = listSelectableModels({
    llm: {
      provider: 'deepseek-official',
      protocol: 'openai',
      model: 'deepseek-chat',
      apiKey: secretDemo,
      providers: {
        anthropic: { protocol: 'anthropic', model: 'claude-sonnet-4-5', apiKey: secretDemo },
      },
    },
  });
  assert.ok(selectable.length >= 10);
  assert.equal(selectable[0].active, true);
  assert.equal(selectable[0].model, 'deepseek-chat');
  assert.equal(JSON.stringify(selectable).includes(secretDemo), false, 'listSelectableModels 绝不能回显 apiKey');
  assert.deepEqual(REASONING_EFFORT_LEVELS, ['off', 'low', 'medium', 'high', 'max']);

  // 4b. SessionRuntime 保存并透传 provider / model / reasoningEffort，并暴露 getSessionEngineSnapshot
  const dir = makeTmpDir('as-v20-runtime-snap-');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_v20_runtime' }).id;
    const tools = new ToolRegistry();
    const seenOpts = [];
    const mockLlm = {
      provider: 'deepseek-official',
      protocol: 'openai',
      model: 'deepseek-chat',
      resolveProfile(callOpts = {}) {
        return {
          id: callOpts.provider || 'deepseek-official',
          protocol: callOpts.provider === 'anthropic' ? 'anthropic' : 'openai',
          model: callOpts.model || 'deepseek-chat',
          reasoningEffort: callOpts.reasoningEffort || 'off',
        };
      },
      async chatRetry(_msgs, _specs, _onDelta, _tries, callOpts) {
        seenOpts.push(callOpts);
        return {
          text: '已按指定模型与思考强度完成',
          reasoning: '',
          toolCalls: [],
          usage: {
            protocol: 'anthropic',
            inputTokens: 5000,
            outputTokens: 120,
            cacheReadTokens: 4800,
            cacheWriteTokens: 0,
            cacheMissTokens: 200,
            cacheHitRatio: 0.96,
            totalTokens: 5120,
          },
        };
      },
    };
    const cfg = structuredClone(DEFAULTS);
    cfg.huanqi = { processGuard: false };
    const loop = new AgentLoop({ store, llm: mockLlm, tools, config: cfg });
    const runtime = createHarnessRuntime({ store, loop, tools });

    const setRes = runtime.setSessionModelConfig(sid, {
      provider: 'anthropic',
      model: 'claude-sonnet-4-5',
      reasoningEffort: 'high',
    });
    assert.equal(setRes.ok, true);
    assert.equal(runtime.getSessionModelConfig(sid).reasoningEffort, 'high');

    const turnRes = await runtime.runTurn(sid, '请用高强度思考模式回答');
    assert.equal(turnRes.ok, true);
    assert.equal(seenOpts[0].provider, 'anthropic');
    assert.equal(seenOpts[0].model, 'claude-sonnet-4-5');
    assert.equal(seenOpts[0].reasoningEffort, 'high');

    // 派生一个子任务并验证 getSessionEngineSnapshot 包含六槽位、缓存命中率、模型配置与子任务树
    await runtime.spawnSubtask({ parentSessionId: sid, task: '子调研任务' });
    const snap = runtime.getSessionEngineSnapshot(sid);
    assert.equal(snap.ok, true);
    assert.equal(snap.modelConfig.provider, 'anthropic');
    assert.equal(snap.modelConfig.model, 'claude-sonnet-4-5');
    assert.equal(snap.modelConfig.reasoningEffort, 'high');
    assert.equal(snap.cache.cacheHitRatio, 0.96);
    assert.equal(snap.cache.cacheReadTokens, 4800);
    assert.ok(snap.sixSlotBreakdown.persona >= 0 && snap.sixSlotBreakdown.manual > 0);
    assert.equal(snap.subtasks.length, 1);
    assert.equal(snap.subtaskCounts.done, 1);
  } finally {
    rmDir(dir);
  }
});

test('5. Stage 3：无打扰 MCP 回执 (_hmmChain 仅在 loaded/updated 附着、held 零字节) + 43 工具严格不变 + SnowLuma 增强探诊 + 反重力脉搏', async () => {
  // 5a. 45 个 MCP 工具严格锁定零无序增殖（原 43 + soul_echo_topic_card + soul_echo_pulse）
  assert.equal(MCP_TOOLS.length, 45, 'MCP_TOOLS 数量必须严格保持 45 个');
  for (const added of ['soul_echo_topic_card', 'soul_echo_pulse', 'soul_companion_bus']) {
    assert.ok(MCP_TOOLS.some((t) => t.name === added), `missing expected MCP tool: ${added}`);
  }

  // 5b. 无打扰 MCP _hmmChain 附着测试（loaded 附带 → held 0 字节 → updated 附带）
  let pendingDelta = {
    chainAction: 'loaded',
    chainId: 'chain-e1-w:42',
    stageVersion: 1,
    primaryPtr: 'log:sess-demo#seq=42',
    primaryNodeId: 'w:42',
    loadedWeight: 0.88,
    snippet: '关键历史结论摘要',
    reasoningTrace: [{ turn: 2, nodeId: 'w:42', viaEdge: 'adjacent', ptr: 'log:sess-demo#seq=42' }],
  };
  const fakeDispatcher = {
    consumePendingMcpDelta() {
      const d = pendingDelta;
      pendingDelta = { chainAction: 'held' };
      return d;
    },
  };

  try {
    setMcpToolDeps({ hmmDispatcher: fakeDispatcher });
    const rLoaded = JSON.parse(await callTool('soul_echo_pulse', { action: 'state', sessionId: 'sess-demo' }, { sessionId: 'sess-demo' }));
    assert.ok(rLoaded._hmmChain, 'loaded 状态应附着紧凑 _hmmChain');
    assert.equal(rLoaded._hmmChain.action, 'loaded');
    assert.equal(rLoaded._hmmChain.ptr, 'log:sess-demo#seq=42');
    assert.equal(rLoaded._hmmChain.stageVersion, 1);

    // 下一次进入 held：0 字节不附带 _hmmChain
    const rHeldRaw = await callTool('soul_echo_pulse', { action: 'state', sessionId: 'sess-demo' }, { sessionId: 'sess-demo' });
    const rHeld = JSON.parse(rHeldRaw);
    assert.equal(Object.prototype.hasOwnProperty.call(rHeld, '_hmmChain'), false, 'held 状态绝不得附带 _hmmChain');

    // 再次进入 updated：附着 v2
    pendingDelta = {
      chainAction: 'updated',
      chainId: 'chain-e1-w:42',
      stageVersion: 2,
      primaryPtr: 'log:sess-demo#seq=58',
      primaryNodeId: 'w:58',
      loadedWeight: 1.15,
      snippet: '阶段性升级证据',
      reasoningTrace: [],
    };
    const rUpdated = JSON.parse(await callTool('soul_echo_pulse', { action: 'state', sessionId: 'sess-demo' }, { sessionId: 'sess-demo' }));
    assert.equal(rUpdated._hmmChain.action, 'updated');
    assert.equal(rUpdated._hmmChain.stageVersion, 2);
    assert.equal(rUpdated._hmmChain.ptr, 'log:sess-demo#seq=58');
  } finally {
    setMcpToolDeps({});
  }

  // 5c. SnowLuma 增强探诊：OneBot 3002/3003 不通而 SnowLuma WebUI 在线 + 日志含 Hook 超时 → snowluma_hook_pending
  const logDir = makeTmpDir('as-v20-snowluma-logs-');
  const closedPort = await getClosedPort();
  const mockWebUi = await startMockHttp((_req, res) => {
    res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
    res.end('<html><title>SnowLuma WebUI</title></html>');
  });
  try {
    const secretTok = 'mock-secret-onebot-token-do-not-echo';
    fs.writeFileSync(
      path.join(logDir, 'snowluma-latest.log'),
      `[2026-12-03 10:00:01] INFO WebUI started on 5099\n[2026-12-03 10:00:15] WARN NTQQ hook inject timeout after 15000ms (Bearer ${secretTok})\n`,
      'utf8'
    );
    const probe = await probeQqGateway({
      httpUrl: `http://127.0.0.1:${closedPort}`,
      wsUrl: `ws://127.0.0.1:${closedPort}/`,
      token: secretTok,
      snowlumaWebUiUrl: mockWebUi.url,
      snowlumaLogDir: logDir,
      timeoutMs: 800,
    });
    assert.equal(probe.ok, false);
    assert.equal(probe.status, 'gateway_offline');
    assert.equal(probe.substatus, 'snowluma_hook_pending');
    assert.equal(probe.reason, 'snowluma_hook_pending');
    assert.equal(probe.snowluma.webUi.reachable, true);
    assert.equal(probe.snowluma.hookLog.checked, true);
    assert.equal(probe.snowluma.hookLog.recentHookTimeout, true);
    assert.equal(probe.snowluma.hookLog.hookTimeoutCount, 1);
    assert.equal(JSON.stringify(probe).includes(secretTok), false, 'SnowLuma 探诊绝不得回显明文 token');
  } finally {
    await mockWebUi.close();
    rmDir(logDir);
  }

  // 5d. 反重力 agy-stop-sync.mjs 低延迟 HMM 脉搏实测（验证 POST /api/echo/hmm/observe 携带 host=antigravity + X-Soul-Token）
  const agyScript = (() => {
    if (process.env.AGENT_SOUL_AGY_STOP_SCRIPT && fs.existsSync(process.env.AGENT_SOUL_AGY_STOP_SCRIPT)) {
      return process.env.AGENT_SOUL_AGY_STOP_SCRIPT;
    }
    const pluginsRoot = path.join(os.homedir(), '.gemini', 'config', 'plugins');
    if (fs.existsSync(pluginsRoot)) {
      for (const entry of fs.readdirSync(pluginsRoot, { withFileTypes: true })) {
        if (!entry.isDirectory()) continue;
        const cand = path.join(pluginsRoot, entry.name, 'scripts', 'agy-stop-sync.mjs');
        if (fs.existsSync(cand)) return cand;
      }
    }
    return '';
  })();
  if (agyScript && fs.existsSync(agyScript)) {
    const receivedPulses = [];
    const mockCore = await startMockHttp(async (req, res) => {
      let body = '';
      for await (const c of req) body += c;
      if (req.url === '/api/echo/hmm/observe') {
        receivedPulses.push({ headers: req.headers, body: JSON.parse(body || '{}') });
      }
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end('{"ok":true}');
    });
    const mockBridge = await startMockHttp((_req, res) => {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end('{"ok":true}');
    });
    const tmpData = makeTmpDir('as-v20-agy-pulse-');
    try {
      fs.writeFileSync(path.join(tmpData, 'token.txt'), 'test-local-soul-token-v20\n', 'utf8');
      const inputJson = JSON.stringify({
        hookEventName: 'Stop',
        conversationId: 'agy-conv-pulse-test-01',
        lastUserMessage: '请帮我核对 Prompt Prefix Cache 命中率与 Soul Ark 清单',
      });
      const child = execFileAsync(process.execPath, [agyScript], {
        env: {
          ...process.env,
          AGENT_SOUL_PORT: String(mockCore.port),
          AGENT_SOUL_DATA: tmpData,
          AGY_BRIDGE_PORT: String(mockBridge.port),
        },
        timeout: 6000,
      });
      child.child.stdin.write(inputJson);
      child.child.stdin.end();
      const { stdout } = await child;
      assert.equal(stdout.trim(), '{}');
      assert.equal(receivedPulses.length, 1, 'Stop 钩子应异步 POST 一次 /api/echo/hmm/observe');
      assert.equal(receivedPulses[0].headers['x-soul-token'], 'test-local-soul-token-v20');
      assert.equal(receivedPulses[0].body.host, 'antigravity');
      assert.equal(receivedPulses[0].body.sessionId, 'agy-conv-pulse-test-01');
      assert.match(receivedPulses[0].body.text, /Prompt Prefix Cache/);
    } finally {
      await mockCore.close();
      await mockBridge.close();
      rmDir(tmpData);
    }
  }
});

test('6. Soul Ark 灵魂方舟：导出 / 零凭据泄露强制拦截 / SHA-256 篡改检测 / 只读守卫 / 预演与还原全链路', async () => {
  const workDir = makeTmpDir('as-v20-soul-ark-');
  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  try {
    // 6a. 准备真实 SQLite meta.sqlite (mo_ledger) + echo-graph.db (gn/ge 跨平台桥边) + 模拟宪章文件
    const metaDbPath = path.join(workDir, 'meta.sqlite');
    const graphDbPath = path.join(workDir, 'echo-graph.db');
    const charterDir = path.join(workDir, 'soul', '10-宪章');
    fs.mkdirSync(charterDir, { recursive: true });
    fs.writeFileSync(path.join(charterDir, '01-我是谁.md'), '# 宪章\n保持真诚与透明。\n', 'utf8');

    const metaSt = openMetaStore({ path: metaDbPath, mode: 'readwrite', migrateOnOpen: true });
    metaSt.close();
    const ledgerSvc = createLedgerService({ dbPath: metaDbPath, readonly: false, defaultSessionId: SYSTEM_SEED_SESSION_ID });
    const w1 = await ledgerSvc.append({ type: 'fact', text: 'Soul Ark 导出测试事实 #1', ref: 'session:ark-test-01' });
    const w2 = await ledgerSvc.append({ type: 'gain', text: '99% 前缀缓存落地验证成功' });
    assert.equal(w1.ok, true);
    assert.equal(w2.ok, true);
    ledgerSvc.close();

    const graphSt = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
    ensureGraphSchema(graphSt.db);
    graphSt.db.prepare('INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,?)')
      .run('src-1', 'w:1', 'word', 'dsh-s1', 1, Date.now(), 2);
    graphSt.db.prepare('INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,?)')
      .run('src-1', 'w:2', 'word', 'agy-s1', 1, Date.now(), 1);
    graphSt.db.prepare('INSERT INTO ge (sid, src, dst, kind, weight) VALUES (?,?,?,?,?)')
      .run('src-1', 'w:1', 'w:2', 'cross_platform_bridge', 0.96);
    graphSt.close();

    // 构造含各类敏感字段的 config（动态拼接测试样式，避免触发源码静态扫描误报）
    const fakeKey = 'sk' + '-testark99887766554433221100';
    const fakeToken = 'mock-bearer-tok-9876543210';
    const fakeSecret = ['top', 'sec', 'val'].join('-');
    const fakeCookie = ['sid', 'abc123'].join('=');
    const fakePwd = ['demo', 'pass', '123'].join('-');
    const dirtyConfig = {
      host: '127.0.0.1',
      port: 7310,
      soul: { root: path.join(workDir, 'soul') },
      llm: {
        provider: 'deepseek-official',
        model: 'deepseek-chat',
        apiKey: fakeKey,
        providers: {
          openai: { protocol: 'openai', apiKey: fakeKey, secret: fakeSecret },
        },
      },
      auth: { token: fakeToken, cookie: fakeCookie, password: fakePwd },
      note: '普通备注说明',
    };

    // 验证 sanitizeConfigForArk 彻底移除所有敏感字段
    const cleanCfg = sanitizeConfigForArk(dirtyConfig);
    const cleanStr = JSON.stringify(cleanCfg);
    assert.equal(cleanStr.includes(fakeKey), false);
    assert.equal(cleanStr.includes(fakeToken), false);
    assert.equal(cleanStr.includes(fakeSecret), false);
    assert.equal(cleanStr.includes(fakeCookie), false);
    assert.equal(cleanStr.includes(fakePwd), false);
    assert.equal(cleanCfg.llm.apiKey, undefined);
    assert.equal(cleanCfg.auth.token, undefined);
    assert.equal(cleanCfg.auth.cookie, undefined);
    assert.equal(cleanCfg.auth.password, undefined);
    assert.equal(scanArkContentForCredentials(cleanStr).ok, true);

    const outDir = path.join(workDir, 'arks');

    // 6b. 只读模式（SOUL_READONLY）严格拦写，0 字节写盘
    process.env.AGENT_SOUL_READONLY = '1';
    const roExp = exportSoulArk({ config: dirtyConfig, metaDb: metaDbPath, graphDb: graphDbPath, outDir, label: 'ro-blocked' });
    assert.equal(roExp.ok, false);
    assert.equal(roExp.code, 'SOUL_READONLY');
    assert.equal(fs.existsSync(outDir), false, 'SOUL_READONLY 必须 0 字节写盘');
    delete process.env.AGENT_SOUL_READONLY;

    // 6c. 凭据自检强制拦截：若附加未脱敏载荷含凭据样式，必须阻断且 0 字节写盘
    const leakBlock = exportSoulArk({
      config: dirtyConfig,
      metaDb: metaDbPath,
      graphDb: graphDbPath,
      outDir,
      label: 'must-block',
      extraFiles: [{ path: 'bad-leak.json', content: `{"raw":"${fakeKey}"}` }],
    });
    assert.equal(leakBlock.ok, false);
    assert.equal(leakBlock.blocked, true);
    assert.equal(leakBlock.code, 'ARK_CREDENTIAL_LEAK_BLOCKED');
    assert.ok(leakBlock.findings.length >= 1);
    assert.equal(fs.existsSync(outDir), false, '凭据拦截触发后绝不能在磁盘残留任何文件');

    // 6d. 正常导出 Soul Ark
    const exp = exportSoulArk({
      config: dirtyConfig,
      metaDb: metaDbPath,
      graphDb: graphDbPath,
      outDir,
      label: 'v20-release',
    });
    assert.equal(exp.ok, true, exp.error);
    assert.equal(exp.exported, true);
    assert.ok(fs.existsSync(exp.arkPath));
    assert.ok(fs.existsSync(exp.manifestPath));
    assert.equal(exp.manifest.counts.ledgerRows, 2);
    assert.equal(exp.manifest.counts.charterFiles, 1);
    assert.equal(exp.manifest.counts.graphBridgeEdges, 1);
    assert.equal(exp.manifest.credentialScan.passed, true);
    assert.equal(exp.manifest.credentialScan.findings, 0);

    // 6e. verifySoulArk 全文件 SHA-256 校验通过
    const verOk = verifySoulArk(exp.arkPath);
    assert.equal(verOk.ok, true, verOk.errors.join('; '));
    assert.equal(verOk.valid, true);
    assert.equal(verOk.filesChecked, 4);
    assert.equal(verOk.credentialLeakCount, 0);

    // 6f. 只读模式下 dryRun=true 允许预演，dryRun=false 被 SOUL_READONLY 拦截
    const restoreDir = path.join(workDir, 'restored');
    process.env.AGENT_SOUL_READONLY = '1';
    const dryRes = importSoulArk({ arkPath: exp.arkPath, targetDir: restoreDir, dryRun: true });
    assert.equal(dryRes.ok, true);
    assert.equal(dryRes.dryRun, true);
    assert.equal(dryRes.imported, false);
    assert.equal(fs.existsSync(restoreDir), false);

    const roImp = importSoulArk({ arkPath: exp.arkPath, targetDir: restoreDir, dryRun: false });
    assert.equal(roImp.ok, false);
    assert.equal(roImp.code, 'SOUL_READONLY');
    assert.equal(fs.existsSync(restoreDir), false);
    delete process.env.AGENT_SOUL_READONLY;

    // 6g. 正常还原到目标目录
    const imp = importSoulArk({ arkPath: exp.arkPath, targetDir: restoreDir, dryRun: false });
    assert.equal(imp.ok, true, imp.error);
    assert.equal(imp.imported, true);
    assert.equal(imp.restoredFiles.length, 4);
    assert.ok(fs.existsSync(imp.receiptPath));
    const restoredLedgerLines = fs.readFileSync(path.join(restoreDir, 'mo-ledger.jsonl'), 'utf8').trim().split('\n');
    assert.equal(restoredLedgerLines.length, 2);
    const restoredBridges = fs.readFileSync(path.join(restoreDir, 'echo-graph-bridges.jsonl'), 'utf8').trim().split('\n');
    assert.equal(JSON.parse(restoredBridges[0]).kind, 'cross_platform_bridge');

    // 6h. 篡改任意载荷一字节后：verifySoulArk 与 importSoulArk 均必须立刻 fail-closed 拦截
    const ledgerArkFile = path.join(exp.arkPath, 'mo-ledger.jsonl');
    fs.appendFileSync(ledgerArkFile, '{"tampered":true}\n', 'utf8');
    const verBad = verifySoulArk(exp.arkPath);
    assert.equal(verBad.ok, false);
    assert.equal(verBad.code, 'ARK_CHECKSUM_MISMATCH');
    const impBad = importSoulArk({ arkPath: exp.arkPath, targetDir: path.join(workDir, 'restored-bad'), dryRun: false });
    assert.equal(impBad.ok, false);
    assert.equal(impBad.imported, false);
    assert.equal(fs.existsSync(path.join(workDir, 'restored-bad')), false);
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    rmDir(workDir);
  }
});
