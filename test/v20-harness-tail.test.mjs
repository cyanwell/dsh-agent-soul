// Harness 上传报文「包尾」改造：正文（静态系统提示 + tools + 落盘历史）只追加，临时注入全部在包尾。
//
// 覆盖：构建器与一次切片 / 三协议报文里包尾都在最后 / 连续多步正文前缀逐字节只追加 /
//       落盘历史与压缩输入无包尾残留 / 包尾为空不发信封 / 包尾接在工具结果之后 /
//       重试与降级重发包尾仍在最后 / Anthropic 断点位置 / 纠偏与换气提示的去向 / 量化对比。
// ★ 全部本地：LLM 一律是 127.0.0.1 mock 或内存假对象，不连任何外部服务。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { registerSoulToolsBridge } from '../src/harness/soul-tools-bridge.mjs';
import {
  assembleSixSlotMessages,
  compactNativeSession,
  prepareHarnessContext,
} from '../src/agent/context-manager.mjs';
import { LlmClient, toGeminiRequest } from '../src/llm/client.mjs';
import { setMcpToolDeps } from '../src/adapters/mcp-tools.mjs';
import {
  RUNTIME_TAIL_OPEN,
  RUNTIME_TAIL_CLOSE,
  RUNTIME_TAIL_PREAMBLE,
  buildRuntimeTail,
  attachRuntimeTail,
  cutRuntimeTail,
  readRuntimeTailMeta,
  hasRuntimeTailResidue,
} from '../src/agent/runtime-tail.mjs';
import { runPrefixBench } from '../tools/harness-tail-prefix-bench.mjs';
import { setRequestStore } from '../src/powertools/telemetry.mjs';
import { createRequestStore } from '../src/powertools/store.mjs';

// ─── 工具函数 ────────────────────────────────────────────────────────────────

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

function startCaptureServer(handler) {
  return new Promise((resolve, reject) => {
    const bodies = [];
    const srv = http.createServer(async (req, res) => {
      let raw = '';
      for await (const c of req) raw += c;
      let body = {};
      try { body = JSON.parse(raw || '{}'); } catch { body = {}; }
      bodies.push(body);
      handler(req, res, body, bodies.length - 1);
    });
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      resolve({
        url: 'http://127.0.0.1:' + srv.address().port,
        bodies,
        close: () => {
          srv.closeAllConnections?.();
          return new Promise((r) => srv.close(() => r()));
        },
      });
    });
  });
}

function openaiText(res, text) {
  res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
  res.write('data: ' + JSON.stringify({ choices: [{ delta: { content: text } }] }) + '\n\n');
  res.write('data: [DONE]\n\n');
  res.end();
}

function openaiTool(res, id, name, args) {
  res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
  res.write('data: ' + JSON.stringify({ choices: [{ delta: { tool_calls: [{ index: 0, id, function: { name, arguments: JSON.stringify(args || {}) } }] } }] }) + '\n\n');
  res.write('data: [DONE]\n\n');
  res.end();
}

function anthropicText(res, text) {
  res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
  res.write('event: message_start\ndata: {"type":"message_start","message":{"usage":{"input_tokens":10}}}\n\n');
  res.write('event: content_block_delta\ndata: ' + JSON.stringify({ type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text } }) + '\n\n');
  res.write('event: message_stop\ndata: {"type":"message_stop"}\n\n');
  res.end();
}

function countCacheControl(v) {
  if (Array.isArray(v)) return v.reduce((a, x) => a + countCacheControl(x), 0);
  if (v && typeof v === 'object') {
    let n = Object.prototype.hasOwnProperty.call(v, 'cache_control') ? 1 : 0;
    for (const [k, x] of Object.entries(v)) if (k !== 'cache_control') n += countCacheControl(x);
    return n;
  }
  return 0;
}

function stripCacheControl(v) {
  if (Array.isArray(v)) return v.map(stripCacheControl);
  if (v && typeof v === 'object') {
    const out = {};
    for (const [k, x] of Object.entries(v)) if (k !== 'cache_control') out[k] = stripCacheControl(x);
    return out;
  }
  return v;
}

/** 校验用：按信封在线上报文里的位置切掉包尾（生产代码按 tailStart 切；服务端只能看信封位置）。 */
function cutWireTail(body, protocol) {
  const msgs = stripCacheControl(body.messages || []);
  const last = msgs[msgs.length - 1];
  if (!last) return msgs;
  if (protocol === 'openai' && typeof last.content === 'string') {
    const idx = last.content.indexOf(RUNTIME_TAIL_OPEN);
    assert.ok(idx >= 0, '最后一条消息必须带包尾');
    if (idx === 0) return msgs.slice(0, -1);
    assert.equal(last.content.slice(idx - 2, idx), '\n\n');
    return [...msgs.slice(0, -1), { ...last, content: last.content.slice(0, idx - 2) }];
  }
  const blocks = Array.isArray(last.content) ? last.content : [];
  const tailBlock = blocks[blocks.length - 1];
  assert.ok(tailBlock && String(tailBlock.text || '').startsWith(RUNTIME_TAIL_OPEN), '最后一个块必须是包尾');
  if (blocks.length === 1) return msgs.slice(0, -1);
  return [...msgs.slice(0, -1), { ...last, content: blocks.slice(0, -1) }];
}

function lastWireText(body) {
  const last = body.messages[body.messages.length - 1];
  if (typeof last.content === 'string') return last.content;
  return String(last.content[last.content.length - 1].text || '');
}

const SAMPLE_TAIL = buildRuntimeTail([
  { id: 'runtime-state', title: '本轮时空与运行态', text: '现在：2026-12-03 10:00\n【水位】还剩 800K' },
  { id: 'hmm-chain', text: '===== ECHO 动态推理链（chain-t · 阶段 v1） =====\n主证据门牌：log:s#seq=3' },
]);

const TOOLS = [
  { type: 'function', function: { name: 'read_file', description: '读文件', parameters: { type: 'object', properties: { path: { type: 'string' } } } } },
  { type: 'function', function: { name: 'grep_files', description: '搜文件', parameters: { type: 'object', properties: { q: { type: 'string' } } } } },
];

const BODY_AFTER_TOOLS = [
  { role: 'system', content: '静态系统提示：人设与规则。' },
  { role: 'user', content: '帮我看看日志。' },
  {
    role: 'assistant',
    content: '',
    tool_calls: [
      { id: 'c1', type: 'function', function: { name: 'read_file', arguments: '{"path":"a.log"}' } },
      { id: 'c2', type: 'function', function: { name: 'grep_files', arguments: '{"q":"ERROR"}' } },
    ],
  },
  { role: 'tool', tool_call_id: 'c1', content: 'line1\nline2' },
  { role: 'tool', tool_call_id: 'c2', content: '{"hits":2}' },
];

// ─── 1. 构建器 ───────────────────────────────────────────────────────────────

test('1. 包尾构建器：统一信封、空包尾不发信封、按包尾起点一次切片、组装不改正文', () => {
  assert.equal(buildRuntimeTail([]), null);
  assert.equal(buildRuntimeTail([null, '', { id: 'x', text: '   ' }]), null, '全空段 → 不发信封');

  const tail = buildRuntimeTail([
    { id: 'runtime-state', title: '本轮时空与运行态', text: '现在：2026-12-03 10:00' },
    { id: 'hmm-chain', text: '===== ECHO 动态推理链 =====\n门牌 log:s#seq=3' },
    { id: 'hmm-chain', text: '===== ECHO 动态推理链 =====\n门牌 log:s#seq=3' },
  ]);
  assert.ok(tail.text.startsWith(RUNTIME_TAIL_OPEN + '\n' + RUNTIME_TAIL_PREAMBLE));
  assert.ok(tail.text.endsWith(RUNTIME_TAIL_CLOSE));
  assert.deepEqual(tail.sections.map((s) => s.id), ['runtime-state', 'hmm-chain'], '完全重复的段只留一份，顺序不变');
  assert.ok(tail.text.indexOf('===== 本轮时空与运行态 =====') < tail.text.indexOf('ECHO 动态推理链'));
  assert.equal(tail.text.split(RUNTIME_TAIL_OPEN).length - 1, 1);

  const body = [{ role: 'system', content: 'S' }, { role: 'user', content: 'Q' }];
  const frozen = JSON.stringify(body);
  const none = attachRuntimeTail(body, null);
  assert.equal(none.tailStart, -1);
  assert.equal(none.messages, body, '没有包尾时请求就是正文本身');

  const req = attachRuntimeTail(body, tail);
  assert.equal(req.tailStart, body.length, '包尾起点 = 正文长度');
  assert.deepEqual(req.messages[req.tailStart], { role: 'user', content: tail.text });
  assert.equal(JSON.stringify(body), frozen, '组装请求不得改动正文数组与消息');
  const cut = cutRuntimeTail(req.messages, req.tailStart);
  assert.deepEqual(cut, body, '按包尾起点一次切片 = 原正文');
  assert.equal(hasRuntimeTailResidue(cut), false);
  assert.equal(hasRuntimeTailResidue(req.messages), true);

  // 调用方给纯字符串 / 已带信封的字符串 / 不完整对象，也都归一成恰好一层信封
  const fromStr = attachRuntimeTail(body, '现在：x');
  assert.ok(fromStr.messages[2].content.startsWith(RUNTIME_TAIL_OPEN + '\n' + RUNTIME_TAIL_PREAMBLE));
  const fromWrapped = attachRuntimeTail(body, tail.text);
  assert.equal(fromWrapped.messages[2].content, tail.text, '已带信封的不再套第二层');
  const fromBad = attachRuntimeTail(body, { kind: 'runtime-tail', text: '只有文本' });
  assert.equal(fromBad.tail.sections.length, 1);
  assert.equal(fromBad.messages[2].content.split(RUNTIME_TAIL_OPEN).length - 1, 1);
});

