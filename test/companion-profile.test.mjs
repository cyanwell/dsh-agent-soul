import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';

import { AgentLoop } from '../src/agent/loop.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import {
  COMPANION_THINKING_SAFE_MAX_TOKENS,
  buildCompanionToolView,
  loadCompanionPrefs,
  readCompanionPersona,
  resolveCompanionLlmParams,
  writeCompanionPersona,
} from '../src/companion/profile.mjs';
import {
  createStreamingActionTagFilter,
  parseCompanionReply,
} from '../src/companion/reply-parser.mjs';
import { handleCompanionHttp } from '../src/companion/http.mjs';
import { needsAuth } from '../src/web/auth.mjs';
import { classifyHttp } from '../src/security/write-manifest.mjs';

function makeTmpDir(tag) {
  return fs.mkdtempSync(path.join(os.tmpdir(), `agentsoul-companion-${tag}-`));
}

function makeMockRes() {
  const res = {
    statusCode: 0,
    headers: {},
    body: '',
    writableEnded: false,
    writeHead(status, headers = {}) {
      this.statusCode = status;
      this.headers = headers;
    },
    end(chunk) {
      if (chunk !== undefined) this.body += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk);
      this.writableEnded = true;
    },
  };
  return res;
}

function makeMockReq(method, bodyObj) {
  const req = new EventEmitter();
  req.method = method;
  req.headers = {};
  process.nextTick(() => {
    if (bodyObj !== undefined) {
      req.emit('data', Buffer.from(JSON.stringify(bodyObj), 'utf8'));
    }
    req.emit('end');
  });
  return req;
}

test('companion reply parser: streaming [act:shy] split across chunks, thinking strip, markdown strip and bubbles', () => {
  const actions = [];
  const filter = createStreamingActionTagFilter((act) => actions.push(act));
  let streamed = '';
  for (const ch of ['  [ac', 't:sh', 'y] 哼 ', '突然夸人干嘛啦|||', '笨蛋']) {
    streamed += filter.push(ch);
  }
  streamed += filter.flush();

  assert.equal(actions.length, 1);
  assert.equal(actions[0].action, 'happy');
  assert.equal(actions[0].shy, true);
  assert.equal(actions[0].source, 'tag');
  assert.equal(streamed, '哼 突然夸人干嘛啦|||笨蛋');

  const parsed = parseCompanionReply('<thinking>先分析一下</thinking>[act:happy] **好耶**！|||终于搞定啦');
  assert.equal(parsed.action, 'happy');
  assert.equal(parsed.shy, false);
  assert.equal(parsed.source, 'tag');
  assert.deepEqual(parsed.bubbles, ['好耶！', '终于搞定啦']);

  const fallback = parseCompanionReply('好困呀，先晚安咯');
  assert.equal(fallback.action, 'sleepy');
  assert.equal(fallback.source, 'fallback');
});

test('companion v41f/DeepSeek parameter adaptation prevents empty reply on fixed-thinking models', () => {
  const fastParams = resolveCompanionLlmParams(
    { id: 'deepseek-official', protocol: 'openai', model: 'deepseek-chat' },
    { lengthPreset: 'normal' }
  );
  assert.equal(fastParams.reasoningEffort, 'off');
  assert.equal(fastParams.maxTokens, 240);
  assert.equal(fastParams.thinkingSafeMode, false);

  const compactParams = resolveCompanionLlmParams(
    { id: 'deepseek-official', protocol: 'openai', model: 'deepseek-chat' },
    { lengthPreset: 'compact' }
  );
  assert.equal(compactParams.maxTokens, 160);

  const reasonerParams = resolveCompanionLlmParams(
    { id: 'deepseek-official', protocol: 'openai', model: 'deepseek-reasoner' },
    { lengthPreset: 'compact' }
  );
  assert.equal(reasonerParams.reasoningEffort, 'low');
  assert.equal(reasonerParams.thinkingSafeMode, true);
  assert.ok(reasonerParams.maxTokens >= COMPANION_THINKING_SAFE_MAX_TOKENS);
});

