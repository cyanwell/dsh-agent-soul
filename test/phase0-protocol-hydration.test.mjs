import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

import {
  LlmClient,
  toOpenAIMessages,
  toAnthropicMessages,
  toGeminiRequest,
} from '../src/llm/client.mjs';
import {
  FRAME,
  ATTACHMENT_ID_RE,
  MAX_ATTACHMENT_REF_BYTES,
  ALLOWED_ATTACHMENT_KINDS,
  sanitizeAttachmentRef,
  sanitizeAttachmentRefs,
  makeFrame,
  extractText,
} from '../src/session/frame.mjs';
import { SessionStore } from '../src/session/store.mjs';
import {
  selectActiveWindowFrames,
  framesToDialogWithMeta,
  assembleSixSlotMessages,
  prepareHarnessContext,
  compactNativeSession,
  computePrefixFingerprint,
  analyzePrefixCacheStability,
} from '../src/agent/context-manager.mjs';

function makeTmpDir(tag) {
  return fs.mkdtempSync(path.join(os.tmpdir(), `phase0-proto-${tag}-`));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function startMockHttp(handler) {
  return new Promise((resolve, reject) => {
    const bodies = [];
    const srv = http.createServer(async (req, res) => {
      let raw = '';
      for await (const chunk of req) raw += chunk;
      let body = {};
      try { body = JSON.parse(raw || '{}'); } catch { body = {}; }
      bodies.push(body);
      handler(req, res, body, bodies.length - 1);
    });
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      resolve({
        url: `http://127.0.0.1:${srv.address().port}`,
        bodies,
        close: () => {
          srv.closeAllConnections?.();
          return new Promise((r) => srv.close(() => r()));
        },
      });
    });
  });
}

function makeFakePng(seed, totalBytes = 64) {
  const buf = Buffer.alloc(Math.max(16, totalBytes), seed & 0xff);
  buf[0] = 0x89;
  buf[1] = 0x50;
  buf[2] = 0x4e;
  buf[3] = 0x47;
  buf[4] = 0x0d;
  buf[5] = 0x0a;
  buf[6] = 0x1a;
  buf[7] = 0x0a;
  buf[8] = seed & 0xff;
  buf[9] = (seed >> 8) & 0xff;
  return buf;
}

function stagePngToDir(attachmentsDir, buf, filename = 'shot.png') {
  fs.mkdirSync(attachmentsDir, { recursive: true });
  const sha256 = crypto.createHash('sha256').update(buf).digest('hex');
  const id = `att_${sha256.slice(0, 16)}`;
  fs.writeFileSync(path.join(attachmentsDir, `${id}.bin`), buf);
  const ref = {
    id,
    sha256,
    mime: 'image/png',
    bytes: buf.length,
    kind: 'image',
    filename,
  };
  fs.writeFileSync(path.join(attachmentsDir, `${id}.meta.json`), JSON.stringify(ref), 'utf8');
  return ref;
}

// ─── 1. src/llm/client.mjs ───────────────────────────────────────────────────