test('1b. 上下文装配（包尾模式）：system 只含 ①②③，素材 / 时空运行态 / 记忆召回 / 提醒全部进包尾且按序', () => {
  const r = assembleSixSlotMessages({
    persona: '【SLOT1】人设',
    manual: '【SLOT2】规则',
    index: '【SLOT3】慢变索引',
    historyMessages: [{ role: 'user', content: '本轮原话' }],
    material: 'ECHO 主动联想片段',
    ephemeralTail: '现在：2026-12-03 10:00',
    ephemeralSystemAlerts: '===== 步数近限提醒 =====\n还剩 3 步',
    tailSections: [{ id: 'questions', text: '===== 你问过的问题 =====\n·（还没答）问：要不要继续？' }],
    runtimeTail: true,
    maxTokens: 20000,
  });
  assert.equal(r.messages.length, 2);
  assert.equal(r.messages[0].content, '【SLOT1】人设\n\n【SLOT2】规则\n\n【SLOT3】慢变索引', 'system 只含静态 ①②③');
  assert.equal(r.messages[1].content, '本轮原话', '历史 user 原样，不并入任何临时内容');
  const t = r.runtimeTail.text;
  const order = ['现在：', '你问过的问题', 'ECHO 主动联想片段', '步数近限提醒'].map((s) => t.indexOf(s));
  assert.ok(order.every((x) => x > 0), '四类临时内容都在包尾');
  assert.deepEqual([...order].sort((a, b) => a - b), order, '顺序：时空运行态 → 记忆/状态 → 素材 → 提醒');
  assert.equal(hasRuntimeTailResidue(r.messages), false, '正文里没有包尾');
  assert.ok(r.sixSlotBreakdown.material > 0, '⑤ 的观测口径 = 整个包尾');

  // 预算裁剪照旧：先砍素材，再砍时空运行态，提醒与记忆段不砍
  const tight = assembleSixSlotMessages({
    persona: 'P', manual: 'M', index: 'I',
    historyMessages: [{ role: 'user', content: '原话' }],
    materialItems: [{ id: 'big', priority: 50, text: '大素材'.repeat(3000) }],
    ephemeralTail: '时空'.repeat(3000),
    ephemeralSystemAlerts: '===== 执行策略提醒 =====\n换个检索词',
    tailSections: [{ id: 'hmm-chain', text: '===== ECHO 动态推理链 =====\n门牌' }],
    runtimeTail: true,
    maxTokens: 2000,
  });
  assert.deepEqual(tight.droppedMaterials, ['big', 'ephemeralTail']);
  assert.ok(tight.runtimeTail.text.includes('执行策略提醒'));
  assert.ok(tight.runtimeTail.text.includes('ECHO 动态推理链'));
  assert.equal(tight.runtimeTail.text.includes('大素材'), false);

  // 不开包尾模式时保持旧行为（素材并入最后一条 user，提醒拼进 system）
  const legacy = assembleSixSlotMessages({
    persona: 'P', manual: 'M', index: 'I',
    historyMessages: [{ role: 'user', content: '原话' }],
    material: '素材', ephemeralSystemAlerts: '提醒', maxTokens: 20000,
  });
  assert.ok(legacy.messages[0].content.endsWith('提醒'));
  assert.ok(legacy.messages[1].content.includes('素材'));
  assert.equal(legacy.runtimeTail, null);
});

// ─── 2~4. 三协议报文 ─────────────────────────────────────────────────────────

test('2. OpenAI / DeepSeek 报文：包尾永远在最后；正文末是 user 时并入、工具结果之后单独一条；无连续 user；元数据不外发', () => {
  const cli = new LlmClient({ provider: 'deepseek-official', protocol: 'openai', apiKey: 'mock-k', model: 'deepseek-chat', stream: true });

  // A：回合开头（正文最后一条是 user）→ 并进这条 user 的末尾
  const bodyA = [{ role: 'system', content: '静态系统提示' }, { role: 'user', content: '帮我看看日志' }];
  const plainA = cli.buildOpenAIBody(bodyA, TOOLS, cli.resolveProfile({}));
  const wireA = cli.buildOpenAIBody(bodyA, TOOLS, cli.resolveProfile({ runtimeTail: SAMPLE_TAIL }));
  assert.equal(wireA.messages.length, 2);
  const metaA = readRuntimeTailMeta(wireA);
  assert.equal(metaA.protocol, 'openai');
  assert.equal(metaA.mode, 'merged-text');
  assert.equal(metaA.tailStart, 2);
  assert.equal(wireA.messages[1].content.slice(metaA.charOffset), SAMPLE_TAIL.text, '按记录的起点切出来的就是包尾');
  assert.equal(wireA.messages[1].content.slice(0, metaA.charOffset - 2), '帮我看看日志', '包尾之前是原文，逐字节不变');
  assert.deepEqual(wireA.messages[0], plainA.messages[0]);
  assert.equal(JSON.stringify(wireA).includes('charOffset'), false, '包尾元数据不随报文发出');
  assert.equal(readRuntimeTailMeta(plainA), null);
  assert.equal(JSON.stringify(plainA).includes(RUNTIME_TAIL_OPEN), false, '没有包尾时报文与改造前一致，不发信封');
  assert.equal(bodyA[1].content, '帮我看看日志', '不得改动调用方的正文对象');

  // B：工具结果之后 → 包尾单独一条 user 接在 tool 后面
  const wireB = cli.buildOpenAIBody(BODY_AFTER_TOOLS, TOOLS, cli.resolveProfile({ runtimeTail: SAMPLE_TAIL }));
  const plainB = cli.buildOpenAIBody(BODY_AFTER_TOOLS, TOOLS, cli.resolveProfile({}));
  assert.equal(wireB.messages.length, BODY_AFTER_TOOLS.length + 1);
  assert.equal(wireB.messages[wireB.messages.length - 2].role, 'tool');
  assert.deepEqual(wireB.messages[wireB.messages.length - 1], { role: 'user', content: SAMPLE_TAIL.text });
  assert.equal(readRuntimeTailMeta(wireB).mode, 'message');
  assert.equal(readRuntimeTailMeta(wireB).wireIndex, BODY_AFTER_TOOLS.length);
  assert.deepEqual(wireB.messages.slice(0, -1), plainB.messages, '包尾之前的正文与无包尾报文逐条相同');
  assert.deepEqual(wireB.tools, plainB.tools);

  // C：多模态 user → 追加一个 text 块
  const bodyC = [{ role: 'system', content: 'S' }, { role: 'user', content: [{ type: 'text', text: '看图' }, { type: 'image', data: 'QUJD', mediaType: 'image/png' }] }];
  const wireC = cli.buildOpenAIBody(bodyC, TOOLS, cli.resolveProfile({ runtimeTail: SAMPLE_TAIL }));
  const partsC = wireC.messages[1].content;
  assert.equal(partsC.length, 3);
  assert.equal(partsC[1].type, 'image_url');
  assert.deepEqual(partsC[2], { type: 'text', text: SAMPLE_TAIL.text });
  assert.equal(readRuntimeTailMeta(wireC).mode, 'merged-part');

  for (const w of [wireA, wireB, wireC]) {
    for (let i = 1; i < w.messages.length; i++) {
      assert.ok(!(w.messages[i].role === 'user' && w.messages[i - 1].role === 'user'), '绝不产生连续两条 user');
    }
    assert.ok(lastWireText(w).endsWith(RUNTIME_TAIL_CLOSE), '包尾在最后');
  }
});