test('companion tool policy isolates dangerous tools and only permits readonly memory tools when enabled', async () => {
  const reg = new ToolRegistry();
  reg.register({ name: 'run_shell', description: 'shell', parameters: {}, digest: { kind: 'command', targetArgs: ['command'], foldPolicy: 'turn-end' }, handler: async () => 'boom' });
  reg.register({ name: 'write_file', description: 'write', parameters: {}, digest: { kind: 'file-edit', targetArgs: ['path'], foldPolicy: 'turn-end' }, handler: async () => 'boom' });
  reg.register({ name: 'soul_echo_search', description: 'search', parameters: {}, digest: { kind: 'search', targetArgs: ['query'], foldPolicy: 'turn-end' }, handler: async () => 'ok-search' });
  reg.register({ name: 'soul_ledger', description: 'ledger', parameters: {}, digest: { kind: 'json', targetArgs: [], foldPolicy: 'turn-end' }, handler: async () => 'ok-ledger' });

  const noneView = buildCompanionToolView(reg, 'none');
  assert.equal(noneView.specs().length, 0);
  const blocked = await noneView.execute('soul_echo_search', {});
  assert.equal(blocked.ok, false);

  const memView = buildCompanionToolView(reg, 'memory-readonly');
  const names = memView.specs().map((s) => s.function.name).sort();
  assert.deepEqual(names, ['soul_echo_search', 'soul_ledger']);
  const shellBlocked = await memView.execute('run_shell', {});
  assert.equal(shellBlocked.ok, false);
  const ledgerWriteBlocked = await memView.execute('soul_ledger', { action: 'write' });
  assert.equal(ledgerWriteBlocked.ok, false);
  const searchOk = await memView.execute('soul_echo_search', { query: 'hi' });
  assert.equal(searchOk.ok, true);
  assert.equal(searchOk.content, 'ok-search');
});

