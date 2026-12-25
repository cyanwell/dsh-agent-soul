import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { FRAME } from '../src/session/frame.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { AgentLoop, formatFailedToolContent, resolveToolLoadMode } from '../src/agent/loop.mjs';
import { computePrefixFingerprint } from '../src/agent/context-manager.mjs';
import {
  ToolRegistry,
  CORE_TOOL_NAMES,
  TOOL_ACTIVATE_GROUP_NAME,
  resolveToolGroup,
} from '../src/tools/registry.mjs';
import { registerBuiltins } from '../src/tools/builtin.mjs';
import { registerSoulToolsBridge } from '../src/harness/soul-tools-bridge.mjs';
import { TOOLS as MCP_TOOLS } from '../src/adapters/mcp-tools.mjs';

function makeTempEnv(prefix = 'v462-ltt-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  const storeDir = path.join(dir, 'store');
  const wsDir = path.join(dir, 'ws');
  fs.mkdirSync(storeDir, { recursive: true });
  fs.mkdirSync(wsDir, { recursive: true });
  const store = new SessionStore(storeDir);
  return {
    dir,
    storeDir,
    wsDir,
    store,
    cleanup() {
      try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
    },
  };
}

function makeMockLlm(handler) {
  let callIndex = 0;
  return {
    model: 'mock-model',
    provider: 'mock',
    stat: { callSeq: 0, usageSeq: 0, usage: null },
    async chatRetry(messages, tools, onDelta, callOpts) {
      callIndex += 1;
      return handler({ callIndex, messages, tools, onDelta, callOpts });
    },
  };
}

function registerSynthetic146Tools(wsDir, { toolLoadMode = 'full' } = {}) {
  const registry = new ToolRegistry({ toolLoadMode });
  registerBuiltins(registry, { workspace: wsDir });

  // Add remaining core tools that builtin.mjs doesn't register
  const extraCore = [
    'read_file_range', 'patch_file', 'glob_files', 'grep_files', 'workspace_status',
    'job_start', 'job_output', 'job_kill', 'job_list',
    'todo_read', 'todo_write', 'ask_user', 'delegate', 'tool_log_read',
    'soul_echo_search', 'soul_echo_graph', 'soul_echo_open', 'soul_echo_stats',
    'soul_ptc_catalog', 'soul_ptc_exec',
  ];
  for (const name of extraCore) {
    if (!registry.tools.has(name)) {
      registry.register({
        name,
        effect: name.startsWith('todo_write') || name.startsWith('job_start') || name.startsWith('job_kill') || name === 'patch_file' || name === 'delegate' || name === 'soul_ptc_exec' ? 'exec' : 'read',
        description: `Core tool ${name} for file, job, todo, or ECHO operations.`,
        parameters: {
          type: 'object',
          properties: {
            query: { type: 'string', description: 'Primary input argument' },
            path: { type: 'string', description: 'Optional relative path' },
          },
        },
        handler: async (args) => ({ ok: true, tool: name, args }),
      });
    }
  }

  // Register real MCP tools not already registered
  for (const spec of MCP_TOOLS) {
    if (!spec?.name || registry.tools.has(spec.name)) continue;
    registry.register({
      name: spec.name,
      description: spec.description || `MCP tool ${spec.name}`,
      parameters: spec.inputSchema || { type: 'object', properties: {} },
      handler: async () => ({ ok: true, tool: spec.name }),
    });
  }

  // Add realistic extension groups to reach exactly 146 tools total
  const groupSpecs = [
    ['swarm', 14, 'Multi-agent swarm orchestration and messaging control tool'],
    ['committee', 14, 'Committee governance, audit, voting, and DAG review tool'],
    ['soul_cua', 10, 'Desktop GUI automation window inspection and control tool'],
    ['dejavu', 8, 'Dejavu continuity cards and recall inspection tool'],
    ['always_on', 8, 'Always-on background daemon and trigger policy tool'],
    ['team', 8, 'Cross-backend team spawning and supervision tool'],
    ['heavy_dev', 6, 'Heavy developer test gate and checkpoint tool'],
    ['soul_vm', 6, 'Isolated VM sandbox control and file inspection tool'],
    ['acp', 6, 'ACP backend registration and session snapshot tool'],
    ['live_voice', 4, 'Live voice synthesis and transcription tool'],
    ['mcp_ext__op', 10, 'External MCP extension operation tool with schema'],
  ];
  let i = 0;
  while (registry.tools.size < 146) {
    const [prefix, _target, desc] = groupSpecs[i % groupSpecs.length];
    const name = `${prefix}_ext_${i}`;
    if (!registry.tools.has(name)) {
      registry.register({
        name,
        effect: 'read',
        description: `${desc} (#${i}). Provides structured parameters for extended subsystem workflows, filtering, pagination, and diagnostics.`,
        parameters: {
          type: 'object',
          properties: {
            targetId: { type: 'string', description: 'Identifier of target resource or session' },
            action: { type: 'string', enum: ['inspect', 'run', 'list', 'update'], description: 'Operation to execute' },
            options: {
              type: 'object',
              properties: {
                limit: { type: 'integer', description: 'Maximum items to return' },
                verbose: { type: 'boolean', description: 'Include extended diagnostics' },
                filter: { type: 'string', description: 'Optional filter expression' },
              },
            },
          },
          required: ['targetId'],
        },
        handler: async (args) => ({ ok: true, tool: name, args }),
      });
    }
    i += 1;
  }

  assert.equal(registry.tools.size, 146, 'fixture must contain exactly 146 tools');
  return registry;
}