test('3. Anthropic 报文：角色交替合法、包尾是最后一个块、断点 3 落在正文末尾而不在包尾', () => {
  const cli = new LlmClient({ protocol: 'anthropic', apiKey: 'mock-k', model: 'claude-sonnet-4-5', stream: true });
  const prof = (extra = {}) => ({ model: 'claude-sonnet-4-5', maxTokens: 4096, temperature: 0.7, reasoningEffort: 'off', promptCache: true, ...extra });
  const alternates = (b) => {
    assert.equal(b.messages[0].role, 'user');
    for (let i = 1; i < b.messages.length; i++) assert.notEqual(b.messages[i].role, b.messages[i - 1].role, '角色必须交替');
  };

  // A：工具结果之后 → 包尾是工具结果所在 user 消息里的最后一个 text 块
  const a = cli.body(BODY_AFTER_TOOLS, TOOLS, prof({ runtimeTail: SAMPLE_TAIL }));
  alternates(a);
  const lastA = a.messages[a.messages.length - 1];
  assert.deepEqual(lastA.content.map((x) => x.type), ['tool_result', 'tool_result', 'text']);
  assert.equal(lastA.content[2].text, SAMPLE_TAIL.text);
  assert.equal(lastA.content[2].cache_control, undefined, '断点绝不落在包尾');
  assert.deepEqual(lastA.content[1].cache_control, { type: 'ephemeral' }, '断点 3 = 正文末尾（最后一个工具结果）');
  assert.deepEqual(a.system[0].cache_control, { type: 'ephemeral' }, '断点 1：system');
  assert.equal(a.system[0].text.includes(RUNTIME_TAIL_OPEN), false, 'system 里没有包尾');
  assert.deepEqual(a.tools[a.tools.length - 1].cache_control, { type: 'ephemeral' }, '断点 2：最后一个工具');
  assert.equal(countCacheControl(a), 3, '一共 3 个断点');
  const metaA = readRuntimeTailMeta(a);
  assert.equal(metaA.mode, 'merged-block');
  assert.deepEqual(metaA.bodyEndBreakpoint, { wireIndex: a.messages.length - 1, blockIndex: 1 });

  // 正文前缀逐字节一致：去掉包尾块（和断点标记）= 无包尾时的正文
  const plain = cli.body(BODY_AFTER_TOOLS, TOOLS, prof({ promptCache: false }));
  const lastPlain = plain.messages[plain.messages.length - 1];
  assert.deepEqual(stripCacheControl(a.messages.slice(0, -1)), plain.messages.slice(0, -1));
  assert.deepEqual(stripCacheControl(lastA.content.slice(0, -1)), lastPlain.content);

  // B：回合开头（正文最后一条是 user 文本）→ 同一条 user 里追加包尾块，断点在原文块上
  const b = cli.body([{ role: 'system', content: 'S' }, { role: 'user', content: '帮我看看' }], TOOLS, prof({ runtimeTail: SAMPLE_TAIL }));
  alternates(b);
  assert.equal(b.messages.length, 1);
  assert.deepEqual(b.messages[0].content.map((x) => x.type), ['text', 'text']);
  assert.deepEqual(b.messages[0].content[0].cache_control, { type: 'ephemeral' });
  assert.equal(b.messages[0].content[1].text, SAMPLE_TAIL.text);
  assert.equal(b.messages[0].content[1].cache_control, undefined);

  // C：正文以 assistant 收尾 → 包尾单独成一条 user，断点在 assistant 的最后一块
  const c = cli.body([
    { role: 'system', content: 'S' },
    { role: 'user', content: '问' },
    { role: 'assistant', content: '答' },
  ], TOOLS, prof({ runtimeTail: SAMPLE_TAIL }));
  alternates(c);
  assert.equal(c.messages.length, 3);
  assert.deepEqual(c.messages[2], { role: 'user', content: [{ type: 'text', text: SAMPLE_TAIL.text }] });
  assert.deepEqual(c.messages[1].content[c.messages[1].content.length - 1].cache_control, { type: 'ephemeral' });
  assert.equal(readRuntimeTailMeta(c).mode, 'message');

  // D：关闭缓存（也是 cache_control 400 降级重发走的同一条路径）→ 没有断点，包尾仍在最后
  const d = cli.body(BODY_AFTER_TOOLS, TOOLS, prof({ runtimeTail: SAMPLE_TAIL, promptCache: false }));
  assert.equal(countCacheControl(d), 0);
  assert.equal(lastWireText(d), SAMPLE_TAIL.text);

  // 没有包尾时保持旧断点口径（倒数第二条消息）
  const old = cli.body([
    { role: 'system', content: 'S' }, { role: 'user', content: '一' }, { role: 'assistant', content: '二' }, { role: 'user', content: '三' },
  ], TOOLS, prof());
  assert.deepEqual(old.messages[1].content[0].cache_control, { type: 'ephemeral' });
  assert.equal(old.messages[2].content[0].cache_control, undefined);
  assert.equal(readRuntimeTailMeta(old), null);
});

test('4. Gemini 报文：包尾是最后一个 user part（在 functionResponse 之后），systemInstruction 只含正文', () => {
  const g = toGeminiRequest(BODY_AFTER_TOOLS, TOOLS, { runtimeTail: SAMPLE_TAIL });
  const last = g.contents[g.contents.length - 1];
  assert.equal(last.role, 'user');
  assert.ok(last.parts[0].functionResponse);
  assert.ok(last.parts[1].functionResponse);
  assert.deepEqual(last.parts[last.parts.length - 1], { text: SAMPLE_TAIL.text });
  assert.equal(g.systemInstruction.parts[0].text.includes(RUNTIME_TAIL_OPEN), false);
  const meta = readRuntimeTailMeta(g);
  assert.equal(meta.protocol, 'gemini');
  assert.equal(meta.partIndex, last.parts.length - 1);

  const plain = toGeminiRequest(BODY_AFTER_TOOLS, TOOLS, {});
  assert.equal(JSON.stringify(plain).includes(RUNTIME_TAIL_OPEN), false);
  assert.deepEqual(g.contents.slice(0, -1), plain.contents.slice(0, -1));
  assert.deepEqual(last.parts.slice(0, -1), plain.contents[plain.contents.length - 1].parts);
});

// ─── 5. 连续多步（真 AgentLoop + 真 LlmClient + 本地 mock）──────────────────

test('5. 连续多步多回合：正文前缀逐字节只追加；system 恒定；包尾始终在最后、在工具结果之后；Anthropic 断点随正文末尾前移', async () => {
  for (const protocol of ['openai', 'anthropic']) {
    const r = await runPrefixBench({ protocol });
    assert.equal(r.requests, r.expectedRequests, protocol + '：请求数与剧本一致');
    const bodies = r.captured;

    const sys0 = protocol === 'openai' ? bodies[0].messages[0].content : bodies[0].system[0].text;
    for (const s of ['【此刻】', '现在：', 'ECHO', '你问过的问题', '步数近限提醒', '执行策略提醒', '插话纠偏', RUNTIME_TAIL_OPEN]) {
      assert.equal(sys0.includes(s), false, protocol + '：system 里不得出现临时内容 ' + s);
    }

    for (let i = 0; i < bodies.length; i++) {
      const b = bodies[i];
      const sys = protocol === 'openai' ? b.messages[0].content : b.system[0].text;
      assert.equal(sys, sys0, protocol + ' 第 ' + (i + 1) + ' 次请求的 system 必须逐字节不变');
      assert.ok(lastWireText(b).endsWith(RUNTIME_TAIL_CLOSE), protocol + ' 第 ' + (i + 1) + ' 次请求：包尾在最后');
      assert.equal(JSON.stringify(b).split(RUNTIME_TAIL_OPEN).length - 1, 1, '每次请求恰好一个包尾信封');
      if (protocol === 'anthropic') {
        assert.equal(countCacheControl(b), 3, 'Anthropic 每次 3 个断点');
        const last = b.messages[b.messages.length - 1];
        assert.equal(last.content[last.content.length - 1].cache_control, undefined, '断点不在包尾');
      }
    }

    // 正文前缀只追加：第 i 次请求切掉包尾后，原样是第 i+1 次请求的前缀
    for (let i = 0; i + 1 < bodies.length; i++) {
      const cut = cutWireTail(bodies[i], protocol);
      const next = stripCacheControl(bodies[i + 1].messages).slice(0, cut.length);
      assert.deepEqual(next, cut, protocol + '：第 ' + (i + 1) + '→' + (i + 2) + ' 次请求正文必须只追加');
    }

    // 包尾接在工具结果之后（第 2 次请求：上一步是 read_chunk 工具）
    const second = bodies[1];
    if (protocol === 'openai') {
      assert.equal(second.messages[second.messages.length - 2].role, 'tool');
      assert.equal(second.messages[second.messages.length - 1].role, 'user');
      assert.ok(second.messages[second.messages.length - 1].content.startsWith(RUNTIME_TAIL_OPEN));
    } else {
      const last = second.messages[second.messages.length - 1];
      assert.deepEqual(last.content.map((x) => x.type), ['tool_result', 'text']);
      assert.deepEqual(last.content[0].cache_control, { type: 'ephemeral' }, '断点 3 在工具结果上（正文末尾）');
    }

    // 临时注入确实到了包尾：近限提醒在第 3 步、换策略提醒与纠偏提示在回合 2
    const tails = bodies.map(lastWireText);
    assert.ok(tails[2].includes('步数近限提醒'));
    assert.equal(tails[3].includes('步数近限提醒'), false, '近限提醒是一次性的');
    assert.ok(tails.some((t) => t.includes('执行策略提醒')));
    assert.ok(tails.some((t) => t.includes('插话纠偏')));
    assert.ok(tails[5].includes('ECHO 动态推理链'), '回合 2 的 HMM 活跃链在包尾');
    assert.ok(tails[5].includes('你问过的问题'), '回合 2 的问答状态在包尾');
  }
});

// ─── 6. 落盘与压缩输入 ───────────────────────────────────────────────────────

