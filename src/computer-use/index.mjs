import { ComputerUseRegistry } from './registry.mjs';
import { createPermissionGate } from './permission-gate.mjs';
import { createWindowsUIAProvider } from './windows-uia-provider.mjs';

export { ComputerUseRegistry, createComputerUseRegistry } from './registry.mjs';
export { createPermissionGate, CuaPermissionError } from './permission-gate.mjs';
export { WindowsUIAProvider, createWindowsUIAProvider, toggleMouse } from './windows-uia-provider.mjs';
export { createComputerUseMcpTools, computerUseToolDefinitions, getComputerUseToolDefinitions } from './mcp-tools.mjs';
export { createCuaApprovalQueue } from '../harness/cua-approval-queue.mjs';

function requireProvider(registry) {
  const provider = registry.provider;
  if (!provider) throw Object.assign(new Error('no Computer Use provider is registered'), { code: 'CUA_PROVIDER_UNAVAILABLE' });
  return provider;
}

function resolveWindow(windows, hwnd) {
  const wanted = String(hwnd ?? '');
  const target = windows.find((window) => String(window.hwnd) === wanted);
  if (!target) throw Object.assign(new Error('the selected window is no longer available'), { code: 'CUA_WINDOW_NOT_FOUND' });
  return target;
}

function operationDetails(action) {
  switch (action.type) {
    case 'clickPoint':
    case 'scroll': return { x: action.x, y: action.y, ...(action.type === 'scroll' ? { delta: action.delta } : {}) };
    case 'typeText': return { characterCount: String(action.text ?? '').length };
    case 'pressHotkey': return { keys: Array.isArray(action.keys) ? action.keys.map(String).slice(0, 8) : [] };
    default: return {};
  }
}

/**
 * Compose a standalone CUA runtime. The host remains responsible for passing
 * authenticated owner-session context and a human grant confirmation callback.
 */