// ---------------------------------------------------------------------------
// 1. P0: loop.mjs failed tool stderr / stdout / output pass-through
// ---------------------------------------------------------------------------

test('Task1-unit: formatFailedToolContent preserves exitCode/stdout/stderr/output and deduplicates', () => {
  const nested = {
    ok: false,
    error: 'child process exited with non-zero code 1',
    exitCode: 1,
    rawResult: {
      ok: false,
      error: 'child process exited with non-zero code 1',
      exitCode: 1,
      rawResult: {
        ok: false,
        exitCode: 1,
        stdout: 'STDOUT_DIAG_LINE',
        stderr: 'STDERR_ROOT_CAUSE: missing module foo.mjs',
        output: 'STDOUT_DIAG_LINE\n[stderr]\nSTDERR_ROOT_CAUSE: missing module foo.mjs\n[exit 1]',
      },
    },
  };
  const formatted = formatFailedToolContent(nested);
  assert.match(formatted, /\[失败\] child process exited with non-zero code 1/);
  assert.match(formatted, /STDOUT_DIAG_LINE/);
  assert.match(formatted, /STDERR_ROOT_CAUSE: missing module foo\.mjs/);
  assert.match(formatted, /exit 1|exitCode=1/);
  // Must NOT duplicate stderr twice when already inside output
  assert.equal(formatted.split('STDERR_ROOT_CAUSE: missing module foo.mjs').length - 1, 1);

  // Deduplicate identical error & stderr
  const dup = formatFailedToolContent({ ok: false, error: 'boom', stderr: 'boom', exitCode: 2 });
  assert.equal(dup.split('boom').length - 1, 1);
  assert.match(dup, /exitCode=2/);

  // Plain failure stays clean
  assert.equal(formatFailedToolContent({ ok: false, error: 'denied' }), '[失败] denied');

  // Bounded truncation on huge stderr/output
  const huge = formatFailedToolContent({
    ok: false,
    error: 'child process exited with non-zero code 1',
    exitCode: 1,
    stdout: 'A'.repeat(20000),
    stderr: 'B'.repeat(20000),
  });
  assert.ok(huge.length <= 16050, `expected bounded length, got ${huge.length}`);
  assert.match(huge, /\.\.\.\[truncated\]/);
});

