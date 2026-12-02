import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { applyRunMode, MEMORY_MODE_DISABLES, loadManagedConfig, DEFAULTS } from '../src/config.mjs';
import { TOOLS, toolsForMode, MEMORY_MODE_TOOLS } from '../src/adapters/mcp-tools.mjs';
import { LlmClient, isKeylessProfile } from '../src/llm/client.mjs';
import { capabilityView } from '../src/web/capabilities.mjs';
import { shouldRedirectToSetup, markSetupComplete, readSetupState, installRootOf, dshSessionCandidates, setupSettingsView } from '../src/web/setup.mjs';
import { needsAuth } from '../src/web/auth.mjs';

test('memory mode switches off exactly the documented modules; unknown values mean full', () => {
  const m = applyRunMode({ mode: 'memory', autonomy: { enabled: true, idleThresholdMinutes: 5 } }, {});
  assert.equal(m.mode, 'memory');
  assert.equal(m.aurabot.enabled, false);
  assert.equal(m.chat.enabled, false);
  assert.equal(m.autonomy.enabled, false);
  assert.equal(m.autonomy.idleThresholdMinutes, 5, 'other keys survive');
  assert.equal(m.events.ingress.mode, 'off');
  assert.deepEqual([...MEMORY_MODE_DISABLES].sort(), ['aurabot.enabled', 'autonomy.enabled', 'chat.enabled', 'events.ingress.mode']);
  assert.equal(applyRunMode({ mode: 'lite', chat: { enabled: true } }, {}).mode, 'full');
  assert.equal(applyRunMode({ mode: 'lite', chat: { enabled: true } }, {}).chat.enabled, true);
  assert.equal(applyRunMode({ mode: 'full' }, { AGENT_SOUL_MODE: 'memory' }).mode, 'memory', 'env wins');
});

test('MCP: memory mode lists only memory tools; full mode lists everything', () => {
  const mem = toolsForMode('memory').map((t) => t.name);
  assert.ok(mem.length > 0 && mem.every((n) => MEMORY_MODE_TOOLS.has(n)));
  for (const n of ['soul_ledger', 'soul_autonomy', 'soul_cleanup', 'soul_ask_host']) assert.ok(!mem.includes(n), n + ' must be hidden');
  for (const n of ['soul_echo_search', 'soul_recall']) assert.ok(mem.includes(n), n + ' must stay');
  assert.equal(toolsForMode('full').length, TOOLS.length);
  for (const n of MEMORY_MODE_TOOLS) assert.ok(TOOLS.some((t) => t.name === n), 'allow-list names a real tool: ' + n);
});

test('local OpenAI-compatible endpoints count as configured without a key', () => {
  assert.equal(isKeylessProfile({ id: 'ollama', baseUrl: 'http://127.0.0.1:11434/v1' }), true);
  assert.equal(isKeylessProfile({ id: 'lmstudio', baseUrl: 'http://127.0.0.1:1234/v1' }), true);
  assert.equal(isKeylessProfile({ id: 'custom', baseUrl: 'http://localhost:8080/v1' }), true);
  assert.equal(isKeylessProfile({ id: 'custom', baseUrl: 'https://api.deepseek.com' }), false);
  assert.equal(isKeylessProfile({ id: 'ollama', baseUrl: '' }), false);
  const local = new LlmClient({ protocol: 'openai', provider: 'ollama', baseUrl: 'http://127.0.0.1:11434/v1', model: 'qwen2.5:14b' });
  assert.equal(local.ready(), true);
  const remote = new LlmClient({ protocol: 'openai', provider: 'deepseek-official', baseUrl: 'https://api.deepseek.com', model: 'deepseek-chat' });
  assert.equal(remote.ready(), false);
  const caps = capabilityView({ llm: remote, config: { llm: { provider: 'deepseek-official' }, mode: 'full' }, root: os.tmpdir() });
  const byId = Object.fromEntries(caps.features.map((f) => [f.id, f]));
  assert.equal(byId.ledger.available, true);
  assert.equal(byId.huanqi.available, false);
  assert.match(byId.huanqi.why, /需要模型/);
  assert.ok(!JSON.stringify(caps).match(/sk-/));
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
  const same = setupSettingsView(running, { load: () => running, resolve: (p) => p });
  assert.equal(same.restartRequired, false);
  assert.equal(same.sync.sourceRoot, 'C:/dsh/sessions');
  const off = setupSettingsView(running, { load: () => ({ mode: 'memory', sync: { enabled: false, sourceRoot: null } }), resolve: (p) => p });
  assert.equal(off.mode, 'memory', '显示已保存的模式');
  assert.equal(off.running.mode, 'full');
  assert.equal(off.sync.enabled, false);
  assert.equal(off.sync.sourceRoot, null);
  assert.equal(off.running.sync.sourceRoot, 'C:/dsh/sessions');
  assert.equal(off.restartRequired, true);
  const broken = setupSettingsView(running, { load: () => { throw new Error('config.json 解析失败'); }, resolve: (p) => p });
  assert.equal(broken.restartRequired, false);
  assert.match(broken.savedError, /解析失败/);
});

test('new endpoints: setup needs the main token, capabilities and index status are reads', () => {
  assert.equal(needsAuth('/api/setup/status', 'GET'), true);
  assert.equal(needsAuth('/api/setup/complete', 'POST'), true);
  assert.equal(needsAuth('/api/capabilities', 'GET'), false);
});
