// AgentSoul v4 统一会话权限档位与人工审批桥接（零外部依赖）
//
// ★ 四档统一语义（原生 AgentLoop 与全部外部 TurnBackend 共用同一套标准）：
//   · default      ：默认审批 —— 修改文件与执行命令均需在待答/审批卡确认后放行
//   · accept-edits ：自动编辑 —— 修改/写入文件自动放行，执行命令/高风险动作仍需确认
//   · auto         ：全自动   —— 工作区硬沙箱内自动放行（仍严守路径越界与敏感凭据红线）
//   · plan         ：只读规划 —— 仅允许只读检索与分析，拒绝一切文件修改与命令执行

import { notifyAttention } from '../notify/hooks.mjs';

export const PERMISSION_MODES = Object.freeze(['default', 'accept-edits', 'auto', 'plan']);
export const DEFAULT_PERMISSION_MODE = 'default';

export const PERMISSION_MODE_META = Object.freeze([
  {
    id: 'default',
    label: '默认审批',
    shortLabel: '默认审批',
    description: '写入文件与执行命令前均弹出审批确认，最稳妥。',
  },
  {
    id: 'accept-edits',
    label: '自动允许编辑',
    shortLabel: '自动编辑',
    description: '文件写入与修改自动放行，执行命令仍需人工确认。',
  },
  {
    id: 'auto',
    label: '全自动（沙箱内）',
    shortLabel: '全自动',
    description: '工作区沙箱内写文件与执行命令自动放行，仍严守敏感路径与凭据红线。',
  },
  {
    id: 'plan',
    label: '只读规划',
    shortLabel: '只读规划',
    description: '仅允许读取与检索，禁止一切写入文件与执行命令。',
  },
]);

const EDIT_TOOLS = new Set([
  'write_file',
  'edit_file',
  'patch_file',
  'delete_file',
  'apply_patch',
  'create_file',
  'move_file',
  'rename_file',
]);

const EXEC_TOOLS = new Set([
  'run_shell',
  'run_command',
  'exec',
  'shell',
  'job_start',
  'soul_ask_host',
  'soul_cleanup',
  'dsh_dispatch',
]);

const MODE_ALIASES = Object.freeze({
  default: 'default',
  ask: 'default',
  confirm: 'default',
  'accept-edits': 'accept-edits',
  accept_edits: 'accept-edits',
  acceptedits: 'accept-edits',
  auto: 'auto',
  yolo: 'auto',
  full: 'auto',
  plan: 'plan',
  readonly: 'plan',
  'read-only': 'plan',
});

/** 将任意输入归一化为合法权限档位；无效时返回 fallback（默认空串）。 */
export function normalizePermissionMode(raw, fallback = '') {
  if (raw === undefined || raw === null) return fallback;
  const key = String(raw).trim().toLowerCase();
  if (!key) return fallback;
  return MODE_ALIASES[key] || fallback;
}

/** 判定工具所属的动作类别：'read' | 'edit' | 'execute'。 */
export function classifyToolAction(toolName) {
  const name = String(toolName || '').trim().toLowerCase();
  if (!name) return 'read';
  if (EDIT_TOOLS.has(name) || /^(write_|edit_|patch_|delete_|create_|apply_patch)/.test(name)) {
    return 'edit';
  }
  if (EXEC_TOOLS.has(name) || /^(run_shell|run_command|exec_|shell_)/.test(name)) {
    return 'execute';
  }
  return 'read';
}

/** 根据权限档位和本会话已授出的同类许可，判定某次原生工具调用应放行、拒绝还是请求审批。 */
export function evaluateToolPermission(mode, toolName, sessionGrants = null) {
  const m = normalizePermissionMode(mode, DEFAULT_PERMISSION_MODE);
  const category = classifyToolAction(toolName);
  if (category === 'read') {
    return { action: 'allow', category, mode: m };
  }
  if (m === 'plan') {
    return {
      action: 'deny',
      category,
      mode: m,
      code: 'PERMISSION_PLAN_READONLY',
      reason: `当前会话处于「只读规划 (plan)」权限档位，已拦截 ${category === 'edit' ? '文件写入' : '命令执行'} 工具 ${toolName}。`,
    };
  }
  if (m === 'auto') {
    return { action: 'allow', category, mode: m };
  }
  if (m === 'accept-edits' && category === 'edit') {
    return { action: 'allow', category, mode: m };
  }
  if (sessionGrants && sessionGrants instanceof Set && sessionGrants.has(category)) {
    return { action: 'allow', category, mode: m, viaGrant: true };
  }
  return {
    action: 'ask',
    category,
    mode: m,
    reason: `工具 ${toolName} 需要人工确认放行（当前档位：${m}）`,
  };
}