test('Task1-e2e: real run_shell non-zero exit passes stderr, stdout, and exitCode back to the model', async () => {
  const env = makeTempEnv('v462-stderr-');
  try {
    const registry = new ToolRegistry();
    registerBuiltins(registry, { workspace: env.wsDir });
    const sid = 'sess-stderr-e2e';
    env.store.create(env.wsDir, 'stderr-e2e', { id: sid });
    env.store.append(sid, FRAME.USER, { text: 'run failing command' });

    const seenToolMessages = [];
    const nodeExe = process.execPath;
    const cmd = `& '${nodeExe.replace(/'/g, "''")}' -e "console.log('OUT_MARKER_771'); console.error('ERR_MARKER_992_BAD_CONFIG'); process.exit(2);"; exit $LASTEXITCODE`;
    const llm = makeMockLlm(({ callIndex, messages }) => {
      if (callIndex === 1) {
        return {
          text: '',
          toolCalls: [{ id: 'tc_fail_1', name: 'run_shell', args: { command: cmd, shell: 'powershell' } }],
          usage: null,
        };
      }
      for (const m of messages) {
        if (m.role === 'tool') seenToolMessages.push(String(m.content || ''));
      }
      return { text: 'saw the real stderr', toolCalls: [], usage: null };
    });

    const loop = new AgentLoop({ store: env.store, llm, tools: registry, config: {} });
    const res = await loop.turn(sid, () => {}, { maxSteps: 4 });
    loop.dispose();

    assert.equal(res.text, 'saw the real stderr');
    assert.ok(seenToolMessages.length >= 1, 'model step 2 must receive tool result message');
    const toolBody = seenToolMessages[0];
    assert.match(toolBody, /^\[失败\]/);
    assert.match(toolBody, /OUT_MARKER_771/, 'stdout must be preserved on non-zero exit');
    assert.match(toolBody, /ERR_MARKER_992_BAD_CONFIG/, 'stderr must be preserved on non-zero exit');
    assert.match(toolBody, /exit 2|exitCode=2/, 'exit code must be preserved');
  } finally {
    env.cleanup();
  }
});

// ---------------------------------------------------------------------------
// 2. P1: real-time provider usage backfill (missing strictly null, never 0)
// ---------------------------------------------------------------------------

test('Task2: cache_telemetry & engine snapshot backfill real providerInputTokens and keep missing strictly null', async () => {
  const env = makeTempEnv('v462-usage-');
  try {
    const registry = new ToolRegistry();
    registerBuiltins(registry, { workspace: env.wsDir });
    const sid = 'sess-usage-backfill';
    env.store.create(env.wsDir, 'usage-backfill', { id: sid });
    env.store.append(sid, FRAME.USER, { text: 'step 1 missing usage' });

    let mode = 'missing';
    const llm = makeMockLlm(() => {
      if (mode === 'missing') {
        return { text: 'no usage yet', toolCalls: [], usage: null };
      }
      if (mode === 'measured') {
        return {
          text: 'real usage here',
          toolCalls: [],
          usage: {
            protocol: 'openai',
            inputTokens: 4321,
            outputTokens: 89,
            cacheReadTokens: 2100,
            cacheHitRatio: 0.486,
            totalTokens: 4410,
          },
        };
      }
      if (mode === 'explicit-zero-cache') {
        return {
          text: 'zero cache hit',
          toolCalls: [],
          usage: {
            protocol: 'openai',
            inputTokens: 5000,
            outputTokens: 42,
            cacheReadTokens: 0,
            cacheHitRatio: 0,
            totalTokens: 5042,
          },
        };
      }
      return { text: 'missing again', toolCalls: [], usage: null };
    });

    const loop = new AgentLoop({ store: env.store, llm, tools: registry, config: {} });

    // Turn 1: usage missing -> EVERYTHING strictly null, NEVER 0
    const ev1 = [];
    await loop.turn(sid, (e) => ev1.push(e), { maxSteps: 2 });
    const t1 = ev1.find((e) => e.kind === 'cache_telemetry');
    const s1 = loop.getSessionEngineSnapshot(sid);
    assert.ok(t1 && s1);
    assert.equal(t1.lastProviderInputTokens, null);
    assert.equal(t1.lastProviderCacheReadTokens, null);
    assert.equal(t1.lastProviderCacheHitRatio, null);
    assert.equal(t1.reconciliation.providerInputTokens, null);
    assert.equal(t1.reconciliation.providerDeltaFromCompiled, null);
    assert.equal(s1.lastProviderInputTokens, null);
    assert.equal(s1.reconciliation.providerInputTokens, null);

    // Turn 2: real provider usage -> immediately backfilled in telemetry + snapshot
    mode = 'measured';
    env.store.append(sid, FRAME.USER, { text: 'step 2 measured usage' });
    const ev2 = [];
    await loop.turn(sid, (e) => ev2.push(e), { maxSteps: 2 });
    const t2 = ev2.find((e) => e.kind === 'cache_telemetry');
    const s2 = loop.getSessionEngineSnapshot(sid);
    assert.ok(t2 && s2);
    assert.equal(t2.lastProviderInputTokens, 4321);
    assert.equal(t2.lastProviderCacheReadTokens, 2100);
    assert.equal(t2.lastProviderCacheHitRatio, 0.486);
    assert.equal(t2.reconciliation.providerInputTokens, 4321);
    assert.equal(t2.reconciliation.providerDeltaFromCompiled, 4321 - t2.reconciliation.compiledTotalTokens);
    assert.equal(s2.lastProviderInputTokens, 4321);
    assert.equal(s2.lastProviderCacheReadTokens, 2100);
    assert.equal(s2.lastProviderCacheHitRatio, 0.486);
    assert.equal(s2.reconciliation.providerInputTokens, 4321);

    // Turn 3: missing usage after measured -> preserve lastProvider*, keep current reconciliation.providerInputTokens null
    mode = 'missing-after';
    env.store.append(sid, FRAME.USER, { text: 'step 3 missing again' });
    const ev3 = [];
    await loop.turn(sid, (e) => ev3.push(e), { maxSteps: 2 });
    const t3 = ev3.find((e) => e.kind === 'cache_telemetry');
    assert.ok(t3);
    assert.equal(t3.lastProviderInputTokens, 4321);
    assert.equal(t3.lastProviderCacheReadTokens, 2100);
    assert.equal(t3.lastProviderCacheHitRatio, 0.486);
    assert.equal(t3.reconciliation.providerInputTokens, null);
    assert.equal(t3.reconciliation.providerDeltaFromCompiled, null);

    // Turn 4: explicit cacheReadTokens=0 -> preserved as real 0
    mode = 'explicit-zero-cache';
    env.store.append(sid, FRAME.USER, { text: 'step 4 explicit zero' });
    const ev4 = [];
    await loop.turn(sid, (e) => ev4.push(e), { maxSteps: 2 });
    const t4 = ev4.find((e) => e.kind === 'cache_telemetry');
    assert.ok(t4);
    assert.equal(t4.lastProviderInputTokens, 5000);
    assert.equal(t4.lastProviderCacheReadTokens, 0);
    assert.equal(t4.lastProviderCacheHitRatio, 0);
    assert.equal(t4.reconciliation.providerInputTokens, 5000);

    loop.dispose();
  } finally {
    env.cleanup();
  }
});

