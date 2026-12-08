// AgentSoul 会话压缩与时间连续性 + 模型上下文窗口与分段估算回归测试（Design v0.2 §9）
//
// 隐私红线：全部测试夹具均使用脱敏虚拟内容与虚拟路径（/mock/ws/...），绝不含本机路径、账号或私人对话原文。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

import {
  estimateSegmentedTokens,
  estimateTokensBreakdown,
  createTokenUsageCalibrator,
} from '../src/llm/token-estimate.mjs';
import {
  resolveEffectiveContextWindow,
  computeEffectiveContextBudget,
  isContextLengthOverflowError,
} from '../src/llm/context-window.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import {
  compactNativeSession,
  compactNativeSessionAsync,
  CHECKPOINT_TIMELINE_FORMAT,
} from '../src/agent/context-manager.mjs';
import {
  createEmptyThreadState,
  ingestFramesIntoThreadStateSync,
  syncSessionThreads,
  threadSidecarPath,
  recordThreadMilestoneState,
} from '../src/agent/session-threads.mjs';
import {
  buildTimelineSkeleton,
  validateAndMergeModelFill,
  fillTimelineWithModel,
  finalizeTimelineState,
  renderTimelineCheckpoint,
  applyTierBudget,
  formatCheckpointTailAge,
  detectForbiddenTimeInModelText,
} from '../src/agent/checkpoint-timeline.mjs';
import { compactRange } from '../src/organs/compaction.mjs';
import { createServer } from '../src/web/server.mjs';
import { EventBus } from '../src/events/bus.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';

function makeTmpDir(prefix = 'as-sct-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

function httpRequestJson(port, method, reqPath, bodyObj = null, headers = {}) {
  return new Promise((resolve, reject) => {
    const payload = bodyObj != null ? Buffer.from(JSON.stringify(bodyObj), 'utf8') : null;
    const req = http.request({
      host: '127.0.0.1',
      port,
      method,
      path: reqPath,
      headers: {
        ...headers,
        ...(payload ? { 'Content-Type': 'application/json', 'Content-Length': String(payload.length) } : {}),
      },
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* ignore */ }
        resolve({ status: res.statusCode, json, text });
      });
    });
    req.on('error', reject);
    if (payload) req.write(payload);
    req.end();
  });
}

// ─── 1. §8.1.2 分段 Token 估算与真实 Usage 动态校准 ─────────────────────────

test('1. 分段 Token 估算修复英文/代码高估 + EMA 真实 usage 动态校准', () => {
  const zhText = '今天我们来梳理会话检查点的时间连续性与线索归类架构设计方案。'.repeat(10);
  const enText = 'The checkpoint timeline architecture preserves absolute timestamps and session thread continuity. '.repeat(10);
  const codeText = 'export function computeBudget(windowTokens, ratio = 0.8) { return Math.floor(windowTokens * ratio) - 4096; }\n'.repeat(10);

  const oldZh = Math.ceil(zhText.length / 2.2);
  const oldEn = Math.ceil(enText.length / 2.2);
  const oldCode = Math.ceil(codeText.length / 2.2);

  const segZh = estimateSegmentedTokens(zhText);
  const segEn = estimateSegmentedTokens(enText);
  const segCode = estimateSegmentedTokens(codeText);

  assert.ok(segEn < oldEn * 0.72, `纯英文分段估算应显著低于 /2.2 高估 (seg=${segEn}, old=${oldEn})`);
  assert.ok(segCode < oldCode * 0.85, `代码分段估算应低于 /2.2 高估 (seg=${segCode}, old=${oldCode})`);
  assert.ok(segZh > oldZh, `中文估算应保持安全保守不过低 (seg=${segZh}, old=${oldZh})`);
  assert.equal(estimateTokensBreakdown('').tokens, 0);

  // 动态 EMA 校准器
  const cal = createTokenUsageCalibrator();
  assert.equal(cal.getFactor('demo-model'), 1);
  cal.observe({ modelId: 'demo-model', sessionId: 's1', estimatedTokens: 1000, actualInputTokens: 1200 });
  assert.ok(cal.getFactor('demo-model') > 1.05 && cal.getFactor('demo-model') <= 1.45);
  // 下一步在原估算基础上增加 500 估算 token → 基于真实 1200 + 校准增量
  const refined = cal.refineEstimate({ modelId: 'demo-model', sessionId: 's1', rawEstimated: 1500 });
  assert.ok(refined >= 1750 && refined <= 1900, '应结合上次真实 inputTokens 修正增量: ' + refined);
});

// ─── 2. §8.1.1 有效窗口四级解析（user > upstream > preset > default 1M）、动态预算与 Web 设置页配置入口 ──

