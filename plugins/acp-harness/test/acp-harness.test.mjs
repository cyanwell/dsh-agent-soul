/**
 * Standalone unit & integration test suite for `acp-harness` (HPA §9.4 compliant).
 *
 * Uses a self-contained mock ACP v1 stdio agent process so CI / collaborators can run it
 * deterministically on any machine without requiring third-party CLIs or credentials.
 */

import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { activate, meta } from '../index.mjs';
import { createAcpTurnAdapter } from '../lib/acp-turn-adapter.mjs';
import { normalizeBackendProfile } from '../lib/acp-profiles.mjs';
import { matchPermissionOption } from '../lib/acp-translator.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));

function createMockAcpAgentScript(tmpDir) {
  const scriptPath = path.join(tmpDir, 'mock-acp-agent.mjs');
  const code = `
import readline from 'node:readline';
const rl = readline.createInterface({ input: process.stdin });
let currentMode = 'default';
let currentModel = 'mock-model-a';
let currentEffort = 'high';
let nextReqId = 100;
const pendingClientCalls = new Map();

function send(obj) { process.stdout.write(JSON.stringify(obj) + '\\n'); }
function configOptions() {
  return [
    { id: 'model', category: 'model', currentValue: currentModel, options: [
      { value: 'mock-model-a', name: 'Mock Model A' },
      { value: 'mock-model-b', name: 'Mock Model B' },
    ]},
    { id: 'thought_level', category: 'thought_level', currentValue: currentEffort, options: [
      { value: 'low', name: 'Low' }, { value: 'high', name: 'High' }, { value: 'xhigh', name: 'XHigh' },
    ]},
    { id: 'mode', category: 'mode', currentValue: currentMode, options: [
      { value: 'default', name: 'Default' },
      { value: 'accept-edits', name: 'Accept Edits' },
      { value: 'auto', name: 'Auto' },
      { value: 'plan', name: 'Plan' },
    ]},
  ];
}
function askClient(method, params) {
  return new Promise((resolve) => {
    const id = nextReqId++;
    pendingClientCalls.set(id, resolve);
    send({ jsonrpc: '2.0', id, method, params });
  });
}

rl.on('line', async (line) => {
  const s = line.trim();
  if (!s) return;
  const msg = JSON.parse(s);
  if (msg.id && ('result' in msg || 'error' in msg)) {
    const fn = pendingClientCalls.get(msg.id);
    if (fn) { pendingClientCalls.delete(msg.id); fn(msg.result); }
    return;
  }
  if (msg.method === 'initialize') {
    send({ jsonrpc: '2.0', id: msg.id, result: {
      protocolVersion: 1,
      agentInfo: { name: 'mock-acp', version: '1.0.0' },
      agentCapabilities: { loadSession: true, promptCapabilities: { image: true }, sessionCapabilities: { list: {}, resume: {}, close: {} } },
    }});
  } else if (msg.method === 'session/new') {
    send({ jsonrpc: '2.0', id: msg.id, result: { sessionId: 'acp_sess_1', configOptions: configOptions() } });
    // Emit raw unnormalized config_option_update (category: thought_level) like real agy acp
    send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId: 'acp_sess_1', update: { sessionUpdate: 'config_option_update', configOptions: configOptions() } } });
  } else if (msg.method === 'session/set_config_option') {
    if (msg.params.configId === 'model') currentModel = msg.params.value;
    if (msg.params.configId === 'thought_level') currentEffort = msg.params.value;
    if (msg.params.configId === 'mode') currentMode = msg.params.value;
    send({ jsonrpc: '2.0', id: msg.id, result: { configOptions: configOptions() } });
  } else if (msg.method === 'session/close') {
    send({ jsonrpc: '2.0', id: msg.id, result: { ok: true } });
  } else if (msg.method === 'session/prompt') {
    const sid = msg.params.sessionId;
    const text = (msg.params.prompt || []).find((b) => b.type === 'text')?.text || '';
    send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId: sid, update: { sessionUpdate: 'agent_thought_chunk', content: { type: 'text', text: 'thinking...' } } } });
    if (text.includes('NEED_PERM')) {
      const decision = await askClient('session/request_permission', {
        sessionId: sid,
        toolCall: { toolCallId: 'tc_1', name: 'write_file', title: 'Write demo.txt' },
        options: [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }],
      });
      const chosen = decision?.outcome?.optionId || 'cancelled';
      send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId: sid, update: { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: 'perm=' + chosen + ' mode=' + currentMode + ' model=' + currentModel + ' eff=' + currentEffort } } } });
    } else {
      send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId: sid, update: { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: 'echo:' + text + ' mode=' + currentMode } } } });
    }
    send({ jsonrpc: '2.0', id: msg.id, result: { stopReason: 'end_turn' } });
  }
});
`;
  fs.writeFileSync(scriptPath, code, 'utf8');
  return scriptPath;
}