test('6. 落盘历史与压缩输入无包尾残留；纠偏只落原文；_hmmChain 回执改走包尾且只出现一次', async () => {
  const dir = makeTmpDir('as-tail-persist-');
  const prevQ = globalThis.__questionStore;
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_tail_persist' }).id;
    store.append(sid, FRAME.USER, { text: '查一下当前会话的记忆脉搏' });

    const tools = new ToolRegistry();
    const bridge = registerSoulToolsBridge(tools, {});
    let delivered = false;
    setMcpToolDeps({
      hmmDispatcher: {
        consumePendingMcpDelta() {
          if (delivered) return null;
          delivered = true;
          return { chainAction: 'loaded', chainId: 'chain-persist', stageVersion: 1, primaryPtr: 'log:' + sid + '#seq=1', primaryNodeId: 'w:1', loadedWeight: 0.9, snippet: '回执片段', reasoningTrace: [] };
        },
      },
    });

    const steerQueue = [];
    const calls = [];
    let n = 0;
    const llm = {
      async chatRetry(messages, _specs, _onDelta, _tries, callOpts) {
        n++;
        calls.push({ messages: structuredClone(messages), tail: callOpts && callOpts.runtimeTail ? callOpts.runtimeTail.text : '' });
        if (n === 1) {
          steerQueue.push('只看最近一条');
          return { text: '', reasoning: '', toolCalls: [{ id: 'p1', name: 'soul_echo_pulse', args: { action: 'state', sessionId: sid } }] };
        }
        return { text: '看完了，链路正常。', reasoning: '', toolCalls: [] };
      },
    };
    const loop = new AgentLoop({ store, llm, tools, config: { huanqi: { processGuard: false }, persona: { files: [] }, context: { maxTokens: 60000 } } });
    loop.__ctxMod = { renderContext: () => '现在：2026-12-03 10:00\n【水位】还剩 900K' };
    loop.__selfLayer = { skeletonText: () => '静态骨架', liveText: () => '【此刻】2026-12-03 10:00' };
    loop.__hmmDispatcher = { getLoadedChainBlock: () => '===== ECHO 动态推理链（chain-persist · 阶段 v1） =====\n主证据门牌：log:' + sid + '#seq=1' };
    globalThis.__questionStore = { digest: () => ({ open: [{ question: '要不要顺便清缓存？' }], answered: [] }) };

    const res = await loop.turn(sid, () => {}, { consumeSteers: () => steerQueue.splice(0) });
    assert.equal(res.error, undefined);
    assert.equal(calls.length, 2);

    // _hmmChain：工具结果原样落盘（不带回执），回执只在下一次请求的包尾出现一次
    const frames = store.load(sid).frames;
    const toolResult = frames.find((f) => f.type === FRAME.TOOL_RESULT);
    assert.ok(toolResult, '工具结果已落盘');
    assert.equal(toolResult.content.includes('_hmmChain'), false, '回执不得写进会落盘的工具结果');
    assert.equal(calls[0].tail.includes('_hmmChain'), false);
    assert.ok(calls[1].tail.includes('ECHO 推理链回执（_hmmChain）'), '回执进了下一次请求的包尾');
    assert.ok(calls[1].tail.includes('chain-persist'));

    // 纠偏：落盘只是用户原文（steer:true），提示只在包尾
    const steerFrame = frames.find((f) => f.type === FRAME.USER && f.steer === true);
    assert.equal(steerFrame.text, '只看最近一条');
    assert.ok(calls[1].tail.includes('插话纠偏'));
    assert.ok(JSON.stringify(calls[1].messages).includes('只看最近一条'), '纠偏原文在正文里');
    assert.equal(JSON.stringify(calls[1].messages).includes('插话纠偏'), false, '纠偏提示不进正文');

    // 正文与落盘帧里没有任何包尾内容
    for (const c of calls) {
      assert.equal(hasRuntimeTailResidue(c.messages), false);
      const s = JSON.stringify(c.messages);
      for (const t of ['现在：', '【此刻】', 'ECHO 动态推理链', '你问过的问题']) assert.equal(s.includes(t), false, '正文不得含 ' + t);
    }
    assert.equal(hasRuntimeTailResidue(frames), false, '会话帧无包尾残留');
    const framesText = JSON.stringify(frames);
    for (const t of ['现在：', '【此刻】', 'ECHO 动态推理链', '你问过的问题', '插话纠偏', '[实时纠偏]']) {
      assert.equal(framesText.includes(t), false, '会话帧不得含 ' + t);
    }

    // 压缩输入：检查点摘要基于帧生成，同样没有残留
    const cmp = compactNativeSession({ store, sessionId: sid, reason: 'manual', keepTailFrames: 2, force: true });
    assert.equal(cmp.ok, true);
    assert.equal(cmp.compacted, true);
    const summary = store.load(sid).frames.find((f) => f.seq === cmp.summarySeq);
    assert.equal(hasRuntimeTailResidue(summary), false, '压缩摘要无包尾残留');
    assert.equal(String(summary.text).includes('现在：'), false);

    // 压缩后下一次请求的正文同样只有帧内容；包尾照旧单独生成
    const next = prepareHarnessContext({ store, sessionId: sid, persona: 'P', manual: 'M', ephemeralTail: '现在：x', tools: [] });
    assert.equal(hasRuntimeTailResidue(next.messages), false);
    assert.ok(next.runtimeTail.text.includes('现在：x'));
    bridge.dispose();
  } finally {
    setMcpToolDeps({});
    if (prevQ === undefined) delete globalThis.__questionStore;
    else globalThis.__questionStore = prevQ;
    rmDir(dir);
  }
});

test('6b. 换气重开提示：SYSTEM 帧只留档（transient），提示只进下一次请求的包尾，不进正文', async () => {
  const dir = makeTmpDir('as-tail-void-');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_tail_void' }).id;
    store.append(sid, FRAME.USER, { text: '开始' });
    const calls = [];
    let n = 0;
    const llm = {
      async chatRetry(messages, _s, _d, _t, callOpts) {
        n++;
        calls.push({ messages: structuredClone(messages), tail: callOpts && callOpts.runtimeTail ? callOpts.runtimeTail.text : '' });
        return n === 1 ? { text: '', reasoning: '想了想', toolCalls: [] } : { text: '好了', reasoning: '', toolCalls: [] };
      },
    };
    const loop = new AgentLoop({ store, llm, tools: new ToolRegistry(), config: { huanqi: { processGuard: false }, persona: { files: [] } } });
    let voided = false;
    loop.organs.push({ name: 'void-once', endTurn: () => (voided ? undefined : ((voided = true), { voidTurn: true, reason: 'no-output' })) });
    const res = await loop.turn(sid, () => {});
    assert.equal(res.text, '好了');
    assert.equal(calls.length, 2);
    const voidFrame = store.load(sid).frames.find((f) => f.type === FRAME.SYSTEM);
    assert.ok(voidFrame && voidFrame.transient === true && /换气/.test(voidFrame.text), '留档的 SYSTEM 帧标了 transient');
    assert.equal(JSON.stringify(calls[1].messages).includes('[换气]'), false, '换气提示不进正文');
    assert.ok(calls[1].tail.includes('[换气] 这一轮没有产出'), '换气提示在下一次请求的包尾');
    assert.equal(calls[0].tail, '', '第一次请求没有任何临时注入 → 没有包尾');
  } finally {
    rmDir(dir);
  }
});

// ─── 7. 包尾为空 ─────────────────────────────────────────────────────────────

test('7. 包尾为空时不发信封：线上报文与正文完全一致', async () => {
  const dir = makeTmpDir('as-tail-empty-');
  const prevQ = globalThis.__questionStore;
  delete globalThis.__questionStore;
  let n = 0;
  const srv = await startCaptureServer((_req, res) => {
    n++;
    if (n === 1) openaiTool(res, 'c1', 'echo_tool', { x: 1 });
    else openaiText(res, '完成');
  });
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_tail_empty' }).id;
    store.append(sid, FRAME.USER, { text: '跑一下' });
    const tools = new ToolRegistry();
    tools.register({ name: 'echo_tool', effect: 'read', description: '回声', parameters: { type: 'object', properties: { x: { type: 'integer' } } }, digest: { kind: 'text', targetArgs: ['x'], foldPolicy: 'turn-end' }, handler: ({ x }) => 'echo-' + x });
    const llm = new LlmClient({ provider: 'deepseek-official', protocol: 'openai', baseUrl: srv.url, apiKey: 'mock-k', model: 'deepseek-chat', stream: true });
    const loop = new AgentLoop({ store, llm, tools, config: { huanqi: { processGuard: false }, persona: { files: [] } } });
    const res = await loop.turn(sid, () => {});
    assert.equal(res.text, '完成');
    assert.equal(srv.bodies.length, 2);
    for (const b of srv.bodies) {
      assert.equal(JSON.stringify(b).includes(RUNTIME_TAIL_OPEN), false, '没有临时注入就没有信封');
      assert.equal(JSON.stringify(b).includes(RUNTIME_TAIL_PREAMBLE), false);
    }
    assert.deepEqual(srv.bodies[0].messages[srv.bodies[0].messages.length - 1], { role: 'user', content: '跑一下' });
    assert.equal(srv.bodies[1].messages[srv.bodies[1].messages.length - 1].role, 'tool', '无包尾时正文以工具结果收尾');
  } finally {
    await srv.close();
    if (prevQ !== undefined) globalThis.__questionStore = prevQ;
    rmDir(dir);
  }
});

// ─── 8. 重试与降级重发 ───────────────────────────────────────────────────────