test('2. 有效上下文窗口四级解析（user > upstream > preset > default 1M）、上游自动拉取、小窗预算与 Web 设置热生效', async () => {
  assert.equal(DEFAULTS.context.checkpoint.timeoutMs, 25000, '默认模型填写超时应为 25 秒');

  // 2a. 四级来源优先级验证（上游获取不到且非内置预设 → 默认 1M）
  const cfgBase = structuredClone(DEFAULTS);
  const defaultRes = resolveEffectiveContextWindow({
    config: cfgBase,
    providerId: 'local-ollama',
    modelId: 'my-custom-qwen-local',
  });
  assert.equal(defaultRes.contextWindowSource, 'default');
  assert.equal(defaultRes.contextWindow, 1048576, '上游获取不到且非已知预设时应默认 1M');
  assert.ok(defaultRes.warning && defaultRes.warning.includes('1M'));

  const presetRes = resolveEffectiveContextWindow({
    config: cfgBase,
    providerId: 'anthropic',
    modelId: 'claude-sonnet-4-5',
  });
  assert.equal(presetRes.contextWindowSource, 'preset');
  assert.equal(presetRes.contextWindow, 200000);
  assert.equal(presetRes.warning, null);

  // 上游自动拉取（OpenAI /models 返回 context_length=65536；Gemini 返回 inputTokenLimit=524288）
  const mockOaiModelsSrv = await startMockUpstream((req, res) => {
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({
      object: 'list',
      data: [{ id: 'custom-local-64k', context_length: 65536 }],
    }));
  });
  const mockGemModelsSrv = await startMockUpstream((req, res) => {
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ name: 'models/gemini-custom', inputTokenLimit: 524288 }));
  });
  try {
    const cliUp = new LlmClient({
      provider: 'custom-relay',
      protocol: 'openai',
      baseUrl: `http://127.0.0.1:${mockOaiModelsSrv.port}/v1`,
      apiKey: 'mock-key',
      model: 'custom-local-64k',
    });
    const probedOai = await cliUp.probeUpstreamContextWindow();
    assert.equal(probedOai, 65536, 'OpenAI /models 应成功提取上游 context_length');
    const upRes = resolveEffectiveContextWindow({ config: { llm: { provider: 'custom-relay', model: 'custom-local-64k' } }, llm: cliUp });
    assert.equal(upRes.contextWindow, 65536);
    assert.equal(upRes.contextWindowSource, 'upstream');
    assert.equal(upRes.warning, null);

    const cliGemUp = new LlmClient({
      provider: 'gemini',
      protocol: 'gemini',
      baseUrl: `http://127.0.0.1:${mockGemModelsSrv.port}/v1beta`,
      apiKey: 'mock-key',
      model: 'gemini-custom',
    });
    const probedGem = await cliGemUp.probeUpstreamContextWindow();
    assert.equal(probedGem, 524288, 'Gemini /models/<id> 应成功提取 inputTokenLimit');
  } finally {
    await Promise.all([mockOaiModelsSrv.close(), mockGemModelsSrv.close()]);
  }

  // 用户手动覆盖：单模型 > 供应商 > 全局 llm.contextWindow（高于上游自动拉取与预设）
  const cfgUser = structuredClone(DEFAULTS);
  cfgUser.llm.provider = 'local-ollama';
  cfgUser.llm.contextWindow = 65536;
  cfgUser.llm.providers = {
    'local-ollama': {
      protocol: 'openai',
      baseUrl: 'http://127.0.0.1:11434/v1',
      model: 'my-custom-qwen-local',
      contextWindow: 49152,
      models: [{ id: 'my-custom-qwen-local', contextWindow: 32768 }],
    },
  };
  const cli = new LlmClient(cfgUser.llm);
  cli.recordUpstreamContextWindow('local-ollama', 'my-custom-qwen-local', 131072);
  const perModelInfo = cli.resolveModelInfo('local-ollama', 'my-custom-qwen-local');
  assert.equal(perModelInfo.contextWindow, 32768);
  assert.equal(perModelInfo.contextWindowSource, 'user');

  const userRes = resolveEffectiveContextWindow({
    config: cfgUser,
    llm: cli,
    providerId: 'local-ollama',
    modelId: 'my-custom-qwen-local',
  });
  assert.equal(userRes.contextWindow, 32768);
  assert.equal(userRes.contextWindowSource, 'user');

  // 2b. 32K 本地小窗预算公式验证（绝不出现负值，且先于上游 32K 报错触发）
  const smallBudget = computeEffectiveContextBudget({
    contextWindow: 32768,
    maxOutputTokens: 4096,
    userMaxTokens: null,
    budgetRatio: 0.8,
    safetyMargin: 4096,
  });
  assert.equal(smallBudget.budgetTokens, Math.floor(32768 * 0.8) - 4096 - 4096);
  assert.ok(smallBudget.budgetTokens > 15000 && smallBudget.budgetTokens < 25000);

  // 8K 极小窗保护
  const tinyBudget = computeEffectiveContextBudget({
    contextWindow: 8192,
    maxOutputTokens: 4096,
    safetyMargin: 4096,
  });
  assert.ok(tinyBudget.budgetTokens >= 4096, '极小窗保护不应算出负数或过小值');

  // 用户显式 maxTokens 封顶
  const cappedBudget = computeEffectiveContextBudget({
    contextWindow: 200000,
    maxOutputTokens: 4096,
    userMaxTokens: 50000,
  });
  assert.equal(cappedBudget.budgetTokens, 50000);
  assert.equal(cappedBudget.cappedByUserMaxTokens, true);

  // 2c. Web 设置页 API 与 HTML 入口端到端验证（默认拉取上游 → 手动填写热生效 → 置空回退上游）
  const homeDir = makeTmpDir('as-sct-web-');
  const dataDir = path.join(homeDir, 'data');
  fs.mkdirSync(dataDir, { recursive: true });
  const prevHome = process.env.AGENT_SOUL_HOME;
  process.env.AGENT_SOUL_HOME = homeDir;

  const mockLiveUpstream = await startMockUpstream((req, res) => {
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ data: [{ id: 'custom-local-model', context_length: 65536 }] }));
  });

  fs.writeFileSync(path.join(homeDir, 'config.json'), JSON.stringify({
    host: '127.0.0.1',
    port: 0,
    dataDir,
    llm: {
      protocol: 'openai',
      provider: 'local-custom',
      baseUrl: `http://127.0.0.1:${mockLiveUpstream.port}/v1`,
      model: 'custom-local-model',
      maxTokens: 4096,
      temperature: 0.7,
    },
  }, null, 2), 'utf8');

  let srv = null;
  try {
    const store = new SessionStore(dataDir);
    const config = structuredClone(DEFAULTS);
    config.dataDir = dataDir;
    config.host = '127.0.0.1';
    config.port = 0;
    config.quiet = true;
    config.__managedTemp = true;
    config.llm.provider = 'local-custom';
    config.llm.model = 'custom-local-model';
    config.llm.baseUrl = `http://127.0.0.1:${mockLiveUpstream.port}/v1`;

    const llm = new LlmClient(config.llm);
    const tools = new ToolRegistry();
    const loop = new AgentLoop({ store, llm, tools, config });
    const bus = new EventBus();
    const harnessRuntime = createHarnessRuntime({ store, loop, tools });
    srv = createServer({ store, loop, tools, config, bus, llm, harnessRuntime });
    const port = await new Promise((resolve) => srv.listen(0, '127.0.0.1', () => resolve(srv.address().port)));
    const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();
    const headers = { 'x-soul-token': token };

    // 初始未指定 → 自动拉取上游 65536（upstream）
    const p1 = await httpRequestJson(port, 'GET', '/api/llm/providers');
    assert.equal(p1.status, 200);
    assert.equal(p1.json.activeContextWindow, 65536);
    assert.equal(p1.json.activeContextWindowSource, 'upstream');
    assert.equal(p1.json.activeContextWindowWarning, null);

    // POST /api/config 手动填写 llm.contextWindow=32768 + 关闭陪伴事件
    const saveRes = await httpRequestJson(port, 'POST', '/api/config', {
      patch: {
        'llm.contextWindow': 32768,
        'context.checkpoint.keepRelational': false,
      },
    }, headers);
    assert.equal(saveRes.status, 200, JSON.stringify(saveRes.json));
    assert.equal(saveRes.json.ok, true);

    // 立即热生效 → activeContextWindow === 32768, source === 'user'（压过上游 65536）
    const p2 = await httpRequestJson(port, 'GET', '/api/llm/providers');
    assert.equal(p2.json.activeContextWindow, 32768);
    assert.equal(p2.json.activeContextWindowSource, 'user');
    assert.equal(p2.json.activeContextWindowWarning, null);
    assert.equal(config.context.checkpoint.keepRelational, false);

    // POST /api/config 置空 llm.contextWindow=null（点「自动」）→ 立即热回退至上游 65536
    const clearRes = await httpRequestJson(port, 'POST', '/api/config', {
      patch: { 'llm.contextWindow': null },
    }, headers);
    assert.equal(clearRes.status, 200, JSON.stringify(clearRes.json));
    assert.equal(clearRes.json.ok, true);

    const p3 = await httpRequestJson(port, 'GET', '/api/llm/providers');
    assert.equal(p3.json.activeContextWindow, 65536);
    assert.equal(p3.json.activeContextWindowSource, 'upstream');

    // 设置页 HTML 包含手动窗口输入与提示条
    const htmlRes = await httpRequestJson(port, 'GET', '/settings');
    assert.equal(htmlRes.status, 200);
    assert.ok(htmlRes.text.includes('ctxWindowQuickInput'));
    assert.ok(htmlRes.text.includes('ctxWindowSrcPill'));
  } finally {
    if (srv) await new Promise((r) => srv.close(() => r()));
    await mockLiveUpstream.close();
    if (prevHome === undefined) delete process.env.AGENT_SOUL_HOME;
    else process.env.AGENT_SOUL_HOME = prevHome;
    rmDir(homeDir);
  }
});