test('AgentLoop companion turn isolates main persona by default, preserves prefix cache, and streams clean action events', async () => {
  const dir = makeTmpDir('loop');
  try {
    const store = new SessionStore(path.join(dir, 'sessions'));
    const sess = store.create(dir, 'companion-pet', { id: 'pet-test-1' });
    const reg = new ToolRegistry();
    reg.register({ name: 'run_shell', description: 'shell', parameters: {}, digest: { kind: 'command', targetArgs: ['command'], foldPolicy: 'turn-end' }, handler: async () => 'nope' });

    writeCompanionPersona({ dataDir: dir }, '你是小蓝鲸桌宠，说话软萌简短。', { personaMode: 'custom' });

    const capturedCalls = [];
    const mockLlm = {
      provider: 'deepseek-official',
      protocol: 'openai',
      model: 'deepseek-chat',
      resolveProfile(opts = {}) {
        return {
          id: opts.provider || 'deepseek-official',
          protocol: 'openai',
          model: opts.model || 'deepseek-chat',
          reasoningEffort: opts.reasoningEffort || 'off',
        };
      },
      async chatRetry(messages, specs, onDelta, _retries, callOpts) {
        capturedCalls.push({ messages, specs, callOpts });
        const reply = capturedCalls.length === 1
          ? '[act:happy]好耶！刚等你呢'
          : '好困呀 先歇会儿';
        for (const piece of [reply.slice(0, 5), reply.slice(5)]) {
          onDelta && onDelta({ type: 'text', delta: piece });
        }
        return {
          text: reply,
          reasoning: '',
          toolCalls: [],
          usage: {
            protocol: 'openai',
            inputTokens: 320,
            outputTokens: 18,
            cacheReadTokens: capturedCalls.length === 1 ? 0 : 280,
            cacheWriteTokens: 0,
            cacheHitRatio: capturedCalls.length === 1 ? 0 : 0.875,
          },
        };
      },
    };

    const loop = new AgentLoop({
      store,
      llm: mockLlm,
      tools: reg,
      config: { dataDir: dir },
    });
    // 模拟主会话的重型自我层和工程人格，验证桌宠默认不继承
    loop.__selfLayer = {
      skeletonText: () => 'MAIN_SELF_ENGINEERING_RULES_SECRET_MARKER',
      liveText: () => 'MAIN_LIVE_STATE_MARKER',
    };
    loop.personaText = () => 'MAIN_IDENTITY_HEAVY_ENGINEERING_CONTRACT';

    // 第一轮：带 [act:happy] 标签
    store.append(sess.id, FRAME.USER, { text: '刚下班好累' });
    const events1 = [];
    await loop.turn(sess.id, (ev) => events1.push(ev), {
      profile: 'companion',
      companionOptions: { enableMood: true },
    });

    assert.equal(capturedCalls.length, 1);
    const sys1 = capturedCalls[0].messages.find((m) => m.role === 'system')?.content || '';
    assert.ok(sys1.includes('小蓝鲸桌宠'), 'custom companion persona must be injected into Slot 1');
    assert.ok(!sys1.includes('MAIN_SELF_ENGINEERING_RULES_SECRET_MARKER'), 'must not inherit main SELF in custom mode');
    assert.ok(!sys1.includes('MAIN_IDENTITY_HEAVY_ENGINEERING_CONTRACT'), 'must not inherit main IDENTITY in custom mode');
    assert.equal(capturedCalls[0].specs.length, 0, 'default companion toolPolicy=none must strip all tools');
    assert.equal(capturedCalls[0].callOpts.reasoningEffort, 'off');
    assert.equal(capturedCalls[0].callOpts.maxTokens, 240);

    const deltaText1 = events1.filter((e) => e.kind === 'delta' && e.type === 'text').map((e) => e.delta).join('');
    assert.equal(deltaText1, '好耶！刚等你呢', 'streamed deltas must strip leading [act:happy]');
    const actEv1 = events1.find((e) => e.kind === 'companion_action');
    assert.equal(actEv1?.action, 'happy');
    assert.equal(actEv1?.source, 'tag');

    // 第二轮：无标签回复触发兜底动作，且验证前缀缓存稳定
    store.append(sess.id, FRAME.USER, { text: '喜欢你，辛苦啦' });
    const events2 = [];
    await loop.turn(sess.id, (ev) => events2.push(ev), {
      profile: 'companion',
      companionOptions: { enableMood: true },
    });

    const actEv2 = events2.find((e) => e.kind === 'companion_action');
    assert.equal(actEv2?.action, 'sleepy');
    assert.equal(actEv2?.source, 'fallback');
    const cacheEv2 = events2.find((e) => e.kind === 'cache_telemetry');
    assert.equal(cacheEv2?.prefixStable, true, 'prefix must stay byte-stable across companion turns');

    // 验证显式 inherit-main 可选开关
    store.append(sess.id, FRAME.USER, { text: '测一下继承模式' });
    await loop.turn(sess.id, () => {}, {
      profile: 'companion',
      companionOptions: { personaMode: 'inherit-main' },
    });
    const sys3 = capturedCalls[2].messages.find((m) => m.role === 'system')?.content || '';
    assert.ok(sys3.includes('MAIN_IDENTITY_HEAVY_ENGINEERING_CONTRACT'), 'inherit-main mode should include main persona');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('companion HTTP routes, auth boundaries and readonly manifest enforcement', async () => {
  assert.equal(needsAuth('/api/companion/state', 'GET'), false);
  assert.equal(needsAuth('/api/companion/persona', 'GET'), false);
  assert.equal(needsAuth('/api/companion/persona', 'POST'), true);
  assert.equal(needsAuth('/api/companion/config', 'POST'), true);
  assert.equal(classifyHttp('POST', '/api/companion/persona').verdict, 'write');
  assert.equal(classifyHttp('POST', '/api/companion/config').verdict, 'write');
  assert.equal(classifyHttp('GET', '/api/companion/state').verdict, 'read');

  const dir = makeTmpDir('http');
  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  try {
    delete process.env.AGENT_SOUL_READONLY;
    const cfg = { dataDir: dir };

    // 1. POST /api/companion/persona
    const resSave = makeMockRes();
    await handleCompanionHttp(
      makeMockReq('POST', { text: '你是专属桌宠，温柔简短。', personaMode: 'custom' }),
      resSave,
      '/api/companion/persona',
      { config: cfg }
    );
    assert.equal(resSave.statusCode, 200);
    const saved = JSON.parse(resSave.body);
    assert.equal(saved.ok, true);
    assert.equal(saved.hasCustom, true);
    assert.equal(readCompanionPersona(cfg).text, '你是专属桌宠，温柔简短。');

    // 2. POST /api/companion/config
    const resCfg = makeMockRes();
    await handleCompanionHttp(
      makeMockReq('POST', { lengthPreset: 'compact', toolPolicy: 'memory-readonly', enableMood: true }),
      resCfg,
      '/api/companion/config',
      { config: cfg }
    );
    assert.equal(resCfg.statusCode, 200);
    const prefs = loadCompanionPrefs(cfg);
    assert.equal(prefs.lengthPreset, 'compact');
    assert.equal(prefs.toolPolicy, 'memory-readonly');
    assert.equal(prefs.enableMood, true);

    // 3. GET /api/companion/state
    const resState = makeMockRes();
    await handleCompanionHttp(makeMockReq('GET'), resState, '/api/companion/state', { config: cfg });
    assert.equal(resState.statusCode, 200);
    const st = JSON.parse(resState.body);
    assert.equal(st.ok, true);
    assert.equal(st.persona.mode, 'custom');
    assert.equal(st.prefs.lengthPreset, 'compact');

    // 4. Readonly mode blocks write routes
    process.env.AGENT_SOUL_READONLY = '1';
    const resRo = makeMockRes();
    await handleCompanionHttp(
      makeMockReq('POST', { text: 'should fail' }),
      resRo,
      '/api/companion/persona',
      { config: cfg }
    );
    assert.equal(resRo.statusCode, 403);
    assert.equal(JSON.parse(resRo.body).code, 'SOUL_READONLY');
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