test('1a. client.mjs DeepSeek off sends thinking:disabled + reasoning_effort:none; fixed reasoner skips both; other providers unaffected', () => {
  const sampleMsgs = [
    { role: 'system', content: '你是测试助手。' },
    { role: 'user', content: '你好呀' },
  ];

  const dsCli = new LlmClient({
    provider: 'deepseek-official',
    protocol: 'openai',
    baseUrl: 'https://api.deepseek.com/v1',
    apiKey: 'mock-key',
    model: 'deepseek-v4.1-flash',
    stream: true,
  });

  // DeepSeek 非固定推理模型 off：双发 thinking:disabled + reasoning_effort:'none'
  const offBody = dsCli.buildOpenAIBody(sampleMsgs, [], dsCli.resolveProfile({ reasoningEffort: 'off' }));
  assert.deepEqual(offBody.thinking, { type: 'disabled' });
  assert.equal(offBody.reasoning_effort, 'none');

  const chatOffBody = dsCli.buildOpenAIBody(sampleMsgs, [], dsCli.resolveProfile({ model: 'deepseek-chat', reasoningEffort: 'off' }));
  assert.deepEqual(chatOffBody.thinking, { type: 'disabled' });
  assert.equal(chatOffBody.reasoning_effort, 'none');

  // DeepSeek 非 V4/Flash 开启思考：thinking:enabled，不发 reasoning_effort
  for (const eff of ['low', 'medium', 'high', 'max']) {
    const onBody = dsCli.buildOpenAIBody(sampleMsgs, [], dsCli.resolveProfile({ model: 'deepseek-chat', reasoningEffort: eff }));
    assert.deepEqual(onBody.thinking, { type: 'enabled' });
    assert.equal(onBody.reasoning_effort, undefined);
  }
  // DeepSeek V4.1 Flash 官方端点开启思考：同时保留 thinking:enabled 与细粒度 reasoning_effort（v2.1.0 P0-4）
  for (const [eff, expected] of [['low', 'low'], ['medium', 'medium'], ['high', 'high'], ['max', 'high']]) {
    const onV4Body = dsCli.buildOpenAIBody(sampleMsgs, [], dsCli.resolveProfile({ reasoningEffort: eff }));
    assert.deepEqual(onV4Body.thinking, { type: 'enabled' });
    assert.equal(onV4Body.reasoning_effort, expected);
  }

  // 固定推理模型（deepseek-reasoner / deepseek-r1 / deepseek_r1 等）在 off 下不误发 thinking 或 reasoning_effort
  for (const fixedModel of ['deepseek-reasoner', 'deepseek-r1', 'deepseek_r1', 'deepseek_r1_distill', 'deepseek-r1-distill-qwen']) {
    const fixedBody = dsCli.buildOpenAIBody(sampleMsgs, [], dsCli.resolveProfile({ model: fixedModel, reasoningEffort: 'off' }));
    assert.equal(fixedBody.thinking, undefined, `${fixedModel} must not emit thinking:disabled`);
    assert.equal(fixedBody.reasoning_effort, undefined, `${fixedModel} must not emit reasoning_effort:none`);
  }
  // 非 r1 边界名（如 r10）不应被误判为固定推理模型
  const nonR1Body = dsCli.buildOpenAIBody(sampleMsgs, [], dsCli.resolveProfile({ model: 'deepseek-r10', reasoningEffort: 'off' }));
  assert.deepEqual(nonR1Body.thinking, { type: 'disabled' });
  assert.equal(nonR1Body.reasoning_effort, 'none');

  // 其他 Provider 零回归：OpenAI / Anthropic / Gemini
  const oaiCli = new LlmClient({
    provider: 'openai',
    protocol: 'openai',
    baseUrl: 'https://api.openai.com/v1',
    apiKey: 'mock-key',
    model: 'gpt-4.1-mini',
    stream: true,
  });
  assert.equal(oaiCli.buildOpenAIBody(sampleMsgs, [], oaiCli.resolveProfile({ reasoningEffort: 'off' })).reasoning_effort, undefined);
  assert.equal(oaiCli.buildOpenAIBody(sampleMsgs, [], oaiCli.resolveProfile({ reasoningEffort: 'high' })).reasoning_effort, 'high');
  assert.equal(oaiCli.buildOpenAIBody(sampleMsgs, [], oaiCli.resolveProfile({ reasoningEffort: 'max' })).reasoning_effort, 'high');

  const antCli = new LlmClient({
    protocol: 'anthropic',
    apiKey: 'mock-key',
    model: 'claude-sonnet-4-5',
    stream: true,
  });
  assert.equal(antCli.body(sampleMsgs, [], { model: 'claude-sonnet-4-5', maxTokens: 4096, temperature: 0.7, reasoningEffort: 'off' }).thinking, undefined);

  const gemReq = toGeminiRequest(sampleMsgs, [], { reasoningEffort: 'off' });
  assert.deepEqual(gemReq.generationConfig.thinkingConfig, { thinkingBudget: 0 });
});