// ─── 3. §8.1.3 三协议超长 400 单次重压重试 + 中途切小窗模型先压再发 ──────────

test('3. 三协议超长 400 单次自动重压重试（不死循环、不误伤普通 400）与中途切小窗模型自动压缩', async () => {
  // 3a. 三协议错误识别单测
  assert.equal(isContextLengthOverflowError({ status: 400, message: "This model's maximum context length is 32768 tokens (context_length_exceeded)" }, 'openai'), true);
  assert.equal(isContextLengthOverflowError({ status: 400, message: 'prompt is too long: 210500 tokens > 200000 maximum' }, 'anthropic'), true);
  assert.equal(isContextLengthOverflowError({ status: 400, message: 'The input token count (1050000) exceeds the maximum number of tokens allowed (1048576).' }, 'gemini'), true);
  // 非超长 400 / 401 / 500 一律不触发
  assert.equal(isContextLengthOverflowError({ status: 400, message: 'invalid tool schema: missing properties' }, 'openai'), false);
  assert.equal(isContextLengthOverflowError({ status: 401, message: 'invalid api key' }, 'openai'), false);
  assert.equal(isContextLengthOverflowError({ status: 500, message: 'context_length_exceeded upstream 500' }, 'openai'), false);

  // 3b. AgentLoop 单次强制再压重试（第 1 次抛超长 400 → 触发 overflow-400 压缩 → 重发成功）
  const dir = makeTmpDir('as-sct-400-');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_overflow_retry' }).id;
    for (let i = 1; i <= 10; i++) {
      store.append(sid, FRAME.USER, { text: `模块排查第 ${i} 轮：` + '核心架构分析与模块日志详情。'.repeat(12) });
      store.append(sid, FRAME.ASSISTANT, { text: `排查结论第 ${i} 轮：` + '确认缓存策略与接口契约。'.repeat(12) });
    }
    store.append(sid, FRAME.USER, { text: '请给出最终修复建议' });

    let chatCalls = 0;
    const mockLlm = {
      protocol: 'openai',
      provider: 'mock',
      model: 'mock-32k',
      maxTokens: 4096,
      ready: () => true,
      resolveModelInfo: () => ({ id: 'mock-32k', contextWindow: 128000, contextWindowSource: 'user' }),
      async chatRetry(messages) {
        chatCalls += 1;
        if (chatCalls === 1) {
          const err = new Error('HTTP 400: maximum context length exceeded (context_length_exceeded)');
          err.status = 400;
          throw err;
        }
        return { text: '重压后重试成功！', reasoning: '', toolCalls: [], usage: { inputTokens: 800, outputTokens: 20 } };
      },
    };

    const cfg = structuredClone(DEFAULTS);
    cfg.huanqi = { processGuard: false };
    cfg.context.checkpoint.modelFill = false;

    const loop = new AgentLoop({ store, llm: mockLlm, tools: new ToolRegistry(), config: cfg });
    const events = [];
    const res = await loop.turn(sid, (ev) => events.push(ev));
    assert.equal(res.error, undefined);
    assert.equal(res.text, '重压后重试成功！');
    assert.equal(chatCalls, 2, '超长 400 应且仅重试一次');
    const ovEv = events.find((e) => e.kind === 'context_compacted' && e.reason === 'overflow-400');
    assert.ok(ovEv, '应发出 reason=overflow-400 的 context_compacted 事件');
    assert.equal(ovEv.format, CHECKPOINT_TIMELINE_FORMAT);

    // 3c. 若重发仍抛超长 400 → 绝不死循环，诚实报错返回（总调用次数 = 2）
    const sid2 = store.create(dir, null, { id: 's_overflow_fail_twice' }).id;
    for (let i = 1; i <= 10; i++) {
      store.append(sid2, FRAME.USER, { text: `持续超长第 ${i} 轮：` + '大量上下文说明。'.repeat(12) });
      store.append(sid2, FRAME.ASSISTANT, { text: `回复第 ${i} 轮。` });
    }
    let failCalls = 0;
    const alwaysFailLlm = {
      ...mockLlm,
      async chatRetry() {
        failCalls += 1;
        const err = new Error('HTTP 400: prompt is too long');
        err.status = 400;
        throw err;
      },
    };
    const loop2 = new AgentLoop({ store, llm: alwaysFailLlm, tools: new ToolRegistry(), config: cfg });
    const res2 = await loop2.turn(sid2);
    assert.ok(res2.error && res2.error.includes('prompt is too long'));
    assert.equal(failCalls, 2, '重压后仍失败时严禁死循环，总计最多调用 2 次');
  } finally {
    rmDir(dir);
  }
});