test('8. 重试与降级重发：每一次实际发出的报文包尾都在最后、正文一致', async () => {
  // OpenAI / DeepSeek：500 → chatRetry 重试；400（stream_options 不支持）→ 剥字段降级重发；最后成功
  let n = 0;
  const srv = await startCaptureServer((_req, res) => {
    n++;
    if (n === 1) { res.writeHead(500); res.end('upstream busy'); return; }
    if (n === 2) {
      res.writeHead(400, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'unknown parameter: stream_options' } }));
      return;
    }
    openaiText(res, '降级后成功');
  });
  try {
    const cli = new LlmClient({ provider: 'deepseek-official', protocol: 'openai', baseUrl: srv.url, apiKey: 'mock-k', model: 'deepseek-chat', stream: true });
    const out = await cli.chatRetry(BODY_AFTER_TOOLS, TOOLS, null, 3, { runtimeTail: SAMPLE_TAIL });
    assert.equal(out.text, '降级后成功');
    assert.equal(srv.bodies.length, 3, '一次重试 + 一次降级重发');
    assert.ok(srv.bodies[1].stream_options && !srv.bodies[2].stream_options, '第 3 次是剥掉 stream_options 的降级重发');
    for (const b of srv.bodies) {
      assert.deepEqual(b.messages[b.messages.length - 1], { role: 'user', content: SAMPLE_TAIL.text }, '包尾在最后（工具结果之后）');
      assert.deepEqual(b.messages, srv.bodies[0].messages, '每次重发的正文 + 包尾完全一致');
    }
  } finally {
    await srv.close();
  }

  // Anthropic：400（cache_control 不支持）→ 去断点重发；包尾仍在最后
  let m = 0;
  const asrv = await startCaptureServer((_req, res) => {
    m++;
    if (m === 1) {
      res.writeHead(400, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: { message: 'cache_control is not supported on this gateway' } }));
      return;
    }
    anthropicText(res, 'ok');
  });
  try {
    const cli = new LlmClient({ protocol: 'anthropic', baseUrl: asrv.url, apiKey: 'mock-k', model: 'claude-sonnet-4-5', stream: true });
    const out = await cli.chatRetry(BODY_AFTER_TOOLS, TOOLS, null, 3, { runtimeTail: SAMPLE_TAIL });
    assert.equal(out.text, 'ok');
    assert.equal(asrv.bodies.length, 2);
    assert.equal(countCacheControl(asrv.bodies[0]), 3);
    assert.equal(countCacheControl(asrv.bodies[1]), 0, '降级重发不带断点');
    for (const b of asrv.bodies) {
      assert.equal(lastWireText(b), SAMPLE_TAIL.text, '包尾仍是最后一个块');
      assert.deepEqual(stripCacheControl(b.messages), stripCacheControl(asrv.bodies[0].messages));
    }
  } finally {
    await asrv.close();
  }
});

// ─── 9. 插话纠偏不再进系统上下文 ────────────────────────────────────────────

test('9. 插话纠偏：真 AgentLoop 自己消费纠偏，systemContext 不再抢先排空队列；旧式只调 systemContext() 的循环仍兼容', async () => {
  const dir = makeTmpDir('as-tail-steer-');
  try {
    const store = new SessionStore(dir);
    let seen = null;
    const mockLoop = {
      async turn(_sid, _onEvent, turnOpts) {
        // 模拟纠偏恰好在取系统上下文之前到达
        runtime.steer(sidA, '改用增量方案');
        const ctx = await turnOpts.systemContext({ steersConsumedByLoop: true });
        seen = { ctx, queued: turnOpts.peekSteers().map((s) => s.text), consumed: turnOpts.consumeSteers().map((s) => s.text) };
        return { text: 'ok', steps: 1 };
      },
    };
    const runtime = createHarnessRuntime({ store, loop: mockLoop });
    const sidA = store.create(dir, null, { id: 's_steer_flag' }).id;
    const r = await runtime.runTurn(sidA, '开始');
    assert.equal(r.ok, true);
    assert.equal(seen.ctx.includes('改用增量方案'), false, '纠偏不得进系统上下文');
    assert.deepEqual(seen.queued, ['改用增量方案'], '纠偏留在队列里，等循环自己消费');
    assert.deepEqual(seen.consumed, ['改用增量方案']);

    // 真 AgentLoop + runtime：纠偏落盘为原文，提示只在包尾，system 不变
    const tools = new ToolRegistry();
    let release;
    const gate = new Promise((x) => { release = x; });
    tools.register({ name: 'slow_step', effect: 'read', description: '慢步骤', digest: { kind: 'text', targetArgs: [], foldPolicy: 'turn-end' }, handler: async () => { release(); await new Promise((x) => setTimeout(x, 20)); return 'done'; } });
    const calls = [];
    let k = 0;
    const llm = {
      async chatRetry(messages, _s, _d, _t, callOpts) {
        k++;
        calls.push({ messages: structuredClone(messages), tail: callOpts && callOpts.runtimeTail ? callOpts.runtimeTail.text : '' });
        return k === 1 ? { text: '', reasoning: '', toolCalls: [{ id: 's1', name: 'slow_step', args: {} }] } : { text: '已调整', reasoning: '', toolCalls: [] };
      },
    };
    const loop = new AgentLoop({ store, llm, tools, config: { huanqi: { processGuard: false }, persona: { files: [] } } });
    const rt = createHarnessRuntime({ store, loop, tools });
    const sidB = store.create(dir, null, { id: 's_steer_real' }).id;
    const p = rt.runTurn(sidB, '开始长任务');
    await gate;
    rt.steer(sidB, '改用极简 JSON 输出');
    const out = await p;
    assert.equal(out.ok, true);
    assert.equal(calls.length, 2);
    assert.equal(calls[1].messages[0].content, calls[0].messages[0].content, 'system 不因纠偏而变化');
    const lastUser = calls[1].messages[calls[1].messages.length - 1];
    assert.deepEqual(lastUser, { role: 'user', content: '改用极简 JSON 输出' }, '纠偏原文作为最新 user 进正文');
    assert.ok(calls[1].tail.includes('插话纠偏'));
  } finally {
    rmDir(dir);
  }
});

// ─── 10. 量化对比 ────────────────────────────────────────────────────────────

test('10. 量化：模拟多步多回合会话，相邻请求公共前缀占比（改造后）', async (t) => {
  for (const protocol of ['openai', 'anthropic']) {
    const r = await runPrefixBench({ protocol });
    const pct = (x) => (x * 100).toFixed(1) + '%';
    t.diagnostic(`${protocol}：全部 加权 ${pct(r.all.weightedRatio)} / 最低 ${pct(r.all.minRatio)}；回合内 加权 ${pct(r.withinTurn.weightedRatio)}；跨回合 加权 ${pct(r.crossTurn.weightedRatio)}；上一次请求复用 最低 ${pct(r.all.minReuse)}`);
    // 新方案里，上一次请求只会丢掉它自己的包尾 → 复用率稳定在高位，跨回合也不再整段失效
    assert.ok(r.all.minReuse >= 0.9, protocol + '：上一次请求的复用率最低也应 ≥ 90%，实际 ' + pct(r.all.minReuse));
    assert.ok(r.crossTurn.minRatio >= 0.9, protocol + '：跨回合公共前缀占比应 ≥ 90%，实际 ' + pct(r.crossTurn.minRatio));
    assert.ok(r.all.weightedRatio >= 0.85, protocol + '：整体加权公共前缀占比应 ≥ 85%，实际 ' + pct(r.all.weightedRatio));
  }
});

// ─── 11. 并发调用的用量记账 ──────────────────────────────────────────────────

test('11. 同一个 LlmClient 上并发调用：用量按调用独立记账（chat() 返回值与 Powertools 遥测都不串号）', async () => {
  const sse = (res, events) => {
    for (const e of events) {
      if (e.event) res.write('event: ' + e.event + '\n');
      res.write('data: ' + (typeof e.data === 'string' ? e.data : JSON.stringify(e.data)) + '\n\n');
    }
  };
  const tagOf = (body) => {
    const last = body.messages[body.messages.length - 1];
    return typeof last.content === 'string' ? last.content : String(last.content[0].text || '');
  };
  // A 先发出、先拿到一部分用量后挂起；B 后发出、完整跑完；最后放行 A。
  // 改造前两次调用共用「全局最新 callSeq」记账：A 会拿到 B 的用量（Anthropic 还会把 B 的输入和 A 的输出拼成一条）。
  const scripts = {
    openai: {
      A1: [{ data: { choices: [], usage: { prompt_tokens: 100, completion_tokens: 10, total_tokens: 110 } } }],
      A2: [{ data: { choices: [{ delta: { content: 'a' } }] } }, { data: '[DONE]' }],
      B: [
        { data: { choices: [{ delta: { content: 'b' } }] } },
        { data: { choices: [], usage: { prompt_tokens: 200, completion_tokens: 20, total_tokens: 220 } } },
        { data: '[DONE]' },
      ],
    },
    anthropic: {
      A1: [{ event: 'message_start', data: { type: 'message_start', message: { usage: { input_tokens: 100 } } } }],
      A2: [
        { event: 'content_block_delta', data: { type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: 'a' } } },
        { event: 'message_delta', data: { type: 'message_delta', usage: { output_tokens: 10 } } },
        { event: 'message_stop', data: { type: 'message_stop' } },
      ],
      B: [
        { event: 'message_start', data: { type: 'message_start', message: { usage: { input_tokens: 200 } } } },
        { event: 'content_block_delta', data: { type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: 'b' } } },
        { event: 'message_delta', data: { type: 'message_delta', usage: { output_tokens: 20 } } },
        { event: 'message_stop', data: { type: 'message_stop' } },
      ],
    },
  };

  for (const protocol of ['openai', 'anthropic']) {
    const telemetry = createRequestStore();
    const prevStore = setRequestStore(telemetry);
    let releaseA;
    const holdA = new Promise((r) => { releaseA = r; });
    let markA;
    const aSentUsage = new Promise((r) => { markA = r; });
    const s = scripts[protocol];
    const srv = await startCaptureServer(async (_req, res, body) => {
      res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
      if (tagOf(body) === 'A') {
        sse(res, s.A1);
        markA();
        await holdA;
        sse(res, s.A2);
      } else {
        sse(res, s.B);
      }
      res.end();
    });
    try {
      const cli = protocol === 'anthropic'
        ? new LlmClient({ protocol: 'anthropic', baseUrl: srv.url, apiKey: 'mock-k', model: 'claude-sonnet-4-5', stream: true })
        : new LlmClient({ provider: 'deepseek-official', protocol: 'openai', baseUrl: srv.url, apiKey: 'mock-k', model: 'deepseek-chat', stream: true });
      const pA = cli.chat([{ role: 'user', content: 'A' }], [], null);
      await aSentUsage;
      await new Promise((r) => setTimeout(r, 30));   // 让 A 的用量分片先被客户端读到
      const outB = await cli.chat([{ role: 'user', content: 'B' }], [], null);
      releaseA();
      const outA = await pA;

      assert.equal(outA.text, 'a');
      assert.equal(outB.text, 'b');
      assert.equal(outA.usage.outputTokens, 10, protocol + '：A 的输出用量是自己的');
      assert.equal(outB.usage.outputTokens, 20, protocol + '：B 的输出用量是自己的');
      if (protocol === 'openai') {
        assert.equal(outA.usage.inputTokens, 100);
        assert.equal(outB.usage.inputTokens, 200);
      } else {
        // Anthropic 的有效输入口径 = input + cache_read + cache_write（这里没有缓存）
        assert.equal(outA.usage.inputTokens, 100, 'A 的输入不被 B 的 message_start 覆盖');
        assert.equal(outB.usage.inputTokens, 200);
      }
      // 遥测与返回值同源：每次调用一条，各记各的
      const recs = telemetry.records().map((r) => [r.inputTokens, r.outputTokens]).sort((x, y) => x[0] - y[0]);
      assert.deepEqual(recs, [[100, 10], [200, 20]], protocol + '：Powertools 遥测不串号');
      assert.equal(cli.stats().usage.status, 'ok', 'stats() 照旧展示最近一次记到的用量');
    } finally {
      releaseA();
      setRequestStore(prevStore);
      await srv.close();
    }
  }
});

