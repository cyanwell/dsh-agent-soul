import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { applyRunMode, MEMORY_MODE_DISABLES, loadManagedConfig, DEFAULTS } from '../src/config.mjs';
import { TOOLS, toolsForMode, MEMORY_MODE_TOOL_NAMES, isMemoryModeTool, setRunMode, currentRunMode } from '../src/adapters/mcp-tools.mjs';
import { LlmClient, isKeylessProfile } from '../src/llm/client.mjs';
import { capabilityView } from '../src/web/capabilities.mjs';
import { shouldRedirectToSetup, markSetupComplete, readSetupState, installRootOf, dshSessionCandidates, setupSettingsView, readSavedSetupSettings, countSessionDirs } from '../src/web/setup.mjs';
import { needsAuth } from '../src/web/auth.mjs';

test('memory mode switches off exactly the documented modules; unknown values mean full', () => {
  const m = applyRunMode({
    mode: 'memory', autonomy: { enabled: true, idleThresholdMinutes: 5 },
    events: { ingress: { mode: 'direct-ws', leadRelay: { enabled: true, queuePath: 'q' } }, wake: { deliver: true, x: 1 }, egress: { mode: 'onebot-http' } },
  }, {});
  assert.equal(m.mode, 'memory');
  assert.equal(m.aurabot.enabled, false);
  assert.equal(m.chat.enabled, false);
  assert.equal(m.autonomy.enabled, false);
  assert.equal(m.autonomy.idleThresholdMinutes, 5, 'other keys survive');
  assert.equal(m.events.ingress.mode, 'off');
  assert.equal(m.events.ingress.leadRelay.enabled, false, '跨会话宪章链也关');
  assert.equal(m.events.ingress.leadRelay.queuePath, 'q');
  assert.equal(m.events.wake.deliver, false, '不再叫醒会话');
  assert.equal(m.events.wake.x, 1);
  assert.equal(m.events.egress.mode, 'off', '不再往 QQ 发');
  assert.deepEqual([...MEMORY_MODE_DISABLES].sort(), ['aurabot.enabled', 'autonomy.enabled', 'chat.enabled', 'events.egress.mode', 'events.ingress.leadRelay.enabled', 'events.ingress.mode', 'events.wake.deliver']);
  assert.equal(applyRunMode({ mode: 'lite', chat: { enabled: true } }, {}).mode, 'full');
  assert.equal(applyRunMode({ mode: 'lite', chat: { enabled: true } }, {}).chat.enabled, true);
  assert.equal(applyRunMode({ mode: 'full' }, { AGENT_SOUL_MODE: 'memory' }).mode, 'memory', 'env wins');
  assert.equal(applyRunMode({ mode: 'memory' }, { AGENT_SOUL_MODE: '   ' }).mode, 'memory', '只有空白的环境变量 = 没设');
  assert.equal(applyRunMode({ mode: ' Memory ' }, {}).mode, 'memory');
});

test('MCP: memory mode lists only memory tools; full mode lists everything; the allow-list cannot be mutated', () => {
  const mem = toolsForMode('memory').map((t) => t.name);
  assert.ok(mem.length > 0 && mem.every((n) => isMemoryModeTool(n)));
  for (const n of ['soul_ledger', 'soul_autonomy', 'soul_cleanup', 'soul_ask_host']) assert.ok(!mem.includes(n), n + ' must be hidden');
  for (const n of ['soul_echo_search', 'soul_recall']) assert.ok(mem.includes(n), n + ' must stay');
  assert.equal(toolsForMode('full').length, TOOLS.length);
  for (const n of MEMORY_MODE_TOOL_NAMES) assert.ok(TOOLS.some((t) => t.name === n), 'allow-list names a real tool: ' + n);
  assert.throws(() => { MEMORY_MODE_TOOL_NAMES.push('soul_ledger'); }, TypeError);
  assert.equal(isMemoryModeTool('soul_ledger'), false);
  assert.equal(setRunMode('memory'), 'memory');
  assert.equal(currentRunMode(), 'memory', 'core 交进来的模式优先，不再另读 config.json');
  setRunMode('full');
});