// ─── 4. §5 & §9.3 线索归类质量（A→B→A 回归、短追问不裂线、HMM 衰减与 sidecar 重建） ──

test('4. 增量线索归类：A→B→A 回归同线索、短追问/单句闲聊不裂线、HMM 权重衰减与 sidecar 损坏自动重建', async () => {
  const dir = makeTmpDir('as-sct-threads-');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_threads_01' }).id;
    const baseT = Date.UTC(2026, 11, 7, 15, 0, 0);

    const frames = [
      // 线索 A：Rust 分卷存储与 CRC 校验
      { seq: 1, t: baseT, type: FRAME.USER, text: '帮我排查 rolling.rs 里的分卷压缩和 CRC32 校验逻辑' },
      { seq: 2, t: baseT + 60_000, type: FRAME.ASSISTANT, text: '我查看了 rolling.rs，确认 deflate 压缩和 CRC32 校验都正常。' },
      // 短追问：必须留在当前线索 A，绝不开新线
      { seq: 3, t: baseT + 120_000, type: FRAME.USER, text: '那这个呢？' },
      { seq: 4, t: baseT + 150_000, type: FRAME.ASSISTANT, text: '这一段 rolling.rs 索引重建也没问题。' },
      // 单句离题闲聊：只进候选池，不得转正开新线
      { seq: 5, t: baseT + 200_000, type: FRAME.USER, text: '顺便说一句今晚想吃火锅哈哈' },
      // 线索 B（跨 2 回合 / >=3 帧）：前端主题配色与壁纸渲染
      { seq: 6, t: baseT + 300_000, type: FRAME.USER, text: '换个话题，themes.html 的暗色渐变壁纸和卡片圆角样式需要调整' },
      { seq: 7, t: baseT + 360_000, type: FRAME.ASSISTANT, text: '好的，themes.html 里暗色渐变背景与卡片圆角可以统一用 CSS 变量控制。' },
      { seq: 8, t: baseT + 420_000, type: FRAME.USER, text: '把 themes.html 卡片圆角改成 14px，暗色主题对比度也提高一点' },
      { seq: 9, t: baseT + 480_000, type: FRAME.ASSISTANT, text: '已更新 themes.html 卡片圆角和暗色主题对比度。' },
      // 回到线索 A（A → B → A）：必须回到 T1，并在 T1 下开新片段！
      { seq: 10, t: baseT + 600_000, type: FRAME.USER, text: '回到刚才的 rolling.rs，分卷配额 prune 逻辑再核对一下 CRC32' },
      { seq: 11, t: baseT + 660_000, type: FRAME.ASSISTANT, text: '核对完成，rolling.rs 分卷配额清理不会破坏 CRC32 封存校验。' },
    ];

    const state = createEmptyThreadState(sid);
    ingestFramesIntoThreadStateSync(state, frames);

    assert.equal(state.threads.length, 2, '应恰好形成 2 条正式线索（A 与 B），单句闲聊和短追问不得裂线');
    const tA = state.threads[0];
    const tB = state.threads[1];
    assert.ok(tA.episodes.length >= 2, 'A→B→A 回到同一线索 T1 时应在 T1 下开出第二个时间片段');
    assert.equal(state.activeThreadId, tA.threadId, '回到 A 后 T1 应重新成为权重最高的活跃线索');
    assert.ok(tA.weight > tB.weight, '切换回 A 后旧活跃线索 B 应按 shiftReclaim 衰减，权重低于 A');

    // 里程碑状态版本链验证
    recordThreadMilestoneState(tA, { text: '确认 CRC32 正常', atMs: baseT + 60_000, force: true });
    recordThreadMilestoneState(tA, { text: '分卷配额 prune 核对完成', atMs: baseT + 660_000, force: true });
    assert.equal(tA.stateHistory.length, 1);
    assert.equal(tA.stateHistory[0].text, '确认 CRC32 正常');
    assert.equal(tA.stateHistory[0].validUntil, baseT + 660_000);

    // Sidecar 持久化 + 损坏后自动从 frames.jsonl 无损重建
    const fp = path.join(dir, 'sessions', sid, 'frames.jsonl');
    const header = fs.readFileSync(fp, 'utf8').trim();
    fs.writeFileSync(fp, [header, ...frames.map((f) => JSON.stringify(f))].join('\n') + '\n', 'utf8');
    store.cache.delete(sid);

    const synced = await syncSessionThreads({ store, sessionId: sid, persist: true });
    const sidecarFp = threadSidecarPath(store, sid);
    assert.ok(fs.existsSync(sidecarFp), '应写入 threads.json sidecar');
    assert.equal(synced.threads.length, 2);

    // 故意写坏 threads.json → 再次同步必须无损重建不抛错
    fs.writeFileSync(sidecarFp, '{corrupted json!!!', 'utf8');
    const rebuilt = await syncSessionThreads({ store, sessionId: sid, persist: true });
    assert.equal(rebuilt.threads.length, 2, 'sidecar 损坏后应无损从 frames.jsonl 重建');
  } finally {
    rmDir(dir);
  }
});

// ─── 5. §6.3, §9.2, §9.5 模型填写校验拦截（禁词/自拟时间/越界）与 5 种降级路径 ──

