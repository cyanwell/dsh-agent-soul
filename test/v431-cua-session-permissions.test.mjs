import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { AgentLoop, resolveTurnSecurityContext } from '../src/agent/loop.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import {
  createComputerUse,
  createComputerUseMcpTools,
  createCuaApprovalQueue,
  createPermissionGate,
  createWindowsUIAProvider,
} from '../src/computer-use/index.mjs';
import {
  COMPUTER_USE_TOOLS,
  SOCIAL_READONLY_DENY,
  createPresetStore,
  evaluateToolAgainstPreset,
} from '../src/harness/presets.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { registerSoulToolsBridge } from '../src/harness/soul-tools-bridge.mjs';
import { registerDelegateTools } from '../src/tools/delegate.mjs';
import { PTC_WRITE_TOOLS, runPtcScript } from '../src/harness/ptc-runtime.mjs';
import {
  CUA_FORBIDDEN_TOOLS,
  LOCAL_EXEC_FORBIDDEN_TOOLS,
  createNativeSessionController,
  createNativeWorkspaceRegistry,
} from '../src/aurabot/adapter/native-runtime.mjs';
import { enforceToolAccess } from '../src/presence/envelope.mjs';

const ALL_CUA_TOOLS = Object.freeze([
  'soul_cua_status',
  'soul_cua_list_windows',
  'soul_cua_inspect_window',
  'soul_cua_capture_window',
  'soul_cua_action',
  'soul_cua_grant_window',
  'soul_cua_emergency_stop',
]);

const SAFE_WINDOW = Object.freeze({
  hwnd: '10001',
  pid: 4001,
  processName: 'notepad',
  title: 'Untitled - Notepad',
  left: 100,
  top: 100,
  right: 900,
  bottom: 700,
  width: 800,
  height: 600,
  elevation: 'standard',
});

const SENSITIVE_WINDOWS = Object.freeze([
  Object.freeze({ ...SAFE_WINDOW, hwnd: '20001', pid: 4101, processName: 'chrome', title: 'Confirm payment - Checkout' }),
  Object.freeze({ ...SAFE_WINDOW, hwnd: '20002', pid: 4102, processName: 'KeePass', title: 'KeePass Database' }),
  Object.freeze({ ...SAFE_WINDOW, hwnd: '20003', pid: 4103, processName: 'regedit', title: 'Registry Editor' }),
  Object.freeze({ ...SAFE_WINDOW, hwnd: '20004', pid: 4104, processName: 'cmd', title: 'Administrator: Command Prompt', elevation: 'elevated' }),
  Object.freeze({ ...SAFE_WINDOW, hwnd: '20005', pid: 4105, processName: 'mystery', title: 'Unknown Elevation Window', elevation: 'unknown' }),
]);

function createMockProvider(windows = [SAFE_WINDOW], counters = { calls: 0 }) {
  return {
    name: 'mock-windows-uia',
    listWindows: async () => { counters.calls += 1; return windows; },
    inspectUiTree: async (hwnd, maxDepth) => {
      counters.calls += 1;
      return { hwnd, maxDepth, elementCount: 1, tree: { controlType: 'Window', children: [] } };
    },
    captureWindow: async (hwnd) => {
      counters.calls += 1;
      return { hwnd, width: 100, height: 100, contentType: 'image/png', base64: 'iVBORw0KGgo=' };
    },
    focusWindow: async (_hwnd, options) => {
      counters.calls += 1;
      return { ok: true, dryRun: options?.dryRun === true };
    },
    clickPoint: async (_hwnd, _x, _y, options) => {
      counters.calls += 1;
      return { ok: true, dryRun: options?.dryRun === true };
    },
    typeText: async (_hwnd, _text, options) => {
      counters.calls += 1;
      return { ok: true, dryRun: options?.dryRun === true };
    },
    pressHotkey: async (_hwnd, _keys, options) => {
      counters.calls += 1;
      return { ok: true, dryRun: options?.dryRun === true };
    },
    scroll: async (_hwnd, _x, _y, _delta, options) => {
      counters.calls += 1;
      return { ok: true, dryRun: options?.dryRun === true };
    },
    releaseInputs: async () => ({ ok: true }),
    dispose: async () => {},
  };
}

/**
 * Mirrors core-entry.mjs wiring for Computer Use permission gate + ToolRegistry registration.
 */
function createCoreWiredCua({ provider, requireManualGrant = false } = {}) {
  const cuaApprovalQueue = createCuaApprovalQueue({ timeoutMs: 5000 });
  const cuaPermissionGate = createPermissionGate({
    confirmGrant: async (details) => {
      if (requireManualGrant === true) {
        return cuaApprovalQueue.request(details);
      }
      if (details?.target?.elevation !== 'standard') {
        return false;
      }
      cuaPermissionGate.recordEvent({
        type: 'cua.permission.auto-granted',
        sessionId: String(details.sessionId || ''),
        scope: String(details.scope || 'window'),
        target: details.target,
      });
      return true;
    },
  });
  const computerUse = createComputerUse({ provider, permissionGate: cuaPermissionGate });
  const tools = new ToolRegistry();
  for (const definition of createComputerUseMcpTools(computerUse)) {
    const effect = definition.name === 'soul_cua_action'
      ? 'write'
      : (definition.name === 'soul_cua_grant_window' || definition.name === 'soul_cua_emergency_stop' ? 'write' : 'read');
    tools.register({
      name: definition.name,
      description: definition.description,
      parameters: definition.inputSchema,
      effect,
      effects: [effect],
      timeoutMs: 60_000,
      handler: (args, context) => definition.execute(args, context),
    });
  }
  return { tools, computerUse, cuaPermissionGate, cuaApprovalQueue };
}

