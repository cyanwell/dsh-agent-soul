import crypto from 'node:crypto';
import { FRAME } from '../session/frame.mjs';

export const NO_INHERITANCE = Object.freeze({
  inheritPendingSteers: false, inheritToolGrants: false, inheritCuaGrant: false, inheritWorkspaceLease: false,
});

export function createSessionBranchStore({ sessionStore, runStore = null } = {}) {
  const branches = new Map();

  function createSide({ sourceSessionId, sourceSeq, title = '', permissionMode = 'plan' } = {}) {
    if (!sessionStore || typeof sessionStore.load !== 'function' || typeof sessionStore.create !== 'function') {
      throw Object.assign(new Error('SessionStore is required'), { code: 'SESSION_STORE_REQUIRED' });
    }
    const source = String(sourceSessionId || '').trim();
    const seq = Number(sourceSeq);
    if (!source || !Number.isSafeInteger(seq) || seq < 0) throw Object.assign(new Error('sourceSessionId and sourceSeq are required'), { code: 'INVALID_BRANCH_SOURCE' });
    const loaded = sessionStore.load(source);
    if (!loaded) throw Object.assign(new Error('source session was not found'), { code: 'SESSION_NOT_FOUND' });
    const branchId = `side_${crypto.randomUUID()}`;
    const created = sessionStore.create(loaded.header?.cwd || '', null, { title: String(title || `Side session from ${source}:${seq}`), source: 'side' });
    const targetSessionId = typeof created === 'string' ? created : (created?.sessionId || created?.id);
    const frames = (loaded.frames || []).filter((frame) => frame.seq <= seq && frame.type !== FRAME.SESSION);
    for (const frame of frames) {
      const payload = { ...frame };
      delete payload.seq; delete payload.t; delete payload.type;
      sessionStore.append(targetSessionId, frame.type, payload);
    }
    const branch = Object.freeze({
      branchId, sessionId: targetSessionId, sourceSessionId: source, sourceSeq: seq,
      mode: 'side', title: String(title || 'Side session'), permissionMode: 'plan',
      readonly: true, ...NO_INHERITANCE, status: 'created', createdAt: new Date().toISOString(),
    });
    branches.set(branchId, branch);
    return { ...branch, requestedPermissionMode: permissionMode };
  }

  async function resume(runId, options = {}) {
    if (!runStore || typeof runStore.getRun !== 'function') throw Object.assign(new Error('RunStore is required'), { code: 'RUN_STORE_REQUIRED' });
    const { reconcileRunForResume } = await import('./resume-reconciliation.mjs');
    return reconcileRunForResume(runStore, runId, options);
  }

  return Object.freeze({ createSide, resume, get(branchId) { return branches.get(branchId) || null; }, list() { return [...branches.values()]; } });
}
