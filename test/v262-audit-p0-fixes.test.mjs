// v2.6.2 全功能穿透审计后端 P0/P1 收口专项回归测试（覆盖全部 7 项修复）

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { EventEmitter } from 'node:events';

import { LlmClient } from '../src/llm/client.mjs';
import { listSelectableModels } from '../src/llm/providers.mjs';
import { createServer } from '../src/web/server.mjs';
import { createFirstClassRepoPluginDescriptors } from '../src/plugins/index.mjs';
import { activate as activateDejaVu, meta as dejavuMeta } from '../plugins/dejavu/index.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { detectInstall, createSnowLumaManager } from '../src/aurabot/src/snowluma/manager.js';
import { normalizeVoiceConfig, textToSpeech } from '../src/aurabot/src/voice/tts.js';
import { Autonomy, PHASE } from '../src/organs/autonomy.mjs';
import { handleThemeStoreApi, DEFAULT_STORE_REPO } from '../src/web/theme-store-http.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeMinimalServer(tmpDir, extraDeps = {}) {
  const prevHome = process.env.AGENT_SOUL_HOME;
  process.env.AGENT_SOUL_HOME = tmpDir;
  const cfgPath = path.join(tmpDir, 'config.json');
  const initialConfig = {
    dataDir: tmpDir,
    configFile: cfgPath,
    workspace: tmpDir,
    llm: {
      provider: 'deepseek-official',
      protocol: 'openai',
      baseUrl: 'https://api.deepseek.com',
      apiKey: '',
      model: 'deepseek-chat',
      maxTokens: 4096,
      providers: {},
    },
    autonomy: {
      enabled: false,
      idleThresholdMinutes: 15,
      warmupMinutes: 5,
      maxRunsPerDay: 8,
      quietHours: null,
      targetSession: null,
      pushToHost: true,
    },
    ...(extraDeps.initialConfig || {}),
  };
  fs.writeFileSync(cfgPath, JSON.stringify(initialConfig, null, 2) + '\n', 'utf8');

  const store = new SessionStore(tmpDir);
  const llm = new LlmClient(initialConfig.llm);
  const autonomy = extraDeps.autonomy || new Autonomy(store, initialConfig.autonomy, path.join(tmpDir, 'autonomy.json'));
  const srv = createServer({
    store,
    loop: { active: () => [], stats: () => ({}) },
    tools: { list: () => [] },
    config: initialConfig,
    bus: { on: () => {}, emit: () => {}, recent: () => [] },
    sched: { list: () => [] },
    persona: { summary: () => ({}), prompt: () => '' },
    autonomy,
    ledger: { views: () => ({ act: [], wait: [], stale: [] }) },
    control: { peers: () => [] },
    degradation: null,
    llm,
  });

  return {
    srv,
    cfgPath,
    config: initialConfig,
    llm,
    autonomy,
    async start() {
      await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
      const { port } = srv.address();
      const tokenPath = path.join(tmpDir, 'token.txt');
      const token = fs.existsSync(tokenPath) ? fs.readFileSync(tokenPath, 'utf8').trim() : '';
      return {
        baseUrl: `http://127.0.0.1:${port}`,
        token,
      };
    },
    async close() {
      autonomy.dispose();
      await new Promise((resolve) => srv.close(resolve));
      if (prevHome === undefined) delete process.env.AGENT_SOUL_HOME;
      else process.env.AGENT_SOUL_HOME = prevHome;
    },
  };
}

async function reqJson(baseUrl, token, method, pathname, body = null) {
  const headers = { 'X-Soul-Token': token };
  let rawBody;
  if (body !== null) {
    headers['Content-Type'] = 'application/json';
    rawBody = JSON.stringify(body);
  }
  const resp = await fetch(baseUrl + pathname, { method, headers, body: rawBody });
  const text = await resp.text();
  return { status: resp.status, json: text ? JSON.parse(text) : null };
}

// ---------------------------------------------------------------------------
// 1. P0-1: LlmClient.resolveProfile() 默认对话继承 modelOverrides
// ---------------------------------------------------------------------------
test('P0-1: LlmClient.resolveProfile 无参或未传 provider 时继承默认供应商逐模型覆写', () => {
  const client = new LlmClient({
    provider: 'my-relay',
    protocol: 'openai',
    baseUrl: 'https://relay.example.test/v1',
    apiKey: 'mock-test-key-123456',
    model: 'custom-model-a',
    maxTokens: 4096,
    reasoningEffort: 'low',
    providers: {
      'my-relay': {
        provider: 'my-relay',
        protocol: 'openai',
        baseUrl: 'https://relay.example.test/v1',
        apiKey: 'mock-test-key-123456',
        defaultModel: 'custom-model-a',
        models: ['custom-model-a', 'custom-model-b'],
        modelOverrides: {
          'custom-model-a': {
            id: 'custom-model-a',
            maxTokens: 16384,
            defaultReasoningEffort: 'high',
            disableThinkingCompat: true,
            contextWindow: 256000,
          },
          'custom-model-b': {
            id: 'custom-model-b',
            maxTokens: 8192,
            defaultReasoningEffort: 'medium',
            disableThinkingCompat: false,
            contextWindow: 128000,
          },
        },
      },
    },
  });

  // (1) 无参调用
  const p0 = client.resolveProfile();
  assert.equal(p0.model, 'custom-model-a');
  assert.equal(p0.maxTokens, 16384);
  assert.equal(p0.reasoningEffort, 'high');
  assert.equal(p0.strictNoThinking, true);
  assert.equal(p0.contextWindow, 256000);

  // (2) 常规对话传 { signal: null } 但不传 provider
  const p1 = client.resolveProfile({ signal: null });
  assert.equal(p1.maxTokens, 16384);
  assert.equal(p1.reasoningEffort, 'high');
  assert.equal(p1.strictNoThinking, true);
  assert.equal(p1.contextWindow, 256000);

  // (3) 仅切换 model 不传 provider
  const p2 = client.resolveProfile({ model: 'custom-model-b' });
  assert.equal(p2.model, 'custom-model-b');
  assert.equal(p2.maxTokens, 8192);
  assert.equal(p2.reasoningEffort, 'medium');
  assert.equal(p2.strictNoThinking, false);
  assert.equal(p2.contextWindow, 128000);

  // (4) 单次调用显式传 maxTokens / reasoningEffort 优先级高于 modelOverrides
  const p3 = client.resolveProfile({ maxTokens: 2048, reasoningEffort: 'minimal' });
  assert.equal(p3.maxTokens, 2048);
  assert.equal(p3.reasoningEffort, 'minimal');
});