test('HPA §9.1: every plugin JS file stays strictly under 400 lines', () => {
  const files = [
    path.resolve(HERE, '../index.mjs'),
    path.resolve(HERE, '../lib/acp-profiles.mjs'),
    path.resolve(HERE, '../lib/acp-rpc.mjs'),
    path.resolve(HERE, '../lib/acp-translator.mjs'),
    path.resolve(HERE, '../lib/acp-turn-adapter.mjs'),
  ];
  for (const f of files) {
    const lines = fs.readFileSync(f, 'utf8').split(/\r?\n/).length;
    assert.ok(lines <= 400, `${path.basename(f)} has ${lines} lines (> 400 limit)`);
  }
});

test('ACP TurnAdapter bridges streaming, unified permissionMode, and QuestionStore approval', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'acp-harness-test-'));
  try {
    const mockScript = createMockAcpAgentScript(tmpDir);
    const norm = normalizeBackendProfile({
      id: 'mock-agent',
      name: 'Mock ACP Agent',
      command: process.execPath,
      args: [mockScript],
      versionArgs: [],
    });
    assert.equal(norm.ok, true);

    const adapter = createAcpTurnAdapter({
      profile: norm.profile,
      executable: process.execPath,
      version: 'mock-1.0',
      pluginDataDir: tmpDir,
      defaultCwd: tmpDir,
    });

    const events = [];
    const res = await adapter.runTurn({
      sessionId: 's_soul_demo',
      text: 'NEED_PERM please write',
      model: 'mock-model-b',
      reasoningEffort: 'max',
      permissionMode: 'accept-edits',
      onEvent: (ev) => events.push(ev),
      requestApproval: async (req) => {
        assert.ok(req.title.includes('Write demo.txt'));
        assert.deepEqual(req.options, ['Allow', 'Deny']);
        return { ok: true, decision: 'answered', answer: 'Allow' };
      },
    });

    assert.equal(res.ok, true);
    assert.equal(res.text, 'perm=allow mode=accept-edits model=mock-model-b eff=xhigh');
    assert.equal(res.reasoning, 'thinking...');
    assert.ok(events.some((e) => e.kind === 'delta' && e.type === 'reasoning'));
    assert.ok(events.some((e) => e.kind === 'delta' && e.type === 'text'));

    const models = adapter.listModels();
    assert.equal(models.length, 2);
    assert.equal(models[0].provider, 'acp:mock-agent');
    assert.equal(models[0].supportsReasoning, true, 'raw config_option_update must preserve supportsReasoning');
    assert.deepEqual(models[0].reasoningEfforts, ['low', 'high', 'xhigh']);
    assert.equal(models[0].supportsVision, true);

    await adapter.dispose();
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('HPA lifecycle: capabilities match registrations, custom backend mounts, dispose cleans all', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'acp-plugin-ctx-'));
  const registeredBackends = new Map();
  const tools = [];
  const mcpTools = [];
  const services = [];
  const cleanups = [];

  const mockHarnessRuntime = {
    registerTurnBackend(b) {
      registeredBackends.set(b.id, b);
      return () => registeredBackends.delete(b.id);
    },
  };

  const mockCtx = {
    dataDir: tmpDir,
    config: { pluginDataDir: path.join(tmpDir, 'pdata'), defaultCwd: tmpDir },
    getService: (name) => (name === 'harnessRuntime' ? mockHarnessRuntime : null),
    registerTool: async (t) => { tools.push(t); return { ok: true }; },
    registerMcpTool: async (t) => { mcpTools.push(t); return { ok: true }; },
    registerService: async (n, s) => { services.push({ n, s }); return { ok: true }; },
    onDispose: (fn) => cleanups.push(fn),
    log: () => {},
  };

  try {
    const mockScript = createMockAcpAgentScript(tmpDir);
    const act = await activate(mockCtx);
    assert.equal(act.ok, true);
    assert.equal(act.id, meta.id);

    // Exact HPA capability parity check
    assert.ok(tools.length >= 3, 'declared tool capability must register tools');
    assert.ok(mcpTools.length >= 1, 'declared mcp capability must register mcp tool');
    assert.ok(services.length >= 1, 'declared service capability must register service');

    // Register a custom standard ACP v1 backend at runtime via tool
    const regTool = tools.find((t) => t.name === 'acp_register_backend');
    const regRes = await regTool.handler({
      id: 'custom-mock',
      name: 'Custom Mock ACP',
      command: process.execPath,
      args: [mockScript],
    });
    assert.equal(regRes.ok, true);
    assert.equal(regRes.mounted, true);
    assert.ok(registeredBackends.has('acp-custom-mock'));

    // Snapshot DTO purity (JSON round-trip clean)
    const snap = await mcpTools[0].handler();
    assert.equal(snap.ok, true);
    assert.equal(snap.protocol, 'acp-v1');
    assert.doesNotThrow(() => JSON.stringify(snap));

    // Dispose cleans up every registered backend
    for (const fn of cleanups) await fn();
    assert.equal(registeredBackends.size, 0);
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Security: matchPermissionOption never escalates one-shot approval to allow_always and prioritizes deny', () => {
  const alwaysFirstOpts = [
    { optionId: 'allow_always', kind: 'allow_always', name: '总是允许' },
    { optionId: 'allow_once', kind: 'allow_once', name: '允许一次' },
    { optionId: 'reject_always', kind: 'reject_always', name: '总是拒绝' },
    { optionId: 'reject_once', kind: 'reject_once', name: '拒绝一次' },
  ];

  // 核心回归：allow_always 排在最前时，随口回复「是 / 允许 / yes / ok」只能命中 allow_once
  for (const ans of ['是', '允许', '同意', 'yes', 'ok', 'allow', '允许一次']) {
    const picked = matchPermissionOption(alwaysFirstOpts, ans);
    assert.equal(picked?.optionId, 'allow_once', `answer "${ans}" must pick allow_once, not allow_always`);
  }

  // 仅当用户显式表达「总是/始终/always」或精确点击按钮时，才允许命中 allow_always
  assert.equal(matchPermissionOption(alwaysFirstOpts, '总是允许')?.optionId, 'allow_always');
  assert.equal(matchPermissionOption(alwaysFirstOpts, 'always allow')?.optionId, 'allow_always');
  assert.equal(matchPermissionOption(alwaysFirstOpts, '本会话允许')?.optionId, 'allow_always');

  // 拒绝永远优先于 always：回「总是拒绝 / always deny」绝不误命中 allow_always
  assert.equal(matchPermissionOption(alwaysFirstOpts, '总是拒绝')?.optionId, 'reject_always');
  assert.equal(matchPermissionOption(alwaysFirstOpts, 'always deny')?.optionId, 'reject_always');
  assert.equal(matchPermissionOption(alwaysFirstOpts, '否')?.optionId, 'reject_once');
  assert.equal(matchPermissionOption(alwaysFirstOpts, '拒绝')?.optionId, 'reject_once');

  // 若后端只提供 allow_always 而无 allow_once，随口回复「是」必须返回 null（取消），绝不静默放大
  const onlyAlwaysOpts = [
    { optionId: 'allow_always', kind: 'allow_always', name: 'Always Allow' },
    { optionId: 'reject_once', kind: 'reject_once', name: 'Deny' },
  ];
  assert.equal(matchPermissionOption(onlyAlwaysOpts, '是'), null);
  assert.equal(matchPermissionOption(onlyAlwaysOpts, 'yes'), null);
  assert.equal(matchPermissionOption(onlyAlwaysOpts, 'Always Allow')?.optionId, 'allow_always');

  // 即使 kind 仅写 allow、但 name 含 Always，普通「是」也不得命中它
  const sneakyNameOpts = [
    { optionId: 'opt_1', kind: 'allow', name: 'Always allow this tool' },
    { optionId: 'opt_2', kind: 'allow', name: 'Allow' },
  ];
  assert.equal(matchPermissionOption(sneakyNameOpts, '是')?.optionId, 'opt_2');

  // 通用双按钮（Allow / Deny，不含 always）仍可正常匹配
  const simpleOpts = [
    { optionId: 'allow', kind: 'allow', name: 'Allow' },
    { optionId: 'deny', kind: 'deny', name: 'Deny' },
  ];
  assert.equal(matchPermissionOption(simpleOpts, '是')?.optionId, 'allow');
  assert.equal(matchPermissionOption(simpleOpts, '否')?.optionId, 'deny');
});
