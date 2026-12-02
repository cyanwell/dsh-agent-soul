import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { loadManagedConfig, DEFAULTS } from '../src/config.mjs';
import { LlmClient, isKeylessProfile } from '../src/llm/client.mjs';
import { capabilityView, SUPPORTED_HOSTS } from '../src/web/capabilities.mjs';
import {
  shouldRedirectToSetup,
  markSetupComplete,
  readSetupState,
  installRootOf,
  dshSessionCandidates,
  setupSettingsView,
  readSavedSetupSettings,
  saveSetupConfig,
  countSessionDirs,
  handleSetupApi,
} from '../src/web/setup.mjs';
import { needsAuth } from '../src/web/auth.mjs';
import { classifyHttp } from '../src/security/write-manifest.mjs';

test('local OpenAI-compatible endpoints count as configured without a key', () => {
  assert.equal(isKeylessProfile({ id: 'ollama', baseUrl: 'http://127.0.0.1:11434/v1' }), true);
  assert.equal(isKeylessProfile({ id: 'lmstudio', baseUrl: 'http://127.0.0.1:1234/v1' }), true);
  assert.equal(isKeylessProfile({ id: 'custom', baseUrl: 'http://localhost:8080/v1' }), true);
  assert.equal(isKeylessProfile({ id: 'custom', baseUrl: 'https://api.deepseek.com' }), false);
  assert.equal(isKeylessProfile({ id: 'ollama', baseUrl: '' }), false);
  assert.equal(isKeylessProfile({ id: 'lmstudio', protocol: 'anthropic', baseUrl: 'https://api.deepseek.com/anthropic' }), false);
  assert.equal(isKeylessProfile({ id: 'ollama', protocol: 'openai', baseUrl: 'https://ollama.example.com/v1' }), false);
  assert.equal(isKeylessProfile({ id: 'ollama', protocol: 'openai', baseUrl: 'http://192.168.1.20:11434/v1' }), true);
  assert.equal(isKeylessProfile({ id: 'custom', protocol: 'openai', baseUrl: 'http://192.168.1.20:8000/v1' }), false);
  assert.equal(isKeylessProfile({ id: 'custom', baseUrl: 'http://127.0.0.1.example.com/v1' }), false);
  assert.equal(isKeylessProfile({ id: 'custom', baseUrl: 'http://127.0.0.2:9000/v1' }), true);
});