// ---------------------------------------------------------------------------
// 2. P0-2 & P1-1: provider-models / custom-providers 覆写保留 + model/defaultModel 对齐
// ---------------------------------------------------------------------------
test('P0-2 & P1-1: provider-models 继承/清空覆写 + custom-providers 保覆写 + model/defaultModel 字段双向对齐', async () => {
  const tmpDir = makeTmpDir('as-v262-p02-');
  const ctx = makeMinimalServer(tmpDir);
  try {
    const { baseUrl, token } = await ctx.start();

    // 先保存自定义供应商 + 2 个模型 + 逐模型覆写
    const rCreate = await reqJson(baseUrl, token, 'POST', '/api/llm/custom-providers', {
      action: 'save',
      spec: {
        id: 'acme-gw',
        name: 'Acme Gateway',
        protocol: 'openai',
        baseUrl: 'https://gw.example.test/v1',
        model: 'acme-pro',
        models: ['acme-pro', 'acme-lite'],
        modelOverrides: {
          'acme-pro': { maxTokens: 12288, contextWindow: 200000, disableThinkingCompat: true },
          'acme-lite': { maxTokens: 6144, contextWindow: 64000 },
        },
      },
    });
    assert.equal(rCreate.status, 200);
    assert.equal(rCreate.json.ok, true);

    // P0-2a: 修改自定义供应商名称与 URL（不传 spec.modelOverrides），旧覆写不得清空
    const rRename = await reqJson(baseUrl, token, 'POST', '/api/llm/custom-providers', {
      action: 'save',
      spec: {
        id: 'acme-gw',
        name: 'Acme Gateway v2',
        protocol: 'openai',
        baseUrl: 'https://gw2.example.test/v1',
        model: 'acme-pro',
      },
    });
    assert.equal(rRename.status, 200);
    let disk = JSON.parse(fs.readFileSync(ctx.cfgPath, 'utf8'));
    assert.equal(disk.llm.providers['acme-gw'].modelOverrides['acme-pro'].maxTokens, 12288);
    assert.equal(disk.llm.providers['acme-gw'].modelOverrides['acme-lite'].maxTokens, 6144);
    assert.equal(disk.llm.providers['acme-gw'].model, 'acme-pro');
    assert.equal(disk.llm.providers['acme-gw'].defaultModel, 'acme-pro');

    // P0-2b: POST /api/llm/provider-models 不带 replaceOverrides，更新模型列表新增 acme-mini 并把 acme-lite 恢复默认(null)
    const rPm = await reqJson(baseUrl, token, 'POST', '/api/llm/provider-models', {
      provider: 'acme-gw',
      models: ['acme-pro', 'acme-lite', 'acme-mini'],
      modelOverrides: {
        'acme-lite': null,
        'acme-mini': { maxTokens: 4096, contextWindow: 32000 },
      },
    });
    assert.equal(rPm.status, 200);
    assert.equal(rPm.json.modelOverrides['acme-pro'].maxTokens, 12288, 'acme-pro 原有覆写应继承');
    assert.equal(rPm.json.modelOverrides['acme-lite'], undefined, '显式 null 应删除覆写恢复默认');
    assert.equal(rPm.json.modelOverrides['acme-mini'].contextWindow, 32000, '新模型覆写应合并');

    // P0-2c: replaceOverrides: true 整表替换清空未显式传入的覆写
    const rPmReplace = await reqJson(baseUrl, token, 'POST', '/api/llm/provider-models', {
      provider: 'acme-gw',
      models: ['acme-pro', 'acme-lite'],
      replaceOverrides: true,
      modelOverrides: {},
    });
    assert.equal(rPmReplace.status, 200);
    assert.deepEqual(rPmReplace.json.modelOverrides, {});

    // P1-1: POST /api/config 更新 llm.provider + llm.model 时同步写入 defaultModel 和 model
    const rCfg = await reqJson(baseUrl, token, 'POST', '/api/config', {
      patch: {
        'llm.provider': 'acme-gw',
        'llm.model': 'acme-lite',
      },
    });
    assert.equal(rCfg.status, 200);
    disk = JSON.parse(fs.readFileSync(ctx.cfgPath, 'utf8'));
    assert.equal(disk.llm.providers['acme-gw'].defaultModel, 'acme-lite');
    assert.equal(disk.llm.providers['acme-gw'].model, 'acme-lite');

    // P1-1 读侧兼容仅含 defaultModel 的旧配置
    const readCompatClient = new LlmClient({
      provider: 'deepseek-official',
      providers: {
        'legacy-only-dm': {
          protocol: 'openai',
          baseUrl: 'https://legacy.example.test/v1',
          apiKey: 'mock-key-abcdef',
          defaultModel: 'legacy-m1',
        },
      },
    });
    assert.equal(readCompatClient.providers.get('legacy-only-dm').model, 'legacy-m1');
    const selectable = listSelectableModels({
      llm: {
        provider: 'deepseek-official',
        providers: {
          'legacy-only-dm': {
            protocol: 'openai',
            baseUrl: 'https://legacy.example.test/v1',
            apiKey: 'mock-key-abcdef',
            defaultModel: 'legacy-m1',
          },
        },
      },
    });
    assert.ok(selectable.some((x) => x.provider === 'legacy-only-dm' && x.model === 'legacy-m1'));
  } finally {
    await ctx.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

// ---------------------------------------------------------------------------
// 3. P0-5: 既视感 DejaVu 3.1.0 版本升级、同版本不再遮蔽、timeoutMs=3000 + 未预热安全返回 + SSE 事件
// ---------------------------------------------------------------------------
test('P0-5: DejaVu 3.1.0 激活、严格版本覆盖、未预热安全返回与 dejavu_hit SSE 事件', async () => {
  const tmpDir = makeTmpDir('as-v262-dejavu-');
  try {
    // 3a) plugin.json 与 index.mjs 版本均为 3.1.0
    const mf = JSON.parse(fs.readFileSync(path.resolve('plugins/dejavu/plugin.json'), 'utf8'));
    assert.equal(mf.version, '3.1.0');
    assert.equal(dejavuMeta.version, '3.1.0');

    // 3b) 同版本号用户副本 (3.1.0) 不得遮蔽内置版本；仅严格更高版本 (3.2.0) 才避让
    const userPluginsDir = path.join(tmpDir, 'plugins');
    const userDejaVuDir = path.join(userPluginsDir, 'dejavu');
    fs.mkdirSync(userDejaVuDir, { recursive: true });
    fs.writeFileSync(path.join(userDejaVuDir, 'plugin.json'), JSON.stringify({ id: 'dejavu', version: '3.1.0' }));
    const sameVer = createFirstClassRepoPluginDescriptors({ userPluginsDir, ids: ['dejavu'] });
    assert.equal(sameVer.length, 1, '同版本号旧用户副本不应遮蔽官方内置插件');
    assert.equal(sameVer[0].version, '3.1.0');

    fs.writeFileSync(path.join(userDejaVuDir, 'plugin.json'), JSON.stringify({ id: 'dejavu', version: '3.2.0' }));
    const higherVer = createFirstClassRepoPluginDescriptors({ userPluginsDir, ids: ['dejavu'] });
    assert.equal(higherVer.length, 0, '严格更高版本用户副本应正常接管');

    // 3c) timeoutMs === 3000 且未预热完成时直接安全返回 null，不拖垮首轮
    let registeredProvider = null;
    let recallCalled = 0;
    let warmCalled = 0;
    let readyFlag = false;
    const mockEngine = {
      status: () => ({ ready: readyFlag }),
      warm: async () => { warmCalled += 1; readyFlag = true; return { ok: true }; },
      recall: async () => {
        recallCalled += 1;
        return { ok: true, hit: true, hint: '[既视感] 曾经确认过偏爱简洁实现' };
      },
      cfg: {},
    };
    const timers = [];
    const disposers = [];
    await activateDejaVu({
      dataDir: tmpDir,
      pluginDataDir: path.join(tmpDir, 'plugins', 'dejavu', 'data'),
      readonly: false,
      config: { dataDir: tmpDir },
      log: () => {},
      getService: (name) => (name === '__nativeDejaVu' ? { engine: mockEngine } : null),
      registerService: () => {},
      registerTailProvider: (p) => { registeredProvider = p; },
      registerRoute: () => {},
      registerMcpTool: () => {},
      setTimeout: (fn, ms) => { const t = setTimeout(fn, ms); t.unref?.(); timers.push(t); return t; },
      clearTimeout: (t) => clearTimeout(t),
      setInterval: (fn, ms) => { const t = setInterval(fn, ms); t.unref?.(); timers.push(t); return t; },
      clearInterval: (t) => clearInterval(t),
      onDispose: (fn) => disposers.push(fn),
    });
    assert.ok(registeredProvider, '应注册 dejavu-card tail provider');
    assert.equal(registeredProvider.id, 'dejavu-card');
    assert.equal(registeredProvider.timeoutMs, 3000);

    // 未预热时调用 → 立即安全返回 null，不阻塞等待 recall
    const coldRes = await registeredProvider.handler({ sessionId: 's1', latestUserText: '这是一段足够长的中文测试语句用来触发既视感检测' });
    assert.equal(coldRes, null);
    assert.equal(recallCalled, 0);
    assert.ok(warmCalled >= 1, '未预热时应异步触发后台预热');

    // 等待预热完成后调用 → 正常返回认识卡
    await new Promise((r) => setTimeout(r, 20));
    const warmRes = await registeredProvider.handler({ sessionId: 's1', latestUserText: '这是一段足够长的中文测试语句用来触发既视感检测' });
    assert.ok(warmRes && warmRes.id === 'dejavu-card');
    assert.equal(recallCalled, 1);

    for (const d of disposers) d();
    for (const t of timers) { clearTimeout(t); clearInterval(t); }

    // 3d) AgentLoop 收集到 dejavu-card 时发轻量 SSE 事件 { type: 'dejavu_hit', count, preview }
    const store = new SessionStore(path.join(tmpDir, 'sessions'));
    const sess = store.create(tmpDir);
    store.append(sess.id, FRAME.USER, { text: '你好，帮我看下既视感卡片是否生效' });
    const fakeLlm = {
      provider: 'deepseek-official',
      model: 'deepseek-chat',
      ready: () => true,
      resolveModelInfo: () => ({ contextWindow: 128000, maxTokens: 4096 }),
      chat: async () => ({
        text: '已收到。',
        toolCalls: [],
        usage: { inputTokens: 100, outputTokens: 20, totalTokens: 120 },
      }),
    };
    const fakeWinPath = ['C:', 'Users', 'Alice', 'demo'].join('\\');
    const fakePluginHost = {
      getService: () => null,
      collectRuntimeTailSections: async () => ([
        { id: 'dejavu-card', title: '既视感认识卡', text: `过往记录：项目路径 ${fakeWinPath} 与 token Bearer mocktok12345 应脱敏` },
      ]),
    };
    const loop = new AgentLoop({
      store,
      llm: fakeLlm,
      tools: { list: () => [], specs: () => [], execute: async () => ({ ok: true }) },
      persona: { prompt: () => 'system' },
      config: { dataDir: tmpDir },
    });
    loop.__pluginHost = fakePluginHost;
    const events = [];
    await loop.turn(sess.id, (ev) => events.push(ev));
    const hitEv = events.find((e) => e && e.type === 'dejavu_hit');
    assert.ok(hitEv, '命中 dejavu-card 时必须发送 dejavu_hit 事件');
    assert.equal(hitEv.count, 1);
    assert.equal(typeof hitEv.preview, 'string');
    assert.ok(!hitEv.preview.includes('Alice'), 'preview 应脱敏用户主目录名');
    assert.ok(!hitEv.preview.includes('mocktok12345'), 'preview 应脱敏 Bearer token');
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

// ---------------------------------------------------------------------------
// 4. P0-3: SnowLuma 路径自动发现（不碰 config.js，不覆盖有效显式目录）
// ---------------------------------------------------------------------------
test('P0-3: SnowLuma detectInstall 自动发现且绝不覆盖用户有效显式目录', () => {
  const tmpDir = makeTmpDir('as-v262-snowluma-');
  try {
    const explicitDir = path.join(tmpDir, 'user-snowluma');
    const cand1Dir = path.join(tmpDir, 'cand-missing');
    const cand2Dir = path.join(tmpDir, 'cand-hit');
    fs.mkdirSync(explicitDir, { recursive: true });
    fs.mkdirSync(path.join(cand2Dir, 'config'), { recursive: true });
    fs.writeFileSync(path.join(explicitDir, 'index.mjs'), '// explicit\n');
    fs.writeFileSync(path.join(explicitDir, 'release.json'), JSON.stringify({ version: '1.15.0' }));
    fs.writeFileSync(path.join(cand2Dir, 'index.mjs'), '// discovered\n');
    fs.writeFileSync(path.join(cand2Dir, 'release.json'), JSON.stringify({ version: '1.14.9' }));
    fs.writeFileSync(path.join(cand2Dir, 'config', 'onebot.json'), JSON.stringify({
      networks: { httpServers: [{ host: '127.0.0.1', port: 3001, enable: true }] },
    }));

    // (1) 显式目录有效 → 原样使用，autoDiscovered === false
    const rDirect = detectInstall(explicitDir, { candidates: [cand1Dir, cand2Dir] });
    assert.equal(rDirect.installed, true);
    assert.equal(rDirect.dir, explicitDir);
    assert.equal(rDirect.autoDiscovered, false);
    assert.equal(rDirect.version, '1.15.0');

    // (2) 配置目录为空或不存在 → 自动发现 cand2Dir，标明 autoDiscovered: true
    const rEmpty = detectInstall('', { candidates: [cand1Dir, cand2Dir] });
    assert.equal(rEmpty.installed, true);
    assert.equal(rEmpty.dir, cand2Dir);
    assert.equal(rEmpty.autoDiscovered, true);
    assert.equal(rEmpty.version, '1.14.9');

    const rMissing = detectInstall(path.join(tmpDir, 'nonexistent'), { candidates: [cand1Dir, cand2Dir] });
    assert.equal(rMissing.installed, true);
    assert.equal(rMissing.dir, cand2Dir);
    assert.equal(rMissing.autoDiscovered, true);

    // (3) 全部候选都不存在 → installed: false
    const rNone = detectInstall('', { candidates: [cand1Dir] });
    assert.equal(rNone.installed, false);
    assert.equal(rNone.autoDiscovered, false);

    // (4) createSnowLumaManager.detect / endpoint 在无显式目录时能协同工作（使用真实存在的有效目录验证不回退）
    const mgr = createSnowLumaManager({
      getConfig: () => ({ botQQ: '10001', snowluma: { dir: cand2Dir, webuiPort: 5099, webuiPassword: '' } }),
      log: { info: () => {}, warn: () => {}, debug: () => {} },
    });
    assert.equal(mgr.detect().installed, true);
    assert.equal(mgr.endpoint().httpUrl, 'http://127.0.0.1:3001');
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

// ---------------------------------------------------------------------------
// 5. P0-4: AuraBot 语音配置扁平/嵌套统一兼容与多引擎真实合成
// ---------------------------------------------------------------------------
test('P0-4: normalizeVoiceConfig 统一兼容扁平与嵌套字段，breeze/fish/volcano/minimax/cosyvoice 均可真实合成', async () => {
  const flatCfg = normalizeVoiceConfig({
    engine: 'breezeblue',
    cosyvoiceUrl: 'http://127.0.0.1:50099',
    cosyvoiceSpkId: '甜美女声',
    cosyvoiceMode: 'instruct',
    gptsovitsUrl: 'http://127.0.0.1:9899',
    httpUrlTemplate: 'http://127.0.0.1:8080/tts?q={text}',
    breezeMode: 'cloud',
    breezeUrl: 'https://api.breeze.blue',
    breezeVoiceId: 'voice-test-001',
    breezeApiKey: 'mock-breeze-key',
    volcanoVoiceType: 'zh_female_vv_uranus_bigtts',
    minimaxVoiceId: 'Chinese (Mandarin)_Soft_Girl',
    minimaxModel: 'speech-2.8-turbo',
    fishReferenceId: 'fish-ref-001',
  });
  assert.equal(flatCfg.engine, 'breeze');
  assert.equal(flatCfg.cosyvoice.url, 'http://127.0.0.1:50099');
  assert.equal(flatCfg.cosyvoice.spkId, '甜美女声');
  assert.equal(flatCfg.cosyvoice.mode, 'instruct');
  assert.equal(flatCfg.gptsovits.url, 'http://127.0.0.1:9899');
  assert.equal(flatCfg.http.urlTemplate, 'http://127.0.0.1:8080/tts?q={text}');
  assert.equal(flatCfg.breeze.voiceId, 'voice-test-001');
  assert.equal(flatCfg.breeze.apiKey, 'mock-breeze-key');
  assert.equal(flatCfg.volcano.voiceType, 'zh_female_vv_uranus_bigtts');
  assert.equal(flatCfg.minimax.voiceId, 'Chinese (Mandarin)_Soft_Girl');
  assert.equal(flatCfg.fish.referenceId, 'fish-ref-001');

  // 嵌套旧格式保持 100% 兼容
  const nestedCfg = normalizeVoiceConfig({
    engine: 'cosyvoice',
    cosyvoice: { url: 'http://127.0.0.1:50123', spkId: '旧音色', mode: 'sft' },
  });
  assert.equal(nestedCfg.cosyvoice.url, 'http://127.0.0.1:50123');
  assert.equal(nestedCfg.cosyvoice.spkId, '旧音色');

  // 构造最小合法 MP3 payload (>= 400 bytes, ID3 header)
  const fakeMp3 = Buffer.concat([Buffer.from('ID3\x03\x00\x00\x00\x00\x00\x00'), Buffer.alloc(600, 0x55)]);
  const createdFiles = [];
  try {
    // 5a) BreezeBlue（扁平字段）
    const calls = [];
    const mockFetchMp3 = async (url, init) => {
      calls.push({ url: String(url), method: init?.method, headers: init?.headers, body: init?.body });
      return {
        ok: true,
        status: 200,
        headers: { get: () => 'audio/mpeg' },
        arrayBuffer: async () => fakeMp3.buffer.slice(fakeMp3.byteOffset, fakeMp3.byteOffset + fakeMp3.byteLength),
      };
    };
    const rBreeze = await textToSpeech('你好世界', {
      engine: 'breeze',
      breezeUrl: 'https://api.breeze.blue',
      breezeVoiceId: 'voice-test-001',
      breezeApiKey: 'mock-breeze-key',
      fetchImpl: mockFetchMp3,
    });
    createdFiles.push(rBreeze.file);
    assert.equal(rBreeze.engine, 'breeze');
    assert.ok(fs.existsSync(rBreeze.file));
    assert.ok(calls[0].url.includes('/v1/text-to-speech/voice-test-001'));

    // 5b) Fish Audio（扁平字段）
    const rFish = await textToSpeech('测试鱼音', {
      engine: 'fish',
      fishReferenceId: 'fish-ref-001',
      fishApiKey: 'mock-fish-key',
      fetchImpl: mockFetchMp3,
    });
    createdFiles.push(rFish.file);
    assert.equal(rFish.engine, 'fish');
    assert.ok(calls[1].url.includes('/v1/tts'));
    assert.ok(String(calls[1].body).includes('fish-ref-001'));

    // 5c) Volcano（JSON base64 回包）
    const mockFetchVolcano = async (url, init) => {
      calls.push({ url: String(url), body: init?.body });
      const j = Buffer.from(JSON.stringify({ code: 3000, data: fakeMp3.toString('base64') }), 'utf8');
      return {
        ok: true,
        status: 200,
        headers: { get: () => 'application/json' },
        arrayBuffer: async () => j.buffer.slice(j.byteOffset, j.byteOffset + j.byteLength),
      };
    };
    const rVolcano = await textToSpeech('火山测试', {
      engine: 'volcano',
      volcanoVoiceType: 'zh_female_vv_uranus_bigtts',
      volcanoApiKey: 'mockapp:mocktoken',
      fetchImpl: mockFetchVolcano,
    });
    createdFiles.push(rVolcano.file);
    assert.equal(rVolcano.engine, 'volcano');
    assert.ok(String(calls[2].body).includes('zh_female_vv_uranus_bigtts'));

    // 5d) MiniMax（JSON hex 回包）
    const mockFetchMinimax = async (url, init) => {
      calls.push({ url: String(url), body: init?.body });
      const j = Buffer.from(JSON.stringify({ data: { audio: fakeMp3.toString('hex') }, base_resp: { status_code: 0 } }), 'utf8');
      return {
        ok: true,
        status: 200,
        headers: { get: () => 'application/json' },
        arrayBuffer: async () => j.buffer.slice(j.byteOffset, j.byteOffset + j.byteLength),
      };
    };
    const rMini = await textToSpeech('迷你测试', {
      engine: 'minimax',
      minimaxVoiceId: 'Chinese (Mandarin)_Soft_Girl',
      minimaxModel: 'speech-2.8-turbo',
      minimaxApiKey: 'mock-minimax-key',
      fetchImpl: mockFetchMinimax,
    });
    createdFiles.push(rMini.file);
    assert.equal(rMini.engine, 'minimax');
    assert.ok(String(calls[3].body).includes('speech-2.8-turbo'));

    // 5e) CosyVoice 扁平字段
    const rCosy = await textToSpeech('扁平可西', {
      engine: 'cosyvoice',
      cosyvoiceUrl: 'http://127.0.0.1:50099',
      cosyvoiceSpkId: '中文女',
      fetchImpl: mockFetchMp3,
    });
    createdFiles.push(rCosy.file);
    assert.equal(rCosy.engine, 'cosyvoice');
    assert.ok(calls[4].url.startsWith('http://127.0.0.1:50099/inference_sft'));
  } finally {
    for (const f of createdFiles) {
      try { fs.unlinkSync(f); } catch {}
    }
  }
});

// ---------------------------------------------------------------------------
// 6. P1-3: autonomy 开关热生效与定时器防泄漏
// ---------------------------------------------------------------------------
test('P1-3: Autonomy.reconfigure 热生效且动态启停空闲定时器，POST /api/config 无需重启', async () => {
  const tmpDir = makeTmpDir('as-v262-autonomy-');
  const ctx = makeMinimalServer(tmpDir);
  try {
    const { baseUrl, token } = await ctx.start();
    assert.equal(ctx.autonomy.config.enabled, false);
    assert.equal(ctx.autonomy.isIdleTimerRunning(), false);
    assert.equal(ctx.autonomy.check().phase, PHASE.DISABLED);

    // 经 POST /api/config 热开启自主并修改阈值/上限/勿扰时段
    const rOn = await reqJson(baseUrl, token, 'POST', '/api/config', {
      patch: {
        'autonomy.enabled': true,
        'autonomy.idleThresholdMinutes': 25,
        'autonomy.maxRunsPerDay': 12,
        'autonomy.quietHours': [2, 6],
      },
    });
    assert.equal(rOn.status, 200);
    assert.equal(rOn.json.ok, true);
    assert.deepEqual(rOn.json.restartRequired, [], 'autonomy 属于 HOT_RELOAD_GROUPS，无需重启');
    assert.equal(ctx.autonomy.config.enabled, true);
    assert.equal(ctx.autonomy.config.idleThresholdMinutes, 25);
    assert.equal(ctx.autonomy.config.maxRunsPerDay, 12);
    assert.deepEqual(ctx.autonomy.config.quietHours, [2, 6]);
    assert.equal(ctx.autonomy.isIdleTimerRunning(), true);
    assert.equal(ctx.autonomy.manual().ok, true);

    // 重复调用 reconfigure({ enabled: true }) 不应泄漏新定时器（复用原句柄）
    const timerHandleBefore = ctx.autonomy._idleTimer;
    ctx.autonomy.reconfigure({ enabled: true, maxRunsPerDay: 15 });
    assert.equal(ctx.autonomy._idleTimer, timerHandleBefore, '重复开启不应泄漏重复定时器');
    assert.equal(ctx.autonomy.config.maxRunsPerDay, 15);

    // 经 POST /api/config 热关闭自主 → 定时器立即停止
    const rOff = await reqJson(baseUrl, token, 'POST', '/api/config', {
      patch: { 'autonomy.enabled': false },
    });
    assert.equal(rOff.status, 200);
    assert.deepEqual(rOff.json.restartRequired, []);
    assert.equal(ctx.autonomy.config.enabled, false);
    assert.equal(ctx.autonomy.isIdleTimerRunning(), false);
    assert.equal(ctx.autonomy.check().phase, PHASE.DISABLED);
  } finally {
    await ctx.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

// ---------------------------------------------------------------------------
// 7. P0-6 & P1-6: 主题商店外置资源自动推导 Release URL + 安装目录缓存安全兜底
// ---------------------------------------------------------------------------
function mockReqRes({ method = 'POST', url = '/', body = {} } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.url = url;
  req.headers = { host: '127.0.0.1:7310', 'content-type': 'application/json' };
  req.socket = { remoteAddress: '127.0.0.1' };
  req.destroy = () => {};
  process.nextTick(() => {
    req.emit('data', Buffer.from(JSON.stringify(body), 'utf8'));
    req.emit('end');
  });
  const res = {
    statusCode: 0,
    headers: {},
    bodyText: '',
    writableEnded: false,
    headersSent: false,
    writeHead(code, headers) { this.statusCode = code; this.headers = { ...(headers || {}) }; this.headersSent = true; },
    end(chunk) { if (chunk !== undefined) this.bodyText += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk); this.writableEnded = true; },
    json() { return this.bodyText ? JSON.parse(this.bodyText) : null; },
  };
  return { req, res };
}

function buildMinimalZip(name, dataBuf) {
  const nameBuf = Buffer.from(name, 'utf8');
  let crcv = 0 ^ -1;
  for (let i = 0; i < dataBuf.length; i++) {
    let c = (crcv ^ dataBuf[i]) & 0xff;
    for (let k = 0; k < 8; k++) c = c & 1 ? (c >>> 1) ^ 0xedb88320 : c >>> 1;
    crcv = (crcv >>> 8) ^ c;
  }
  const crc = (crcv ^ -1) >>> 0;
  const local = Buffer.alloc(30);
  local.writeUInt32LE(0x04034b50, 0); local.writeUInt16LE(20, 4);
  local.writeUInt32LE(crc, 14); local.writeUInt32LE(dataBuf.length, 18); local.writeUInt32LE(dataBuf.length, 22);
  local.writeUInt16LE(nameBuf.length, 26);
  const central = Buffer.alloc(46);
  central.writeUInt32LE(0x02014b50, 0); central.writeUInt16LE(20, 4); central.writeUInt16LE(20, 6);
  central.writeUInt32LE(crc, 16); central.writeUInt32LE(dataBuf.length, 20); central.writeUInt32LE(dataBuf.length, 24);
  central.writeUInt16LE(nameBuf.length, 28); central.writeUInt32LE(0, 42);
  const lp = Buffer.concat([local, nameBuf, dataBuf]);
  const cp = Buffer.concat([central, nameBuf]);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0); eocd.writeUInt16LE(1, 8); eocd.writeUInt16LE(1, 10);
  eocd.writeUInt32LE(cp.length, 12); eocd.writeUInt32LE(lp.length, 16);
  return Buffer.concat([lp, cp, eocd]);
}

test('P0-6 & P1-6: 主题商店自动推导 GitHub Release URL（维持 SHA-256 红线）+ install 目录缓存兜底', async () => {
  const tmpDir = makeTmpDir('as-v262-store-');
  const wallpapersRoot = path.join(tmpDir, 'wallpapers');
  try {
    const validPng = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x00]);
    const zipBuf = buildMinimalZip('bg.png', validPng);
    const zipSha = crypto.createHash('sha256').update(zipBuf).digest('hex');

    const themeId = 'derived-ext-theme';
    const themeDir = path.join(tmpDir, 'themes', themeId);
    fs.mkdirSync(themeDir, { recursive: true });
    fs.writeFileSync(path.join(themeDir, 'manifest.json'), JSON.stringify({
      schema: 'agentsoul.theme/v1',
      id: themeId,
      name: 'Derived Theme',
      colorScheme: 'dark',
      tokens: {
        surface: { canvas: '#060918', card: '#0B1024' },
        text: { primary: '#F3F5FF', secondary: '#B8C3E6' },
        accent: { primary: '#F6C86E' },
      },
      externalAssets: {
        pack4k: {
          filename: 'derived-pack-4k.zip',
          sha256: zipSha,
        },
        noShaPack: {
          filename: 'no-sha.zip',
        },
        badNamePack: {
          filename: '../escape.zip',
          sha256: zipSha,
        },
      },
    }));

    const fetchedUrls = [];
    const deps = {
      dataDir: tmpDir,
      wallpapersRoot,
      auth: { ok: () => true },
      fetchFn: async (u) => {
        fetchedUrls.push(String(u));
        return {
          status: 200,
          headers: { get: () => null },
          arrayBuffer: async () => zipBuf.buffer.slice(zipBuf.byteOffset, zipBuf.byteOffset + zipBuf.byteLength),
        };
      },
    };

    // P0-6a: assetSpec.url 为空且未传 downloadUrl → 自动推导 DEFAULT_STORE_REPO Release HTTPS URL
    const call1 = mockReqRes({
      url: '/api/themes/store/external-asset',
      body: { themeId, assetKey: 'pack4k' },
    });
    await handleThemeStoreApi(call1.req, call1.res, new URL(call1.req.url, 'http://127.0.0.1:7310'), deps);
    assert.equal(call1.res.statusCode, 200);
    assert.equal(call1.res.json().ok, true);
    assert.equal(call1.res.json().urlSource, 'derived-release');
    assert.equal(
      fetchedUrls[0],
      `https://github.com/${DEFAULT_STORE_REPO}/releases/latest/download/derived-pack-4k.zip`,
    );
    assert.ok(fs.existsSync(path.join(wallpapersRoot, themeId, 'bg.png')));

    // P0-6b: 传了非法 downloadUrl 时，凭安全 filename 自动推导白名单 Release URL 而非请求非法地址
    const call2 = mockReqRes({
      url: '/api/themes/store/external-asset',
      body: { themeId, assetKey: 'pack4k', downloadUrl: 'http://127.0.0.1:9999/evil.zip' },
    });
    await handleThemeStoreApi(call2.req, call2.res, new URL(call2.req.url, 'http://127.0.0.1:7310'), deps);
    assert.equal(call2.res.statusCode, 200);
    assert.equal(call2.res.json().urlSource, 'derived-release');
    assert.ok(fetchedUrls.every((u) => u.startsWith('https://github.com/')));

    // P0-6c: 强制 SHA256 红线与非法文件名红线绝不放松
    const callNoSha = mockReqRes({
      url: '/api/themes/store/external-asset',
      body: { themeId, assetKey: 'noShaPack' },
    });
    await handleThemeStoreApi(callNoSha.req, callNoSha.res, new URL(callNoSha.req.url, 'http://127.0.0.1:7310'), deps);
    assert.equal(callNoSha.res.statusCode, 400);
    assert.equal(callNoSha.res.json().code, 'SHA256_REQUIRED');

    const callBadName = mockReqRes({
      url: '/api/themes/store/external-asset',
      body: { themeId, assetKey: 'badNamePack' },
    });
    await handleThemeStoreApi(callBadName.req, callBadName.res, new URL(callBadName.req.url, 'http://127.0.0.1:7310'), deps);
    assert.equal(callBadName.res.statusCode, 400);
    assert.equal(callBadName.res.json().code, 'EXTERNAL_ASSET_URL_MISSING');

    // P1-6: install 兼容 manifestUrl 透传 + 目录缓存有效 manifest 兜底（保留 WCAG/schema 强校验）
    const cachedThemeId = 'cached-offline-theme';
    const badCachedThemeId = 'cached-bad-wcag-theme';
    fs.writeFileSync(path.join(tmpDir, 'themes-store-cache.json'), JSON.stringify({
      schema: 'agentsoul.theme-registry/v1',
      fetchedAt: Date.now(),
      themes: [
        {
          id: cachedThemeId,
          manifestUrl: `https://raw.githubusercontent.com/${DEFAULT_STORE_REPO}/v4main/themes/${cachedThemeId}/manifest.json`,
          manifest: {
            schema: 'agentsoul.theme/v1',
            id: cachedThemeId,
            name: 'Offline Cached Theme',
            colorScheme: 'dark',
            tokens: {
              surface: { canvas: '#060918', card: '#0B1024' },
              text: { primary: '#F3F5FF', secondary: '#B8C3E6' },
              accent: { primary: '#F6C86E' },
            },
          },
        },
        {
          id: badCachedThemeId,
          manifest: {
            schema: 'agentsoul.theme/v1',
            id: badCachedThemeId,
            name: 'Low Contrast Theme',
            colorScheme: 'dark',
            tokens: {
              surface: { canvas: '#111111', card: '#121212' },
              text: { primary: '#181818', secondary: '#191919' },
              accent: { primary: '#1a1a1a' },
            },
          },
        },
      ],
    }));

    const offlineDeps = {
      dataDir: tmpDir,
      wallpapersRoot,
      auth: { ok: () => true },
      fetchFn: async () => { throw new Error('offline simulated'); },
    };
    const callInstall = mockReqRes({
      url: '/api/themes/store/install',
      body: {
        id: cachedThemeId,
        manifestUrl: `https://raw.githubusercontent.com/${DEFAULT_STORE_REPO}/v4main/themes/${cachedThemeId}/manifest.json`,
      },
    });
    await handleThemeStoreApi(callInstall.req, callInstall.res, new URL(callInstall.req.url, 'http://127.0.0.1:7310'), offlineDeps);
    assert.equal(callInstall.res.statusCode, 200);
    assert.equal(callInstall.res.json().ok, true);
    assert.equal(callInstall.res.json().sourceMode, 'cache-fallback');
    assert.ok(fs.existsSync(path.join(tmpDir, 'themes', cachedThemeId, 'manifest.json')));

    // 缓存兜底依然强制过 WCAG 门禁
    const callInstallBad = mockReqRes({
      url: '/api/themes/store/install',
      body: { id: badCachedThemeId },
    });
    await handleThemeStoreApi(callInstallBad.req, callInstallBad.res, new URL(callInstallBad.req.url, 'http://127.0.0.1:7310'), offlineDeps);
    assert.equal(callInstallBad.res.statusCode, 400);
    assert.equal(callInstallBad.res.json().code, 'WCAG_GATE_FAILED');
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