// ---------------------------------------------------------------------------
// 3. P1: tiered on-demand tool routing & >=60% opening toolsTokens reduction
// ---------------------------------------------------------------------------

test('Task3-tax: 146-tool tiered mode cuts opening toolsTokens by >= 60% vs full mode', () => {
  const env = makeTempEnv('v462-tax-');
  try {
    const registry = registerSynthetic146Tools(env.wsDir, { toolLoadMode: 'full' });

    const fullSpecs = registry.specs();
    const tieredSpecs = registry.specs('global', { mode: 'tiered' });

    const fullFp = computePrefixFingerprint([], fullSpecs);
    const tieredFp = computePrefixFingerprint([], tieredSpecs);

    const reduction = (fullFp.toolsTokens - tieredFp.toolsTokens) / fullFp.toolsTokens;
    console.log(
      `[TOOL_TAX_BENCH] totalTools=${registry.tools.size} fullSpecs=${fullSpecs.length} tieredSpecs=${tieredSpecs.length} `
      + `fullToolsTokens=${fullFp.toolsTokens} tieredToolsTokens=${tieredFp.toolsTokens} `
      + `reduction=${(reduction * 100).toFixed(2)}%`
    );

    assert.equal(fullSpecs.length, 146);
    assert.ok(tieredSpecs.some((s) => s.function.name === TOOL_ACTIVATE_GROUP_NAME), 'tiered specs must expose tool_activate_group');
    assert.ok(tieredSpecs.every((s) => resolveToolGroup(s.function.name) === 'core'), 'tiered initial specs must all be core');
    assert.ok(CORE_TOOL_NAMES.has('read_file') && CORE_TOOL_NAMES.has('run_shell') && CORE_TOOL_NAMES.has('soul_echo_search'));
    assert.ok(reduction >= 0.60, `expected >= 60% reduction, got ${(reduction * 100).toFixed(2)}%`);
  } finally {
    env.cleanup();
  }
});

