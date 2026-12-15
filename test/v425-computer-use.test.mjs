import test from 'node:test';
import assert from 'node:assert/strict';
import {
  ComputerUseRegistry,
  CuaPermissionError,
  createComputerUse,
  createPermissionGate,
  createWindowsUIAProvider,
  toggleMouse,
} from '../src/computer-use/index.mjs';

const owner = Object.freeze({ identityDomain: 'owner_private', channel: 'primary', sessionId: 'owner-session-1' });
const safeWindow = Object.freeze({
  hwnd: '12345', pid: 4242, processName: 'notepad', title: 'Notes',
  left: 10, top: 20, right: 810, bottom: 620, width: 800, height: 600, elevation: 'standard',
});

function mockProvider(overrides = {}) {
  return {
    name: 'mock-windows-uia',
    listWindows: async () => [safeWindow],
    inspectUiTree: async (hwnd, maxDepth) => ({ hwnd, maxDepth, elementCount: 1, tree: { controlType: 'Window', children: [] } }),
    captureWindow: async (hwnd) => ({ hwnd, width: 10, height: 10, contentType: 'image/png', base64: 'iVBORw0KGgo=' }),
    focusWindow: async (_hwnd, options) => ({ ok: true, dryRun: options?.dryRun === true }),
    clickPoint: async (_hwnd, _x, _y, options) => ({ ok: true, dryRun: options?.dryRun === true }),
    typeText: async (_hwnd, _text, options) => ({ ok: true, dryRun: options?.dryRun === true }),
    pressHotkey: async (_hwnd, _keys, options) => ({ ok: true, dryRun: options?.dryRun === true }),
    scroll: async (_hwnd, _x, _y, _delta, options) => ({ ok: true, dryRun: options?.dryRun === true }),
    releaseInputs: async () => ({ ok: true }),
    dispose: async () => {},
    ...overrides,
  };
}

test('one provider owns the runtime slot until asynchronous disposal completes', async () => {
  const registry = new ComputerUseRegistry();
  let finishDispose;
  let disposeCalls = 0;
  const registration = registry.register('windows-uia', {
    dispose() { disposeCalls++; return new Promise((resolve) => { finishDispose = resolve; }); },
  });
  assert.equal(registry.providerName, 'windows-uia');
  const firstDispose = registration.dispose();
  const secondDispose = registration.dispose();
  assert.strictEqual(firstDispose, secondDispose);
  assert.throws(() => registry.register('other-provider', {}), /already registered/u);
  assert.equal(registry.providerName, 'windows-uia');
  finishDispose();
  await firstDispose;
  await registration.dispose();
  assert.equal(disposeCalls, 1);
  assert.equal(registry.registered, false);
  assert.equal(registry.register('replacement', {}).providerName, 'replacement');
});

test('social isolated, QQ, and untrusted external sources cannot use any CUA entry', async () => {
  let calls = 0;
  const runtime = createComputerUse({ provider: mockProvider({ listWindows: async () => { calls++; return [safeWindow]; } }) });
  const denied = [
    { identityDomain: 'social_isolated', channel: 'primary', sessionId: 'qq-session' },
    { identityDomain: 'owner_private', channel: 'qq', sessionId: 'qq-owner' },
    { identityDomain: 'owner_private', channel: 'onebot', sessionId: 'onebot' },
    { identityDomain: 'owner_private', channel: 'group-chat', sessionId: 'group' },
    { identityDomain: 'owner_private', channel: 'primary', sourceTrust: 'untrusted', sessionId: 'external' },
  ];
  for (const context of denied) {
    await assert.rejects(runtime.listWindows(context), (error) => error instanceof CuaPermissionError && error.code === 'CUA_SOCIAL_DOMAIN_DENIED');
    assert.throws(() => runtime.status(context), (error) => error.code === 'CUA_SOCIAL_DOMAIN_DENIED');
  }
  assert.equal(calls, 0, 'the provider must not be reached after a social or external denial');
  await runtime.dispose();
});

test('payment, password, registry, and elevated or unknown-elevation windows fail closed', async () => {
  const gate = createPermissionGate({ confirmGrant: async () => true });
  const targets = [
    { ...safeWindow, title: 'Confirm payment' },
    { ...safeWindow, processName: 'KeePass' },
    { ...safeWindow, title: 'Registry Editor' },
    { ...safeWindow, elevation: 'elevated' },
    { ...safeWindow, elevation: 'unknown' },
  ];
  for (const target of targets) {
    await assert.rejects(gate.grantWindow(owner, target), (error) => error.code === 'CUA_SENSITIVE_TARGET_DENIED');
    assert.throws(() => gate.authorizeWindow(owner, target), (error) => error.code === 'CUA_SENSITIVE_TARGET_DENIED');
  }
});