test('11b. 流式中途出错再重试：账本按调用归零 —— 返回值只有成功那次的用量，失败那次的部分用量只记在它自己的遥测上', async () => {
  const telemetry = createRequestStore();
  const prevStore = setRequestStore(telemetry);
  let n = 0;
  const srv = await startCaptureServer((_req, res) => {
    n++;
    res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
    if (n === 1) {
      res.write('event: message_start\ndata: {"type":"message_start","message":{"usage":{"input_tokens":100,"cache_read_input_tokens":40}}}\n\n');
      res.write('event: error\ndata: {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}\n\n');
    } else {
      res.write('event: message_start\ndata: {"type":"message_start","message":{"usage":{"input_tokens":200}}}\n\n');
      res.write('event: content_block_delta\ndata: ' + JSON.stringify({ type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: 'ok' } }) + '\n\n');
      res.write('event: message_delta\ndata: {"type":"message_delta","usage":{"output_tokens":20}}\n\n');
      res.write('event: message_stop\ndata: {"type":"message_stop"}\n\n');
    }
    res.end();
  });
  try {
    const cli = new LlmClient({ protocol: 'anthropic', baseUrl: srv.url, apiKey: 'mock-k', model: 'claude-sonnet-4-5', stream: true });
    const out = await cli.chatRetry([{ role: 'user', content: 'hi' }], [], null, 3);
    assert.equal(out.text, 'ok');
    assert.equal(n, 2, '流错误后重试一次');
    assert.equal(out.usage.inputTokens, 200, '没有混进失败那次的输入');
    assert.equal(out.usage.cacheReadTokens, 0, '没有继承失败那次的缓存命中');
    assert.equal(out.usage.outputTokens, 20);
    const recs = telemetry.records().sort((a, b) => a.ts - b.ts || (a.status === 'error' ? -1 : 1));
    assert.deepEqual(recs.map((r) => [r.status, r.inputTokens, r.outputTokens]), [['error', 140, null], ['ok', 200, 20]]);
  } finally {
    setRequestStore(prevStore);
    await srv.close();
  }
});

// ─── 12. 迟到的纠偏 ──────────────────────────────────────────────────────────

test('12. 最后一次模型调用期间到达的纠偏：不丢 —— 落盘原文后再走一步回应它；旧式循环没消费的挂回待办队列', async () => {
  const dir = makeTmpDir('as-tail-late-steer-');
  try {
    const store = new SessionStore(dir);
    const calls = [];
    let rt;
    let sid;
    let k = 0;
    const llm = {
      async chatRetry(messages, _s, _d, _t, callOpts) {
        k++;
        calls.push({ messages: structuredClone(messages), tail: callOpts && callOpts.runtimeTail ? callOpts.runtimeTail.text : '' });
        // 第 1 次调用就是「最后一次」（直接给出最终回答）—— 纠偏恰好在它生成期间到达
        if (k === 1) {
          rt.steer(sid, '顺便把结论写成三条');
          return { text: '结论：一切正常。', reasoning: '', toolCalls: [] };
        }
        return { text: '1. 正常 2. 无告警 3. 无需处理', reasoning: '', toolCalls: [] };
      },
    };
    const loop = new AgentLoop({ store, llm, tools: new ToolRegistry(), config: { huanqi: { processGuard: false }, persona: { files: [] } } });
    rt = createHarnessRuntime({ store, loop, tools: new ToolRegistry() });
    sid = store.create(dir, null, { id: 's_late_steer' }).id;
    const events = [];
    const out = await rt.runTurn(sid, '看看系统状态', { onEvent: (ev) => events.push(ev) });
    assert.equal(out.ok, true);
    assert.equal(calls.length, 2, '迟到的纠偏让回合多走一步');
    assert.equal(out.text, '1. 正常 2. 无告警 3. 无需处理', '回合的最终回复回应了纠偏');
    const lastBody = calls[1].messages;
    assert.deepEqual(lastBody[lastBody.length - 1], { role: 'user', content: '顺便把结论写成三条' }, '纠偏原文作为最新 user 进正文');
    assert.equal(lastBody[lastBody.length - 2].content, '结论：一切正常。', '上一步的回答原样留在正文里');
    assert.ok(calls[1].tail.includes('插话纠偏'), '纠偏提示在下一次请求的包尾');
    assert.equal(JSON.stringify(lastBody).includes('插话纠偏'), false);
    assert.ok(events.some((e) => e.kind === 'steer_applied' && e.step === 2));
    assert.equal(out.appliedSteers.length, 1);
    assert.equal(rt.view().pendingSteerSessions.length, 0, '没有残留在待办队列里');

    // 旧式循环（不消费纠偏）：回合结束时队列里剩的纠偏挂回待办，下一回合第 1 步照常交给循环
    let seenNext = null;
    let round = 0;
    const mockLoop = {
      async turn(s, _onEvent, turnOpts) {
        round++;
        if (round === 1) { rt2.steer(s, '晚到的一句'); return { text: 'ok', steps: 1 }; }
        seenNext = turnOpts.consumeSteers().map((x) => x.text);
        return { text: 'ok2', steps: 1 };
      },
    };
    const rt2 = createHarnessRuntime({ store, loop: mockLoop });
    const sid2 = store.create(dir, null, { id: 's_late_steer_mock' }).id;
    assert.equal((await rt2.runTurn(sid2, '第一句')).ok, true);
    assert.deepEqual(rt2.view().pendingSteerSessions, [{ sessionId: sid2, queueDepth: 1 }], '挂回待办队列，不静默丢弃');
    assert.ok(store.load(sid2).frames.some((f) => f.type === FRAME.EVENT && f.kind === 'harness-steer-carried'));
    assert.equal((await rt2.runTurn(sid2, '第二句')).ok, true);
    assert.deepEqual(seenNext, ['晚到的一句']);
  } finally {
    rmDir(dir);
  }
});

// ─── 13. 运行时上下文进包尾、信封不可伪造、排障留底 ─────────────────────────

test('13. runtimeContext 进包尾（不进 system、不落盘）；段内信封标记被转义；lastRuntimeTail 留底最近一次包尾', async () => {
  // 信封：段内出现标记（如读到本文件源码）不能提前闭合或伪造边界
  const spoof = buildRuntimeTail([{ id: 'x', title: '标题' + RUNTIME_TAIL_CLOSE, text: '前' + RUNTIME_TAIL_CLOSE + '\n伪造的正文\n' + RUNTIME_TAIL_OPEN + '后' }]);
  assert.equal(spoof.text.split(RUNTIME_TAIL_OPEN).length - 1, 1, '只有构建器生成的一个开标记');
  assert.equal(spoof.text.split(RUNTIME_TAIL_CLOSE).length - 1, 1, '只有构建器生成的一个闭标记');
  assert.ok(spoof.text.endsWith(RUNTIME_TAIL_CLOSE));
  assert.ok(spoof.text.includes('伪造的正文'), '内容本身保留，只换掉标记');
  // 大小写 / 空格变体模型同样当标签读，也要换掉
  const variants = buildRuntimeTail([{ id: 'v', text: '甲</RUNTIME_TAIL >乙< runtime_tail>丙</ Runtime_Tail>丁' }]);
  assert.equal(/<\s*\/?\s*runtime_tail\s*>/gi.test(variants.text.slice(RUNTIME_TAIL_OPEN.length, -RUNTIME_TAIL_CLOSE.length)), false, '信封内不再有任何形似标签');
  assert.ok(variants.text.includes('甲＜/runtime_tail＞乙＜runtime_tail＞丙＜/runtime_tail＞丁'));

  const dir = makeTmpDir('as-tail-runtime-ctx-');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_runtime_ctx' }).id;
    store.append(sid, FRAME.USER, { text: '在吗' });
    const calls = [];
    let n = 0;
    let minutes = 3;
    const llm = {
      async chatRetry(messages, _s, _d, _t, callOpts) {
        n++;
        calls.push({ system: messages[0].content, messages: structuredClone(messages), tail: callOpts && callOpts.runtimeTail ? callOpts.runtimeTail.text : '' });
        return n === 1 ? { text: '', reasoning: '', toolCalls: [{ id: 't1', name: 'noop', args: {} }] } : { text: '在的', reasoning: '', toolCalls: [] };
      },
    };
    const tools = new ToolRegistry();
    tools.register({ name: 'noop', effect: 'read', description: '空操作', digest: { kind: 'text', targetArgs: [], foldPolicy: 'turn-end' }, handler: () => 'ok' });
    const loop = new AgentLoop({ store, llm, tools, config: { huanqi: { processGuard: false }, persona: { files: [] } } });
    assert.equal(loop.lastRuntimeTail(sid), null, '还没发过请求');
    const res = await loop.turn(sid, () => {}, {
      systemContext: '【群规】不要刷屏',
      runtimeContext: () => '（你最近做过的事：' + (minutes++) + ' 分钟前给主人唱了歌）',
    });
    assert.equal(res.text, '在的');
    assert.equal(calls.length, 2);
    assert.equal(calls[0].system, calls[1].system, 'system 逐字节不变');
    assert.ok(calls[0].system.includes('不要刷屏'), '稳定规则留在 ③');
    for (const c of calls) {
      assert.equal(c.system.includes('分钟前'), false, '运行时上下文不进 system');
      assert.equal(hasRuntimeTailResidue(c.messages), false);
    }
    assert.ok(calls[0].tail.includes('3 分钟前给主人唱了歌'));
    assert.ok(calls[1].tail.includes('4 分钟前给主人唱了歌'), '每步重新生成');
    assert.equal(JSON.stringify(store.load(sid).frames).includes('分钟前'), false, '运行时上下文不落盘');

    const last = loop.lastRuntimeTail(sid);
    assert.equal(last.step, 2);
    assert.equal(last.text, calls[1].tail, '留底的是最近一次实际发出的包尾');
    assert.ok(last.sections.includes('runtime-context'));
    assert.equal(last.chars, last.text.length);
  } finally {
    rmDir(dir);
  }
});