test('capabilityView returns complete Agent Soul v4 feature set with no memory mode or external addon split', () => {
  // 当前选中的供应商没 key、别的供应商有：能力清单不能把需要模型的能力标成可用
  const multi = new LlmClient({
    protocol: 'openai',
    provider: 'deepseek-official',
    baseUrl: 'https://api.deepseek.com',
    model: 'deepseek-chat',
    providers: {
      other: { id: 'other', enabled: true, protocol: 'openai', baseUrl: 'https://api.example.com/v1', apiKey: 'sk-' + 'x'.repeat(24), model: 'm' },
    },
  });
  const capsMulti = capabilityView({ llm: multi, config: { llm: { provider: 'deepseek-official' } }, root: os.tmpdir() });
  assert.equal(capsMulti.llm.ready, false, '按 chat() 默认用的那份判断');
  assert.equal('mode' in capsMulti, false, '不暴露精简 mode 字段');

  const local = new LlmClient({ protocol: 'openai', provider: 'ollama', baseUrl: 'http://127.0.0.1:11434/v1', model: 'qwen2.5:14b' });
  assert.equal(local.ready(), true);

  const remote = new LlmClient({ protocol: 'openai', provider: 'deepseek-official', baseUrl: 'https://api.deepseek.com', model: 'deepseek-chat' });
  assert.equal(remote.ready(), false);

  const caps = capabilityView({
    llm: remote,
    config: { llm: { provider: 'deepseek-official' } },
    root: os.tmpdir(),
    aurabotLoaded: true,
    aurabotState: 'mounted',
    kernel: { status: () => ({ available: true, ready: true, pid: 100, rssMb: 28 }) },
    control: { snapshot: () => [{ host: 'dsh', caps: ['mcp'] }] },
  });
  const byId = Object.fromEntries(caps.features.map((f) => [f.id, f]));
  for (const reqId of ['echo', 'memory-graph', 'semantic-search', 'huanqi', 'persona', 'local-chat', 'mobile-chat', 'aurabot-native', 'rust-kernel', 'hosts']) {
    assert.ok(byId[reqId], '完整灵魂清单必须包含: ' + reqId);
  }
  assert.equal(byId.persona.available, true);
  assert.equal(byId['aurabot-native'].available, true);
  assert.equal(byId['rust-kernel'].available, true);
  assert.equal(byId.huanqi.available, false);
  assert.match(byId.huanqi.why, /需要模型/);
  assert.match(byId.huanqi.why, /免 key 端点/);
  assert.deepEqual(caps.hosts.supported.map((h) => h.id), SUPPORTED_HOSTS.map((h) => h.id));
  assert.equal(caps.hosts.supported.length, 5);
  const rawJson = JSON.stringify(caps);
  assert.ok(!rawJson.match(/sk-/));
  assert.ok(!rawJson.includes('扩展包'), 'Aurabot 是内建原生模块，不出现外挂扩展包措辞');
  assert.ok(!rawJson.includes('精简模式'), '不出现精简模式措辞');

  const capsLocal = capabilityView({ llm: local, config: { llm: { provider: 'ollama' } }, root: os.tmpdir(), aurabotState: 'failed' });
  assert.equal(capsLocal.llm.keyless, true);
  assert.equal(capsLocal.llm.ready, true);
  assert.match(capsLocal.features.find((f) => f.id === 'aurabot-native').why, /挂载失败/);
});

test('setup: only genuinely fresh installs are redirected; completion is persisted', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-setup-'));
  try {
    const empty = { list: () => [] };
    const used = { list: () => [{ id: 's1' }] };
    assert.equal(shouldRedirectToSetup({ dataDir: dir, store: empty }), true);
    assert.equal(shouldRedirectToSetup({ dataDir: dir, store: used }), false, 'existing users are never redirected');
    markSetupComplete(dir);
    assert.equal(readSetupState(dir).completed, true);
    assert.equal(shouldRedirectToSetup({ dataDir: dir, store: empty }), false);
    assert.equal(installRootOf(path.join('C:', 'X', 'app', '1.2.6')), path.join('C:', 'X'));
    const c = dshSessionCandidates({ sync: { sourceRoot: null } }, {}, dir);
    assert.ok(Array.isArray(c) && c.every((x) => typeof x.path === 'string'));
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('saveSetupConfig saves model / keyless / authStyle / soul root / hosts atomically and strips memory mode', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'as-setup-save-'));
  try {
    fs.writeFileSync(path.join(root, 'config.json'), JSON.stringify({ dataDir: 'data', port: 7310, mode: 'memory' }, null, 2));
    const r1 = saveSetupConfig({
      llm: {
        provider: 'ollama',
        providerName: '本地 Ollama',
        protocol: 'openai',
        keyless: true,
        model: 'qwen2.5:14b',
        authStyle: 'none',
      },
      soul: { root: path.join(root, 'soul') },
      sync: { enabled: true, sourceRoot: path.join(root, 'dsh-sessions') },
      hosts: { selected: ['dsh', 'antigravity', 'claude-code', 'codex', 'openclaw', 'unknown-host'] },
    }, { root });
    assert.equal(r1.ok, true);
    assert.equal(r1.llm.keyless, true);
    assert.equal(r1.llm.configured, true);
    assert.equal(r1.llm.baseUrl, 'http://127.0.0.1:11434/v1');
    assert.equal(r1.llm.authStyle, 'none');
    assert.deepEqual(r1.hosts.selected, ['dsh', 'antigravity', 'claude-code', 'codex', 'openclaw']);
    const onDisk = JSON.parse(fs.readFileSync(path.join(root, 'config.json'), 'utf8'));
    assert.equal(onDisk.mode, undefined, '不允许残留或写入 mode: memory');
    assert.equal(onDisk.port, 7310, '保留其他配置');

    // 保存带 authStyle 与 apiKeyRef 的远端模型，且响应绝不泄露明文 key
    const fakeKey = 'sk-' + 'live-UnitTestDummyKeyValue123456';
    const r2 = saveSetupConfig({
      llm: {
        provider: 'deepseek-official',
        protocol: 'anthropic',
        baseUrl: 'https://api.deepseek.com/anthropic',
        model: 'deepseek-chat',
        authStyle: 'x-api-key',
        keyless: false,
        apiKey: fakeKey,
      },
    }, { root });
    assert.equal(r2.llm.configured, true);
    assert.equal(r2.llm.keyless, false);
    assert.equal(r2.llm.authStyle, 'x-api-key');
    assert.ok(!JSON.stringify(r2).includes(fakeKey), '返回体绝不回显明文 apiKey');

    // 非法 authStyle 拒绝
    assert.throws(() => saveSetupConfig({ llm: { authStyle: 'bogus' } }, { root }), (e) => e.code === 'INVALID_AUTH_STYLE');
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('managed preflight config still loads: DEFAULTS must not trip mobile chat disabled check', () => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'as-managed-'));
  try {
    const file = path.join(home, 'config.json');
    fs.writeFileSync(file, JSON.stringify({ dataDir: 'data' }));
    const cfg = loadManagedConfig(file, { home });
    assert.equal(cfg.chat.enabled, false);
    assert.equal(cfg.__managedTemp, true);
    assert.equal(DEFAULTS.chat, undefined, 'chat 的默认值在 CHAT_DEFAULTS，不进 DEFAULTS');
    fs.writeFileSync(file, JSON.stringify({ dataDir: 'data', chat: { enabled: true } }));
    assert.throws(() => loadManagedConfig(file, { home }), /mobile chat disabled/);
  } finally { fs.rmSync(home, { recursive: true, force: true }); }
});