test('1b. client.mjs HTTP 400 strict gateway rejecting reasoning_effort: strips & retries once, remembers endpoint so next turn never hits 400', async () => {
  const sampleMsgs = [{ role: 'user', content: '晚上好' }];

  // 情形 1：严格官方网关明确报错字段名 reasoning_effort（但支持 thinking 与 stream_options）
  const srvNamed = await startMockHttp((_req, res, body) => {
    if (Object.prototype.hasOwnProperty.call(body, 'reasoning_effort')) {
      res.writeHead(400, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({
        error: { message: "Unrecognized request argument supplied: reasoning_effort" },
      }));
      return;
    }
    res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
    res.write('data: {"choices":[{"delta":{"content":"官方直连成功"}}]}\n\n');
    res.write('data: [DONE]\n\n');
    res.end();
  });

  try {
    const cli = new LlmClient({
      provider: 'deepseek-official',
      protocol: 'openai',
      baseUrl: srvNamed.url,
      apiKey: 'mock-key',
      model: 'deepseek-v4.1-flash',
      stream: true,
    });

    // 首轮：带 reasoning_effort='none' 吃 400 -> 精确只剥 reasoning_effort（保留 thinking 与 stream_options）重发成功
    const r1 = await cli.chat(sampleMsgs, [], null, { reasoningEffort: 'off' });
    assert.equal(r1.text, '官方直连成功');
    assert.equal(srvNamed.bodies.length, 2);
    assert.equal(srvNamed.bodies[0].reasoning_effort, 'none');
    assert.deepEqual(srvNamed.bodies[0].thinking, { type: 'disabled' });
    assert.equal(srvNamed.bodies[1].reasoning_effort, undefined);
    assert.deepEqual(srvNamed.bodies[1].thinking, { type: 'disabled' });
    assert.deepEqual(srvNamed.bodies[1].stream_options, { include_usage: true });

    // 次轮（同地址 + 同模型）：已记住端点，首次请求直接不发 reasoning_effort，0 次 400！
    const r2 = await cli.chat(sampleMsgs, [], null, { reasoningEffort: 'off' });
    assert.equal(r2.text, '官方直连成功');
    assert.equal(srvNamed.bodies.length, 3, '后续请求不应再白吃一次 400');
    assert.equal(srvNamed.bodies[2].reasoning_effort, undefined);
    assert.deepEqual(srvNamed.bodies[2].thinking, { type: 'disabled' });

    // 同地址不同模型不受污染，依然探测发送 reasoning_effort:'none'
    const otherModelBody = cli.buildOpenAIBody(sampleMsgs, [], cli.resolveProfile({ model: 'deepseek-chat', reasoningEffort: 'off' }));
    assert.equal(otherModelBody.reasoning_effort, 'none');
  } finally {
    await srvNamed.close();
  }

  // 情形 2：简陋网关仅返回通用 "bad request"（不指明字段名），且非流式（无 stream_options）
  const srvGeneric = await startMockHttp((_req, res, body) => {
    if (Object.prototype.hasOwnProperty.call(body, 'reasoning_effort')) {
      res.writeHead(400, { 'Content-Type': 'text/plain' });
      res.end('bad request');
      return;
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({
      choices: [{ message: { content: '兜底剥离成功' } }],
    }));
  });

  try {
    const cli = new LlmClient({
      provider: 'deepseek-official',
      protocol: 'openai',
      baseUrl: srvGeneric.url,
      apiKey: 'mock-key',
      model: 'deepseek-v4.1-flash',
      stream: false,
    });

    const r1 = await cli.chat(sampleMsgs, [], null, { reasoningEffort: 'off' });
    assert.equal(r1.text, '兜底剥离成功');
    assert.equal(srvGeneric.bodies.length, 2);
    assert.equal(srvGeneric.bodies[0].reasoning_effort, 'none');
    assert.equal(srvGeneric.bodies[1].reasoning_effort, undefined);
    assert.equal(srvGeneric.bodies[1].thinking, undefined);

    // 后续请求已记忆，不再发送 reasoning_effort，直接一次成功
    const r2 = await cli.chat(sampleMsgs, [], null, { reasoningEffort: 'off' });
    assert.equal(r2.text, '兜底剥离成功');
    assert.equal(srvGeneric.bodies.length, 3);
    assert.equal(srvGeneric.bodies[2].reasoning_effort, undefined);
  } finally {
    await srvGeneric.close();
  }

  // 情形 3：重试仍报 400（非扩展字段导致）时，绝不错误拉黑该端点
  const srvAlwaysFail = await startMockHttp((_req, res) => {
    res.writeHead(400, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ error: { message: 'bad request: account suspended' } }));
  });
  try {
    const cli = new LlmClient({
      provider: 'deepseek-official',
      protocol: 'openai',
      baseUrl: srvAlwaysFail.url,
      apiKey: 'mock-key',
      model: 'deepseek-v4.1-flash',
      stream: false,
    });
    await assert.rejects(cli.chat(sampleMsgs, [], null, { reasoningEffort: 'off' }), /HTTP 400/);
    const nextBody = cli.buildOpenAIBody(sampleMsgs, [], cli.resolveProfile({ reasoningEffort: 'off' }));
    assert.equal(nextBody.reasoning_effort, 'none', '失败的重试不应误记端点');
  } finally {
    await srvAlwaysFail.close();
  }
});

// ─── 2. src/session/frame.mjs ────────────────────────────────────────────────