test('soul_guard decides "model usable" exactly like chat() does (resolveProfile + isKeylessProfile)', () => {
  const src = fs.readFileSync(new URL('../src/adapters/mcp-tools.mjs', import.meta.url), 'utf8');
  const at = src.indexOf("if (name === 'soul_guard') {");
  const block = src.slice(at, at + 2500);
  assert.ok(block.includes('cli.resolveProfile()') && block.includes('isKeylessProfile(prof)'));
  assert.ok(!block.includes("id === 'ollama'"), '不再手抄一份免 key 判据');
});

test('local OpenAI-compatible endpoints count as configured without a key', () => {
  assert.equal(isKeylessProfile({ id: 'ollama', baseUrl: 'http://127.0.0.1:11434/v1' }), true);
  assert.equal(isKeylessProfile({ id: 'lmstudio', baseUrl: 'http://127.0.0.1:1234/v1' }), true);
  assert.equal(isKeylessProfile({ id: 'custom', baseUrl: 'http://localhost:8080/v1' }), true);
  assert.equal(isKeylessProfile({ id: 'custom', baseUrl: 'https://api.deepseek.com' }), false);
  assert.equal(isKeylessProfile({ id: 'ollama', baseUrl: '' }), false);
  // 第二轮复核修：按实际地址判断，不再只看供应商 id
  assert.equal(isKeylessProfile({ id: 'lmstudio', protocol: 'anthropic', baseUrl: 'https://api.deepseek.com/anthropic' }), false, '协议不对、地址是远端：不算免 key');
  assert.equal(isKeylessProfile({ id: 'ollama', protocol: 'openai', baseUrl: 'https://ollama.example.com/v1' }), false, '公网地址：不算');
  assert.equal(isKeylessProfile({ id: 'ollama', protocol: 'openai', baseUrl: 'http://192.168.1.20:11434/v1' }), true, '局域网另一台机器上的 Ollama');
  assert.equal(isKeylessProfile({ id: 'custom', protocol: 'openai', baseUrl: 'http://192.168.1.20:8000/v1' }), false, '非内置本地供应商的私网地址：要 key');
  assert.equal(isKeylessProfile({ id: 'custom', baseUrl: 'http://127.0.0.1.example.com/v1' }), false);
  assert.equal(isKeylessProfile({ id: 'custom', baseUrl: 'http://127.0.0.2:9000/v1' }), true);
  // 当前选中的供应商没 key、别的供应商有：能力清单不能说「可用」
  const multi = new LlmClient({ protocol: 'openai', provider: 'deepseek-official', baseUrl: 'https://api.deepseek.com', model: 'deepseek-chat',
    providers: { other: { id: 'other', enabled: true, protocol: 'openai', baseUrl: 'https://api.example.com/v1', apiKey: 'sk-' + 'x'.repeat(24), model: 'm' } } });
  const capsMulti = capabilityView({ llm: multi, config: { llm: { provider: 'deepseek-official' }, mode: 'full' }, root: os.tmpdir() });
  assert.equal(capsMulti.llm.ready, false, '按 chat() 默认用的那份判断');
  const local = new LlmClient({ protocol: 'openai', provider: 'ollama', baseUrl: 'http://127.0.0.1:11434/v1', model: 'qwen2.5:14b' });
  assert.equal(local.ready(), true);
  const remote = new LlmClient({ protocol: 'openai', provider: 'deepseek-official', baseUrl: 'https://api.deepseek.com', model: 'deepseek-chat' });
  assert.equal(remote.ready(), false);
  const caps = capabilityView({ llm: remote, config: { llm: { provider: 'deepseek-official' }, mode: 'full' }, root: os.tmpdir() });
  const byId = Object.fromEntries(caps.features.map((f) => [f.id, f]));
  assert.equal(byId.ledger.available, true);
  assert.equal(byId.huanqi.available, false);
  assert.match(byId.huanqi.why, /需要模型/);
  assert.match(byId.huanqi.why, /免 key 端点/);
  assert.ok(!JSON.stringify(caps).match(/sk-/));
  const capsLocal = capabilityView({ llm: local, config: { llm: { provider: 'ollama' }, mode: 'full' }, root: os.tmpdir(), aurabotState: 'failed' });
  assert.equal(capsLocal.llm.keyless, true);
  assert.match(capsLocal.features.find((f) => f.id === 'aurabot').why, /挂载失败/);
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

test('managed preflight config still loads: new DEFAULTS keys must not trip its "mobile chat disabled" check', () => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'as-managed-'));
  try {
    const file = path.join(home, 'config.json');
    fs.writeFileSync(file, JSON.stringify({ dataDir: 'data' }));
    const cfg = loadManagedConfig(file, { home });
    assert.equal(cfg.chat.enabled, false);
    assert.equal(cfg.__managedTemp, true);
    assert.equal(DEFAULTS.chat, undefined, 'chat 的默认值在 CHAT_DEFAULTS，不进 DEFAULTS');
    fs.writeFileSync(file, JSON.stringify({ dataDir: 'data', chat: { enabled: true } }));
    assert.throws(() => loadManagedConfig(file, { home }), /mobile chat disabled/, '显式打开手机通道仍然被拒');
  } finally { fs.rmSync(home, { recursive: true, force: true }); }
});

