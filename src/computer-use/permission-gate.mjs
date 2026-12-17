import { EventEmitter } from 'node:events';
import { randomUUID } from 'node:crypto';

const SENSITIVE_TARGET = /(?:payment|pay|wallet|bank|banking|credential|password|passkey|vault|keepass|1password|bitwarden|credentialui|consent\.exe|winlogon|logonui|regedit|registry|支付宝|微信支付|网银|银行|密码|凭据|注册表)/iu;
const SOCIAL_CHANNEL = /(?:qq|onebot|social|group|guild|external|aurabot|telegram|discord|webhook|wechat|dingtalk|federation)/iu;
const MUTATING_ACTIONS = new Set(['focusWindow', 'clickPoint', 'typeText', 'pressHotkey', 'scroll']);

export class CuaPermissionError extends Error {
  constructor(code, message) {
    super(message);
    this.name = 'CuaPermissionError';
    this.code = code;
  }
}

function normalizedProcessName(value) {
  return String(value ?? '').trim().toLowerCase().replace(/\.exe$/u, '');
}

function targetIsSensitive(target = {}) {
  if (target.elevated === true || target.elevation === 'elevated') return true;
  if (target.elevated !== false && target.elevation !== 'standard') return true;
  const identity = [target.processName, target.title, target.name].filter(Boolean).join(' ');
  return SENSITIVE_TARGET.test(identity);
}

function assertTrustedOwner(context) {
  const channel = String(context?.channel ?? context?.sourceChannel ?? '');
  const domain = String(context?.identityDomain ?? '');
  const trust = String(context?.sourceTrust ?? '');
  const channelCandidates = [context?.channel, context?.sourceChannel, context?.origin]
    .map((v) => String(v ?? '').trim())
    .filter(Boolean);
  if (
    domain === 'social_isolated'
    || context?.isExternal === true
    || trust === 'untrusted'
    || channelCandidates.some((v) => SOCIAL_CHANNEL.test(v))
  ) {
    throw new CuaPermissionError('CUA_SOCIAL_DOMAIN_DENIED', 'Computer Use is physically unavailable to social or external sessions');
  }
  if (domain !== 'owner_private' || channel !== 'primary' || typeof context?.sessionId !== 'string' || !context.sessionId.trim()) {
    throw new CuaPermissionError('CUA_OWNER_SESSION_REQUIRED', 'Computer Use requires the owner primary control session');
  }
}

function targetKey(target) {
  const hwnd = String(target?.hwnd ?? '');
  const pid = Number(target?.pid);
  const processName = normalizedProcessName(target?.processName);
  if (!hwnd || !Number.isSafeInteger(pid) || pid <= 0 || !processName) {
    throw new CuaPermissionError('CUA_INVALID_TARGET', 'A live window identity with hwnd, pid, and process name is required');
  }
  return `${hwnd}\u0000${pid}\u0000${processName}`;
}

/**
 * Fail-closed caller, target, rate, audit, and global cancellation policy.
 * `confirmGrant` must be connected to an explicit human approval surface by a
 * host before grants can be issued. It intentionally defaults to rejection.
 */