test('2. frame.mjs AttachmentRef sanitization, security guards, 4KB cap, and zero index pollution in extractText', () => {
  assert.equal(MAX_ATTACHMENT_REF_BYTES, 4096);
  assert.deepEqual([...ALLOWED_ATTACHMENT_KINDS].sort(), ['file', 'image']);
  assert.equal(ATTACHMENT_ID_RE.test('att_0123456789abcdef'), true);
  assert.equal(ATTACHMENT_ID_RE.test('att_0123456789abcdef0123456789abcdef'), true);
  assert.equal(ATTACHMENT_ID_RE.test('../att_0123456789abcdef'), false);

  const sha = 'a'.repeat(64);
  const validDirty = {
    id: 'att_0123456789abcdef',
    sha256: sha.toUpperCase(),
    mime: ' IMAGE/PNG ',
    bytes: 2048,
    kind: 'IMAGE',
    filename: '  screen.png  ',
    stagedPath: 'C:\\Users\\admin\\secret\\att_0123456789abcdef.bin',
    base64: 'iVBORw0KGgoAAAANSUhEUg==',
    dataUrl: 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUg==',
    extraField: 'should-be-dropped',
  };

  const clean = sanitizeAttachmentRef(validDirty);
  assert.deepEqual(clean, {
    id: 'att_0123456789abcdef',
    sha256: sha,
    mime: 'image/png',
    bytes: 2048,
    kind: 'image',
    filename: 'screen.png',
  });
  assert.equal(Object.prototype.hasOwnProperty.call(clean, 'stagedPath'), false);
  assert.equal(Object.prototype.hasOwnProperty.call(clean, 'base64'), false);
  assert.equal(Object.prototype.hasOwnProperty.call(clean, 'dataUrl'), false);
  assert.equal(Object.prototype.hasOwnProperty.call(clean, 'extraField'), false);

  // filename 省略或为空时不写出 filename 字段
  const noFilename = sanitizeAttachmentRef({
    id: 'att_abcdef0123456789',
    sha256: sha,
    mime: 'image/webp',
    bytes: 512,
    kind: 'image',
    filename: '   ',
  });
  assert.deepEqual(noFilename, {
    id: 'att_abcdef0123456789',
    sha256: sha,
    mime: 'image/webp',
    bytes: 512,
    kind: 'image',
  });
  assert.equal(Object.prototype.hasOwnProperty.call(noFilename, 'filename'), false);

  // 路径穿越 / 绝对路径 / 越界 ID 全部拦截
  const badIds = [
    '../att_0123456789abcdef',
    'att_0123456789abcdef/../../etc/passwd',
    'att_0123456789abcdef\\evil',
    '/tmp/att_0123456789abcdef',
    'C:\\att_0123456789abcdef',
    'att_0123456789abcde', // 15 hex (< 16)
    'att_' + 'f'.repeat(33), // 33 hex (> 32)
    'att_ABCDEF0123456789', // 大写不合法
    'att_0123456789abcdef.bin',
  ];
  for (const badId of badIds) {
    assert.equal(
      sanitizeAttachmentRef({ id: badId, sha256: sha, mime: 'image/png', bytes: 100, kind: 'image' }),
      null,
      `must reject id=${badId}`
    );
  }

  // 非法 bytes / mime / kind / sha256 拦截
  assert.equal(sanitizeAttachmentRef({ id: 'att_0123456789abcdef', sha256: sha, mime: 'image/png', bytes: 0, kind: 'image' }), null);
  assert.equal(sanitizeAttachmentRef({ id: 'att_0123456789abcdef', sha256: sha, mime: 'image/png', bytes: -5, kind: 'image' }), null);
  assert.equal(sanitizeAttachmentRef({ id: 'att_0123456789abcdef', sha256: sha, mime: 'image/png', bytes: 12.5, kind: 'image' }), null);
  assert.equal(sanitizeAttachmentRef({ id: 'att_0123456789abcdef', sha256: sha, mime: 'image/png', bytes: '100', kind: 'image' }), null);
  assert.equal(sanitizeAttachmentRef({ id: 'att_0123456789abcdef', sha256: sha, mime: '   ', bytes: 100, kind: 'image' }), null);
  assert.equal(sanitizeAttachmentRef({ id: 'att_0123456789abcdef', sha256: sha, mime: 'image/png', bytes: 100, kind: 'audio' }), null);
  assert.equal(sanitizeAttachmentRef({ id: 'att_0123456789abcdef', sha256: 'short', mime: 'image/png', bytes: 100, kind: 'image' }), null);

  // filename 纯 basename 清洗：剥离 Windows `\` 与 POSIX `/` 路径前缀、清除控制字符、拒 `.`/`..`、上限 120 字符
  const winPathRef = sanitizeAttachmentRef({
    id: 'att_0123456789abcdef',
    sha256: sha,
    mime: 'image/png',
    bytes: 512,
    kind: 'image',
    filename: 'C:\\Users\\admin\\secret\\a.png',
  });
  assert.equal(winPathRef.filename, 'a.png');

  const posixPathRef = sanitizeAttachmentRef({
    id: 'att_0123456789abcdef',
    sha256: sha,
    mime: 'image/png',
    bytes: 512,
    kind: 'image',
    filename: '../../etc/dir/sub/shot\x00\r\n\x1f.png',
  });
  assert.equal(posixPathRef.filename, 'shot.png');

  for (const badDot of ['.', '..', 'foo/bar/.', 'C:\\secret\\..', 'a/b/\x00..']) {
    const dotRef = sanitizeAttachmentRef({
      id: 'att_0123456789abcdef',
      sha256: sha,
      mime: 'image/png',
      bytes: 512,
      kind: 'image',
      filename: badDot,
    });
    assert.ok(dotRef);
    assert.equal(Object.prototype.hasOwnProperty.call(dotRef, 'filename'), false, `dot filename ${badDot} must be omitted`);
  }

  const longFilenameRef = sanitizeAttachmentRef({
    id: 'att_0123456789abcdef',
    sha256: sha,
    mime: 'image/png',
    bytes: 512,
    kind: 'image',
    filename: 'C:\\secret\\' + 'a'.repeat(160),
  });
  assert.equal(longFilenameRef.filename, 'a'.repeat(120));

  // 超 4KB 引用严格拦截
  const over4kb = sanitizeAttachmentRef({
    id: 'att_0123456789abcdef',
    sha256: sha,
    mime: 'application/x-' + 'x'.repeat(4100),
    bytes: 1024,
    kind: 'file',
  });
  assert.equal(over4kb, null);

  // makeFrame 落帧自动清洗 Windows 绝对路径 filename，绝不泄漏本机目录结构
  const winUserFrame = makeFrame(1, FRAME.USER, {
    text: '看这张截图',
    attachments: [{
      id: 'att_0123456789abcdef',
      sha256: sha,
      mime: 'image/png',
      bytes: 2048,
      kind: 'image',
      filename: 'C:\\Users\\admin\\secret\\a.png',
    }],
  });
  assert.equal(winUserFrame.attachments[0].filename, 'a.png');
  assert.equal(JSON.stringify(winUserFrame).includes('Users\\admin'), false);

  // sanitizeAttachmentRefs 仅保留合法且已清洗条目
  const batch = sanitizeAttachmentRefs([
    validDirty,
    { id: '../evil', sha256: sha, mime: 'image/png', bytes: 1, kind: 'image' },
    null,
    over4kb,
  ]);
  assert.equal(batch.length, 1);
  assert.deepEqual(batch[0], clean);

  // makeFrame 自动清洗 USER 帧 attachments
  const userFrame = makeFrame(1, FRAME.USER, { text: '看这张截图', attachments: [validDirty, { id: '../bad', sha256: sha, mime: 'image/png', bytes: 1, kind: 'image' }] });
  assert.deepEqual(userFrame.attachments, [clean]);

  // extractText 零污染：FRAME.EVENT 不泄漏 projectedNote，FRAME.USER 不 dump attachments
  const eventFrame = makeFrame(2, FRAME.EVENT, {
    eventType: 'delegated_task_closed',
    delegatedTaskId: 'task_99',
    projectedIntoNextUser: true,
    projectedNote: '高度敏感后台摘要_DO_NOT_INDEX',
  });
  assert.equal(extractText(eventFrame), '[事件] delegated_task_closed');
  assert.equal(extractText(eventFrame).includes('DO_NOT_INDEX'), false);

  const extractedUser = extractText(userFrame);
  assert.equal(extractedUser, '看这张截图');
  assert.equal(extractedUser.includes('att_0123456789abcdef'), false);
  assert.equal(extractedUser.includes(sha), false);

  // 端到端验证 SessionStore 写入 index.jsonl 零污染
  const dir = makeTmpDir('index-clean');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_index_clean' }).id;
    store.append(sid, FRAME.USER, { text: '你好', attachments: [clean] });
    store.append(sid, FRAME.EVENT, {
      eventType: 'delegated_task_closed',
      projectedIntoNextUser: true,
      projectedNote: '绝不可进索引的结案正文',
    });
    const indexRaw = fs.readFileSync(path.join(store.dir(sid), 'index.jsonl'), 'utf8');
    assert.equal(indexRaw.includes('绝不可进索引的结案正文'), false);
    assert.equal(indexRaw.includes('att_0123456789abcdef'), false);
    assert.equal(indexRaw.includes('[事件] delegated_task_closed'), true);
  } finally {
    rmDir(dir);
  }
});