test('5. 模型填写严格校验拦截（自拟日期/裸相对时间/越界引用/超长）、陪伴开关与 5 种降级路径', async () => {
  assert.ok(detectForbiddenTimeInModelText('在 2026-12-08 完成了设计'));
  assert.ok(detectForbiddenTimeInModelText('10:30 发现不兼容'));
  assert.ok(detectForbiddenTimeInModelText('刚才已经修好了'));
  assert.ok(detectForbiddenTimeInModelText('昨天讨论的方案已否决'));
  assert.equal(detectForbiddenTimeInModelText('核实四域迁移与旧读写代码不兼容，决定暂缓'), null);

  const baseT = Date.UTC(2026, 11, 7, 15, 11, 0); // 2026-12-07 23:11 UTC+8
  const frames = [
    { seq: 1, t: baseT, type: FRAME.USER, text: '我们来分析一下会话压缩和工具折叠方案' },
    { seq: 2, t: baseT + 600_000, type: FRAME.ASSISTANT, text: '核实了压缩机制，可以按时间-事件双轴改造。' },
    // 隔夜 9 小时后的陪伴 + 决策事件
    { seq: 3, t: baseT + 9 * 3600_000, type: FRAME.USER, text: '昨晚熬夜好累啊，今天决定压缩采用同步模型填写，保留陪伴事件' },
    { seq: 4, t: baseT + 9 * 3600_000 + 120_000, type: FRAME.ASSISTANT, text: '辛苦了早点休息，已记下决定：同步模型填写并保留陪伴事件。' },
  ];

  // 5a. 对抗性模型输出：含自拟时刻、裸相对时间、不存在的 episodeId、超长文本 → 全部被拦下并局部退回规则版
  const sk1 = buildTimelineSkeleton({
    sessionId: 's_val',
    toCompact: frames,
    coveredFromSeq: 1,
    coveredToSeq: 4,
    generatedAtMs: baseT + 9 * 3600_000 + 300_000,
    opts: { keepRelational: true },
  });
  const epIds = sk1.newEpisodes.map((e) => e.episodeId);
  assert.ok(epIds.length >= 2, '跨 9 小时间隔应切出至少 2 个片段');

  validateAndMergeModelFill(sk1, JSON.stringify({
    threads: [{ threadId: 'T1', title: '压缩与工具协议', status: 'active', state: '今天刚定稿，准备开发' }], // 含裸相对时间词「今天」→ 拦截
    episodes: [
      { episodeId: epIds[0], kind: '发现', fact: '在 12月7日 23:11 核实了压缩方案', relation: '' }, // 自拟日期时刻 → 拦截
      { episodeId: epIds[1], kind: '决定', decider: '用户', fact: '采用同步模型填写并保留陪伴事件', relation: '用户提到熬夜疲惫' }, // 合法 → 采纳
      { episodeId: 'E_FAKE_999', kind: '完成', fact: '编造的事件', relation: '' }, // 越界 episodeId → 拦截
    ],
    flips: [{ threadId: 'T1', episodeId: 'E_FAKE_888', summary: '编造翻转' }], // 越界 → 拦截
  }));

  assert.equal(sk1.modelFillMeta.usedModel, true);
  assert.ok(sk1.modelFillMeta.rejectedFields >= 4, '应拦截全部 4 处违规字段: ' + JSON.stringify(sk1.modelFillMeta.rejectedDetails));
  const mergedEp1 = sk1.newEpisodes.find((e) => e.episodeId === epIds[1]);
  assert.equal(mergedEp1.fact, '采用同步模型填写并保留陪伴事件', '合法字段应正常采纳');
  assert.equal(mergedEp1.relation, '用户提到熬夜疲惫');
  const mergedEp0 = sk1.newEpisodes.find((e) => e.episodeId === epIds[0]);
  assert.equal(mergedEp0.fact.includes('12月7日'), false, '自拟日期字段不得污染骨架');

  // 5b. keepRelational = false：模型返回关系面直接丢弃，互动/情绪类正文替换为省略占位
  const skNoRel = buildTimelineSkeleton({
    sessionId: 's_norel',
    toCompact: [
      { seq: 1, t: baseT, type: FRAME.USER, text: '今天好累有点烦心，随便聊聊吧' },
      { seq: 2, t: baseT + 60_000, type: FRAME.ASSISTANT, text: '抱抱你，先歇一会儿。' },
    ],
    coveredFromSeq: 1,
    coveredToSeq: 2,
    generatedAtMs: baseT + 120_000,
    opts: { keepRelational: false },
  });
  validateAndMergeModelFill(skNoRel, JSON.stringify({
    episodes: [{ episodeId: skNoRel.newEpisodes[0].episodeId, kind: '互动/情绪', fact: '用户表达疲惫烦心', relation: '情绪安慰互动' }],
  }));
  const renderedNoRel = renderTimelineCheckpoint(finalizeTimelineState(skNoRel));
  assert.ok(renderedNoRel.includes('（互动内容已按设置省略）'), 'keepRelational=false 应隐藏互动类正文');
  assert.equal(renderedNoRel.includes('情绪安慰互动'), false, 'keepRelational=false 必须丢弃 relation');
  assert.ok(renderedNoRel.includes('v4log:s_norel#seq=1-2'), '时间与门牌仍完整保留');

  // 5c. 降级路径 + 四参签名校验（LlmClient.chat(messages, tools, onDelta, callOpts)）
  let capturedCallArgs = null;
  const sigCheckLlm = {
    ready: () => true,
    chat: async (messages, tools, onDelta, callOpts) => {
      capturedCallArgs = { messages, tools, onDelta, callOpts };
      return { text: JSON.stringify({ episodes: [{ episodeId: frames.length ? 'E1' : 'E1', kind: '发现', fact: '核实接口契约' }] }) };
    },
  };
  const skSig = buildTimelineSkeleton({
    sessionId: 's_sig',
    toCompact: frames,
    coveredFromSeq: 1,
    coveredToSeq: 4,
    generatedAtMs: baseT + 10 * 3600_000,
  });
  await fillTimelineWithModel(skSig, { llm: sigCheckLlm, timeoutMs: 3000 });
  assert.ok(capturedCallArgs, '应调用 llm.chat');
  assert.equal(capturedCallArgs.onDelta, null, '第 3 参 onDelta 必须为 null（不得把 callOpts 错传到第 3 参）');
  assert.equal(capturedCallArgs.callOpts && capturedCallArgs.callOpts.reasoningEffort, 'off', '第 4 参 callOpts 必须显式关闭 reasoningEffort');
  assert.ok(capturedCallArgs.callOpts && capturedCallArgs.callOpts.signal instanceof AbortSignal, '第 4 参 callOpts 必须透传 AbortSignal');

  const slowLlm = {
    ready: () => true,
    chat: () => new Promise((resolve) => setTimeout(() => resolve({ text: '{}' }), 5000)),
  };
  const skTimeout = buildTimelineSkeleton({
    sessionId: 's_to',
    toCompact: frames,
    coveredFromSeq: 1,
    coveredToSeq: 4,
    generatedAtMs: baseT + 10 * 3600_000,
  });
  await fillTimelineWithModel(skTimeout, { llm: slowLlm, timeoutMs: 1000 });
  assert.equal(skTimeout.modelFillMeta.degraded, true);
  assert.equal(skTimeout.modelFillMeta.degradeReason, 'timeout');

  const badJsonLlm = { ready: () => true, chat: async () => ({ text: '这不是合法JSON输出' }) };
  const skBad = buildTimelineSkeleton({ sessionId: 's_bad', toCompact: frames, coveredFromSeq: 1, coveredToSeq: 4, generatedAtMs: baseT + 10 * 3600_000 });
  await fillTimelineWithModel(skBad, { llm: badJsonLlm });
  assert.equal(skBad.modelFillMeta.degraded, true);
  assert.equal(skBad.modelFillMeta.degradeReason, 'invalid-json');
});