test('setup status reports saved vs running settings and when a restart is needed', () => {
  const running = { mode: 'full', sync: { sourceRoot: 'C:/dsh/sessions' } };
  const same = setupSettingsView(running, { load: () => running, resolve: (p) => p, env: {} });
  assert.equal(same.restartRequired, false);
  assert.equal(same.sync.sourceRoot, 'C:/dsh/sessions');
  const off = setupSettingsView(running, { load: () => ({ mode: 'memory', sync: { enabled: false, sourceRoot: null } }), resolve: (p) => p, env: {} });
  assert.equal(off.mode, 'memory', '显示已保存的模式');
  assert.equal(off.running.mode, 'full');
  assert.equal(off.sync.enabled, false);
  assert.equal(off.sync.sourceRoot, null);
  assert.equal(off.running.sync.sourceRoot, 'C:/dsh/sessions');
  assert.equal(off.restartRequired, true);
  const broken = setupSettingsView(running, { load: () => { throw new Error('config.json 解析失败'); }, resolve: (p) => p, env: {} });
  assert.equal(broken.restartRequired, false);
  assert.match(broken.savedError, /解析失败/);
  // 第二轮复核补：环境变量盖着模式时不提示「重启后生效」，而是说清楚被谁盖着；AGENT_SOUL_SYNC=off 时运行中显示不同步
  const env = setupSettingsView({ mode: 'memory', sync: {} }, { load: () => ({ mode: 'full', sync: {} }), resolve: (p) => p, env: { AGENT_SOUL_MODE: 'memory', AGENT_SOUL_SYNC: 'off' } });
  assert.deepEqual(env.envOverride, { mode: 'memory', variable: 'AGENT_SOUL_MODE' });
  assert.equal(env.restartRequired, false);
  assert.equal(env.running.sync.via, 'env-off');
});

test('saved settings are read straight from config.json / config.local.json (no env, no secrets)', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-saved-'));
  try {
    fs.writeFileSync(path.join(dir, 'config.json'), '\uFEFF' + JSON.stringify({ mode: 'memory', sync: { sourceRoot: 'a' }, llm: { apiKeyRef: 'dpapi:x' } }));
    fs.writeFileSync(path.join(dir, 'config.local.json'), JSON.stringify({ sync: { enabled: false } }));
    const s = readSavedSetupSettings(dir);
    assert.equal(s.mode, 'memory');
    assert.deepEqual(s.sync, { sourceRoot: 'a', enabled: false });
    fs.writeFileSync(path.join(dir, 'config.local.json'), '{oops');
    assert.throws(() => readSavedSetupSettings(dir));
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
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

test('new endpoints: setup needs the main token, capabilities and index status are reads', () => {
  assert.equal(needsAuth('/api/setup/status', 'GET'), true);
  assert.equal(needsAuth('/api/setup/complete', 'POST'), true);
  assert.equal(needsAuth('/api/capabilities', 'GET'), false);
});