// ─── 3. src/agent/context-manager.mjs ────────────────────────────────────────

test('3a. context-manager.mjs monotonic image hydration (1..4 prefixStable), 5th image & missing .bin degrade cleanly, checkpoint releases quota', () => {
  const dir = makeTmpDir('mono-hydrate');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_mono_img' }).id;
    const attachmentsDir = path.join(dir, 'attachments');
    const tools = [
      { type: 'function', function: { name: 'delegate_to_backend', description: 'test', parameters: { type: 'object', properties: {} } } },
    ];

    const refs = [];
    const fps = [];

    // 连续 4 轮各带 1 张图片：1..4 全部单调水合，每轮 prefixStable === true
    for (let i = 1; i <= 4; i++) {
      const png = makeFakePng(i, 128 + i * 16);
      const ref = stagePngToDir(attachmentsDir, png, `img_${i}.png`);
      refs.push({ ref, b64: png.toString('base64') });

      store.append(sid, FRAME.USER, { text: `请看第 ${i} 张图`, attachments: [ref] });
      const win = selectActiveWindowFrames(store.load(sid).frames);
      const dialog = framesToDialogWithMeta(win.frames, { attachmentsDir, maxActiveImages: 4 });

      assert.equal(dialog.hydratedImageCount, i);
      assert.equal(dialog.degradedAttachments.length, 0);

      // 校验第 i 轮最新消息包含标准 image_url data URL 块
      const latestUser = dialog.messages[dialog.messages.length - 1];
      assert.equal(latestUser.role, 'user');
      assert.ok(Array.isArray(latestUser.content));
      assert.deepEqual(latestUser.content[0], { type: 'text', text: `请看第 ${i} 张图` });
      assert.deepEqual(latestUser.content[1], {
        type: 'image_url',
        image_url: { url: `data:image/png;base64,${png.toString('base64')}` },
      });

      // 验证四协议转换均可正常消费该 image_url 块
      const oaiMsgs = toOpenAIMessages(dialog.messages);
      const antRes = toAnthropicMessages(dialog.messages);
      const gemRes = toGeminiRequest(dialog.messages, []);
      assert.equal(oaiMsgs[oaiMsgs.length - 1].content[1].type, 'image_url');
      assert.equal(antRes.messages[antRes.messages.length - 1].content[1].type, 'image');
      assert.equal(antRes.messages[antRes.messages.length - 1].content[1].source.data, png.toString('base64'));
      assert.equal(gemRes.contents[gemRes.contents.length - 1].parts[1].inlineData.data, png.toString('base64'));

      const asm = assembleSixSlotMessages({
        persona: '你是陪伴角色。',
        manual: '简短回复。',
        historyMessages: dialog.messages,
        runtimeTail: true,
      });
      const fp = computePrefixFingerprint(asm.messages, tools);
      if (fps.length > 0) {
        const stab = analyzePrefixCacheStability(fps[fps.length - 1], fp);
        assert.equal(stab.prefixStable, true, `Turn ${i} must keep prefixStable=true, got ${stab.breakReason}`);
      }
      fps.push(fp);

      store.append(sid, FRAME.ASSISTANT, { text: `收到第 ${i} 张图` });
    }

    // 第 5 张图到来（尚未触发 summary 检查点）：前 4 张保持逐字节不动，第 5 张就地降级确定性占位文本，prefixStable === true！
    const png5 = makeFakePng(5, 256);
    const ref5 = stagePngToDir(attachmentsDir, png5, 'img_5.png');
    store.append(sid, FRAME.USER, { text: '这是第 5 张图', attachments: [ref5] });

    const dialog5 = framesToDialogWithMeta(selectActiveWindowFrames(store.load(sid).frames).frames, {
      attachmentsDir,
      maxActiveImages: 4,
    });
    assert.equal(dialog5.hydratedImageCount, 4);
    assert.equal(dialog5.degradedAttachments.length, 1);
    assert.equal(dialog5.degradedAttachments[0].id, ref5.id);
    assert.equal(dialog5.degradedAttachments[0].reason, 'active_cap_reached');
    const msg5 = dialog5.messages[dialog5.messages.length - 1];
    assert.equal(typeof msg5.content, 'string');
    assert.ok(msg5.content.includes('这是第 5 张图'));
    assert.ok(msg5.content.includes(`[图片附件未水合/已过期: ${ref5.id} (image/png, ${ref5.bytes}B)]`));

    const asm5 = assembleSixSlotMessages({
      persona: '你是陪伴角色。',
      manual: '简短回复。',
      historyMessages: dialog5.messages,
      runtimeTail: true,
    });
    const fp5 = computePrefixFingerprint(asm5.messages, tools);
    assert.equal(analyzePrefixCacheStability(fps[3], fp5).prefixStable, true, '第 5 张图降级占位绝不能破坏前 4 轮缓存前缀');

    store.append(sid, FRAME.ASSISTANT, { text: '第 5 张图我先记下引用了' });

    // 执行 summary 检查点压缩：折叠前段旧图后，活跃窗口配额释放，第 5 张与新图可重新水合！
    const comp = compactNativeSession({
      store,
      sessionId: sid,
      keepTailFrames: 4,
      ratio: 0.6,
      force: true,
    });
    assert.equal(comp.ok, true);
    assert.equal(comp.compacted, true);

    const png6 = makeFakePng(6, 300);
    const ref6 = stagePngToDir(attachmentsDir, png6, 'img_6.png');
    store.append(sid, FRAME.USER, { text: '压缩后的第 6 张图', attachments: [ref6] });

    const activeAfterCompact = selectActiveWindowFrames(store.load(sid).frames);
    assert.ok(activeAfterCompact.checkpoint !== null);
    const dialogAfterCompact = framesToDialogWithMeta(activeAfterCompact.frames, {
      attachmentsDir,
      maxActiveImages: 4,
    });
    assert.ok(dialogAfterCompact.hydratedImageCount >= 2 && dialogAfterCompact.hydratedImageCount <= 4);
    const msg6 = dialogAfterCompact.messages[dialogAfterCompact.messages.length - 1];
    assert.ok(Array.isArray(msg6.content), '检查点释放配额后新图应重新成功水合');
    assert.deepEqual(msg6.content[1], {
      type: 'image_url',
      image_url: { url: `data:image/png;base64,${png6.toString('base64')}` },
    });

    // 缺失 .bin 磁盘文件降级：删掉 ref6 的 .bin 文件后绝不抛错，确定性占位，且不破坏前序消息
    const fpBeforeMissing = computePrefixFingerprint(
      assembleSixSlotMessages({
        persona: 'P',
        manual: 'M',
        historyMessages: dialogAfterCompact.messages.slice(0, -1),
        runtimeTail: true,
      }).messages,
      tools
    );
    fs.unlinkSync(path.join(attachmentsDir, `${ref6.id}.bin`));
    const dialogMissing = framesToDialogWithMeta(activeAfterCompact.frames, {
      attachmentsDir,
      maxActiveImages: 4,
    });
    assert.ok(dialogMissing.degradedAttachments.some((d) => d.id === ref6.id && d.reason === 'blob_missing_on_disk'));
    const msg6Missing = dialogMissing.messages[dialogMissing.messages.length - 1];
    assert.equal(typeof msg6Missing.content, 'string');
    assert.ok(msg6Missing.content.includes(`[图片附件未水合/已过期: ${ref6.id} (image/png, ${ref6.bytes}B)]`));
    const fpAfterMissingPrefix = computePrefixFingerprint(
      assembleSixSlotMessages({
        persona: 'P',
        manual: 'M',
        historyMessages: dialogMissing.messages.slice(0, -1),
        runtimeTail: true,
      }).messages,
      tools
    );
    assert.equal(analyzePrefixCacheStability(fpBeforeMissing, fpAfterMissingPrefix).prefixStable, true);
  } finally {
    rmDir(dir);
  }
});