test('window grants require explicit approval and are scoped to one session and current process identity', async () => {
  let approvals = 0;
  const gate = createPermissionGate({ confirmGrant: async () => { approvals++; return true; } });
  const granted = await gate.grantWindow(owner, safeWindow);
  assert.equal(granted.ok, true);
  assert.equal(approvals, 1);
  assert.equal(gate.authorizeWindow(owner, safeWindow), true);
  assert.throws(() => gate.authorizeWindow({ ...owner, sessionId: 'another-session' }, safeWindow), (error) => error.code === 'CUA_WINDOW_NOT_GRANTED');
  assert.throws(() => gate.authorizeWindow(owner, { ...safeWindow, pid: 77 }), (error) => error.code === 'CUA_WINDOW_NOT_GRANTED');
  const noConsent = createPermissionGate();
  await assert.rejects(noConsent.grantWindow(owner, safeWindow), (error) => error.code === 'CUA_GRANT_NOT_CONFIRMED');
  const changedTarget = createPermissionGate({ confirmGrant: async () => true });
  await assert.rejects(changedTarget.grantWindow(owner, safeWindow, { verifyTarget: async () => ({ ...safeWindow, pid: 89 }) }),
    (error) => error.code === 'CUA_TARGET_IDENTITY_CHANGED');
  const processGate = createPermissionGate({ confirmGrant: async () => true });
  await processGate.grantWindow(owner, safeWindow, { scope: 'process' });
  assert.equal(processGate.authorizeWindow(owner, { ...safeWindow, hwnd: '12346' }), true);
});

test('dryRun passes the same whitelist and rate checks without invoking desktop side effects', async () => {
  let sideEffects = 0;
  let expectedTarget;
  const provider = mockProvider({ focusWindow: async (_hwnd, options) => { expectedTarget = options?.expectedWindow; if (!options?.dryRun) sideEffects++; return { ok: true, dryRun: options?.dryRun }; } });
  const runtime = createComputerUse({ provider, permissionGate: createPermissionGate({ confirmGrant: async () => true }) });
  await runtime.grantWindow(owner, safeWindow.hwnd);
  const result = await runtime.action(owner, { hwnd: safeWindow.hwnd, type: 'focusWindow', dryRun: true });
  assert.equal(result.dryRun, true);
  assert.equal(sideEffects, 0);
  assert.deepEqual(expectedTarget, safeWindow);
  await runtime.dispose();
});

test('global emergency stop aborts active actions and requests release of held inputs', async () => {
  let releaseCount = 0;
  const provider = mockProvider({
    async clickPoint(_hwnd, _x, _y, { signal }) {
      return new Promise((_, reject) => {
        signal.addEventListener('abort', () => reject(signal.reason), { once: true });
      });
    },
    async releaseInputs() { releaseCount++; return { ok: true }; },
  });
  const runtime = createComputerUse({ provider, permissionGate: createPermissionGate({ confirmGrant: async () => true }) });
  await runtime.grantWindow(owner, safeWindow.hwnd);
  const pending = runtime.action(owner, { hwnd: safeWindow.hwnd, type: 'clickPoint', x: 22, y: 30 });
  await new Promise((resolve) => setImmediate(resolve));
  const stop = await runtime.emergencyStop(owner, 'operator-stop');
  assert.equal(stop.ok, true);
  assert.equal(stop.aborted, 1);
  await assert.rejects(pending, (error) => error.code === 'CUA_EMERGENCY_STOP');
  assert.equal(releaseCount, 1);
  assert.equal(runtime.status(owner).stopped, true);
  await runtime.dispose();
});

test('runtime disposal aborts in-flight work and waits before disposing its provider', async () => {
  let actionSettled = false;
  let providerDisposed = false;
  const provider = mockProvider({
    async clickPoint(_hwnd, _x, _y, { signal }) {
      return new Promise((_, reject) => signal.addEventListener('abort', () => {
        actionSettled = true;
        reject(signal.reason);
      }, { once: true }));
    },
    async dispose() {
      assert.equal(actionSettled, true);
      providerDisposed = true;
    },
  });
  const runtime = createComputerUse({ provider, permissionGate: createPermissionGate({ confirmGrant: async () => true }) });
  await runtime.grantWindow(owner, safeWindow.hwnd);
  const pending = runtime.action(owner, { hwnd: safeWindow.hwnd, type: 'clickPoint', x: 22, y: 30 });
  await new Promise((resolve) => setImmediate(resolve));
  await runtime.dispose();
  await assert.rejects(pending, (error) => error.code === 'CUA_RUNTIME_DISPOSED');
  assert.equal(providerDisposed, true);
});