function summarizeArgsForApproval(args) {
  if (!args || typeof args !== 'object') return '';
  try {
    const s = JSON.stringify(args, null, 2);
    return s.length > 900 ? s.slice(0, 900) + '\n…(已截断)' : s;
  } catch {
    return String(args).slice(0, 400);
  }
}

/**
 * 通过 Soul 统一的 QuestionStore（/api/questions + POST /api/answer）发起阻塞式人工审批。
 * 同时推送 SSE `approval_request` 事件，并在 AbortSignal 触发或超时时自动撤回问题卡片。
 */
export function requestApprovalViaQuestionStore({
  questionStore,
  sessionId,
  title,
  detail = '',
  options = ['允许一次', '本会话允许同类', '拒绝'],
  signal = null,
  onEvent = null,
  timeoutMs = 10 * 60 * 1000,
} = {}) {
  if (!questionStore || typeof questionStore.add !== 'function' || typeof questionStore.onAnswer !== 'function') {
    return Promise.resolve({ ok: false, decision: 'unavailable', answer: '', error: 'QuestionStore 未就绪' });
  }

  const cleanOptions = Array.isArray(options) && options.length
    ? options.map((o) => String(o)).slice(0, 6)
    : ['允许', '拒绝'];

  let rec;
  try {
    rec = questionStore.add(sessionId || 'default', {
      question: String(title || '需要你的审批确认'),
      detail: String(detail || ''),
      options: cleanOptions,
      urgency: 'block',
      delivered: true,
      stage: 'approval-pending',
    });
  } catch (e) {
    return Promise.resolve({
      ok: false,
      decision: 'error',
      answer: '',
      error: String((e && e.message) || e),
    });
  }

  try {
    notifyAttention({
      sessionId: sessionId || 'default',
      source: 'permission-approval',
      title: '工具权限等待审批',
      text: rec.question,
    });
  } catch { /* 提示音异常不阻塞审批 */ }

  if (typeof onEvent === 'function') {
    try {
      onEvent({
        kind: 'approval_request',
        sessionId: sessionId || 'default',
        questionId: rec.id,
        question: rec.question,
        detail: rec.detail,
        options: rec.options,
        at: rec.askedAt,
      });
    } catch { /* ignore */ }
  }

  return new Promise((resolve) => {
    let settled = false;
    let offAnswer = null;
    let timer = null;

    const finish = (res) => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      if (typeof offAnswer === 'function') {
        try { offAnswer(); } catch { /* ignore */ }
      }
      if (signal && onAbort) {
        try { signal.removeEventListener('abort', onAbort); } catch { /* ignore */ }
      }
      if (typeof onEvent === 'function') {
        try {
          onEvent({
            kind: 'approval_resolved',
            sessionId: sessionId || 'default',
            questionId: rec.id,
            decision: res.decision,
            answer: res.answer || '',
          });
        } catch { /* ignore */ }
      }
      resolve(res);
    };

    const onAbort = () => {
      if (typeof questionStore.withdraw === 'function') {
        try { questionStore.withdraw(rec.id, 'turn_aborted'); } catch { /* ignore */ }
      }
      finish({ ok: false, decision: 'cancelled', answer: '', questionId: rec.id });
    };

    if (signal) {
      if (signal.aborted) {
        onAbort();
        return;
      }
      signal.addEventListener('abort', onAbort, { once: true });
    }

    timer = setTimeout(() => {
      if (typeof questionStore.withdraw === 'function') {
        try { questionStore.withdraw(rec.id, 'approval_timeout'); } catch { /* ignore */ }
      }
      finish({ ok: false, decision: 'timeout', answer: '', questionId: rec.id });
    }, timeoutMs);
    if (timer.unref) timer.unref();

    offAnswer = questionStore.onAnswer((ev) => {
      if (!ev || ev.questionId !== rec.id) return;
      finish({
        ok: true,
        decision: 'answered',
        answer: String(ev.text || '').trim(),
        by: ev.by || 'panel',
        questionId: rec.id,
      });
    });
  });
}

/** 将中文/英文按钮回复文本归一化为原生工具审批判定：'allow_once' | 'allow_session' | 'deny'。 */
export function interpretNativeApprovalAnswer(rawAnswer) {
  const s = String(rawAnswer || '').trim().toLowerCase();
  if (!s) return 'deny';
  if (/同类|always|session|全部允许|本会话/.test(s)) return 'allow_session';
  if (/^(是|允许|允许一次|同意|放行|ok|yes|y|allow|allow_once|approve)$/.test(s) || /^允许/.test(s)) {
    return 'allow_once';
  }
  return 'deny';
}

export { summarizeArgsForApproval };