test('3b. context-manager.mjs prepareHarnessContext auto-derives attachmentsDir from store.root & respects attachmentResolver priority & path-traversal safety', () => {
  const dir = makeTmpDir('auto-wire');
  try {
    const store = new SessionStore(dir);
    assert.equal(store.root, path.join(dir, 'sessions'));
    const sid = store.create(dir, null, { id: 's_auto_wire' }).id;
    const attachmentsDir = path.join(dir, 'attachments');

    const png = makeFakePng(42, 96);
    const ref = stagePngToDir(attachmentsDir, png, 'auto.png');
    const fileRef = {
      id: 'att_1122334455667788',
      sha256: 'b'.repeat(64),
      mime: 'text/plain',
      bytes: 400,
      kind: 'file',
      filename: 'notes.txt',
    };
    const evilRef = {
      id: '../secret_escape',
      sha256: 'c'.repeat(64),
      mime: 'image/png',
      bytes: 123,
      kind: 'image',
    };

    // 即使写入磁盘的帧混入非法 ID，也不得越界读盘或抛错
    store.append(sid, FRAME.USER, {
      text: '自动水合测试',
      attachments: [fileRef, evilRef, ref],
    });

    // 模拟 loop.mjs:1005 零改动调用：完全不传 attachmentsDir / attachmentResolver
    const prepared = prepareHarnessContext({
      store,
      sessionId: sid,
      persona: '人设',
      manual: '规则',
      runtimeTail: true,
      tools: [],
    });

    assert.equal(prepared.hydratedImageCount, 1);
    assert.equal(prepared.degradedAttachments.length, 1);
    assert.equal(prepared.degradedAttachments[0].reason, 'invalid_ref');

    const userMsg = prepared.messages.find((m) => m.role === 'user');
    assert.ok(userMsg && Array.isArray(userMsg.content));
    assert.ok(userMsg.content[0].text.includes('自动水合测试'));
    assert.ok(userMsg.content[0].text.includes('notes.txt'));
    assert.ok(userMsg.content[0].text.includes('[图片附件未水合/已过期: invalid]'));
    assert.equal(userMsg.content[0].text.includes('secret_escape'), false, '占位文本不回显路径穿越字符串');
    assert.deepEqual(userMsg.content[1], {
      type: 'image_url',
      image_url: { url: `data:image/png;base64,${png.toString('base64')}` },
    });

    // 验证显式 attachmentResolver 优先于 attachmentsDir
    const customPng = makeFakePng(99, 32);
    let resolverCalls = 0;
    const preparedCustom = prepareHarnessContext({
      store,
      sessionId: sid,
      persona: '人设',
      manual: '规则',
      attachmentResolver: (r) => {
        resolverCalls += 1;
        assert.equal(r.id, ref.id);
        return { ok: true, mediaType: 'image/webp', dataBase64: customPng.toString('base64') };
      },
      tools: [],
    });
    assert.equal(resolverCalls, 1);
    const customUser = preparedCustom.messages.find((m) => m.role === 'user');
    assert.deepEqual(customUser.content[1], {
      type: 'image_url',
      image_url: { url: `data:image/webp;base64,${customPng.toString('base64')}` },
    });
  } finally {
    rmDir(dir);
  }
});