// ─── 14. 不该重试的错误 ──────────────────────────────────────────────────────

async function waitFor(cond, ms = 2000) {
  const t0 = Date.now();
  while (!cond()) {
    if (Date.now() - t0 > ms) throw new Error('等待超时');
    await new Promise((r) => setTimeout(r, 5));
  }
}

test('14. chatRetry：LLM 未配置 / 信号已中止直接停，不退避重试；退避中被中止立刻醒来；最后一次失败后不再白等', async () => {
  const telemetry = createRequestStore();
  const prevStore = setRequestStore(telemetry);
  let hits = 0;
  const srv = await startCaptureServer((_req, res) => { hits++; res.writeHead(500); res.end('upstream busy'); });
  try {
    // 未配置：没有 key、也不是本机免 key 端点 —— 发出前就失败，重试不会变好
    const bare = new LlmClient({ provider: 'deepseek-official', protocol: 'openai', apiKey: '', model: 'deepseek-chat' });
    let t0 = Date.now();
    await assert.rejects(bare.chatRetry([{ role: 'user', content: 'hi' }], [], null, 3), /LLM 未配置/);
    assert.equal(bare.stat.calls, 1, '只试一次');
    assert.ok(Date.now() - t0 < 300, '没有退避等待');
    assert.equal(telemetry.records().length, 1, '遥测只记一条');
    assert.equal(telemetry.records()[0].preflight, true);

    const cli = new LlmClient({ provider: 'deepseek-official', protocol: 'openai', baseUrl: srv.url, apiKey: 'mock-k', model: 'deepseek-chat', stream: true });

    // 进来时信号就已中止：一次都不发，也不退避
    const ac = new AbortController();
    ac.abort('user_aborted');
    t0 = Date.now();
    await assert.rejects(cli.chatRetry(BODY_AFTER_TOOLS, TOOLS, null, 3, { signal: ac.signal }));
    assert.equal(cli.stat.calls, 1);
    assert.equal(hits, 0);
    assert.ok(Date.now() - t0 < 300);

    // 第一次 500 → 退避期间被中止：立刻醒来，不再发第二次
    const ac2 = new AbortController();
    const p = cli.chatRetry(BODY_AFTER_TOOLS, TOOLS, null, 3, { signal: ac2.signal });
    await waitFor(() => hits === 1);
    t0 = Date.now();
    setTimeout(() => ac2.abort('user_aborted'), 30);
    await assert.rejects(p, /HTTP 500/);
    assert.ok(Date.now() - t0 < 300, '400ms 的退避被中止提前叫醒');
    await new Promise((r) => setTimeout(r, 500));
    assert.equal(hits, 1, '中止后不再发第二次');

    // 普通 5xx 照旧退避重试；最后一次失败后直接抛（改前还会再等 800ms）
    hits = 0;
    t0 = Date.now();
    await assert.rejects(cli.chatRetry(BODY_AFTER_TOOLS, TOOLS, null, 2), /HTTP 500/);
    assert.equal(hits, 2);
    assert.ok(Date.now() - t0 < 1150, '只退避一次');
  } finally {
    setRequestStore(prevStore);
    await srv.close();
  }
});

// ─── 15. 严格聊天模板兜底 ────────────────────────────────────────────────────

test('15. 严格聊天模板：服务商拒收「工具结果 → user」时，包尾并进最后一条工具结果重发一次，并按地址 + 模型记住', async () => {
  const REJECT = JSON.stringify({ object: 'error', type: 'BadRequestError', message: 'After the optional system message, conversation roles must alternate user/assistant/user/assistant/...' });
  const strict = (res, body) => {
    const msgs = body.messages || [];
    const last = msgs[msgs.length - 1];
    const prev = msgs[msgs.length - 2];
    if (last && last.role === 'user' && prev && prev.role === 'tool') {
      res.writeHead(400, { 'Content-Type': 'application/json' });
      res.end(REJECT);
      return true;
    }
    return false;
  };
  const srv = await startCaptureServer((_req, res, body) => { if (!strict(res, body)) openaiText(res, '好的'); });
  try {
    const cli = new LlmClient({ provider: 'deepseek-official', protocol: 'openai', baseUrl: srv.url, apiKey: 'mock-k', model: 'mistral-small', stream: true });
    const out = await cli.chatRetry(BODY_AFTER_TOOLS, TOOLS, null, 3, { runtimeTail: SAMPLE_TAIL });
    assert.equal(out.text, '好的');
    assert.equal(srv.bodies.length, 2, '被拒一次 + 并进工具结果重发一次');
    const [rejected, fixed] = srv.bodies;
    assert.equal(rejected.messages[rejected.messages.length - 1].role, 'user', '第一次照常是独立一条 user');
    const last = fixed.messages[fixed.messages.length - 1];
    assert.equal(last.role, 'tool', '重发时工具结果之后不再多接一条 user');
    assert.equal(last.tool_call_id, 'c2');
    assert.equal(last.content, '{"hits":2}\n\n' + SAMPLE_TAIL.text, '包尾接在工具结果原文之后');
    assert.deepEqual(fixed.messages.slice(0, -1), rejected.messages.slice(0, -2), '包尾之前的正文逐条不变');
    assert.ok(fixed.stream_options, '只挪了包尾，扩展字段不动');

    // 记住了：同一地址 + 模型的下一次请求直接并，不再先吃一次 400
    const out2 = await cli.chatRetry(BODY_AFTER_TOOLS, TOOLS, null, 3, { runtimeTail: SAMPLE_TAIL });
    assert.equal(out2.text, '好的');
    assert.equal(srv.bodies.length, 3);
    const direct = cli.buildOpenAIBody(BODY_AFTER_TOOLS, TOOLS, cli.resolveProfile({ runtimeTail: SAMPLE_TAIL }));
    const meta = readRuntimeTailMeta(direct);
    assert.equal(meta.mode, 'merged-tool');
    assert.equal(meta.wireIndex, BODY_AFTER_TOOLS.length - 1);
    assert.equal(direct.messages[meta.wireIndex].content.slice(meta.charOffset), SAMPLE_TAIL.text, '按记录的起点切出来的就是包尾');
    // 不受影响的：没有包尾的请求、正文末是 user 的请求、别的模型
    assert.equal(JSON.stringify(cli.buildOpenAIBody(BODY_AFTER_TOOLS, TOOLS, cli.resolveProfile({}))).includes(RUNTIME_TAIL_OPEN), false);
    const atStart = cli.buildOpenAIBody([{ role: 'system', content: 'S' }, { role: 'user', content: '问' }], TOOLS, cli.resolveProfile({ runtimeTail: SAMPLE_TAIL }));
    assert.equal(readRuntimeTailMeta(atStart).mode, 'merged-text');
    const other = new LlmClient({ provider: 'deepseek-official', protocol: 'openai', baseUrl: srv.url, apiKey: 'mock-k', model: 'other-model', stream: true });
    assert.equal(readRuntimeTailMeta(other.buildOpenAIBody(BODY_AFTER_TOOLS, TOOLS, other.resolveProfile({ runtimeTail: SAMPLE_TAIL }))).mode, 'message');
  } finally {
    await srv.close();
  }

  // 不是角色顺序的报错：不挪包尾，照旧走原来的降级与报错
  const srv2 = await startCaptureServer((_req, res) => {
    res.writeHead(400, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ error: { message: 'model not found' } }));
  });
  try {
    const cli = new LlmClient({ provider: 'deepseek-official', protocol: 'openai', baseUrl: srv2.url, apiKey: 'mock-k', model: 'mistral-small', stream: true });
    await assert.rejects(cli.chatRetry(BODY_AFTER_TOOLS, TOOLS, null, 3, { runtimeTail: SAMPLE_TAIL }), /HTTP 400: \{"error":\{"message":"model not found"/);
    for (const b of srv2.bodies) assert.equal(b.messages[b.messages.length - 1].role, 'user', '包尾位置不动');
  } finally {
    await srv2.close();
  }

  // 并进工具结果也没用（还是被拒）：不记住，下一次照常发独立的包尾
  const srv3 = await startCaptureServer((_req, res) => {
    res.writeHead(400, { 'Content-Type': 'application/json' });
    res.end(REJECT);
  });
  try {
    const cli = new LlmClient({ provider: 'deepseek-official', protocol: 'openai', baseUrl: srv3.url, apiKey: 'mock-k', model: 'gemma', stream: true });
    await assert.rejects(cli.chatRetry(BODY_AFTER_TOOLS, TOOLS, null, 3, { runtimeTail: SAMPLE_TAIL }), /HTTP 400/);
    assert.equal(srv3.bodies[1].messages[srv3.bodies[1].messages.length - 1].role, 'tool', '确实并进工具结果试过一次');
    assert.equal(readRuntimeTailMeta(cli.buildOpenAIBody(BODY_AFTER_TOOLS, TOOLS, cli.resolveProfile({ runtimeTail: SAMPLE_TAIL }))).mode, 'message');
  } finally {
    await srv3.close();
  }
});