test('toggleMouse always sends the matching up event when the action throws', async () => {
  const events = [];
  await assert.rejects(toggleMouse('left', async (button, direction) => { events.push([button, direction]); }, async () => {
    throw new Error('simulated pointer failure after mouse down');
  }), /simulated pointer failure/u);
  assert.deepEqual(events, [['left', 'down'], ['left', 'up']]);

  const dispatched = [];
  const provider = createWindowsUIAProvider({ platform: 'win32', invokeImpl: async (operation, args) => {
    dispatched.push([operation, args.direction]);
    if (operation === 'listWindows') return { windows: [safeWindow] };
    if (operation === 'toggleMouse' && args.direction === 'down') throw new Error('down acknowledgement lost');
    return { ok: true };
  } });
  await assert.rejects(provider.clickPoint(safeWindow.hwnd, 20, 30), /down acknowledgement lost/u);
  assert.deepEqual(dispatched.filter(([operation]) => operation === 'toggleMouse'), [
    ['toggleMouse', 'down'], ['toggleMouse', 'up'],
  ]);
});

test('action rate limit applies per owner session', async () => {
  const runtime = createComputerUse({
    provider: mockProvider(),
    permissionGate: createPermissionGate({ confirmGrant: async () => true, maxActionsPerMinute: 1 }),
  });
  await runtime.grantWindow(owner, safeWindow.hwnd);
  await runtime.action(owner, { hwnd: safeWindow.hwnd, type: 'focusWindow', dryRun: true });
  await assert.rejects(runtime.action(owner, { hwnd: safeWindow.hwnd, type: 'focusWindow', dryRun: true }), (error) => error.code === 'CUA_RATE_LIMIT');
  await runtime.dispose();
});

test('typed content is never copied to audit events and pointer audit has overlay coordinates', async () => {
  const runtime = createComputerUse({ provider: mockProvider(), permissionGate: createPermissionGate({ confirmGrant: async () => true }) });
  await runtime.grantWindow(owner, safeWindow.hwnd);
  const unsubscribe = runtime.onAudit(owner, () => { throw new Error('observer failure'); });
  await runtime.action(owner, { hwnd: safeWindow.hwnd, type: 'typeText', text: 'private-account-token', dryRun: true });
  await runtime.action(owner, { hwnd: safeWindow.hwnd, type: 'clickPoint', x: 50, y: 61, dryRun: true });
  const audit = runtime.readAudit(owner, { limit: 100 });
  assert.equal(JSON.stringify(audit).includes('private-account-token'), false);
  assert.ok(audit.some((entry) => entry.type === 'cua.operation.started' && entry.x === 50 && entry.y === 61));
  assert.ok(audit.some((entry) => entry.type === 'cua.pointer' && entry.point.x === 50 && entry.point.y === 61));
  unsubscribe();
  await runtime.dispose();
});

test('MCP adapter exports the seven standard soul_cua tools', async () => {
  const { createComputerUseMcpTools } = await import('../src/computer-use/index.mjs');
  const runtime = createComputerUse({ provider: mockProvider() });
  const tools = createComputerUseMcpTools(runtime);
  assert.deepEqual(tools.map((tool) => tool.name), [
    'soul_cua_status', 'soul_cua_list_windows', 'soul_cua_inspect_window', 'soul_cua_capture_window',
    'soul_cua_action', 'soul_cua_grant_window', 'soul_cua_emergency_stop',
  ]);
  await runtime.dispose();
});

test('real Windows listWindows read-only smoke test', { skip: process.platform !== 'win32' }, async () => {
  const provider = createWindowsUIAProvider();
  const windows = await provider.listWindows();
  assert.ok(Array.isArray(windows));
  assert.ok(windows.every((window) => typeof window.hwnd === 'string'
    && Number.isInteger(window.pid) && typeof window.processName === 'string'
    && ['standard', 'elevated', 'unknown'].includes(window.elevation)));
  // Do not print titles or identifiers from the user's desktop to the test log.
  assert.ok(windows.length >= 0);
});