test('Task3-e2e: tool_activate_group activates swarm dynamically with toolSchemaVersionChanged=true and session isolation', async () => {
  const env = makeTempEnv('v462-tiered-e2e-');
  try {
    const registry = registerSynthetic146Tools(env.wsDir);
    assert.equal(resolveToolLoadMode({}, {}), 'full');
    assert.equal(resolveToolLoadMode({}, { harness: { toolLoadMode: 'tiered' } }), 'tiered');
    assert.equal(resolveToolLoadMode({ toolLoadMode: 'tiered' }, { harness: { toolLoadMode: 'full' } }), 'tiered');

    const sidA = 'sess-tiered-A';
    const sidB = 'sess-tiered-B';
    env.store.create(env.wsDir, 'tiered-A', { id: sidA });
    env.store.create(env.wsDir, 'tiered-B', { id: sidB });
    env.store.append(sidA, FRAME.USER, { text: 'activate swarm tools' });
    env.store.append(sidB, FRAME.USER, { text: 'just check visible tools' });

    const seenByCall = [];
    const llm = makeMockLlm(({ callIndex, tools }) => {
      const names = (tools || []).map((t) => t.name || t.function?.name);
      seenByCall.push({ callIndex, count: names.length, names });
      if (callIndex === 1) {
        return {
          text: '',
          toolCalls: [{ id: 'tc_act_1', name: 'tool_activate_group', args: { group: 'swarm' } }],
          usage: null,
        };
      }
      if (callIndex === 2) {
        return { text: 'swarm tools ready', toolCalls: [], usage: null };
      }
      return { text: 'session B isolated', toolCalls: [], usage: null };
    });

    const loop = new AgentLoop({
      store: env.store,
      llm,
      tools: registry,
      config: { harness: { toolLoadMode: 'tiered' } },
    });

    const eventsA = [];
    await loop.turn(sidA, (e) => eventsA.push(e), { maxSteps: 4 });

    // Step 1: only core tools (no swarm_*)
    assert.ok(seenByCall[0].names.includes('tool_activate_group'));
    assert.ok(!seenByCall[0].names.some((n) => n.startsWith('swarm_')));

    // Step 2: swarm_* dynamically added & toolSchemaVersionChanged=true emitted
    assert.ok(seenByCall[1].names.some((n) => n.startsWith('swarm_')));
    assert.ok(seenByCall[1].count > seenByCall[0].count);
    const teleA = eventsA.filter((e) => e.kind === 'cache_telemetry');
    assert.equal(teleA.length, 2);
    assert.equal(teleA[0].toolSchemaVersionChanged, false);
    assert.equal(teleA[1].toolSchemaVersionChanged, true);
    assert.equal(teleA[1].toolLoadMode, 'tiered');

    // Session B must remain isolated (no swarm_*)
    const eventsB = [];
    await loop.turn(sidB, (e) => eventsB.push(e), { maxSteps: 2 });
    assert.ok(!seenByCall[2].names.some((n) => n.startsWith('swarm_')));

    // Default 'full' mode exposes all 146 tools
    const sidFull = 'sess-full-default';
    env.store.create(env.wsDir, 'full-default', { id: sidFull });
    env.store.append(sidFull, FRAME.USER, { text: 'full mode check' });
    const loopFull = new AgentLoop({ store: env.store, llm, tools: registry, config: {} });
    await loopFull.turn(sidFull, () => {}, { maxSteps: 2 });
    assert.equal(seenByCall[3].count, 146);

    loop.dispose();
    loopFull.dispose();
  } finally {
    env.cleanup();
  }
});

test('Task3-bridge: registerSoulToolsBridge registers tool_activate_group and forwards specs opts', () => {
  const registry = new ToolRegistry();
  const fakePluginHost = {
    listMcpTools: () => [{ name: 'qq_bridge_probe', description: 'probe', inputSchema: { type: 'object', properties: {} } }],
    callMcpTool: async () => ({ ok: true }),
  };
  const bridge = registerSoulToolsBridge(registry, { pluginHost: fakePluginHost });
  try {
    assert.ok(registry.tools.has(TOOL_ACTIVATE_GROUP_NAME));
    const fullSpecs = registry.specs();
    const tieredSpecs = registry.specs('global', { mode: 'tiered' });
    assert.ok(fullSpecs.some((s) => s.function.name === 'qq_bridge_probe'));
    assert.ok(!tieredSpecs.some((s) => s.function.name === 'qq_bridge_probe'));
    assert.ok(tieredSpecs.some((s) => s.function.name === TOOL_ACTIVATE_GROUP_NAME));
  } finally {
    bridge.dispose();
  }
});