test('setup status reports saved vs running settings and when a restart is needed', () => {
  const running = {
    llm: { provider: 'deepseek-official', baseUrl: 'https://api.deepseek.com', model: 'deepseek-chat', authStyle: 'auto' },
    sync: { sourceRoot: 'C:/dsh/sessions' },
    soul: { root: 'C:/soul' },
  };
  const same = setupSettingsView(running, { load: () => running, resolve: (p) => p, env: {} });
  assert.equal(same.restartRequired, false);
  assert.equal(same.sync.sourceRoot, 'C:/dsh/sessions');

  const changed = setupSettingsView(running, {
    load: () => ({
      llm: { provider: 'ollama', baseUrl: 'http://127.0.0.1:11434/v1', model: 'qwen2.5:14b', keyless: true, authStyle: 'none' },
      sync: { enabled: false, sourceRoot: null },
      soul: { root: 'C:/soul' },
    }),
    resolve: (p) => p,
    env: {},
  });
  assert.equal(changed.llm.keyless, true);
  assert.equal(changed.sync.enabled, false);
  assert.equal(changed.sync.sourceRoot, null);
  assert.equal(changed.running.sync.sourceRoot, 'C:/dsh/sessions');
  assert.equal(changed.restartRequired, true);

  const broken = setupSettingsView(running, { load: () => { throw new Error('config.json 解析失败'); }, resolve: (p) => p, env: {} });
  assert.equal(broken.restartRequired, false);
  assert.match(broken.savedError, /解析失败/);

  const envOff = setupSettingsView({ llm: {}, sync: {} }, { load: () => ({ llm: {}, sync: {} }), resolve: (p) => p, env: { AGENT_SOUL_SYNC: 'off' } });
  assert.equal(envOff.running.sync.via, 'env-off');
});