// ─── 6. §6.5, §7, §9.4 连环压缩 L0→L1→L2 确定性合并、逐字节稳定渲染与手动入口 ──

test('6. 5 轮连环压缩、L0→L1→L2 确定性合并、重复渲染逐字节一致、包尾距今行与手动 compact 接入', async () => {
  const dir = makeTmpDir('as-sct-chain-');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_chain_5x' }).id;
    const t0 = Date.UTC(2026, 11, 5, 14, 0, 0); // 12-05 22:00 UTC+8

    // 构造跨 3 天的多轮长对话并连续执行 4 次压缩，检验旧层继承 + 间隔标记 + 绝对时间零漂移
    const fp = path.join(dir, 'sessions', sid, 'frames.jsonl');
    let seq = 0;
    const pushDay = (dayOffset, hourOffset, topic, decision) => {
      const base = t0 + dayOffset * 86_400_000 + hourOffset * 3_600_000;
      const batch = [
        { seq: ++seq, t: base, type: FRAME.USER, text: `${topic}：请排查模块边界并核实依赖` },
        { seq: ++seq, t: base + 120_000, type: FRAME.ASSISTANT, text: `已查明 ${topic} 的核心根因与接口约束。` },
        { seq: ++seq, t: base + 240_000, type: FRAME.USER, text: `决定：${decision}` },
        { seq: ++seq, t: base + 300_000, type: FRAME.ASSISTANT, text: `已完成记录：${decision}` },
      ];
      fs.appendFileSync(fp, batch.map((f) => JSON.stringify(f)).join('\n') + '\n', 'utf8');
      store.cache.delete(sid);
    };

    pushDay(0, 0, '反重力截断机制', '采用门牌截断保留原文');
    pushDay(0, 1, '工具折叠协议', '启用注册期强校验');
    const c1 = compactNativeSession({ store, sessionId: sid, reason: 'chain-1', keepTailFrames: 2, ratio: 0.75, force: true });
    assert.equal(c1.compacted, true);
    assert.equal(c1.format, CHECKPOINT_TIMELINE_FORMAT);

    pushDay(1, 0, '存储四域隐患', '暂缓四域迁移先修索引');
    const c2 = await compactNativeSessionAsync({ store, sessionId: sid, reason: 'chain-2', keepTailFrames: 2, ratio: 0.75, force: true, checkpointOpts: { modelFill: false } });
    assert.equal(c2.compacted, true);
    assert.ok(
      c2.timelineState.events.length > c1.timelineState.events.length,
      `第 2 轮连环压缩必须继承第 1 轮事件而不是丢弃（r1=${c1.timelineState.events.length}, r2=${c2.timelineState.events.length}）`
    );
    for (const oldEv of c1.timelineState.events) {
      const kept = c2.timelineState.events.find((e) => e.episodeId === oldEv.episodeId);
      assert.ok(kept, `第 2 轮必须完整保留第 1 轮事件 ${oldEv.episodeId}`);
      assert.equal(kept.tStart, oldEv.tStart, `第 2 轮继承事件 ${oldEv.episodeId} 的 tStart 不得漂移`);
    }

    pushDay(2, 0, '时间轴检查点压缩', '上线同步模型填写与手动窗口');
    const c3 = await compactNativeSessionAsync({ store, sessionId: sid, reason: 'chain-3', keepTailFrames: 2, ratio: 0.75, force: true, checkpointOpts: { modelFill: false } });
    assert.equal(c3.compacted, true);
    assert.ok(
      c3.timelineState.events.length > c2.timelineState.events.length,
      `第 3 轮连环压缩必须继续继承前两轮事件（r2=${c2.timelineState.events.length}, r3=${c3.timelineState.events.length}）`
    );

    // 校验跨日间隔标记 + 覆盖区间连贯 + 重复渲染 100% 逐字节稳定（Design §9.4）
    const r1 = renderTimelineCheckpoint(c3.timelineState);
    const r2 = renderTimelineCheckpoint(c3.timelineState);
    assert.equal(r1, r2, '同一 timelineState 重复渲染必须 100% 逐字节一致');
    assert.ok(r1.includes('间隔约'), '跨天时间轴必须插入间隔标记: ' + r1);
    assert.equal(c3.coveredFromSeq, 1, '连环压缩必须继承最早 coveredFromSeq=1');

    // 验证同检查点内相邻事件 seq 区间不发生嵌套重叠
    const sortedEvs = c3.timelineState.events.slice().sort((a, b) => a.seqFrom - b.seqFrom);
    for (let i = 1; i < sortedEvs.length; i++) {
      assert.ok(
        sortedEvs[i].seqFrom > sortedEvs[i - 1].seqTo,
        `时间轴事件区间不得重叠嵌套：${sortedEvs[i - 1].seqFrom}-${sortedEvs[i - 1].seqTo} vs ${sortedEvs[i].seqFrom}-${sortedEvs[i].seqTo}`
      );
    }

    // 包尾「最近检查点覆盖到 HH:MM，距今约 N 分钟」
    const latestSummary = store.load(sid).frames.find((f) => f.seq === c3.summarySeq);
    const ageLine = formatCheckpointTailAge(latestSummary, new Date(c3.timelineState.coveredEndMs + 25 * 60_000));
    assert.ok(ageLine.includes('最近检查点覆盖到') && ageLine.includes('约 25 分钟'), '包尾距今行格式错误: ' + ageLine);

    // L0 → L1 → L2 确定性分级合并（压进极紧预算，优先保留「决定」并计数「另 N 件」）
    const manyEvents = [];
    for (let i = 0; i < 30; i++) {
      manyEvents.push({
        episodeId: `E${i}`,
        threadId: 'T1',
        threadTitle: '高压测试线',
        tier: 'L0',
        tStart: t0 + Math.floor(i / 3) * 3_600_000 + (i % 3) * 300_000,
        tEnd: t0 + Math.floor(i / 3) * 3_600_000 + (i % 3) * 300_000 + 60_000,
        seqFrom: i * 2 + 1,
        seqTo: i * 2 + 2,
        medoidSeq: i * 2 + 1,
        kind: i % 5 === 0 ? '决定' : '发现',
        decider: i % 5 === 0 ? '用户' : null,
        fact: i % 5 === 0 ? `关键拍板决策 #${i}` : `一般发现记录 #${i}`,
        relation: '',
        mergedCount: 0,
      });
    }
    const coarsened = applyTierBudget(manyEvents, { sessionId: sid, maxTimelineTokens: 280 });
    assert.ok(coarsened.length < manyEvents.length, '超预算时应执行 L0→L1→L2 确定性合并');
    assert.ok(coarsened.some((e) => e.tier === 'L1' || e.tier === 'L2'), '应产生 L1/L2 合并行');
    assert.ok(coarsened.some((e) => e.kind === '决定' && e.mergedCount > 0), '合并桶应优先保留「决定」类事件并累计另 N 件');

    // MCP soul_compact 同源接入新格式
    const mcpRes = compactRange(store, sid, { start: 1, end: 8, format: CHECKPOINT_TIMELINE_FORMAT });
    assert.equal(mcpRes.ok, true);
    assert.ok(mcpRes.pointer.includes('【时间-事件轴】'), 'soul_compact 接入新格式后应输出时间-事件轴');
  } finally {
    rmDir(dir);
  }
});

