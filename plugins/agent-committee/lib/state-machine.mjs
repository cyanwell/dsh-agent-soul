// state-machine.mjs —— 委员会 v0.4 主状态机（严格跃迁表守卫 + 状态×角色工具权限矩阵）。
// 程序锁死流程：支持纯盲审、盲审→有限讨论→独立终投、以及程序取证+证据型审计闭环。

export const COMMITTEE_STATES = Object.freeze([
  'OPEN',
  'DELIBERATING',
  'TALLYING',
  'DISCUSSING',
  'FINAL_VOTING',
  'AWAITING_USER',
  'DECIDED',
  'DAG_READY',
  'EXECUTING',
  'AUDITING',
  'ESCALATED',
  'ACCEPTANCE',
  'DONE',
  'CLOSED',
]);

export const ROUND_KINDS = Object.freeze([
  'anchor',
  'discussion',
  'final',
  'acceptance',
]);

const ALLOWED_TRANSITIONS = Object.freeze({
  OPEN: ['DELIBERATING', 'DISCUSSING', 'CLOSED'],
  DELIBERATING: ['TALLYING', 'AWAITING_USER', 'ESCALATED', 'CLOSED'],
  TALLYING: ['DELIBERATING', 'DISCUSSING', 'FINAL_VOTING', 'AWAITING_USER', 'ESCALATED', 'CLOSED'],
  DISCUSSING: ['DISCUSSING', 'FINAL_VOTING', 'DELIBERATING', 'ESCALATED', 'CLOSED'],
  FINAL_VOTING: ['TALLYING', 'AWAITING_USER', 'ESCALATED', 'CLOSED'],
  AWAITING_USER: ['DECIDED', 'DELIBERATING', 'DISCUSSING', 'CLOSED'],
  DECIDED: ['DAG_READY', 'DELIBERATING', 'CLOSED'],
  DAG_READY: ['EXECUTING', 'DAG_READY', 'DELIBERATING', 'CLOSED'],
  EXECUTING: ['AUDITING', 'ACCEPTANCE', 'ESCALATED', 'DONE', 'CLOSED'],
  AUDITING: ['ACCEPTANCE', 'EXECUTING', 'ESCALATED', 'DONE', 'CLOSED'],
  ESCALATED: ['EXECUTING', 'DELIBERATING', 'DISCUSSING', 'FINAL_VOTING', 'DAG_READY', 'AUDITING', 'CLOSED'],
  ACCEPTANCE: ['DONE', 'EXECUTING', 'ESCALATED', 'CLOSED'],
  DONE: ['CLOSED'],
  CLOSED: [],
});

/**
 * 服务端强制的「工具 -> 允许角色 + 允许状态」权限矩阵。
 * 彻底杜绝非 DSH 宿主越权调 Tier-1 拍板工具、在非讨论态调用 committee_discuss、或审计员越权写节点。
 */
export const TOOL_PERMISSION_MATRIX = Object.freeze({
  // Tier 1：仅书记 / 用户可调
  committee_convene: { roles: ['chair', 'user'], phases: null },
  committee_chair_vote: { roles: ['chair', 'user'], phases: ['DELIBERATING', 'FINAL_VOTING', 'TALLYING', 'AWAITING_USER', 'DISCUSSING'] },
  committee_user_decide: { roles: ['chair', 'user'], phases: ['AWAITING_USER', 'ESCALATED', 'DISCUSSING'] },
  committee_plan_dag: { roles: ['chair', 'user'], phases: ['DECIDED', 'DAG_READY', 'ESCALATED'] },
  committee_start_dag: { roles: ['chair', 'user'], phases: ['DAG_READY', 'EXECUTING', 'ESCALATED'] },
  committee_audit: { roles: ['chair', 'user'], phases: ['EXECUTING', 'AUDITING', 'ESCALATED'] },
  committee_accept: { roles: ['chair', 'user'], phases: ['EXECUTING', 'AUDITING', 'DONE'] },
  committee_dissolve: { roles: ['chair', 'user'], phases: null },
  committee_rollback: { roles: ['chair', 'user'], phases: ['EXECUTING', 'AUDITING', 'ESCALATED', 'ACCEPTANCE'] },

  // Tier 2：委员审议 / 有限讨论 / 节点督办
  committee_report: { roles: ['member', 'chair'], phases: ['DELIBERATING', 'FINAL_VOTING', 'ACCEPTANCE'] },
  committee_discuss: { roles: ['member'], phases: ['DISCUSSING'] },
  committee_seal_round: { roles: ['chair', 'user'], phases: ['DELIBERATING', 'DISCUSSING', 'FINAL_VOTING', 'ACCEPTANCE'] },
  dag_dispatch_node: { roles: ['member', 'chair'], phases: ['EXECUTING'] },
  dag_review_node: { roles: ['member', 'chair'], phases: ['EXECUTING'] },
  dag_engineer_control: { roles: ['member', 'chair'], phases: ['EXECUTING', 'ESCALATED'] },
  dag_supervise_node: { roles: ['member', 'chair'], phases: ['EXECUTING', 'ESCALATED'] },

  // Tier 3：执行工程师
  dag_task_report: { roles: ['engineer', 'member', 'chair'], phases: ['EXECUTING'] },

  // 独立审计员
  committee_audit_report: { roles: ['auditor', 'chair'], phases: ['AUDITING'] },
});

export function getAllowedTransitions() {
  return ALLOWED_TRANSITIONS;
}

export function canTransition(fromState, toState) {
  const allowed = ALLOWED_TRANSITIONS[fromState];
  return Array.isArray(allowed) && allowed.includes(toState);
}

export function checkToolPermission({ toolName, role, phase }) {
  const rule = TOOL_PERMISSION_MATRIX[toolName];
  if (!rule) return { ok: true };
  if (role && Array.isArray(rule.roles) && !rule.roles.includes(role)) {
    return {
      ok: false,
      code: 'FORBIDDEN_ROLE',
      message: `角色 ${role} 无权调用工具 ${toolName}（允许角色: ${rule.roles.join(', ')}）`,
    };
  }
  if (phase && Array.isArray(rule.phases) && !rule.phases.includes(phase)) {
    return {
      ok: false,
      code: 'WRONG_PHASE',
      message: `当前阶段 (${phase}) 禁止调用 ${toolName}（允许阶段: ${rule.phases.join(', ')}）`,
    };
  }
  return { ok: true };
}

export function transitionCommittee(committee, toState, reason = '') {
  const from = committee.phase;
  if (!canTransition(from, toState)) {
    return {
      ok: false,
      code: 'INVALID_TRANSITION',
      message: `非法状态跃迁: ${from} -> ${toState}（允许: ${(ALLOWED_TRANSITIONS[from] || []).join(', ') || '无'}）`,
      from,
      to: toState,
    };
  }
  const now = new Date().toISOString();
  committee.phase = toState;
  committee.updatedAt = now;
  if (!Array.isArray(committee.phaseHistory)) committee.phaseHistory = [];
  committee.phaseHistory.push({ from, to: toState, reason: String(reason || ''), at: now });
  if (committee.phaseHistory.length > 80) committee.phaseHistory.shift();
  return { ok: true, from, to: toState, at: now };
}