export function createComputerUse({
  provider = createWindowsUIAProvider(),
  registry = new ComputerUseRegistry(),
  permissionGate = createPermissionGate(),
  providerName = provider?.name ?? 'desktop-provider',
} = {}) {
  const registration = registry.register(providerName, provider);
  let disposed = false;
  let disposing;

  function ensureLive() {
    if (disposed) throw Object.assign(new Error('Computer Use runtime has been disposed'), { code: 'CUA_RUNTIME_DISPOSED' });
    return requireProvider(registry);
  }

  async function listWindows(context) {
    permissionGate.authorizeSession(context);
    const active = permissionGate.beginOperation(context, 'listWindows');
    try {
      const result = await ensureLive().listWindows({ signal: active.signal });
      active.finish({ ok: true, windowCount: result.length });
      return result;
    } catch (error) {
      active.finish({ ok: false, errorCode: error?.code ?? 'CUA_OPERATION_FAILED' });
      throw error;
    }
  }

  async function inspectWindow(context, hwnd, { maxDepth = 5 } = {}) {
    permissionGate.authorizeSession(context);
    const providerNow = ensureLive();
    const windows = await listWindows(context);
    const target = resolveWindow(windows, hwnd);
    permissionGate.authorizeWindow(context, target, { action: 'inspectUiTree' });
    const active = permissionGate.beginOperation(context, 'inspectUiTree', target, { maxDepth });
    try {
      const result = await providerNow.inspectUiTree(target.hwnd, maxDepth, { signal: active.signal, expectedWindow: target });
      active.finish({ ok: true, elementCount: result.elementCount ?? null });
      return result;
    } catch (error) {
      active.finish({ ok: false, errorCode: error?.code ?? 'CUA_OPERATION_FAILED' });
      throw error;
    }
  }

  async function captureWindow(context, hwnd) {
    permissionGate.authorizeSession(context);
    const providerNow = ensureLive();
    const windows = await listWindows(context);
    const target = resolveWindow(windows, hwnd);
    permissionGate.authorizeWindow(context, target, { action: 'captureWindow' });
    const active = permissionGate.beginOperation(context, 'captureWindow', target);
    try {
      const result = await providerNow.captureWindow(target.hwnd, { signal: active.signal, expectedWindow: target });
      active.finish({ ok: true, width: result.width, height: result.height, contentType: result.contentType });
      return result;
    } catch (error) {
      active.finish({ ok: false, errorCode: error?.code ?? 'CUA_OPERATION_FAILED' });
      throw error;
    }
  }

  async function action(context, request) {
    permissionGate.authorizeSession(context);
    const providerNow = ensureLive();
    if (!request || typeof request !== 'object') throw new TypeError('action request must be an object');
    const type = String(request.type ?? '');
    if (!['focusWindow', 'clickPoint', 'typeText', 'pressHotkey', 'scroll'].includes(type)) throw new TypeError('unsupported Computer Use action');
    const windows = await listWindows(context);
    const target = resolveWindow(windows, request.hwnd);
    permissionGate.authorizeWindow(context, target, { action: type, rateLimit: true });
    const details = operationDetails({ ...request, type });
    const active = permissionGate.beginOperation(context, type, target, { ...details, dryRun: request.dryRun === true });
    try {
      const options = { dryRun: request.dryRun === true, signal: active.signal, expectedWindow: target };
      if (type === 'clickPoint' || type === 'scroll') {
        permissionGate.recordEvent({
          type: 'cua.pointer',
          operationId: active.id,
          sessionId: context.sessionId,
          target: { hwnd: String(target.hwnd), pid: Number(target.pid), processName: String(target.processName) },
          point: { x: Number(request.x), y: Number(request.y) },
          gesture: type === 'clickPoint' ? 'click' : 'scroll',
          phase: 'dispatching',
        });
      }
      let result;
      switch (type) {
        case 'focusWindow': result = await providerNow.focusWindow(target.hwnd, options); break;
        case 'clickPoint': result = await providerNow.clickPoint(target.hwnd, request.x, request.y, { ...options, button: request.button ?? 'left' }); break;
        case 'typeText': result = await providerNow.typeText(target.hwnd, request.text, options); break;
        case 'pressHotkey': result = await providerNow.pressHotkey(target.hwnd, request.keys, options); break;
        case 'scroll': result = await providerNow.scroll(target.hwnd, request.x, request.y, request.delta, options); break;
      }
      active.finish({ ok: true, dryRun: request.dryRun === true });
      return result;
    } catch (error) {
      active.finish({ ok: false, errorCode: error?.code ?? 'CUA_OPERATION_FAILED' });
      throw error;
    }
  }

  async function grantWindow(context, hwnd, { scope = 'window' } = {}) {
    permissionGate.authorizeSession(context);
    ensureLive();
    const target = resolveWindow(await listWindows(context), hwnd);
    return permissionGate.grantWindow(context, target, {
      scope,
      verifyTarget: async () => resolveWindow(await listWindows(context), hwnd),
    });
  }

  async function emergencyStop(context, reason) {
    const result = permissionGate.emergencyStop(context, reason);
    try {
      await permissionGate.whenIdle();
      await registry.provider?.releaseInputs?.();
      permissionGate.recordEvent({ type: 'cua.inputs.released', sessionId: context.sessionId, reason: 'emergency-stop' });
    } catch (error) {
      permissionGate.recordEvent({ type: 'cua.inputs.release-failed', sessionId: context.sessionId, code: error?.code ?? 'CUA_INPUT_RELEASE_FAILED' });
      throw Object.assign(new Error('Emergency stop is active, but Windows did not confirm that held inputs were released', { cause: error }), { code: 'CUA_INPUT_RELEASE_FAILED' });
    }
    return result;
  }

  function status(context) {
    permissionGate.authorizeOwner(context);
    return Object.freeze({ provider: registry.providerName, registered: registry.registered, ...permissionGate.status() });
  }

  function readAudit(context, options) {
    permissionGate.authorizeOwner(context);
    return permissionGate.readAudit(options);
  }

  function onAudit(context, listener) {
    permissionGate.authorizeOwner(context);
    return permissionGate.onAudit(listener);
  }

  function dispose() {
    if (disposed) return disposing ?? Promise.resolve();
    disposed = true;
    permissionGate.shutdown('runtime-disposed');
    disposing = permissionGate.whenIdle().then(() => registration.dispose()).catch((error) => {
      disposed = false;
      disposing = undefined;
      throw error;
    });
    return disposing;
  }

  return Object.freeze({
    status,
    listWindows,
    inspectWindow,
    captureWindow,
    action,
    grantWindow,
    emergencyStop,
    readAudit,
    onAudit,
    dispose,
  });
}
