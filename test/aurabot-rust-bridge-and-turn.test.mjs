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
  createSocialSafeToolView,
  executeInternalAurabotTurn,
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
    assert.deepEqual(seenLoopTools, ['soul_echo_graph', 'soul_echo_search'], 'AgentLoop 必须强制只看到社交只读工具');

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
    assert.equal(directCalls[0].messages[directCalls[0].messages.length - 1].content, '你好呀');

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
  assert.doesNotMatch(studioJs, /\/aurabot\/api\/state/);
  assert.doesNotMatch(studioJs, /\/aurabot\/api\/snowluma\//);
  assert.doesNotMatch(eventsHtml, /\/aurabot\/api\/snowluma\//);
  assert.match(eventsHtml, /\/api\/aurabot\/rust\/api\/snowluma\/start/);
  assert.match(eventsHtml, /\/api\/aurabot\/rust\/api\/snowluma\/stop/);
  assert.match(eventsHtml, /\/api\/aurabot\/rust\/api\/snowluma\/attach/);
});
