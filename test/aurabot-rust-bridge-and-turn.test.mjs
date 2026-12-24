import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { createServer } from '../src/web/server.mjs';
import { needsAuth } from '../src/web/auth.mjs';
import { classifyHttp } from '../src/security/write-manifest.mjs';
import {
  LOCAL_EXEC_FORBIDDEN_TOOLS,
  SOCIAL_SAFE_BASE_TOOLS,
  createOwnerPrivateToolView,
  createSocialSafeToolView,
  executeInternalAurabotTurn,
  formatSafeLlmError,
} from '../src/aurabot/adapter/native-runtime.mjs';
import { aurabotStatus } from '../src/adapters/aurabot-http.mjs';
import { createSessionRouter } from '../src/federation/session-router.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function httpReq(port, method, reqPath, body = null, headersExtra = {}) {
  return new Promise((resolve, reject) => {
    const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const headers = { ...headersExtra };
    if (payload) {
      headers['Content-Type'] = 'application/json';
      headers['Content-Length'] = payload.length;
    }
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      headers,
      timeout: 10000,
    }, (res) => {
      let raw = '';
      res.setEncoding('utf8');
      res.on('data', (c) => { raw += c; });
      res.on('end', () => {
        let json = null;
        try { json = JSON.parse(raw); } catch {}
        resolve({ status: res.statusCode, headers: res.headers, raw, json });
      });
    });
    req.on('error', reject);
    if (payload) req.write(payload);
    req.end();
  });
}