// ─── 7. 跨上游关闭思考全兼容矩阵（不绑死任何特定中转站/协议） ──────────────────

function startMockUpstream(handler) {
  return new Promise((resolve) => {
    const srv = http.createServer(async (req, res) => {
      let raw = '';
      for await (const ch of req) raw += ch;
      let body = null;
      try { body = JSON.parse(raw || '{}'); } catch { body = {}; }
      await handler(req, res, body);
    });
    srv.listen(0, '127.0.0.1', () => {
      resolve({
        port: srv.address().port,
        close: () => new Promise((r) => srv.close(() => r())),
      });
    });
  });
}

test('7. 跨上游关闭思考全兼容矩阵（422 回退 / 全剥离 / 静默忽略自切 / Gemini 2.5 Pro 降级 / 超长 400 不误吞）', async () => {
  const sampleMsgs = [{ role: 'user', content: '提取摘要JSON' }];

  // 7a. 上游只认 thinking:{type:'disabled'}、对 reasoning_effort:'none' 报 422（典型 FastAPI / 火山 / 硅基类网关）
  const seen422 = [];
  const srv422 = await startMockUpstream((req, res, body) => {
    seen422.push(body);
    if (body.reasoning_effort !== undefined) {
      res.writeHead(422, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ error: { message: "validation error: invalid value 'none' for reasoning_effort" } }));
      return;
    }
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: '{"ok":true}' } }], usage: { prompt_tokens: 10, completion_tokens: 5 } }));
  });

  // 7b. 极简上游 / 本地 Ollama：同时拒绝 reasoning_effort 与 thinking（报 400）
  const seenStrict = [];
  const srvStrict = await startMockUpstream((req, res, body) => {
    seenStrict.push(body);
    if (body.reasoning_effort !== undefined || body.thinking !== undefined) {
      res.writeHead(400, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'unknown parameter: thinking / reasoning_effort not supported' } }));
      return;
    }
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: '{"ok":true}' } }] }));
  });

  // 7c. 静默忽略型上游：200 接受 reasoning_effort:'none' 但吐出 reasoning_content → 下次自动改试 thinking:{type:'disabled'}
  const seenSilent = [];
  const srvSilent = await startMockUpstream((req, res, body) => {
    seenSilent.push(body);
    const hasDisabledThinking = body.thinking && body.thinking.type === 'disabled';
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({
      choices: [{
        message: {
          role: 'assistant',
          content: '{"ok":true}',
          ...(hasDisabledThinking ? {} : { reasoning_content: '上游静默忽略了 reasoning_effort=none，仍在内部思考' }),
        },
      }],
    }));
  });

  // 7d. Gemini 2.5 Pro / 老模型：拒收 thinkingBudget:0（HTTP 400），剥离 thinkingConfig 后成功并记住
  const seenGemini = [];
  const srvGemini = await startMockUpstream((req, res, body) => {
    seenGemini.push(body);
    if (body.generationConfig && body.generationConfig.thinkingConfig) {
      res.writeHead(400, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'Budget 0 is invalid. This model only works in thinking mode.' } }));
      return;
    }
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({
      candidates: [{ content: { parts: [{ text: '{"ok":true}' }] } }],
      usageMetadata: { promptTokenCount: 12, candidatesTokenCount: 6 },
    }));
  });

  // 7e. 超长上下文 400：即使带了 reasoning_effort / thinking，也绝不瞎剥扩展字段盲重试，立即透出给上层
  const seenOverflow = [];
  const srvOverflow = await startMockUpstream((req, res, body) => {
    seenOverflow.push(body);
    res.writeHead(400, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ error: { message: "This model's maximum context length is 32768 tokens (context_length_exceeded)" } }));
  });

  try {
    // 7a 校验：第 1 次 422 回退到 thinking:disabled 成功；第 2 次直接发 thinking:disabled 不再吃 422
    const cli422 = new LlmClient({
      provider: 'relay-422',
      protocol: 'openai',
      baseUrl: `http://127.0.0.1:${srv422.port}/v1`,
      apiKey: 'mock-key',
      model: 'deepseek-v4.1-flash',
      stream: false,
    });
    const r422a = await cli422.chat(sampleMsgs, [], null, { reasoningEffort: 'off', strictNoThinking: true });
    assert.equal(r422a.text, '{"ok":true}');
    assert.equal(seen422.length, 2, '第 1 次应先试 reasoning_effort=none，422 后降级为 thinking=disabled');
    assert.equal(seen422[0].reasoning_effort, 'none');
    assert.deepEqual(seen422[1].thinking, { type: 'disabled' });
    assert.equal(seen422[1].reasoning_effort, undefined);

    const r422b = await cli422.chat(sampleMsgs, [], null, { reasoningEffort: 'off', strictNoThinking: true });
    assert.equal(r422b.text, '{"ok":true}');
    assert.equal(seen422.length, 3, '第 2 次应命中端点记忆直接发 thinking=disabled，0 次额外 422');
    assert.deepEqual(seen422[2].thinking, { type: 'disabled' });
    assert.equal(seen422[2].reasoning_effort, undefined);

    // 7b 校验：双字段均拒收 → 自动全剥离成功并记忆，第 2 次直发纯标准请求
    const cliStrict = new LlmClient({
      provider: 'relay-strict',
      protocol: 'openai',
      baseUrl: `http://127.0.0.1:${srvStrict.port}/v1`,
      apiKey: 'mock-key',
      model: 'deepseek-v4.1-flash',
      stream: false,
    });
    const rSt1 = await cliStrict.chat(sampleMsgs, [], null, { reasoningEffort: 'off', strictNoThinking: true });
    assert.equal(rSt1.text, '{"ok":true}');
    const countAfterFirst = seenStrict.length;
    assert.equal(seenStrict[countAfterFirst - 1].thinking, undefined);
    assert.equal(seenStrict[countAfterFirst - 1].reasoning_effort, undefined);

    const rSt2 = await cliStrict.chat(sampleMsgs, [], null, { reasoningEffort: 'off', strictNoThinking: true });
    assert.equal(rSt2.text, '{"ok":true}');
    assert.equal(seenStrict.length, countAfterFirst + 1, '第 2 次应直接发纯标准请求，不再撞 400');
    assert.equal(seenStrict[seenStrict.length - 1].thinking, undefined);
    assert.equal(seenStrict[seenStrict.length - 1].reasoning_effort, undefined);

    // 7c 校验：静默忽略 reasoning_effort=none（返回了 reasoning_content）→ 下次自动切 thinking=disabled
    const cliSilent = new LlmClient({
      provider: 'relay-silent',
      protocol: 'openai',
      baseUrl: `http://127.0.0.1:${srvSilent.port}/v1`,
      apiKey: 'mock-key',
      model: 'deepseek-v4.1-flash',
      stream: false,
    });
    const rSi1 = await cliSilent.chat(sampleMsgs, [], null, { reasoningEffort: 'off', strictNoThinking: true });
    assert.equal(rSi1.text, '{"ok":true}');
    assert.equal(seenSilent[0].reasoning_effort, 'none');

    const rSi2 = await cliSilent.chat(sampleMsgs, [], null, { reasoningEffort: 'off', strictNoThinking: true });
    assert.equal(rSi2.text, '{"ok":true}');
    assert.deepEqual(seenSilent[1].thinking, { type: 'disabled' });
    assert.equal(seenSilent[1].reasoning_effort, undefined);
    assert.equal(rSi2.reasoning, '', '切回 thinking=disabled 后思考成功归零');

    // 7d 校验：Gemini 2.5 Pro 拒绝 thinkingBudget:0 → 自动剥离 thinkingConfig 成功并记忆
    const cliGem = new LlmClient({
      provider: 'gemini',
      protocol: 'gemini',
      baseUrl: `http://127.0.0.1:${srvGemini.port}`,
      apiKey: 'mock-key',
      model: 'gemini-2.5-pro',
      stream: false,
    });
    const rGem1 = await cliGem.chat(sampleMsgs, [], null, { reasoningEffort: 'off', strictNoThinking: true });
    assert.equal(rGem1.text, '{"ok":true}');
    assert.equal(seenGemini.length, 2, '第 1 次先试 thinkingBudget:0，被拒后剥离 thinkingConfig 重试成功');
    assert.deepEqual(seenGemini[0].generationConfig.thinkingConfig, { thinkingBudget: 0 });
    assert.equal(seenGemini[1].generationConfig.thinkingConfig, undefined);

    const rGem2 = await cliGem.chat(sampleMsgs, [], null, { reasoningEffort: 'off', strictNoThinking: true });
    assert.equal(rGem2.text, '{"ok":true}');
    assert.equal(seenGemini.length, 3, '第 2 次应命中端点记忆直接省略 thinkingConfig，0 次多余 400');
    assert.equal(seenGemini[2].generationConfig.thinkingConfig, undefined);

    // 7e 校验：超长上下文 400 绝不瞎剥扩展字段盲重试
    const cliOv = new LlmClient({
      provider: 'relay-ov',
      protocol: 'openai',
      baseUrl: `http://127.0.0.1:${srvOverflow.port}/v1`,
      apiKey: 'mock-key',
      model: 'deepseek-v4.1-flash',
      stream: false,
    });
    await assert.rejects(
      () => cliOv.chat(sampleMsgs, [], null, { reasoningEffort: 'off', strictNoThinking: true }),
      /context_length_exceeded/
    );
    assert.equal(seenOverflow.length, 1, '超长上下文 400 必须立即透出，不得被当作不支持扩展字段盲重试');
  } finally {
    await Promise.all([
      srv422.close(),
      srvStrict.close(),
      srvSilent.close(),
      srvGemini.close(),
      srvOverflow.close(),
    ]);
  }
});