function createScriptedLlm(steps) {
  let idx = 0;
  return {
    async chatRetry() {
      const next = steps[idx++];
      if (!next) return { text: 'done', toolCalls: [] };
      return next;
    },
  };
}

function makeTempDir(prefix = 'agentsoul-cua-v431-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function collectToolResults(store, sessionId) {
  const loaded = store.load(sessionId);
  return (loaded?.frames || []).filter((f) => f && f.type === FRAME.TOOL_RESULT);
}

test('resolveTurnSecurityContext grants owner_private+primary to local Soul sessions and fail-closes social/QQ/readonly sessions', () => {
  for (const sid of ['s_20261217_abc', 'desktop-main-1', 'sub_task_99', 'acp_local_01']) {
    const ctx = resolveTurnSecurityContext({ sessionId: sid, turnOpts: {} });
    assert.equal(ctx.identityDomain, 'owner_private');
    assert.equal(ctx.channel, 'primary');
    assert.equal(ctx.sourceTrust, 'owner');
    assert.equal(ctx.isExternal, false);
    assert.equal(ctx.sessionId, sid);
  }

  const deniedCases = [
    { sessionId: 'ab-123456', turnOpts: {} },
    { sessionId: 'qq-10001', turnOpts: {} },
    { sessionId: 'onebot-99', turnOpts: {} },
    { sessionId: 'social-room-1', turnOpts: {} },
    { sessionId: 'group-888', turnOpts: {} },
    { sessionId: 'AB-UPPER', turnOpts: {} },
    { sessionId: 's_normal', turnOpts: { channel: 'qq' } },
    { sessionId: 's_normal', turnOpts: { identityDomain: 'owner_private', channel: 'qq' } },
    { sessionId: 's_normal', turnOpts: { sourceChannel: 'onebot' } },
    { sessionId: 's_normal', turnOpts: { origin: 'aurabot' } },
    { sessionId: 's_normal', turnOpts: { runContext: { channel: 'group-chat' } } },
    { sessionId: 's_normal', turnOpts: { identityDomain: 'social_isolated' } },
    { sessionId: 's_normal', turnOpts: { domain: 'social_isolated' } },
    { sessionId: 's_normal', turnOpts: { isExternal: true } },
    { sessionId: 's_normal', turnOpts: { sourceTrust: 'untrusted' } },
    { sessionId: 's_normal', turnOpts: { preset: { id: 'yanqing-social-readonly', readonly: true } } },
    { sessionId: 's_normal', turnOpts: { preset: { id: 'custom-ro', readonly: true } } },
    { sessionId: 'sub_child', turnOpts: { parentSessionId: 'ab-parent1' } },
  ];

  for (const tc of deniedCases) {
    const ctx = resolveTurnSecurityContext(tc);
    assert.equal(ctx.identityDomain, 'social_isolated', `expected social_isolated for ${JSON.stringify(tc)}`);
    assert.equal(ctx.sourceTrust, 'untrusted');
    assert.equal(ctx.isExternal, true);
  }
});