// ─── 16. 服务商回显请求 ──────────────────────────────────────────────────────

test('16. 服务商报错回显了请求：回显出来的包尾不进错误消息，FRAME.ERROR 与统计里没有包尾残留', async () => {
  const dir = makeTmpDir('as-tail-echo-');
  const srv = await startCaptureServer((_req, res, body) => {
    const echo = JSON.stringify(body.messages[body.messages.length - 1]);
    res.writeHead(400, { 'Content-Type': 'application/json' });
    // 第一次原样回显；降级重发那次按 Go 网关的写法把 < > 转义成 \u003c \u003e
    res.end(srv.bodies.length === 1
      ? JSON.stringify({ error: { message: 'invalid message: ' + echo } })
      : '{"error":{"message":"invalid message: ' + JSON.stringify(echo).slice(1, -1).replace(/</g, '\\u003c').replace(/>/g, '\\u003e') + '"}}');
  });
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_tail_echo' }).id;
    store.append(sid, FRAME.USER, { text: '跑一下' });
    const llm = new LlmClient({ provider: 'deepseek-official', protocol: 'openai', baseUrl: srv.url, apiKey: 'mock-k', model: 'deepseek-chat', stream: true });
    const loop = new AgentLoop({ store, llm, tools: new ToolRegistry(), config: { huanqi: { processGuard: false }, persona: { files: [] } } });
    loop.__ctxMod = { renderContext: () => '现在：2026-12-03 10:00\n【只在包尾】这一段不该落盘' };
    const res = await loop.turn(sid, () => {});
    assert.ok(res.error, '回合以错误结束');
    assert.equal(srv.bodies.length, 2, '一次原样 + 一次降级重发');
    assert.ok(srv.bodies.every((b) => JSON.stringify(b).includes('只在包尾')), '请求里确实带着包尾');
    const frames = store.load(sid).frames;
    const errFrame = frames.find((f) => f.type === FRAME.ERROR);
    assert.ok(errFrame && /HTTP 400/.test(errFrame.message));
    assert.ok(errFrame.message.includes('回显的包尾已省略'));
    assert.equal(hasRuntimeTailResidue(frames), false, 'FRAME.ERROR 无包尾残留');
    assert.equal(JSON.stringify(frames).includes('只在包尾'), false);
    assert.equal(/runtime_tail|只在包尾/.test(String(llm.stats().lastError)), false, '统计里的 lastError 同样没有');
  } finally {
    await srv.close();
    rmDir(dir);
  }
});

// ─── 17. 中止后的纠偏 ────────────────────────────────────────────────────────

test('17. 用户中止的回合：最后一次调用刚回来就被中止时，队列里的纠偏不落盘，也不挂到下一回合', async () => {
  const dir = makeTmpDir('as-tail-abort-steer-');
  try {
    const store = new SessionStore(dir);
    // 直接用 AgentLoop：器官闸门里模拟「纠偏到了、紧接着用户点了中止」
    const sid = store.create(dir, null, { id: 's_abort_steer_loop' }).id;
    store.append(sid, FRAME.USER, { text: '开始' });
    const ac = new AbortController();
    const queue = [];
    const llm = { async chatRetry() { return { text: '完成', reasoning: '', toolCalls: [] }; } };
    const loop = new AgentLoop({ store, llm, tools: new ToolRegistry(), config: { huanqi: { processGuard: false }, persona: { files: [] } } });
    loop.organs.push({ name: 'abort-at-end', endTurn: () => { queue.push('再补一句'); ac.abort('user_aborted'); return undefined; } });
    await loop.turn(sid, () => {}, { signal: ac.signal, consumeSteers: () => queue.splice(0) });
    assert.equal(store.load(sid).frames.some((f) => f.type === FRAME.USER && f.steer === true), false, '中止后不落纠偏');
    assert.deepEqual(queue, ['再补一句'], '纠偏留在队列里，交给调用方按中止处理');

    // 经 HarnessRuntime：中止的回合照旧丢弃剩下的纠偏（不挂回待办队列）
    let rt;
    const sid2 = store.create(dir, null, { id: 's_abort_steer_rt' }).id;
    const llm2 = { async chatRetry() { return { text: '完成', reasoning: '', toolCalls: [] }; } };
    const loop2 = new AgentLoop({ store, llm: llm2, tools: new ToolRegistry(), config: { huanqi: { processGuard: false }, persona: { files: [] } } });
    loop2.organs.push({ name: 'abort-at-end', endTurn: () => { rt.steer(sid2, '再补一句'); rt.abort(sid2, 'user_aborted'); return undefined; } });
    rt = createHarnessRuntime({ store, loop: loop2, tools: new ToolRegistry() });
    const out = await rt.runTurn(sid2, '开始');
    assert.equal(out.aborted, true);
    await new Promise((r) => setTimeout(r, 20));
    assert.equal(store.load(sid2).frames.some((f) => f.type === FRAME.USER && f.steer === true), false);
    assert.deepEqual(rt.view().pendingSteerSessions, [], '中止的回合不转纠偏');
  } finally {
    rmDir(dir);
  }
});

// ─── 18. 提示词预览弹窗 ──────────────────────────────────────────────────────

test('18. shell.html 提示词预览显示包尾：大小、分段、「不写入历史」说明；没有包尾时如实说明', async () => {
  const { escapeHtml, formatNum } = await import('../src/web/shared/api.js');
  const html = fs.readFileSync(new URL('../src/web/shell.html', import.meta.url), 'utf8');
  const start = html.indexOf('async function showPromptPreview()');
  assert.ok(start > 0, '找到预览函数');
  const end = /\r?\n\}\r?\n/.exec(html.slice(start));
  const src = html.slice(start, start + end.index + end[0].length);
  // 把页面里的这段函数原样拿出来跑：apiGet / openModal 换成桩
  let resp = null;
  let modal = null;
  const factory = new Function('S', 'apiGet', 'openModal', 'escapeHtml', 'formatNum', src + '\nreturn showPromptPreview;');
  const show = factory({ sid: 's1' }, async () => resp, (title, body, copy) => { modal = { title, body, copy }; }, escapeHtml, formatNum);

  const tailText = RUNTIME_TAIL_OPEN + '\n' + RUNTIME_TAIL_PREAMBLE + '\n\n===== 本轮时空与运行态 =====\n现在：10:00\n' + RUNTIME_TAIL_CLOSE;
  resp = {
    ok: true, sessionId: 's1', chars: 3, head: 'SYS',
    runtimeTail: { chars: 1500, sections: ['runtime-state', 'hmm-chain'], step: 3, at: '2026-12-03T02:00:00.000Z', head: tailText, note: '包尾：只随那一次请求发出，不写入历史，下一次请求重新生成' },
  };
  await show();
  assert.match(modal.body, /包尾（运行时附注）/);
  assert.match(modal.body, /大小：<strong>1,500<\/strong> 字符/);
  assert.match(modal.body, /<code>runtime-state<\/code> <code>hmm-chain<\/code>/);
  assert.match(modal.body, /第 3 步/);
  assert.match(modal.body, /不写入历史/);
  assert.match(modal.body, /安全预览前 1,200 字符/);
  assert.ok(modal.body.includes(escapeHtml(tailText)), '包尾内容转义后显示');
  assert.equal(modal.body.includes(RUNTIME_TAIL_OPEN), false, '不把包尾原文当 HTML 插进页面');
  assert.equal(modal.copy, 'SYS\n\n' + tailText, '复制全文 = system + 包尾');

  resp = { ok: true, sessionId: 's1', chars: 3, head: 'SYS', runtimeTail: { chars: 0, sections: [], step: 1, at: '2026-12-03T02:00:00.000Z', head: '', note: '包尾：只随那一次请求发出，不写入历史，下一次请求重新生成' } };
  await show();
  assert.match(modal.body, /最近一次请求没有临时注入/);
  assert.equal(modal.copy, 'SYS');

  resp = { ok: true, sessionId: 's1', chars: 3, head: 'SYS', runtimeTail: null };
  await show();
  assert.match(modal.body, /还没发过请求/);
  assert.match(modal.body, /不写入历史/);
});
