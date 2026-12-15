import crypto from 'node:crypto';

export function createCuaApprovalQueue({ now = Date.now, timeoutMs = 10 * 60_000 } = {}) {
  const pending = new Map();

  function request(details = {}) {
    const requestId = crypto.randomUUID();
    return new Promise((resolve) => {
      const timer = setTimeout(() => finish(requestId, false, 'approval_timeout'), Math.max(1000, timeoutMs));
      pending.set(requestId, { requestId, createdAt: new Date(now()).toISOString(), details: sanitize(details), resolve, timer });
    });
  }
  function finish(id, approved, reason = 'human_decision') {
    const item = pending.get(String(id));
    if (!item) return { ok: false, code: 'APPROVAL_NOT_PENDING' };
    pending.delete(String(id)); clearTimeout(item.timer);
    const decision = Object.freeze({ requestId: item.requestId, approved: approved === true, humanApproved: true, reason: String(reason).slice(0, 100), decidedAt: new Date(now()).toISOString() });
    item.resolve(decision.approved);
    return { ok: true, decision };
  }
  return Object.freeze({
    request,
    approve(id, { humanApproved = false } = {}) { if (humanApproved !== true) return { ok: false, code: 'HUMAN_CONFIRMATION_REQUIRED' }; return finish(id, true); },
    reject(id) { return finish(id, false, 'human_rejected'); },
    list() { return [...pending.values()].map(({ resolve, timer, ...item }) => ({ ...item })); },
  });
}

function sanitize(details) {
  const target = details?.target && typeof details.target === 'object' ? details.target : {};
  return Object.freeze({
    sessionId: String(details?.sessionId || ''), scope: String(details?.scope || 'window'),
    target: Object.freeze({ hwnd: String(target.hwnd || ''), pid: Number(target.pid) || null, processName: String(target.processName || '').slice(0, 100), elevation: String(target.elevation || 'unknown'), title: String(target.title || '').slice(0, 160) }),
  });
}