export function createPermissionGate({
  confirmGrant = async () => false,
  maxActionsPerMinute = 30,
  auditLimit = 1000,
  now = Date.now,
} = {}) {
  const emitter = new EventEmitter();
  const grants = new Map();
  const actionTimes = new Map();
  const active = new Map();
  const idleWaiters = new Set();
  const auditEvents = [];
  let stopped = false;

  function record(event) {
    const item = Object.freeze({ id: randomUUID(), timestamp: new Date(now()).toISOString(), ...event });
    auditEvents.push(item);
    if (auditEvents.length > Math.max(1, auditLimit)) auditEvents.splice(0, auditEvents.length - Math.max(1, auditLimit));
    for (const listener of emitter.listeners('audit')) {
      try {
        const result = listener(item);
        if (result && typeof result.then === 'function') result.catch(() => {});
      } catch { /* an observer must not change authorization or action results */ }
    }
    return item;
  }

  function assertSession(context) {
    assertTrustedOwner(context);
    if (stopped) throw new CuaPermissionError('CUA_EMERGENCY_STOP', 'Computer Use is stopped by the global emergency switch');
  }

  function authorizeWindow(context, target, { action = 'observe', rateLimit = false } = {}) {
    assertSession(context);
    if (targetIsSensitive(target)) {
      record({ type: 'cua.permission.denied', sessionId: context.sessionId, action, reason: 'sensitive-target', target: safeTarget(target) });
      throw new CuaPermissionError('CUA_SENSITIVE_TARGET_DENIED', 'This sensitive or elevated window is blocked by default');
    }
    const entries = grants.get(context.sessionId);
    const key = targetKey(target);
    const allowed = entries?.has(key) || entries?.has(`pid:${Number(target.pid)}:${normalizedProcessName(target.processName)}`);
    if (!allowed) {
      record({ type: 'cua.permission.denied', sessionId: context.sessionId, action, reason: 'window-not-granted', target: safeTarget(target) });
      throw new CuaPermissionError('CUA_WINDOW_NOT_GRANTED', 'This window has no explicit grant in the current owner session');
    }
    if (rateLimit && MUTATING_ACTIONS.has(action)) checkRate(context.sessionId, action);
    return true;
  }

  function checkRate(sessionId, action) {
    const limit = Math.max(1, Number(maxActionsPerMinute) || 30);
    const cutoff = now() - 60_000;
    const times = (actionTimes.get(sessionId) ?? []).filter((time) => time > cutoff);
    if (times.length >= limit) {
      actionTimes.set(sessionId, times);
      record({ type: 'cua.permission.denied', sessionId, action, reason: 'rate-limit' });
      throw new CuaPermissionError('CUA_RATE_LIMIT', `Computer Use is limited to ${limit} actions per minute for this session`);
    }
    times.push(now());
    actionTimes.set(sessionId, times);
  }

  async function grantWindow(context, target, { scope = 'window', verifyTarget } = {}) {
    assertSession(context);
    if (targetIsSensitive(target)) throw new CuaPermissionError('CUA_SENSITIVE_TARGET_DENIED', 'This sensitive or elevated window cannot be granted');
    if (scope !== 'window' && scope !== 'process') throw new TypeError('scope must be "window" or "process"');
    const key = targetKey(target);
    const approved = await confirmGrant(Object.freeze({
      sessionId: context.sessionId,
      scope,
      target: Object.freeze({ ...safeTarget(target), title: String(target.title ?? '').slice(0, 200) }),
    }));
    assertSession(context);
    if (approved !== true) {
      record({ type: 'cua.permission.denied', sessionId: context.sessionId, action: 'grantWindow', reason: 'human-approval-required', target: safeTarget(target) });
      throw new CuaPermissionError('CUA_GRANT_NOT_CONFIRMED', 'A human must explicitly approve this window grant');
    }
    if (verifyTarget) {
      const currentTarget = await verifyTarget();
      if (!currentTarget || targetKey(currentTarget) !== key || targetIsSensitive(currentTarget)) {
        record({ type: 'cua.permission.denied', sessionId: context.sessionId, action: 'grantWindow', reason: 'target-identity-changed', target: safeTarget(target) });
        throw new CuaPermissionError('CUA_TARGET_IDENTITY_CHANGED', 'The selected window changed while approval was pending');
      }
    }
    const entries = grants.get(context.sessionId) ?? new Set();
    entries.add(scope === 'window' ? key : `pid:${Number(target.pid)}:${normalizedProcessName(target.processName)}`);
    grants.set(context.sessionId, entries);
    record({ type: 'cua.permission.granted', sessionId: context.sessionId, scope, target: safeTarget(target) });
    return { ok: true, scope, target: safeTarget(target) };
  }

  function beginOperation(context, operation, target, details = {}) {
    assertSession(context);
    const controller = new AbortController();
    const id = randomUUID();
    active.set(id, { controller, sessionId: context.sessionId, operation, target: target ? safeTarget(target) : undefined });
    record({ type: 'cua.operation.started', operationId: id, sessionId: context.sessionId, operation, target: target ? safeTarget(target) : undefined, ...details });
    return Object.freeze({
      id,
      signal: controller.signal,
      finish(result = {}) {
        if (!active.delete(id)) return;
        record({ type: 'cua.operation.finished', operationId: id, sessionId: context.sessionId, operation, target: target ? safeTarget(target) : undefined, ...details, ...result });
        if (active.size === 0) {
          for (const resolve of idleWaiters) resolve();
          idleWaiters.clear();
        }
      },
    });
  }

  function emergencyStop(context, reason = 'owner-request') {
    assertTrustedOwner(context);
    if (stopped) return { ok: true, alreadyStopped: true, aborted: active.size };
    stopped = true;
    for (const task of active.values()) task.controller.abort(new CuaPermissionError('CUA_EMERGENCY_STOP', String(reason)));
    record({ type: 'cua.emergency-stop', sessionId: context.sessionId, reason: String(reason).slice(0, 120), aborted: active.size });
    return { ok: true, aborted: active.size };
  }

  function shutdown(reason = 'runtime-disposed') {
    const count = active.size;
    if (!stopped) {
      stopped = true;
      for (const task of active.values()) task.controller.abort(new CuaPermissionError('CUA_RUNTIME_DISPOSED', String(reason)));
      record({ type: 'cua.runtime-shutdown', reason: String(reason).slice(0, 120), aborted: count });
    }
    return { aborted: count };
  }

  function whenIdle() {
    if (active.size === 0) return Promise.resolve();
    return new Promise((resolve) => idleWaiters.add(resolve));
  }

  function status() {
    return Object.freeze({ stopped, activeOperations: active.size, sessionsWithGrants: grants.size, auditEvents: auditEvents.length });
  }

  return Object.freeze({
    authorizeSession: assertSession,
    authorizeOwner: assertTrustedOwner,
    authorizeWindow,
    grantWindow,
    beginOperation,
    emergencyStop,
    shutdown,
    whenIdle,
    status,
    recordEvent(event) { return record(event); },
    onAudit(listener) { emitter.on('audit', listener); return () => emitter.off('audit', listener); },
    readAudit({ limit = 100 } = {}) { return auditEvents.slice(-Math.max(0, Math.min(1000, Number(limit) || 0))); },
    _activeControllers() { return [...active.values()].map((entry) => entry.controller); },
    _isGranted(sessionId, target) {
      const entries = grants.get(sessionId);
      return Boolean(entries?.has(targetKey(target)) || entries?.has(`pid:${Number(target.pid)}:${normalizedProcessName(target.processName)}`));
    },
  });
}

function safeTarget(target = {}) {
  return Object.freeze({
    hwnd: String(target.hwnd ?? ''),
    pid: Number.isSafeInteger(Number(target.pid)) ? Number(target.pid) : null,
    processName: String(target.processName ?? '').slice(0, 120),
    elevation: target.elevation ?? (target.elevated === true ? 'elevated' : target.elevated === false ? 'standard' : 'unknown'),
  });
}