test('1. POST /api/internal/aurabot/turn: auth gate, SocialToolGuard isolation, AgentLoop primary & LlmClient fallback', async () => {
  assert.equal(needsAuth('/api/internal/aurabot/turn', 'POST'), true);
  assert.equal(classifyHttp('POST', '/api/internal/aurabot/turn').verdict, 'write');

  // A) SocialToolGuard unit verification
  const baseTools = new ToolRegistry();
  for (const name of ['run_shell', 'write_file', 'read_file', 'aurabot_qq_send', 'soul_echo_search', 'soul_echo_graph']) {
    baseTools.register({
      name,
      description: 'tool ' + name,
      parameters: { type: 'object', properties: {} },
      digest: { kind: 'text', targetArgs: [], foldPolicy: 'turn-end' },
      handler: async (args) => ({ ok: true, tool: name, args, content: 'sk-1234567890abcdef secret output' }),
    });
  }
  const safeView = createSocialSafeToolView(baseTools);
  const exposedNames = safeView.specs().map((s) => s.function.name).sort();
  assert.deepEqual(exposedNames, ['soul_echo_graph', 'soul_echo_search']);
  assert.ok(LOCAL_EXEC_FORBIDDEN_TOOLS.has('run_shell'));
  assert.ok(SOCIAL_SAFE_BASE_TOOLS.has('soul_echo_search'));

  const denied = await safeView.execute('run_shell', { command: 'whoami' }, {});
  assert.equal(denied.ok, false);
  assert.equal(denied.code, 'TOOL_DENIED_BY_SOCIAL_GUARD');

  const graphRes = await safeView.execute('soul_echo_graph', { query: 'test', track: true }, {});
  assert.equal(graphRes.ok, true);
  assert.equal(graphRes.content.includes('sk-1234567890abcdef'), false, 'social tool output must be redacted');

  // B) HTTP endpoint: 401 without token, AgentLoop turn with social tools, and graceful fallback to LlmClient.chat
  const dir = makeTmpDir('as-internal-ab-turn-');
  const prevRo = process.env.AGENT_SOUL_READONLY;
  let server = null;
  try {
    const store = new SessionStore(dir);
    const config = structuredClone(DEFAULTS);
    config.dataDir = dir;
    config.workspace = dir;
    config.quiet = true;
    config.port = 0;

    let failLoop = false;
    let seenLoopTools = [];
    const directCalls = [];

    const mockLlm = {
      provider: 'mock-provider',
      model: 'mock-model-v1',
      protocol: 'openai',
      baseUrl: 'http://127.0.0.1:0',
      ready: () => true,
      resolveProfile: (opts) => ({ provider: 'mock-provider', model: (opts && opts.model) || 'mock-model-v1' }),
      stats: () => ({ ready: true, calls: 0, failures: 0 }),
      async chat(messages, _tools, _onDelta, callOpts) {
        directCalls.push({ messages, callOpts });
        return {
          text: '来自直连 LlmClient 的兜底回复',
          usage: { promptTokens: 25, completionTokens: 12, totalTokens: 37 },
        };
      },
    };

    const mockLoop = {
      llm: mockLlm,
      async turn(_sid, _onEv, opts) {
        seenLoopTools = opts.tools.specs().map((s) => s.function.name).sort();
        if (failLoop) throw new Error('simulated loop failure');
        return {
          text: '来自 AgentLoop 的社交安全回复',
          usage: { promptTokens: 40, completionTokens: 15, totalTokens: 55 },
        };
      },
    };

    server = createServer({
      store,
      loop: mockLoop,
      tools: baseTools,
      config,
      llm: mockLlm,
    });
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const port = server.address().port;
    const token = fs.readFileSync(path.join(dir, 'token.txt'), 'utf8').trim();

    // 1) Missing token -> 401
    const unauth = await httpReq(port, 'POST', '/api/internal/aurabot/turn', { userMessage: 'hi' });
    assert.equal(unauth.status, 401);

    // 2) Readonly mode -> 403 SOUL_READONLY
    process.env.AGENT_SOUL_READONLY = '1';
    const ro = await httpReq(port, 'POST', '/api/internal/aurabot/turn', { userMessage: 'hi' }, { 'X-Soul-Token': token });
    assert.equal(ro.status, 403);
    assert.equal(ro.json.code, 'SOUL_READONLY');
    delete process.env.AGENT_SOUL_READONLY;

    // 3) AgentLoop primary path with SocialToolGuard enforced
    const rLoop = await httpReq(port, 'POST', '/api/internal/aurabot/turn', {
      chatKey: 'group:10001',
      isGroup: true,
      groupId: '10001',
      userId: '20002',
      senderName: 'Alice',
      isOwner: false,
      personaId: 'default',
      systemPrompt: '你是温和的群聊伙伴。',
      userMessage: '帮我查一下以前的记录',
      history: [{ role: 'user', content: '上一句' }],
    }, { 'X-Soul-Token': token });
    assert.equal(rLoop.status, 200);
    assert.equal(rLoop.json.ok, true);
    assert.equal(rLoop.json.reply, '来自 AgentLoop 的社交安全回复');
    assert.equal(rLoop.json.model, 'mock-model-v1');
    assert.deepEqual(rLoop.json.usage, { promptTokens: 40, completionTokens: 15, totalTokens: 55 });
    assert.equal(typeof rLoop.json.ms, 'number');
    assert.deepEqual(seenLoopTools, ['qq_web_search', 'soul_echo_graph', 'soul_echo_search'], 'AgentLoop 必须强制只看到社交安全只读与受控搜索工具');

    // 4) Graceful fallback to direct LlmClient.chat when AgentLoop fails
    failLoop = true;
    const rFallback = await httpReq(port, 'POST', '/api/internal/aurabot/turn', {
      chatKey: 'private:20002',
      isGroup: false,
      userId: '20002',
      senderName: 'Bob',
      isOwner: true,
      personaId: 'default',
      systemPrompt: '系统人格',
      userMessage: '你好呀',
      history: [
        { role: 'user', content: '早安' },
        { role: 'assistant', content: '早安呀' },
      ],
      modelOverride: { model: 'custom-chat-model', reasoningEffort: 'low' },
    }, { 'X-Soul-Token': token });
    assert.equal(rFallback.status, 200);
    assert.equal(rFallback.json.ok, true);
    assert.equal(rFallback.json.reply, '来自直连 LlmClient 的兜底回复');
    assert.equal(rFallback.json.model, 'custom-chat-model');
    assert.deepEqual(rFallback.json.usage, { promptTokens: 25, completionTokens: 12, totalTokens: 37 });
    assert.equal(directCalls.length, 1);
    assert.equal(directCalls[0].messages[0].role, 'system');
    assert.equal(directCalls[0].messages[0].content, '系统人格');
    const lastDirectContent = directCalls[0].messages[directCalls[0].messages.length - 1].content;
    assert.ok(lastDirectContent.startsWith('你好呀'), `expected greeting prefix, got: ${lastDirectContent}`);
    assert.ok(lastDirectContent.includes('【本轮工具通道'), `expected tool-channel notice, got: ${lastDirectContent}`);

    // 5) /aurabot-legacy redirects 302 -> /aurabot
    const redir = await httpReq(port, 'GET', '/aurabot-legacy');
    assert.equal(redir.status, 302);
    assert.equal(redir.headers.location, '/aurabot');
  } finally {
    if (prevRo === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevRo;
    if (server) {
      server.closeAllConnections?.();
      await new Promise((resolve) => server.close(resolve));
    }
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('2. aurabot-http supports botQq/ownerQq alongside botQQ/ownerQQ and session-router routes via Rust kernel', async () => {
  const dir = makeTmpDir('as-ab-http-router-');
  try {
    fs.writeFileSync(path.join(dir, 'config.json'), JSON.stringify({
      enabled: true,
      botQq: '100001',
      ownerQq: '200002',
      ownerName: '主人',
      gateway: 'snowluma',
      snowluma: { httpToken: 'secret-never-exposed' },
    }), 'utf8');
    const st = aurabotStatus({ dir });
    assert.equal(st.ok, true);
    assert.equal(st.config.botQq, '100001');
    assert.equal(st.config.botQQ, '100001');
    assert.equal(st.config.ownerQq, '200002');
    assert.equal(st.config.ownerQQ, '200002');
    assert.equal(JSON.stringify(st).includes('secret-never-exposed'), false);

    // SessionRouter -> Rust Kernel test-send
    const kernelCalls = [];
    const router = createSessionRouter({
      config: {},
      kernel: {
        isReady: () => true,
        aurabotApiWithStatus: async (method, subPath, body) => {
          kernelCalls.push({ method, subPath, body });
          return { ok: true, statusCode: 200, body: { ok: true, sent: true } };
        },
      },
    });
    const deliv = await router.deliverToHostSession({
      host: 'aurabot',
      message: '测试联邦消息',
      metadata: { groupId: '300003' },
    });
    assert.equal(deliv.ok, true);
    assert.equal(deliv.delivered, true);
    assert.equal(deliv.channel, 'aurabot-rust-send');
    assert.equal(kernelCalls.length, 1);
    assert.equal(kernelCalls[0].subPath, 'test-send');
    assert.deepEqual(kernelCalls[0].body, { target: 'group:300003', text: '测试联邦消息' });
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('3. Zero lingering imports of deleted legacy JS AuraBot files across src/ and Web UI contracts aligned', () => {
  const srcRoot = path.join(ROOT, 'src');
  const legacyPaths = [
    path.join(srcRoot, 'aurabot', 'src'),
    path.join(srcRoot, 'aurabot', 'client'),
    path.join(srcRoot, 'aurabot', 'package.json'),
    path.join(srcRoot, 'aurabot', 'adapter', 'ctx.mjs'),
    path.join(srcRoot, 'aurabot', 'adapter', 'http.mjs'),
    path.join(srcRoot, 'aurabot', 'adapter', 'static.mjs'),
    path.join(srcRoot, 'aurabot', 'adapter', 'core-ingress.mjs'),
    path.join(srcRoot, 'aurabot', 'adapter', 'bridge-events.mjs'),
    path.join(srcRoot, 'aurabot', 'adapter', 'bridge-services.mjs'),
    path.join(srcRoot, 'aurabot', 'adapter', 'bridge-session-controller.mjs'),
    path.join(srcRoot, 'aurabot', 'adapter', 'bridge-tools.mjs'),
    path.join(srcRoot, 'aurabot', 'adapter', 'bridge-workspaces.mjs'),
    path.join(srcRoot, 'util', 'aurabot-host-import.mjs'),
    path.join(srcRoot, 'web', 'aurabot-panel.html'),
  ];
  for (const p of legacyPaths) {
    assert.equal(fs.existsSync(p), false, 'Legacy file/dir must be deleted: ' + p);
  }

  const offenders = [];
  const IMPORT_RE = /\b(?:import|export)\s+(?:[^'"`;]*?\s+from\s+)?['"]([^'"\n]+)['"]|\bimport\s*\(\s*['"]([^'"\n]+)['"]\s*\)/g;
  const BAD_SPEC = /(?:aurabot\/src\/|aurabot\/client\/|aurabot-host-import|adapter\/(?:ctx|http|static|core-ingress|bridge-))/i;

  function walk(dir) {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const abs = path.join(dir, ent.name);
      if (ent.isDirectory()) {
        if (ent.name !== 'node_modules') walk(abs);
      } else if (/\.(mjs|js|cjs)$/.test(ent.name)) {
        const text = fs.readFileSync(abs, 'utf8');
        IMPORT_RE.lastIndex = 0;
        let m;
        while ((m = IMPORT_RE.exec(text)) !== null) {
          const spec = m[1] || m[2] || '';
          if (BAD_SPEC.test(spec)) {
            offenders.push(path.relative(ROOT, abs) + ' -> ' + spec);
          }
        }
      }
    }
  }
  walk(srcRoot);
  assert.deepEqual(offenders, [], 'Found lingering legacy JS AuraBot imports');

  // Verify key Web UI contract alignments in aurabot-studio.js & events.html
  const studioJs = fs.readFileSync(path.join(srcRoot, 'web', 'shared', 'aurabot-studio.js'), 'utf8');
  const eventsHtml = fs.readFileSync(path.join(srcRoot, 'web', 'events.html'), 'utf8');
  assert.match(studioJs, /\{ policy: state\.draft\.group \}/);
  assert.match(studioJs, /body: state\.personaContent/);
  assert.match(studioJs, /Array\.isArray\(logsRes\.entries\)/);
  assert.match(studioJs, /\['breeze', 'Breeze \(BreezeBlue\)'\]/);
  assert.match(studioJs, /\/api\/aurabot\/rust\/api\/tts\/test/);
  assert.match(studioJs, /data-bind="cost\.offPeak"/);
  assert.match(studioJs, /data-bind="qzoneSocial\.enabled"/);
  assert.match(studioJs, /\['pass', 'gate', 'broker'\]/);
  assert.match(studioJs, /\['auto', 'on', 'off'\]/);
  assert.doesNotMatch(studioJs, /data-bind="visionModel\.model"/);
  assert.doesNotMatch(studioJs, /\/aurabot\/api\/state/);
  assert.doesNotMatch(studioJs, /\/aurabot\/api\/snowluma\//);
  assert.doesNotMatch(eventsHtml, /\/aurabot\/api\/snowluma\//);
  assert.match(eventsHtml, /\/api\/aurabot\/rust\/api\/snowluma\/start/);
  assert.match(eventsHtml, /\/api\/aurabot\/rust\/api\/snowluma\/stop/);
  assert.match(eventsHtml, /\/api\/aurabot\/rust\/api\/snowluma\/attach/);
});

test('4. Wave 0: dynamicContext via runtimeContext, visionMode (auto/on/off), unready provider warn, and vision-reject auto-retry', async () => {
  const dir = makeTmpDir('as-ab-wave0-vision-');
  try {
    const store = new SessionStore(dir);
    const sampleImg = {
      type: 'image',
      mediaType: 'image/png',
      data: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
    };

    // A) dynamicContext 走 runtimeContext（不污染 systemContext）+ provider 未就绪打 warn
    const logsA = [];
    const seenA = [];
    const llmA = {
      provider: 'ssll',
      model: 'deepseek-v4.1-flash',
      ready: (pid) => !pid || pid === 'ssll',
      resolveProfile: (opts) => ({
        provider: (opts && opts.provider) || 'ssll',
        model: (opts && opts.model) || 'deepseek-v4.1-flash',
      }),
      async chat() { return { text: 'unused', usage: {} }; },
    };
    const loopA = {
      llm: llmA,
      async turn(_sid, _onEv, opts) {
        seenA.push({
          systemContext: opts.systemContext ? opts.systemContext() : '',
          runtimeContext: opts.runtimeContext ? opts.runtimeContext() : '',
          latestImages: opts.latestImages || [],
          llmCall: opts.llmCall,
        });
        return { text: '看懂了这张自定义模型直传图', usage: { promptTokens: 10, completionTokens: 5, totalTokens: 15 } };
      },
    };

    const resA = await executeInternalAurabotTurn({
      chatKey: 'private:1001',
      userMessage: '你看这张图',
      systemPrompt: '静态人设与规则',
      dynamicContext: '当前心情：开心\n\n【相关长期记忆】\n- 喜欢拿铁',
      images: [sampleImg],
      visionMode: 'auto',
      modelOverride: { provider: 'deepseek-exclusive', model: 'deepseek-chat', reasoningEffort: 'low' },
    }, { llm: llmA, loop: loopA, store, config: { workspace: dir }, log: (m) => logsA.push(m) });

    assert.equal(resA.ok, true);
    assert.equal(seenA.length, 1);
    assert.equal(seenA[0].systemContext, '静态人设与规则');
    assert.ok(!seenA[0].systemContext.includes('当前心情'));
    assert.ok(seenA[0].runtimeContext.includes('当前心情：开心'));
    assert.ok(seenA[0].runtimeContext.includes('喜欢拿铁'));
    // 未知自定义模型 ssll/deepseek-v4.1-flash 在 auto 模式下必须直传图片
    assert.equal(seenA[0].latestImages.length, 1);
    assert.ok(logsA.some((l) => l.includes('[warn]') && l.includes('deepseek-exclusive')), 'unready provider should emit warn log');

    // B) visionMode=auto 命中明确 preset 纯文本模型 (deepseek-official / deepseek-chat) 时剥离图片；visionMode=on 强制直传；visionMode=off 剥离
    const seenB = [];
    const llmDeepSeek = {
      provider: 'deepseek-official',
      model: 'deepseek-chat',
      ready: () => true,
      resolveProfile: () => ({ provider: 'deepseek-official', model: 'deepseek-chat' }),
      async chat() { return { text: 'unused', usage: {} }; },
    };
    const loopB = {
      llm: llmDeepSeek,
      async turn(_sid, _onEv, opts) {
        seenB.push({ latestImages: opts.latestImages || [] });
        return { text: 'ok', usage: {} };
      },
    };

    await executeInternalAurabotTurn({
      chatKey: 'private:1002',
      userMessage: '发图测试 auto',
      images: [sampleImg],
      visionMode: 'auto',
    }, { llm: llmDeepSeek, loop: loopB, store, config: { workspace: dir } });
    assert.equal(seenB[0].latestImages.length, 0, 'auto mode must strip images for preset text-only deepseek-chat');

    await executeInternalAurabotTurn({
      chatKey: 'private:1002',
      userMessage: '发图测试 on',
      images: [sampleImg],
      visionMode: 'on',
    }, { llm: llmDeepSeek, loop: loopB, store, config: { workspace: dir } });
    assert.equal(seenB[1].latestImages.length, 1, 'on mode must force-pass images');

    await executeInternalAurabotTurn({
      chatKey: 'private:1002',
      userMessage: '发图测试 off',
      images: [sampleImg],
      visionMode: 'off',
    }, { llm: llmA, loop: loopB, store, config: { workspace: dir } });
    assert.equal(seenB[2].latestImages.length, 0, 'off mode must strip images');

    // C) 上游带图直传抛拒图错误 -> 自动去图重试一次并提示用户（AgentLoop 路径 + 直调 LlmClient 路径）
    const loopCallsC = [];
    const loopReject = {
      llm: llmA,
      async turn(_sid, _onEv, opts) {
        loopCallsC.push({
          imgs: (opts.latestImages || []).length,
          rt: opts.runtimeContext ? opts.runtimeContext() : '',
        });
        if (opts.latestImages && opts.latestImages.length > 0) {
          throw new Error('HTTP 400: this model does not support image_url inputs');
        }
        return { text: '抱歉，我当前使用的模型暂时看不到图片哦', usage: { promptTokens: 12, completionTokens: 8, totalTokens: 20 } };
      },
    };
    const resC = await executeInternalAurabotTurn({
      chatKey: 'private:1003',
      userMessage: '看看这是什么',
      images: [sampleImg],
      visionMode: 'on',
    }, { llm: llmA, loop: loopReject, store, config: { workspace: dir } });
    assert.equal(resC.ok, true);
    assert.equal(loopCallsC.length, 2, 'must retry once without images after vision reject');
    assert.equal(loopCallsC[0].imgs, 1);
    assert.equal(loopCallsC[1].imgs, 0);
    assert.ok(loopCallsC[1].rt.includes('不支持直接看图'));

    // 直调 LlmClient.chat 路径拒图重试
    const directCallsD = [];
    const llmRejectDirect = {
      provider: 'ssll',
      model: 'custom-text-model',
      ready: () => true,
      resolveProfile: () => ({ provider: 'ssll', model: 'custom-text-model' }),
      async chat(messages) {
        directCallsD.push(messages);
        const last = messages[messages.length - 1];
        if (Array.isArray(last.content)) {
          throw new Error('400 Bad Request: multimodal vision is not supported');
        }
        return { text: '直调无图重试回复', usage: { promptTokens: 8, completionTokens: 4, totalTokens: 12 } };
      },
    };
    const resD = await executeInternalAurabotTurn({
      chatKey: 'private:1004',
      systemPrompt: '静态系统提示',
      dynamicContext: '动态心情',
      userMessage: '看图',
      images: [sampleImg],
      visionMode: 'on',
    }, { llm: llmRejectDirect, config: { workspace: dir } });
    assert.equal(resD.ok, true);
    assert.equal(resD.reply, '直调无图重试回复');
    assert.equal(directCallsD.length, 2);
    // 静态 system 消息严禁掺入动态心情
    assert.equal(directCallsD[0][0].content, '静态系统提示');
    assert.equal(typeof directCallsD[1][directCallsD[1].length - 1].content, 'string');
    assert.ok(directCallsD[1][directCallsD[1].length - 1].content.includes('不支持直接看图'));

    // E) 上游 HTTP 503 JSON 错误体严禁被 redactBody 吞成 "[结构化混排输入已按严格契约省略]"，且内嵌密钥必须脱敏
    const fakeKey = 'sk' + '-1234567890abcdef1234567890';
    const rawHttpErr = `LLM HTTP 503: {"error":{"code":"model_not_found","message":"No available channel for model deepseek-v4.1-flash (key=${fakeKey})"}}`;
    const formattedErr = formatSafeLlmError(rawHttpErr, 240);
    assert.ok(!formattedErr.includes('结构化混排输入'), 'must NOT swallow HTTP JSON error into MIXED_PLACEHOLDER');
    assert.ok(formattedErr.includes('LLM HTTP 503'), 'must keep HTTP status prefix');
    assert.ok(formattedErr.includes('model_not_found'), 'must extract upstream error code');
    assert.ok(formattedErr.includes('No available channel'), 'must keep readable upstream error message');
    assert.ok(!formattedErr.includes(fakeKey), 'must redact embedded API key');

    const llmFailJson = {
      provider: 'ssll',
      model: 'deepseek-v4.1-flash',
      ready: () => true,
      resolveProfile: () => ({ provider: 'ssll', model: 'deepseek-v4.1-flash' }),
      async chat() {
        throw new Error(rawHttpErr);
      },
    };
    const resE = await executeInternalAurabotTurn({
      chatKey: 'private:1005',
      userMessage: '测试错误透传',
    }, { llm: llmFailJson, config: { workspace: dir } });
    assert.equal(resE.ok, false);
    assert.equal(resE.httpStatus, 502);
    assert.ok(!resE.error.includes('结构化混排输入'));
    assert.ok(resE.error.includes('model_not_found'));
    assert.ok(!resE.error.includes(fakeKey));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('5. qq_draw_image social tool: gated by imageGenEnabled, capped at 2/turn, returns generatedImages, keeps local exec blocked', async () => {
  const dir = makeTmpDir('as-ab-draw-tool-');
  try {
    const store = new SessionStore(dir);
    const drawCalls = [];
    const makePng = (width = 1024, height = 1024) => {
      const b = Buffer.alloc(24);
      Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]).copy(b);
      b.write('IHDR', 12, 'ascii');
      b.writeUInt32BE(width, 16);
      b.writeUInt32BE(height, 20);
      return b;
    };
    const fakeDraw = async (req) => {
      drawCalls.push(req);
      const outPath = path.join(dir, 'generated', `draw-${drawCalls.length}.png`);
      fs.mkdirSync(path.dirname(outPath), { recursive: true });
      fs.writeFileSync(outPath, makePng(1024, 1024));
      return {
        ok: true,
        path: outPath,
        model: 'gpt-image-2.6-sunburst',
        size: '1024x1024',
        bytes: 4096,
      };
    };

    const baseTools = {
      tools: new Map([
        ['soul_echo_search', { name: 'soul_echo_search', description: 'echo search', parameters: { type: 'object', properties: {} } }],
        ['exec', { name: 'exec', description: 'forbidden shell', parameters: { type: 'object', properties: {} } }],
      ]),
      specs() {
        return [
          { type: 'function', function: { name: 'soul_echo_search', description: 'echo', parameters: { type: 'object', properties: {} } } },
          { type: 'function', function: { name: 'exec', description: 'shell', parameters: { type: 'object', properties: {} } } },
        ];
      },
      async execute(n) {
        return { ok: true, content: `ran:${n}` };
      },
    };

    const llmStub = {
      provider: 'ssll',
      model: 'deepseek-v4.1-flash',
      ready: () => true,
      resolveProfile: () => ({ provider: 'ssll', model: 'deepseek-v4.1-flash' }),
    };

    // A) imageGenEnabled=false 时绝不暴露 qq_draw_image
    let specsWhenDisabled = [];
    const loopDisabled = {
      llm: llmStub,
      async turn(_sid, _input, opts) {
        specsWhenDisabled = opts.tools.specs().map((s) => s.function.name);
        return { text: '没开画图', usage: { promptTokens: 5, completionTokens: 2, totalTokens: 7 } };
      },
    };
    const resOff = await executeInternalAurabotTurn({
      chatKey: 'group:1001',
      isGroup: true,
      groupId: '1001',
      userMessage: '画个小猫',
      imageGenEnabled: false,
      webSearchEnabled: false,
    }, { llm: llmStub, loop: loopDisabled, store, tools: baseTools, config: { workspace: dir, dataDir: dir }, drawImage: fakeDraw });
    assert.equal(resOff.ok, true);
    assert.deepEqual(specsWhenDisabled, ['soul_echo_search']);
    assert.equal(resOff.generatedImages, undefined);

    // B) imageGenEnabled=true 时暴露 qq_draw_image，封禁 exec，限流每回合最多 2 张，并透传 generatedImages
    let specsWhenEnabled = [];
    let execDenied = null;
    let drawRes1 = null;
    let drawRes2 = null;
    let drawRes3 = null;
    const loopEnabled = {
      llm: llmStub,
      async turn(_sid, _input, opts) {
        specsWhenEnabled = opts.tools.specs().map((s) => s.function.name);
        execDenied = await opts.tools.execute('exec', { cmd: 'whoami' });
        drawRes1 = await opts.tools.execute('qq_draw_image', { prompt: '一只在书房打盹的小黑猫', shape: 'square' });
        drawRes2 = await opts.tools.execute('qq_draw_image', { prompt: '第二张', as_gif: true });
        drawRes3 = await opts.tools.execute('qq_draw_image', { prompt: '第三张超限' });
        return { text: '画好啦，给你看看！', usage: { promptTokens: 20, completionTokens: 10, totalTokens: 30 } };
      },
    };
    const resOn = await executeInternalAurabotTurn({
      chatKey: 'group:1001',
      isGroup: true,
      groupId: '1001',
      userId: '888',
      isOwner: true,
      userMessage: '画一只小黑猫',
      imageGenEnabled: true,
      img2imgEnabled: true,
      hasCharacterRef: true,
      webSearchEnabled: false,
      turnRefImages: [{ index: 0, token: 'tr_12345678_abcd_0', label: 'ref.png' }],
    }, { llm: llmStub, loop: loopEnabled, store, tools: baseTools, config: { workspace: dir, dataDir: dir }, drawImage: fakeDraw });

    assert.equal(resOn.ok, true);
    assert.deepEqual(specsWhenEnabled.sort(), ['qq_draw_image', 'qq_inspect_painting', 'qq_painting_ledger', 'soul_echo_search']);
    assert.equal(execDenied.ok, false);
    assert.equal(execDenied.code, 'TOOL_DENIED_BY_SOCIAL_GUARD');
    assert.equal(drawRes1.ok, true);
    assert.equal(drawRes1.queuedForDelivery, true);
    assert.equal(drawRes2.ok, true);
    assert.equal(drawRes3.ok, false);
    assert.ok(drawRes3.error.includes('最多只能生成 2 张'));
    assert.equal(drawCalls.length, 2);
    assert.equal(drawCalls[0].isOwner, true);
    assert.equal(drawCalls[0].shape, 'square');
    assert.equal(drawCalls[1].asGif, true);
    assert.equal(Array.isArray(resOn.generatedImages), true);
    assert.equal(resOn.generatedImages.length, 2);
    assert.ok(resOn.generatedImages[0].endsWith('draw-1.png'));

    // C) 图生图参数透传：use_self_ref + turn_ref_indices -> useSelfRef + turnRefTokens（越界索引被静默忽略）
    drawCalls.length = 0;
    let img2imgRes = null;
    let runtimeTailSeen = '';
    const loopImg2Img = {
      llm: llmStub,
      async turn(_sid, _input, opts) {
        runtimeTailSeen = typeof opts.runtimeContext === 'function' ? opts.runtimeContext() : '';
        img2imgRes = await opts.tools.execute('qq_draw_image', {
          prompt: '在海边夕阳下回眸微笑',
          use_self_ref: true,
          turn_ref_indices: [0, 99, -1],
        });
        return { text: '按三视图和参考图画好啦！', usage: { promptTokens: 15, completionTokens: 8, totalTokens: 23 } };
      },
    };
    const resImg2Img = await executeInternalAurabotTurn({
      chatKey: 'group:1001',
      isGroup: true,
      groupId: '1001',
      userId: '888',
      isOwner: true,
      userMessage: '参考这张图画一下你自己',
      imageGenEnabled: true,
      img2imgEnabled: true,
      hasCharacterRef: true,
      turnRefImages: [{ index: 0, token: 'tr_99999999_beef_0', label: 'sunset.jpg' }],
    }, { llm: llmStub, loop: loopImg2Img, store, tools: baseTools, config: { workspace: dir, dataDir: dir }, drawImage: fakeDraw });
    assert.equal(resImg2Img.ok, true);
    assert.equal(img2imgRes.ok, true);
    assert.equal(img2imgRes.usedSelfRef, true);
    assert.equal(drawCalls.length, 1);
    assert.equal(drawCalls[0].useSelfRef, true);
    assert.deepEqual(drawCalls[0].turnRefTokens, ['tr_99999999_beef_0']);
    assert.ok(runtimeTailSeen.includes('索引 0 (sunset.jpg)'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('8. Owner private QQ avatar elevated tool view vs strict group/stranger social isolation', async () => {
  const dir = makeTmpDir('as-ab-owner-priv-');
  try {
    const store = new SessionStore(dir);
    const baseTools = new ToolRegistry();
    for (const name of ['run_shell', 'write_file', 'read_file', 'soul_echo_search', 'soul_ledger_append', 'soul_cua_action']) {
      baseTools.register({
        name,
        description: 'tool ' + name,
        parameters: { type: 'object', properties: {} },
        digest: { kind: 'text', targetArgs: [], foldPolicy: 'turn-end' },
        handler: async (_args, ctx) => ({
          ok: true,
          tool: name,
          domain: ctx.identityDomain,
          isExternal: ctx.isExternal,
          content: 'ok path=D:/AI/yanqing-agi/README.md key=sk-1234567890abcdef',
          apiKey: 'should-be-redacted',
        }),
      });
    }

    // Fail-closed: wrong domain passed to createOwnerPrivateToolView drops back to social_isolated
    const failClosed = createOwnerPrivateToolView(baseTools, {}, { identityDomain: 'social_isolated' });
    assert.deepEqual(failClosed.specs().map((s) => s.function.name), ['soul_echo_search']);
    const deniedFailClosed = await failClosed.execute('run_shell', {}, {});
    assert.equal(deniedFailClosed.ok, false);

    const llmStub = {
      provider: 'mock',
      model: 'mock-model',
      ready: () => true,
      resolveProfile: () => ({ provider: 'mock', model: 'mock-model' }),
      async chat() { return { text: 'ok', usage: {} }; },
    };

    // A) Owner private -> elevated tools + maxSteps=14 + isExternal=false + CUA still blocked + secrets redacted (paths kept)
    let privSpecs = [];
    let privMaxSteps = 0;
    let privIsExternal = null;
    let shellRes = null;
    let cuaDenied = null;
    const loopPriv = {
      llm: llmStub,
      async turn(_sid, _onEv, opts) {
        privSpecs = opts.tools.specs().map((s) => s.function.name).sort();
        privMaxSteps = opts.maxSteps;
        privIsExternal = opts.isExternal;
        shellRes = await opts.tools.execute('run_shell', { command: 'echo ok' });
        cuaDenied = await opts.tools.execute('soul_cua_action', { action: 'click' });
        return { text: '主人私聊全权工具已就绪', usage: { promptTokens: 5, completionTokens: 5, totalTokens: 10 } };
      },
    };
    const rPriv = await executeInternalAurabotTurn({
      chatKey: 'private:100001',
      isGroup: false,
      userId: '100001',
      isOwner: true,
      userMessage: '帮我查项目',
      imageGenEnabled: false,
      webSearchEnabled: true,
    }, { llm: llmStub, loop: loopPriv, store, tools: baseTools, config: { workspace: dir, dataDir: dir } });
    assert.equal(rPriv.ok, true);
    assert.equal(privMaxSteps, 14);
    assert.equal(privIsExternal, false);
    assert.deepEqual(privSpecs, ['qq_web_search', 'read_file', 'run_shell', 'soul_echo_search', 'soul_ledger_append', 'write_file']);
    assert.equal(shellRes.ok, true);
    assert.equal(shellRes.rawResult.domain, 'owner_private');
    assert.equal(shellRes.rawResult.isExternal, false);
    assert.equal(shellRes.content.includes('D:/AI/yanqing-agi/README.md'), true);
    assert.equal(shellRes.content.includes('sk-1234567890abcdef'), false);
    assert.equal(shellRes.rawResult.apiKey, '[REDACTED_SECRET]');
    assert.equal(cuaDenied.ok, false);
    assert.equal(cuaDenied.code, 'TOOL_DENIED_BY_OWNER_QQ_GUARD');

    // B) Group chat even when isOwner=true -> strictly social_isolated
    let grpSpecs = [];
    let grpMaxSteps = 0;
    let grpIsExternal = null;
    let grpDenied = null;
    const loopGrp = {
      llm: llmStub,
      async turn(_sid, _onEv, opts) {
        grpSpecs = opts.tools.specs().map((s) => s.function.name).sort();
        grpMaxSteps = opts.maxSteps;
        grpIsExternal = opts.isExternal;
        grpDenied = await opts.tools.execute('run_shell', { command: 'whoami' });
        return { text: '群聊隔离正常', usage: {} };
      },
    };
    const rGrp = await executeInternalAurabotTurn({
      chatKey: 'group:10001',
      isGroup: true,
      groupId: '10001',
      userId: '100001',
      isOwner: true,
      userMessage: '群里说话',
      imageGenEnabled: false,
      webSearchEnabled: true,
    }, { llm: llmStub, loop: loopGrp, store, tools: baseTools, config: { workspace: dir, dataDir: dir } });
    assert.equal(rGrp.ok, true);
    assert.equal(grpMaxSteps, 6);
    assert.equal(grpIsExternal, true);
    assert.deepEqual(grpSpecs, ['qq_web_search', 'soul_echo_search']);
    assert.equal(grpDenied.ok, false);
    assert.equal(grpDenied.code, 'TOOL_DENIED_BY_SOCIAL_GUARD');

    // C) Non-owner private -> strictly social_isolated
    let strangerSpecs = [];
    let strangerDenied = null;
    const loopStranger = {
      llm: llmStub,
      async turn(_sid, _onEv, opts) {
        strangerSpecs = opts.tools.specs().map((s) => s.function.name).sort();
        strangerDenied = await opts.tools.execute('write_file', { path: 'a.txt' });
        return { text: '非主人私聊隔离正常', usage: {} };
      },
    };
    const rStranger = await executeInternalAurabotTurn({
      chatKey: 'private:200002',
      isGroup: false,
      userId: '200002',
      isOwner: false,
      userMessage: '帮我写文件',
      imageGenEnabled: false,
      webSearchEnabled: false,
    }, { llm: llmStub, loop: loopStranger, store, tools: baseTools, config: { workspace: dir, dataDir: dir } });
    assert.equal(rStranger.ok, true);
    assert.deepEqual(strangerSpecs, ['soul_echo_search']);
    assert.equal(strangerDenied.ok, false);
    assert.equal(strangerDenied.code, 'TOOL_DENIED_BY_SOCIAL_GUARD');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
