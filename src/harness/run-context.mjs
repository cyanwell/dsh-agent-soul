import crypto from 'node:crypto';

export const TOOL_RECEIPT_PHASES = Object.freeze([
  'intent', 'running', 'completed', 'failed', 'timed_out', 'cancelled', 'outcome_unknown',
]);

export function createRunContextV1(input = {}) {
  const required = ['runId', 'sessionId', 'turnId', 'stepId', 'workspaceId'];
  const out = {};
  for (const key of required) {
    const value = String(input[key] ?? '').trim();
    if (!value) throw new TypeError(`RunContextV1 requires ${key}`);
    out[key] = value;
  }
  out.leaseEpoch = Number.isSafeInteger(input.leaseEpoch) && input.leaseEpoch >= 0 ? input.leaseEpoch : 1;
  out.execKey = String(input.execKey || '');
  out.domain = String(input.domain || 'unknown');
  if (input.signal) out.signal = input.signal;
  if (input.permissionMode) out.permissionMode = String(input.permissionMode);
  if (input.budgets && typeof input.budgets === 'object') out.budgets = { ...input.budgets };
  return Object.freeze(out);
}

export function createToolReceiptV1(input = {}) {
  const phase = TOOL_RECEIPT_PHASES.includes(input.phase) ? input.phase : 'failed';
  const receipt = {
    execKey: String(input.execKey || ''),
    runId: String(input.runId || ''),
    turnId: String(input.turnId || ''),
    stepId: String(input.stepId ?? input.step ?? ''),
    toolName: String(input.toolName || ''),
    effect: String(input.effect || 'unknown'),
    phase,
    ok: input.ok === true,
    durationMs: Math.max(0, Number(input.durationMs) || 0),
  };
  for (const key of ['parentExecKey', 'providerCallId', 'errorCode', 'outputRef', 'preHash', 'expectedPostHash', 'actualPostHash']) {
    if (input[key] !== undefined && input[key] !== null && input[key] !== '') receipt[key] = String(input[key]);
  }
  return Object.freeze(receipt);
}

export function ephemeralRunId(sessionId, turnId) {
  const digest = crypto.createHash('sha256').update(`${sessionId}\0${turnId}`).digest('hex').slice(0, 20);
  return `ephemeral_${digest}`;
}