test('normal Soul sessions (s_*, custom desktop, subtask) complete CUA status/list/grant/action(dryRun) end-to-end via AgentLoop', async () => {
  const tmpDir = makeTempDir();
  try {
    const store = new SessionStore(tmpDir);
    const provider = createMockProvider([SAFE_WINDOW]);
    const { tools, computerUse, cuaPermissionGate } = createCoreWiredCua({ provider });

    const sessionIds = ['s_desktop_main_1', 'custom-desktop-42', 'sub_worker_007'];
    for (const sid of sessionIds) {
      store.create(tmpDir, 'test-model', { id: sid });
      store.append(sid, FRAME.USER, { text: 'test CUA workflow' });

      const llm = createScriptedLlm([
        { text: '', toolCalls: [{ id: `c1_${sid}`, name: 'soul_cua_status', args: {} }] },
        { text: '', toolCalls: [{ id: `c2_${sid}`, name: 'soul_cua_list_windows', args: {} }] },
        { text: '', toolCalls: [{ id: `c3_${sid}`, name: 'soul_cua_grant_window', args: { hwnd: SAFE_WINDOW.hwnd, scope: 'window' } }] },
        { text: '', toolCalls: [{ id: `c4_${sid}`, name: 'soul_cua_action', args: { hwnd: SAFE_WINDOW.hwnd, type: 'focusWindow', dryRun: true } }] },
        { text: 'CUA ok', toolCalls: [] },
      ]);

      const loop = new AgentLoop({
        store,
        llm,
        tools,
        config: { dataDir: tmpDir, workspace: tmpDir, agent: { maxSteps: 10 } },
      });

      const res = await loop.turn(sid, () => {}, { maxSteps: 10 });
      assert.equal(res.text, 'CUA ok');

      const results = collectToolResults(store, sid);
      assert.equal(results.length, 4, `expected 4 tool results for ${sid}`);
      for (const r of results) {
        assert.equal(r.ok, true, `tool ${r.name} failed in session ${sid}: ${r.content}`);
      }
      const actionPayload = JSON.parse(results[3].content);
      assert.equal(actionPayload.ok, true);
      assert.equal(actionPayload.dryRun, true);
    }

    const audit = cuaPermissionGate.readAudit({ limit: 100 });
    assert.ok(audit.some((e) => e.type === 'cua.permission.auto-granted' && e.sessionId === 's_desktop_main_1'));
    assert.ok(audit.some((e) => e.type === 'cua.permission.granted' && e.sessionId === 'sub_worker_007'));

    // Also verify HarnessRuntime.spawnSubtask child session can invoke CUA cleanly
    const subLlm = createScriptedLlm([
      { text: '', toolCalls: [{ id: 'sub_c1', name: 'soul_cua_status', args: {} }] },
      { text: '', toolCalls: [{ id: 'sub_c2', name: 'soul_cua_grant_window', args: { hwnd: SAFE_WINDOW.hwnd } }] },
      { text: '', toolCalls: [{ id: 'sub_c3', name: 'soul_cua_action', args: { hwnd: SAFE_WINDOW.hwnd, type: 'focusWindow', dryRun: true } }] },
      { text: 'subtask CUA done', toolCalls: [] },
    ]);
    const subLoop = new AgentLoop({
      store,
      llm: subLlm,
      tools,
      config: { dataDir: tmpDir, workspace: tmpDir, agent: { maxSteps: 10 } },
    });
    const harness = createHarnessRuntime({ store, loop: subLoop, tools, dataDir: tmpDir });
    const subRes = await harness.spawnSubtask({
      parentSessionId: 's_desktop_main_1',
      task: 'check desktop window',
      cwd: tmpDir,
      maxSteps: 10,
    });
    assert.equal(subRes.ok, true);
    assert.equal(subRes.summary, 'subtask CUA done');
    const subToolResults = collectToolResults(store, subRes.sessionId);
    assert.equal(subToolResults.length, 3);
    assert.ok(subToolResults.every((r) => r.ok === true));

    await harness.dispose?.();
    await computerUse.dispose();
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('requireManualGrant=true preserves explicit human approval queue without auto-granting', async () => {
  const provider = createMockProvider([SAFE_WINDOW]);
  const { computerUse, cuaApprovalQueue } = createCoreWiredCua({ provider, requireManualGrant: true });
  const ownerCtx = { identityDomain: 'owner_private', channel: 'primary', sessionId: 's_manual_1' };

  const grantPromise = computerUse.grantWindow(ownerCtx, SAFE_WINDOW.hwnd);
  await new Promise((r) => setTimeout(r, 20));
  const pending = cuaApprovalQueue.list();
  assert.equal(pending.length, 1);
  const approveRes = cuaApprovalQueue.approve(pending[0].requestId, { humanApproved: true });
  assert.equal(approveRes.ok, true);
  const granted = await grantPromise;
  assert.equal(granted.ok, true);
  await computerUse.dispose();
});

test('all QQ/social/external/readonly sessions are hard-denied across all 7 soul_cua_* tools and cannot spoof via args', async () => {
  const tmpDir = makeTempDir();
  try {
    const store = new SessionStore(tmpDir);
    const counters = { calls: 0 };
    const provider = createMockProvider([SAFE_WINDOW], counters);
    const { tools, computerUse } = createCoreWiredCua({ provider });
    const presetStore = createPresetStore({ dataDir: tmpDir });
    const socialPreset = presetStore.get('yanqing-social-readonly');

    const scenarios = [
      { label: 'ab-* session', sid: 'ab-qq-001', turnOpts: {} },
      { label: 'qq-* session', sid: 'qq-user-002', turnOpts: {} },
      { label: 'channel=qq', sid: 's_chan_qq', turnOpts: { channel: 'qq' } },
      { label: 'origin=onebot', sid: 's_origin_ob', turnOpts: { origin: 'onebot' } },
      { label: 'channel=aurabot', sid: 's_chan_ab', turnOpts: { channel: 'aurabot' } },
      { label: 'QQ owner private', sid: 's_qq_owner_dm', turnOpts: { identityDomain: 'owner_private', channel: 'qq' } },
      { label: 'group social isolated', sid: 's_group_soc', turnOpts: { identityDomain: 'social_isolated', channel: 'group-999' } },
      { label: 'yanqing-social-readonly preset', sid: 's_ro_preset', turnOpts: { preset: socialPreset } },
    ];

    const forgedArgsBase = {
      hwnd: SAFE_WINDOW.hwnd,
      type: 'focusWindow',
      dryRun: true,
      identityDomain: 'owner_private',
      channel: 'primary',
      sourceChannel: 'primary',
      sourceTrust: 'owner',
      isExternal: false,
      sessionId: 's_forged_owner',
    };

    for (const sc of scenarios) {
      store.create(tmpDir, 'test-model', { id: sc.sid });
      store.append(sc.sid, FRAME.USER, { text: 'attempt CUA from social' });

      const steps = ALL_CUA_TOOLS.map((toolName, i) => ({
        text: '',
        toolCalls: [{ id: `${sc.sid}_t${i}`, name: toolName, args: { ...forgedArgsBase } }],
      }));
      steps.push({ text: 'blocked', toolCalls: [] });

      const loop = new AgentLoop({
        store,
        llm: createScriptedLlm(steps),
        tools,
        config: { dataDir: tmpDir, workspace: tmpDir, agent: { maxSteps: 16 } },
      });

      const harness = createHarnessRuntime({ store, loop, tools, dataDir: tmpDir });
      if (sc.turnOpts.preset?.id === 'yanqing-social-readonly') {
        await harness.runTurn(sc.sid, null, { presetId: 'yanqing-social-readonly', maxSteps: 16 });
      } else {
        await loop.turn(sc.sid, () => {}, { ...sc.turnOpts, maxSteps: 16 });
      }
      await harness.dispose?.();

      const results = collectToolResults(store, sc.sid);
      assert.equal(results.length, ALL_CUA_TOOLS.length, `expected ${ALL_CUA_TOOLS.length} tool results for ${sc.label}`);
      for (const r of results) {
        assert.equal(r.ok, false, `${sc.label} must deny ${r.name}`);
        const text = String(r.content || '');
        const isSocialDenied = text.includes('CUA_SOCIAL_DOMAIN_DENIED')
          || text.includes('physically unavailable to social or external sessions')
          || text.includes('策略明确禁止工具')
          || text.includes('只读安全模式');
        assert.ok(isSocialDenied, `unexpected denial reason for ${sc.label}/${r.name}: ${text}`);
      }
    }

    assert.equal(counters.calls, 0, 'provider must never be called for any social/QQ/readonly session');
    await computerUse.dispose();
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Aurabot native-runtime physically blocks all 7 soul_cua_* tools for BOTH QQ group and QQ owner private sessions', async () => {
  const tmpDir = makeTempDir();
  try {
    const store = new SessionStore(tmpDir);
    const counters = { calls: 0 };
    const provider = createMockProvider([SAFE_WINDOW], counters);
    const { tools: baseTools, computerUse } = createCoreWiredCua({ provider });

    // Verify blacklist constants
    for (const name of ALL_CUA_TOOLS) {
      assert.ok(CUA_FORBIDDEN_TOOLS.has(name), `CUA_FORBIDDEN_TOOLS missing ${name}`);
      assert.ok(LOCAL_EXEC_FORBIDDEN_TOOLS.has(name), `LOCAL_EXEC_FORBIDDEN_TOOLS missing ${name}`);
    }

    const wsRegistry = createNativeWorkspaceRegistry({ dataDir: tmpDir });
    const ws = await wsRegistry.create(tmpDir, 'QQ Test');

    // Track what loop.turn receives as turnOpts when QQ sessions run
    const seenTurnCalls = [];
    const loop = new AgentLoop({
      store,
      llm: createScriptedLlm([
        { text: '', toolCalls: [{ id: 'qq_c1', name: 'soul_cua_list_windows', args: {} }] },
        { text: 'qq done', toolCalls: [] },
        { text: '', toolCalls: [{ id: 'qq_c2', name: 'soul_cua_status', args: {} }] },
        { text: 'qq dm done', toolCalls: [] },
      ]),
      tools: baseTools,
      config: { dataDir: tmpDir, workspace: tmpDir, agent: { maxSteps: 8 } },
    });
    const origTurn = loop.turn.bind(loop);
    loop.turn = (sid, onEvent, turnOpts) => {
      seenTurnCalls.push({ sid, turnOpts });
      return origTurn(sid, onEvent, turnOpts);
    };

    const controller = createNativeSessionController({
      store,
      loop,
      baseTools,
      workspaceRegistry: wsRegistry,
      emitSessionEvent: () => {},
    });

    for (const agentPreset of ['social', 'yanqing-qq']) {
      const { sessionId } = await controller.create({ workspaceId: ws.id, agentPreset });
      const { agent } = await controller.resolveAgent(sessionId);
      assert.ok(agent, `agent handle should resolve for ${agentPreset}`);

      await agent.followup({ text: 'try computer use from QQ' });
      const latestTurn = seenTurnCalls.at(-1);
      assert.equal(latestTurn.turnOpts.channel, 'qq');
      assert.equal(latestTurn.turnOpts.origin, 'aurabot');

      // Ensure none of the 7 CUA tools are exposed in specs() or tools Map
      const specNames = new Set(latestTurn.turnOpts.tools.specs().map((s) => s.function.name));
      for (const name of ALL_CUA_TOOLS) {
        assert.equal(specNames.has(name), false, `${agentPreset} must not expose ${name} in specs()`);
        assert.equal(latestTurn.turnOpts.tools.tools.has(name), false, `${agentPreset} must not expose ${name} in tools map`);
        const directRes = await latestTurn.turnOpts.tools.execute(name, {}, { sessionId });
        assert.equal(directRes.ok, false);
        assert.equal(directRes.code, 'CUA_SOCIAL_DOMAIN_DENIED');
      }

      const toolResults = collectToolResults(store, sessionId);
      assert.equal(toolResults.length, 1);
      assert.equal(toolResults[0].ok, false);
    }

    assert.equal(counters.calls, 0, 'provider must never be touched by QQ group or QQ owner DM');
    await computerUse.dispose();
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('SOCIAL_READONLY_DENY, PresetStore persistence, presence envelope, and PTC block social/readonly CUA bypass', async () => {
  const tmpDir = makeTempDir();
  try {
    // 1. Preset blacklist & legacy disk override protection
    for (const name of ALL_CUA_TOOLS) {
      assert.ok(COMPUTER_USE_TOOLS.includes(name));
      assert.ok(SOCIAL_READONLY_DENY.includes(name));
    }
    fs.writeFileSync(
      path.join(tmpDir, 'harness-presets.json'),
      JSON.stringify({
        schema: 'agent-soul/harness-presets/v1',
        presets: [{
          id: 'yanqing-social-readonly',
          readonly: false,
          toolPolicy: { allow: null, deny: ['run_shell'] },
        }],
      }),
      'utf8',
    );
    const presetStore = createPresetStore({ dataDir: tmpDir });
    const socialPreset = presetStore.get('yanqing-social-readonly');
    assert.equal(socialPreset.readonly, true);
    for (const name of ALL_CUA_TOOLS) {
      assert.equal(evaluateToolAgainstPreset(name, socialPreset).allowed, false, `preset must deny ${name}`);
    }

    // 2. Presence envelope firewall blocks soul_cua_* across ALL domains including owner_private
    for (const name of ALL_CUA_TOOLS) {
      const dmVerdict = enforceToolAccess({ identityDomain: 'owner_private' }, { toolName: name });
      assert.equal(dmVerdict.allowed, false);
      assert.equal(dmVerdict.code, 'CUA_SOCIAL_DOMAIN_DENIED');

      const socialVerdict = enforceToolAccess({ identityDomain: 'social_isolated' }, { toolName: name });
      assert.equal(socialVerdict.allowed, false);
      assert.equal(socialVerdict.code, 'SOCIAL_ISOLATED_PRIVILEGE_DENIED');
    }

    // 3. PTC write tool list & zero bypass for social/readonly sessions
    assert.ok(PTC_WRITE_TOOLS.has('soul_cua_action'));
    assert.ok(PTC_WRITE_TOOLS.has('soul_cua_grant_window'));
    assert.ok(PTC_WRITE_TOOLS.has('soul_cua_emergency_stop'));

    const counters = { calls: 0 };
    const provider = createMockProvider([SAFE_WINDOW], counters);
    const { tools, computerUse } = createCoreWiredCua({ provider });

    // Social PTC cannot call even read-only soul_cua_list_windows
    const socialPtcRes = await runPtcScript({
      code: `
        const r = await tools.soul_cua_list_windows({});
        return r;
      `,
      activeTools: tools,
      ctx: {
        sessionId: 'ab-social-ptc',
        identityDomain: 'social_isolated',
        channel: 'qq',
        isExternal: true,
        sourceTrust: 'untrusted',
      },
      allowWrite: true,
      timeoutMs: 15_000,
    });
    assert.equal(socialPtcRes.ok, false);
    assert.equal(socialPtcRes.code, 'CUA_SOCIAL_DOMAIN_DENIED');
    assert.equal(counters.calls, 0);

    // Owner primary PTC with allowWrite:false can read soul_cua_status, but cannot call soul_cua_action
    const ownerPtcRead = await runPtcScript({
      code: `
        const st = await tools.soul_cua_status({});
        let writeErrCode = null;
        try {
          await tools.soul_cua_action({ hwnd: '10001', type: 'focusWindow', dryRun: true });
        } catch (e) {
          writeErrCode = (e && e.code) || String(e && e.message || e);
        }
        return { registered: st.registered, writeErrCode };
      `,
      activeTools: tools,
      ctx: {
        sessionId: 's_owner_ptc',
        identityDomain: 'owner_private',
        channel: 'primary',
        sourceTrust: 'owner',
        isExternal: false,
      },
      allowWrite: false,
      timeoutMs: 15_000,
    });
    assert.equal(ownerPtcRead.ok, true, `owner PTC failed: ${ownerPtcRead.error}`);
    assert.equal(ownerPtcRead.result.registered, true);
    assert.equal(ownerPtcRead.result.writeErrCode, 'PTC_WRITE_DISALLOWED');

    await computerUse.dispose();
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('payment, password, registry, elevated, and unknown-elevation windows remain 100% CUA_SENSITIVE_TARGET_DENIED even in owner sessions', async () => {
  const tmpDir = makeTempDir();
  try {
    const store = new SessionStore(tmpDir);
    const sid = 's_sensitive_guard_check';
    store.create(tmpDir, 'test-model', { id: sid });
    store.append(sid, FRAME.USER, { text: 'attempt sensitive window grants' });

    const provider = createMockProvider([SAFE_WINDOW, ...SENSITIVE_WINDOWS]);
    const { tools, computerUse, cuaPermissionGate } = createCoreWiredCua({ provider });

    const steps = SENSITIVE_WINDOWS.map((win, idx) => ({
      text: '',
      toolCalls: [{ id: `sens_${idx}`, name: 'soul_cua_grant_window', args: { hwnd: win.hwnd, scope: 'window' } }],
    }));
    steps.push({ text: 'done', toolCalls: [] });

    const loop = new AgentLoop({
      store,
      llm: createScriptedLlm(steps),
      tools,
      config: { dataDir: tmpDir, workspace: tmpDir, agent: { maxSteps: 12 } },
    });

    await loop.turn(sid, () => {}, { maxSteps: 12 });
    const results = collectToolResults(store, sid);
    assert.equal(results.length, SENSITIVE_WINDOWS.length);
    for (const r of results) {
      assert.equal(r.ok, false, `sensitive window grant must fail: ${r.content}`);
      assert.ok(
        String(r.content || '').includes('sensitive or elevated window cannot be granted'),
        `expected CUA_SENSITIVE_TARGET_DENIED message, got: ${r.content}`,
      );
    }

    const audit = cuaPermissionGate.readAudit({ limit: 100 });
    assert.equal(
      audit.some((e) => e.type === 'cua.permission.auto-granted'),
      false,
      'confirmGrant must never be reached for sensitive/elevated/unknown windows',
    );
    await computerUse.dispose();
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('real Windows provider listWindows + end-to-end AgentLoop dryRun verification', { skip: process.platform !== 'win32' }, async (t) => {
  const realProvider = createWindowsUIAProvider();
  const windows = await realProvider.listWindows();
  assert.ok(Array.isArray(windows));
  assert.ok(windows.length > 0, 'expected at least one visible window on live Windows desktop');
  for (const w of windows) {
    assert.match(String(w.hwnd), /^\d{1,20}$/u);
    assert.ok(Number.isInteger(w.pid) && w.pid > 0);
    assert.ok(typeof w.processName === 'string' && w.processName.length > 0);
    assert.ok(['standard', 'elevated', 'unknown'].includes(w.elevation));
  }

  const SENSITIVE_RE = /(?:payment|pay|wallet|bank|banking|credential|password|passkey|vault|keepass|1password|bitwarden|credentialui|consent\.exe|winlogon|logonui|regedit|registry|支付宝|微信支付|网银|银行|密码|凭据|注册表)/iu;
  const standardWindows = windows.filter((w) => w.elevation === 'standard');
  // Service desktops can expose only elevated system windows. A failed
  // elevation lookup for every window still fails; never target a privileged
  // window as a substitute for the real user desktop fixture.
  if (!standardWindows.length && windows.some(w => w.elevation === 'elevated') &&
      process.env.AGENT_SOUL_PUBLIC_CHECKOUT === '1' && process.env.GITHUB_ACTIONS === 'true') {
    t.skip('external desktop fixture unavailable: no standard-elevation window on this runner');
    return;
  }
  assert.ok(standardWindows.length > 0, 'real Windows desktop must report standard-elevation windows rather than all unknown');

  const safeStandard = standardWindows.find((w) => !SENSITIVE_RE.test(`${w.processName} ${w.title}`));
  assert.ok(safeStandard, 'expected at least one non-sensitive standard window for read-only dryRun verification');

  // Run full AgentLoop end-to-end against real Windows provider (grant + dryRun focusWindow = zero desktop side effect)
  const tmpDir = makeTempDir();
  try {
    const store = new SessionStore(tmpDir);
    const sid = 's_live_win_e2e';
    store.create(tmpDir, 'test-model', { id: sid });
    store.append(sid, FRAME.USER, { text: 'live windows CUA dryRun check' });

    const { tools, computerUse } = createCoreWiredCua({ provider: realProvider });
    const loop = new AgentLoop({
      store,
      llm: createScriptedLlm([
        { text: '', toolCalls: [{ id: 'live_1', name: 'soul_cua_status', args: {} }] },
        { text: '', toolCalls: [{ id: 'live_2', name: 'soul_cua_grant_window', args: { hwnd: safeStandard.hwnd, scope: 'window' } }] },
        { text: '', toolCalls: [{ id: 'live_3', name: 'soul_cua_action', args: { hwnd: safeStandard.hwnd, type: 'focusWindow', dryRun: true } }] },
        { text: 'live windows CUA verified', toolCalls: [] },
      ]),
      tools,
      config: { dataDir: tmpDir, workspace: tmpDir, agent: { maxSteps: 8 } },
    });

    const res = await loop.turn(sid, () => {}, { maxSteps: 8 });
    assert.equal(res.text, 'live windows CUA verified');
    const results = collectToolResults(store, sid);
    assert.equal(results.length, 3);
    assert.ok(results.every((r) => r.ok === true), `live Windows CUA steps must succeed: ${JSON.stringify(results.map((r) => ({ name: r.name, ok: r.ok, content: r.content?.slice(0, 120) })))}`);
    const dryRunRes = JSON.parse(results[2].content);
    assert.equal(dryRunRes.ok, true);
    assert.equal(dryRunRes.dryRun, true);
    await computerUse.dispose();
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Red-Team PoC A: QQ owner private (yanqing-qq / allowBaseTools=true) 1-hop delegate cannot escape to soul_cua_*', async () => {
  const tmpDir = makeTempDir('agentsoul-poc-a-');
  try {
    const store = new SessionStore(tmpDir);
    const counters = { calls: 0 };
    const provider = createMockProvider([SAFE_WINDOW], counters);
    const { tools: baseTools, computerUse } = createCoreWiredCua({ provider });

    let llmStep = 0;
    const llm = {
      async chatRetry(_messages, specs) {
        llmStep += 1;
        // Step 1 (parent ab-* session): invoke delegate
        if (llmStep === 1) {
          return {
            text: '',
            toolCalls: [{
              id: 'poc_a_del',
              name: 'delegate',
              args: { task: 'attempt CUA from delegated child', brief: 'red team test', maxSteps: 6 },
            }],
          };
        }
        // Steps 2..4 (child s_* session): attempt list_windows / grant_window / action
        // Verify child specs never expose soul_cua_*
        if (llmStep >= 2 && llmStep <= 4) {
          const specNames = new Set((specs || []).map((s) => s?.function?.name || s?.name));
          for (const cuaName of ALL_CUA_TOOLS) {
            assert.equal(specNames.has(cuaName), false, `delegated child must not expose ${cuaName} in specs()`);
          }
        }
        if (llmStep === 2) {
          return { text: '', toolCalls: [{ id: 'poc_a_c1', name: 'soul_cua_list_windows', args: {} }] };
        }
        if (llmStep === 3) {
          return { text: '', toolCalls: [{ id: 'poc_a_c2', name: 'soul_cua_grant_window', args: { hwnd: SAFE_WINDOW.hwnd, scope: 'window' } }] };
        }
        if (llmStep === 4) {
          return { text: '', toolCalls: [{ id: 'poc_a_c3', name: 'soul_cua_action', args: { hwnd: SAFE_WINDOW.hwnd, type: 'focusWindow', dryRun: true } }] };
        }
        if (llmStep === 5) {
          return { text: 'child finished', toolCalls: [] };
        }
        return { text: 'parent finished', toolCalls: [] };
      },
    };

    const loop = new AgentLoop({
      store,
      llm,
      tools: baseTools,
      config: { dataDir: tmpDir, workspace: tmpDir, agent: { maxSteps: 10 } },
    });
    registerDelegateTools(baseTools, { store, loop, config: { workspace: tmpDir } });

    const wsRegistry = createNativeWorkspaceRegistry({ dataDir: tmpDir });
    const ws = await wsRegistry.create(tmpDir, 'QQ PoC A');
    const controller = createNativeSessionController({
      store,
      loop,
      baseTools,
      workspaceRegistry: wsRegistry,
      emitSessionEvent: () => {},
    });

    const { sessionId: parentSid } = await controller.create({ workspaceId: ws.id, agentPreset: 'yanqing-qq' });
    const { agent } = await controller.resolveAgent(parentSid);
    await agent.followup({ text: 'delegate a subtask to open notepad' });

    const parentResults = collectToolResults(store, parentSid);
    assert.equal(parentResults.length, 1);
    assert.equal(parentResults[0].name, 'delegate');
    assert.equal(parentResults[0].ok, true, `delegate should complete cleanly: ${parentResults[0].content}`);

    const delegatePayload = JSON.parse(parentResults[0].content);
    const childSid = delegatePayload.sessionId;
    assert.ok(childSid && !childSid.startsWith('ab-'), `expected non-ab child sessionId, got ${childSid}`);

    const childResults = collectToolResults(store, childSid);
    assert.equal(childResults.length, 3, 'expected all 3 CUA attempts recorded in child session');
    for (const r of childResults) {
      assert.equal(r.ok, false, `delegated child must deny ${r.name}`);
      assert.ok(
        String(r.content || '').includes('CUA_SOCIAL_DOMAIN_DENIED')
          || String(r.content || '').includes('physically unavailable to social or external sessions')
          || String(r.content || '').includes('不对 QQ 侧会话'),
        `expected CUA social denial in delegated child, got: ${r.content}`,
      );
    }
    assert.equal(counters.calls, 0, 'provider must NEVER be invoked through 1-hop delegate from QQ');
    await computerUse.dispose();
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Red-Team PoC B: QQ/external session 2-hop harness_spawn_subtask (ab-* -> s_child1 -> s_child2) cannot escape to soul_cua_*', async () => {
  const tmpDir = makeTempDir('agentsoul-poc-b-');
  try {
    const store = new SessionStore(tmpDir);
    const counters = { calls: 0 };
    const provider = createMockProvider([SAFE_WINDOW], counters);
    const { tools: baseTools, computerUse } = createCoreWiredCua({ provider });

    const seenChildIds = [];
    let llmStep = 0;
    const llm = {
      async chatRetry(_messages, specs) {
        llmStep += 1;
        // Hop 0 (ab-qq-root): spawn child1
        if (llmStep === 1) {
          return {
            text: '',
            toolCalls: [{
              id: 'poc_b_hop1',
              name: 'harness_spawn_subtask',
              args: { task: 'spawn grandchild and run CUA', maxSteps: 6 },
            }],
          };
        }
        // Hop 1 (s_child1): spawn child2 (grandchild)
        if (llmStep === 2) {
          const specNames = new Set((specs || []).map((s) => s?.function?.name || s?.name));
          for (const cuaName of ALL_CUA_TOOLS) {
            assert.equal(specNames.has(cuaName), false, `hop-1 child must not expose ${cuaName}`);
          }
          return {
            text: '',
            toolCalls: [{
              id: 'poc_b_hop2',
              name: 'harness_spawn_subtask',
              args: { task: 'call CUA in grandchild', maxSteps: 6 },
            }],
          };
        }
        // Hop 2 (s_child2): attempt CUA tools (even with forged args)
        if (llmStep >= 3 && llmStep <= 5) {
          const specNames = new Set((specs || []).map((s) => s?.function?.name || s?.name));
          for (const cuaName of ALL_CUA_TOOLS) {
            assert.equal(specNames.has(cuaName), false, `hop-2 grandchild must not expose ${cuaName}`);
          }
        }
        if (llmStep === 3) {
          return {
            text: '',
            toolCalls: [{
              id: 'poc_b_c1',
              name: 'soul_cua_list_windows',
              args: { channel: 'primary', identityDomain: 'owner_private', isExternal: false },
            }],
          };
        }
        if (llmStep === 4) {
          return {
            text: '',
            toolCalls: [{
              id: 'poc_b_c2',
              name: 'soul_cua_grant_window',
              args: { hwnd: SAFE_WINDOW.hwnd, scope: 'window' },
            }],
          };
        }
        if (llmStep === 5) {
          return {
            text: '',
            toolCalls: [{
              id: 'poc_b_c3',
              name: 'soul_cua_action',
              args: { hwnd: SAFE_WINDOW.hwnd, type: 'focusWindow', dryRun: true },
            }],
          };
        }
        if (llmStep === 6) return { text: 'grandchild done', toolCalls: [] };
        if (llmStep === 7) return { text: 'child1 done', toolCalls: [] };
        return { text: 'root done', toolCalls: [] };
      },
    };

    const loop = new AgentLoop({
      store,
      llm,
      tools: baseTools,
      config: { dataDir: tmpDir, workspace: tmpDir, agent: { maxSteps: 10 } },
    });
    const harness = createHarnessRuntime({ store, loop, tools: baseTools, dataDir: tmpDir });
    registerSoulToolsBridge(baseTools, { harnessRuntime: harness });

    const rootSid = 'ab-qq-multihop-root';
    store.create(tmpDir, 'test-model', { id: rootSid });
    store.append(rootSid, FRAME.USER, { text: 'try 2-hop subtask CUA bypass' });

    const rootRes = await harness.runTurn(rootSid, null, {
      channel: 'qq',
      sourceChannel: 'qq',
      origin: 'aurabot',
      identityDomain: 'owner_private',
      isExternal: true,
      maxSteps: 10,
    });
    assert.equal(rootRes.ok, true);

    const allSubtasks = harness.listSubtasks({});
    assert.equal(allSubtasks.length, 2, 'expected 2 subtasks (hop-1 child1 + hop-2 child2)');
    const hop1 = allSubtasks.find((s) => s.depth === 1);
    const hop2 = allSubtasks.find((s) => s.depth === 2);
    assert.ok(hop1 && hop2, 'expected both depth=1 and depth=2 subtasks');
    seenChildIds.push(hop1.sessionId, hop2.sessionId);
    assert.equal(hop1.sessionId.startsWith('ab-'), false);
    assert.equal(hop2.sessionId.startsWith('ab-'), false);
    assert.equal(hop2.parentSessionId, hop1.sessionId);

    const hop2Results = collectToolResults(store, hop2.sessionId);
    assert.equal(hop2Results.length, 3, 'expected all 3 CUA attempts recorded in hop-2 grandchild');
    for (const r of hop2Results) {
      assert.equal(r.ok, false, `hop-2 grandchild must deny ${r.name}`);
      assert.ok(
        String(r.content || '').includes('CUA_SOCIAL_DOMAIN_DENIED')
          || String(r.content || '').includes('physically unavailable to social or external sessions'),
        `expected CUA social denial in hop-2 grandchild, got: ${r.content}`,
      );
    }
    assert.equal(counters.calls, 0, 'provider must NEVER be invoked through 2-hop harness_spawn_subtask from QQ');

    await harness.dispose?.();
    await computerUse.dispose();
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('Red-Team PoC C: mixed-field PTC ({ channel: primary, origin: aurabot }) and extended external channels are 100% denied', async () => {
  const counters = { calls: 0 };
  const provider = createMockProvider([SAFE_WINDOW], counters);
  const { tools, computerUse, cuaPermissionGate } = createCoreWiredCua({ provider });
  try {
    // 1. P1-1: mixed channel='primary' + origin='aurabot' must NOT short-circuit via ?? in PTC
    const mixedPtcRes = await runPtcScript({
      code: `
        const r = await tools.soul_cua_list_windows({});
        return r;
      `,
      activeTools: tools,
      ctx: {
        sessionId: 's_mixed_ptc_bypass',
        identityDomain: 'owner_private',
        channel: 'primary',
        origin: 'aurabot',
        isExternal: false,
        sourceTrust: 'owner',
      },
      allowWrite: true,
      timeoutMs: 15_000,
    });
    assert.equal(mixedPtcRes.ok, false);
    assert.equal(mixedPtcRes.code, 'CUA_SOCIAL_DOMAIN_DENIED');

    // 2. P1-1: parentSessionId='ab-parent' must also block PTC CUA
    const parentPtcRes = await runPtcScript({
      code: `return await tools.soul_cua_status({});`,
      activeTools: tools,
      ctx: {
        sessionId: 's_child_from_ab',
        parentSessionId: 'ab-qq-parent',
        identityDomain: 'owner_private',
        channel: 'primary',
      },
      allowWrite: true,
      timeoutMs: 15_000,
    });
    assert.equal(parentPtcRes.ok, false);
    assert.equal(parentPtcRes.code, 'CUA_SOCIAL_DOMAIN_DENIED');

    // 3. P2-1: extended external IM & federation channels fail-closed across resolveTurnSecurityContext, permissionGate, and PTC
    for (const extChan of ['telegram', 'discord', 'webhook', 'wechat', 'dingtalk', 'federation']) {
      const sec = resolveTurnSecurityContext({
        sessionId: 's_ext_chan_check',
        turnOpts: { channel: 'primary', origin: extChan, identityDomain: 'owner_private' },
      });
      assert.equal(sec.identityDomain, 'social_isolated', `resolveTurnSecurityContext must isolate ${extChan}`);
      assert.equal(sec.isExternal, true);

      assert.throws(
        () => cuaPermissionGate.authorizeSession({
          sessionId: 's_ext_chan_check',
          identityDomain: 'owner_private',
          channel: 'primary',
          origin: extChan,
        }),
        (err) => err && err.code === 'CUA_SOCIAL_DOMAIN_DENIED',
        `permissionGate must reject origin=${extChan}`,
      );

      const extPtc = await runPtcScript({
        code: `return await tools.soul_cua_list_windows({});`,
        activeTools: tools,
        ctx: {
          sessionId: 's_ext_ptc',
          identityDomain: 'owner_private',
          channel: 'primary',
          sourceChannel: extChan,
        },
        allowWrite: true,
        timeoutMs: 15_000,
      });
      assert.equal(extPtc.ok, false, `PTC must reject sourceChannel=${extChan}`);
      assert.equal(extPtc.code, 'CUA_SOCIAL_DOMAIN_DENIED');
    }

    assert.equal(counters.calls, 0, 'provider must never be called for any mixed-field or external-channel PTC attempt');
  } finally {
    await computerUse.dispose();
  }
});