test('3c. context-manager.mjs 0-LLM FRAME.EVENT(delegated_task_closed) projection: merges into next USER, zero dangling user, respects coveredToSeq, keeps prefixStable', () => {
  const dir = makeTmpDir('event-proj');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_event_proj' }).id;
    const attachmentsDir = path.join(dir, 'attachments');

    store.append(sid, FRAME.USER, { text: '先打个招呼' });
    store.append(sid, FRAME.ASSISTANT, { text: '你好呀！' });
    store.append(sid, FRAME.USER, { text: '帮我后台查一下配置' });
    store.append(sid, FRAME.ASSISTANT, { text: '好，我这就去后台查。', delegatedTaskId: 'task_cfg' });

    // 0-LLM 关窗事件：此时尚无下一条真实 USER
    store.append(sid, FRAME.EVENT, {
      eventType: 'delegated_task_closed',
      delegatedTaskId: 'task_cfg',
      projectedIntoNextUser: true,
      projectedNote: '后台结论：端口为 7310，只读开关关闭。',
    });

    // 不触发 summary 截断，且无下一条 USER 时绝不产生悬尾 user 消息
    const rawBefore = store.load(sid).frames;
    const winBefore = selectActiveWindowFrames(rawBefore);
    assert.equal(winBefore.checkpoint, null);
    assert.equal(winBefore.skippedBeforeCheckpoint, 0);
    assert.equal(winBefore.frames.some((f) => f.type === FRAME.EVENT && f.eventType === 'delegated_task_closed'), true);

    const prepBefore = prepareHarnessContext({
      store,
      sessionId: sid,
      persona: 'P',
      manual: 'M',
      runtimeTail: true,
      tools: [],
    });
    assert.equal(prepBefore.danglingClosureNotesCount, 1);
    const lastBefore = prepBefore.messages[prepBefore.messages.length - 1];
    assert.equal(lastBefore.role, 'assistant', '尚无下条真实 USER 时绝不产出悬尾 user 消息');
    assert.equal(JSON.stringify(prepBefore.messages).includes('端口为 7310'), false);

    // 下一条真实 USER 到来（且同时附带一张图片）：结案摘要前置并入该 USER，图片照常水合
    const png = makeFakePng(7, 80);
    const ref = stagePngToDir(attachmentsDir, png, 'after_close.png');
    store.append(sid, FRAME.USER, { text: '好', attachments: [ref] });

    const prepMerged = prepareHarnessContext({
      store,
      sessionId: sid,
      persona: 'P',
      manual: 'M',
      runtimeTail: true,
      tools: [],
    });
    assert.equal(prepMerged.danglingClosureNotesCount, 0);
    assert.equal(prepMerged.hydratedImageCount, 1);
    const mergedUser = prepMerged.messages[prepMerged.messages.length - 1];
    assert.equal(mergedUser.role, 'user');
    assert.ok(Array.isArray(mergedUser.content));
    assert.ok(mergedUser.content[0].text.startsWith('[后台委派任务结案摘要]\n后台结论：端口为 7310，只读开关关闭。'));
    assert.ok(mergedUser.content[0].text.endsWith('\n\n好'));
    assert.deepEqual(mergedUser.content[1], {
      type: 'image_url',
      image_url: { url: `data:image/png;base64,${png.toString('base64')}` },
    });

    // 再继续一轮对话：校验前序合并后的消息逐字节不变（prefixStable === true）
    const fp1 = computePrefixFingerprint(prepMerged.messages, []);
    store.append(sid, FRAME.ASSISTANT, { text: '收到啦～' });
    store.append(sid, FRAME.USER, { text: '刚才说端口是多少来着？' });
    const prepNext = prepareHarnessContext({
      store,
      sessionId: sid,
      persona: 'P',
      manual: 'M',
      runtimeTail: true,
      tools: [],
    });
    const fp2 = computePrefixFingerprint(prepNext.messages, []);
    const stab = analyzePrefixCacheStability(fp1, fp2);
    assert.equal(stab.prefixStable, true, `follow-up turn must keep prefixStable=true, got ${stab.breakReason}`);
    assert.ok(JSON.stringify(prepNext.messages).includes('端口为 7310'));

    // 检查点覆盖后（seq <= coveredToSeq）的旧 delegated_task_closed 不得泄漏到新活跃窗口
    const comp = compactNativeSession({
      store,
      sessionId: sid,
      keepTailFrames: 2,
      ratio: 0.7,
      force: true,
    });
    assert.equal(comp.compacted, true);
    const winAfterComp = selectActiveWindowFrames(store.load(sid).frames);
    assert.equal(
      winAfterComp.frames.some((f) => f.type === FRAME.EVENT && f.eventType === 'delegated_task_closed' && f.seq <= comp.coveredToSeq),
      false,
      '被 summary 检查点覆盖的旧关窗事件不得再出现在活跃窗口'
    );
  } finally {
    rmDir(dir);
  }
});