test('saved settings are read straight from config.json / config.local.json without touching env or DPAPI', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-saved-'));
  try {
    fs.writeFileSync(path.join(dir, 'config.json'), '\uFEFF' + JSON.stringify({ sync: { sourceRoot: 'a' }, llm: { apiKeyRef: 'dpapi:x', authStyle: 'bearer' }, soul: { root: 's' } }));
    fs.writeFileSync(path.join(dir, 'config.local.json'), JSON.stringify({ sync: { enabled: false } }));
    const s = readSavedSetupSettings(dir);
    assert.deepEqual(s.sync, { sourceRoot: 'a', enabled: false });
    assert.equal(s.llm.authStyle, 'bearer');
    assert.equal(s.soul.root, 's');
    fs.writeFileSync(path.join(dir, 'config.local.json'), '{oops');
    assert.throws(() => readSavedSetupSettings(dir));
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('handleSetupApi serves status, save, and complete end to end', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'as-setup-http-'));
  const dataDir = path.join(root, 'data');
  fs.mkdirSync(dataDir, { recursive: true });
  const makeRes = () => {
    const r = { code: 0, body: null };
    r.writeHead = (c) => { r.code = c; };
    r.end = (b) => { r.body = JSON.parse(b); };
    return r;
  };
  const makePostReq = (obj) => {
    const req = new EventEmitter();
    req.method = 'POST';
    queueMicrotask(() => {
      req.emit('data', Buffer.from(JSON.stringify(obj), 'utf8'));
      req.emit('end');
    });
    return req;
  };
  try {
    const config = { dataDir, llm: {} };
    const stRes = makeRes();
    handleSetupApi({ method: 'GET' }, stRes, '/api/setup/status', { config, root, configRoot: root, store: { list: () => [] } });
    assert.equal(stRes.code, 200);
    assert.equal(stRes.body.completed, false);
    assert.equal(stRes.body.host.supported.length, 5);

    const saveRes = makeRes();
    await handleSetupApi(makePostReq({ llm: { provider: 'ollama', keyless: true, model: 'qwen2.5:7b', authStyle: 'none' } }), saveRes, '/api/setup/save', { config, root, configRoot: root });
    assert.equal(saveRes.code, 200);
    assert.equal(saveRes.body.ok, true);
    assert.equal(saveRes.body.llm.keyless, true);

    const compRes = makeRes();
    await handleSetupApi(makePostReq({}), compRes, '/api/setup/complete', { config, root, configRoot: root });
    assert.equal(compRes.code, 200);
    assert.equal(compRes.body.completed, true);
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('DSH session candidates count sessions, not workspaces (sessions/<workspace>/<session>/)', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-dshcount-'));
  try {
    for (const [ws, n] of [['ws1', 3], ['ws2', 2]]) {
      for (let i = 0; i < n; i++) {
        const d = path.join(dir, ws, 'session-' + i);
        fs.mkdirSync(d, { recursive: true });
        fs.writeFileSync(path.join(d, 'session.v4.jsonl.zstd'), '');
      }
    }
    fs.mkdirSync(path.join(dir, 'ws1', 'not-a-session'));
    assert.equal(countSessionDirs(dir), 5);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
});

test('new endpoints: setup needs the main token and write manifest; capabilities and resources are reads', () => {
  assert.equal(needsAuth('/api/setup/status', 'GET'), true);
  assert.equal(needsAuth('/api/setup/save', 'POST'), true);
  assert.equal(needsAuth('/api/setup/complete', 'POST'), true);
  assert.equal(needsAuth('/api/capabilities', 'GET'), false);
  assert.equal(needsAuth('/api/resources', 'GET'), false);
  assert.equal(classifyHttp('POST', '/api/setup/save').verdict, 'write');
  assert.equal(classifyHttp('POST', '/api/setup/complete').verdict, 'write');
  assert.equal(classifyHttp('GET', '/api/resources').verdict, 'read');
  assert.equal(classifyHttp('GET', '/api/capabilities').verdict, 'read');
});
