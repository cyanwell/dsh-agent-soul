// src/acp-server/protocol.mjs —— AgentSoul PC 端通用 ACP v1 Server 协议层（零外部依赖）
//
// 严格对齐：
//   - Agent Client Protocol v1 (JSON-RPC 2.0 over WebSocket, 一帧一条对象, 禁数组批量)
//   - 手机端远程灵魂契约 v1（_dev.agentsoul/* 扩展方法、dev.agentsoul/* _meta 键、错误码规范）

import os from 'node:os';
import { redactBeforePersist } from '../security/audience-policy.mjs';
import { redactHome } from '../util/redact-home.mjs';

const FALLBACK_PERMISSION_MODE_META = Object.freeze([
  { id: 'default', label: '默认审批', shortLabel: '默认审批', description: '写入文件与执行命令前均弹出审批确认，最稳妥。' },
  { id: 'accept-edits', label: '自动允许编辑', shortLabel: '自动编辑', description: '文件写入与修改自动放行，执行命令仍需人工确认。' },
  { id: 'auto', label: '全自动（沙箱内）', shortLabel: '全自动', description: '工作区沙箱内写文件与执行命令自动放行，仍严守敏感路径与凭据红线。' },
  { id: 'plan', label: '只读规划', shortLabel: '只读规划', description: '仅允许读取与检索，禁止一切写入文件与执行命令。' },
]);

const FALLBACK_MODE_ALIASES = Object.freeze({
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

function fallbackNormalizePermissionMode(raw, fallback = '') {
  if (raw === undefined || raw === null) return fallback;
  const k = String(raw).trim().toLowerCase();
  if (!k) return fallback;
  return FALLBACK_MODE_ALIASES[k] || fallback;
}

const _permPolicy = await import('../harness/permission-policy.mjs').catch(() => null);
const PERMISSION_MODE_META = (_permPolicy && _permPolicy.PERMISSION_MODE_META) || FALLBACK_PERMISSION_MODE_META;
const normalizePermissionMode = (_permPolicy && _permPolicy.normalizePermissionMode) || fallbackNormalizePermissionMode;

export const ACP_PROTOCOL_VERSION = 1;
export const ACP_MAX_FRAME_BYTES = 1024 * 1024; // 1 MiB（草案 §1.4）
export const ACP_MAX_TOOL_TEXT_CHARS = 16000;   // 16000 字截断保护（草案 §1.4 & §4.1）

export const EXT_VERSION = 1;
export const EXT_METHODS_V1 = Object.freeze([
  '_dev.agentsoul/ledger/list',
  '_dev.agentsoul/echo/search',
  '_dev.agentsoul/pointer/open',
]);
export const EXT_NOTIFICATIONS_V1 = Object.freeze([
  '_dev.agentsoul/memory_recall',
]);

export const RPC_ERR = Object.freeze({
  PARSE: -32700,
  INVALID_REQUEST: -32600,
  METHOD_NOT_FOUND: -32601,
  INVALID_PARAMS: -32602,
  INTERNAL: -32603,
  AUTH_BACKEND_REQUIRED: -32000,
  SESSION_BUSY: -32001,
  NOT_FOUND: -32002,
  CANCELLED: -32800,
});

export const REQUEST_ID_RE = /^[A-Za-z0-9_-]{1,64}$/;

export function isPlainObject(v) {
  return v !== null && typeof v === 'object' && !Array.isArray(v);
}

export function isValidRpcId(v) {
  return v === null || typeof v === 'string' || (typeof v === 'number' && Number.isFinite(v));
}

const OUTBOUND_JWT_RE = /\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b/g;

/** 统一出站文本脱敏（先完整脱敏再截断）：清除所有凭据字面量、JWT、Cookie、Bearer 与本机路径。 */
export function sanitizePublicMessage(raw, maxLen = 280, extraDirs = []) {
  let s = String(raw == null ? '' : raw).replace(/[\x00-\x08\x0b\x0c\x0e-\x1f]/g, ' ').trim();
  // 1) 凭据与密钥统一脱敏（先脱敏，避免截断后残片逃逸正则）
  s = redactBeforePersist(s).replace(OUTBOUND_JWT_RE, '[REDACTED_TOKEN]');
  s = redactHome(s);
  const home = os.homedir();
  if (home) {
    const escaped = home.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    s = s.replace(new RegExp(escaped, 'gi'), '~');
  }
  for (const d of extraDirs || []) {
    const clean = String(d || '').trim();
    if (!clean || clean.length < 4) continue;
    const esc = (x) => x.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const variants = new Set([clean, clean.replace(/\\/g, '/'), clean.replace(/\//g, '\\')]);
    for (const v of variants) {
      s = s.replace(new RegExp(esc(v), process.platform === 'win32' ? 'gi' : 'g'), '<data>');
    }
  }
  s = s.replace(/[A-Za-z]:\\Users\\[^\\\s"'`<>|]+/gi, '~');
  s = s.replace(/[A-Za-z]:\\(?:[^\\/:*?"<>|\r\n]+\\){2,}/g, '<path>/');
  s = s.replace(/\/(?:Users|home)\/[^/\s"'`<>|]+/g, '~');
  // 2) 后截断
  return maxLen > 0 && s.length > maxLen ? s.slice(0, maxLen) + '…' : s;
}

const NON_SENSITIVE_TOKEN_METRIC_KEYS = new Set([
  'tokens', 'tokencount', 'maxtokens', 'tokenbudget', 'budgettokens',
  'avgtokens', 'avg_tokens', 'injectedtokens', 'injected_tokens', 'tokencost',
  'token_cost', 'tokensperquery', 'tokens_per_query', 'tokenizerid', 'tokenizer_id',
  'tokenizerspec', 'tokenizer_spec', 'tokenreservation', 'token_reservation',
  'inputtokens', 'outputtokens', 'prompttokens', 'completiontokens', 'totaltokens',
  'fixedtokens', 'toolstokens', 'memorytokens', 'echotokens', 'pageintokens',
  'singlepagetokens', 'recoveredgoldtokens', 'goldtotaltokens',
]);

function isSensitiveOutboundKey(key) {
  const k = String(key || '').trim();
  if (!k) return false;
  const low = k.toLowerCase();
  if (NON_SENSITIVE_TOKEN_METRIC_KEYS.has(low)) return false;
  if (/(?:secret|password|passwd|apikey|api_key|authorization|cookie|credential|private_key|privatekey|signing_key|as_chat|x_chat_token|x_soul_token)/i.test(k)) {
    return true;
  }
  if (/(?:^|[_-])(?:token|auth|bearer|pwd)(?:$|[_-])|token$/i.test(k) && !/tokens$/i.test(k)) {
    return true;
  }
  return false;
}

/** 结构化出站脱敏：递归清理对象/数组中的所有键与值（按敏感键名联动脱敏，先脱敏再截断，超深度上限 fail-closed），严防凭据与本机路径外泄。 */
export function sanitizeOutboundValue(val, { extraDirs = [], maxStringLen = null, _depth = 0 } = {}) {
  if (val === null || val === undefined) return val;
  if (_depth > 20) return '[TRUNCATED_DEPTH]';
  if (typeof val === 'string') {
    let s = redactBeforePersist(val).replace(OUTBOUND_JWT_RE, '[REDACTED_TOKEN]');
    s = redactHome(s);
    for (const d of extraDirs || []) {
      const clean = String(d || '').trim();
      if (!clean || clean.length < 4) continue;
      const esc = (x) => x.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const variants = new Set([clean, clean.replace(/\\/g, '/'), clean.replace(/\//g, '\\')]);
      for (const v of variants) {
        s = s.replace(new RegExp(esc(v), process.platform === 'win32' ? 'gi' : 'g'), '<data>');
      }
    }
    s = s.replace(/[A-Za-z]:\\Users\\[^\\\s"'`<>|]+/gi, '~');
    s = s.replace(/\/(?:Users|home)\/[^/\s"'`<>|]+/g, '~');
    if (Number.isInteger(maxStringLen) && maxStringLen > 0 && s.length > maxStringLen) {
      return truncateMobileText(s, maxStringLen);
    }
    return s;
  }
  if (Array.isArray(val)) {
    return val.map((item) => sanitizeOutboundValue(item, { extraDirs, maxStringLen, _depth: _depth + 1 }));
  }
  if (isPlainObject(val)) {
    const out = {};
    for (const [k, v] of Object.entries(val)) {
      if (isSensitiveOutboundKey(k)) {
        out[k] = (v === null || v === undefined) ? v : '[REDACTED]';
      } else {
        out[k] = sanitizeOutboundValue(v, { extraDirs, maxStringLen, _depth: _depth + 1 });
      }
    }
    return out;
  }
  return val;
}

export function truncateMobileText(raw, maxChars = ACP_MAX_TOOL_TEXT_CHARS) {
  const s = String(raw == null ? '' : raw);
  if (s.length <= maxChars) return s;
  return s.slice(0, Math.max(0, maxChars - 16)) + '\n…(已截断)';
}

export function toIsoTimestamp(raw) {
  if (typeof raw === 'string' && raw.trim()) {
    const t = Date.parse(raw);
    if (Number.isFinite(t)) return new Date(t).toISOString();
  }
  if (typeof raw === 'number' && Number.isFinite(raw) && raw > 0) {
    return new Date(raw).toISOString();
  }
  return new Date().toISOString();
}

export function formatResult(id, result) {
  return { jsonrpc: '2.0', id, result };
}

export function formatError(id, code, message, dataCode = null, extraData = null) {
  const err = {
    code: Number(code) || RPC_ERR.INTERNAL,
    message: sanitizePublicMessage(message || 'Internal error'),
  };
  if (dataCode || (extraData && isPlainObject(extraData))) {
    const safeExtra = extraData && isPlainObject(extraData)
      ? sanitizeOutboundValue(extraData)
      : {};
    err.data = {
      ...safeExtra,
      ...(dataCode ? { code: String(dataCode).toUpperCase() } : {}),
    };
  }
  return { jsonrpc: '2.0', id: isValidRpcId(id) ? id : null, error: err };
}

export function formatNotification(method, params) {
  return { jsonrpc: '2.0', method, params };
}

export function formatRequest(id, method, params) {
  return { jsonrpc: '2.0', id, method, params };
}

/**
 * 解析单条 JSON-RPC 2.0 文本帧。
 * 严格遵循草案 §1.4：禁止 JSON 数组批量，非法语法回 -32700，非法结构回 -32600。
 */
export function parseJsonRpcFrame(rawText) {
  const text = String(rawText == null ? '' : rawText).trim();
  if (!text) return { kind: 'empty' };
  let msg;
  try {
    msg = JSON.parse(text);
  } catch {
    return { kind: 'error', frame: formatError(null, RPC_ERR.PARSE, 'Parse error', 'PARSE_ERROR') };
  }
  if (!isPlainObject(msg)) {
    return { kind: 'error', frame: formatError(null, RPC_ERR.INVALID_REQUEST, 'Invalid request', 'INVALID_REQUEST') };
  }

  const hasId = Object.prototype.hasOwnProperty.call(msg, 'id');
  const replyId = hasId && isValidRpcId(msg.id) ? msg.id : null;

  if (Object.prototype.hasOwnProperty.call(msg, 'method')) {
    if (typeof msg.method !== 'string' || !msg.method.trim() || (hasId && !isValidRpcId(msg.id))) {
      return { kind: 'error', frame: formatError(replyId, RPC_ERR.INVALID_REQUEST, 'Invalid request', 'INVALID_REQUEST') };
    }
    if (hasId) return { kind: 'request', id: msg.id, method: msg.method, params: msg.params };
    return { kind: 'notification', method: msg.method, params: msg.params };
  }

  if (hasId && (Object.prototype.hasOwnProperty.call(msg, 'result') || Object.prototype.hasOwnProperty.call(msg, 'error'))) {
    return { kind: 'response', id: msg.id, result: msg.result, error: msg.error, raw: msg };
  }

  return { kind: 'error', frame: formatError(replyId, RPC_ERR.INVALID_REQUEST, 'Invalid request', 'INVALID_REQUEST') };
}

/** 构造 initialize 握手响应（对齐草案 §2）。 */
export function buildInitializeResult({
  title = '',
  version = '2.6.0',
  defaultCwd = process.cwd(),
  methods = EXT_METHODS_V1,
  notifications = EXT_NOTIFICATIONS_V1,
} = {}) {
  const hostTitle = String(title || '').trim() || os.hostname() || 'AgentSoul';
  return {
    protocolVersion: ACP_PROTOCOL_VERSION,
    agentCapabilities: {
      loadSession: true,
      promptCapabilities: { image: false, audio: false, embeddedContext: false },
      sessionCapabilities: { list: {}, resume: {} },
      _meta: {
        'dev.agentsoul/ext': {
          version: EXT_VERSION,
          methods: Array.isArray(methods) ? [...methods] : [],
          notifications: Array.isArray(notifications) ? [...notifications] : [],
          defaultCwd: String(defaultCwd || process.cwd()),
        },
      },
    },
    authMethods: [],
    agentInfo: {
      name: 'agentsoul',
      title: hostTitle,
      version: String(version || '2.6.0'),
    },
  };
}

const EFFORT_LABELS = Object.freeze({
  off: '关',
  minimal: '极简',
  low: '低',
  medium: '中',
  high: '高',
  max: '极',
  xhigh: '极高',
});

/** 构造标准 ACP configOptions 与 modes（对齐草案 §3.7）。 */
export function buildSessionConfigPayload({ models = [], sessionConfig = {}, permissionMode = 'default' } = {}) {
  const available = Array.isArray(models)
    ? models.filter((m) => m && m.configured !== false && (m.model || m.id))
    : [];

  const curProv = String(sessionConfig.provider || '').trim();
  const curModel = String(sessionConfig.model || '').trim();
  const curEffort = String(sessionConfig.reasoningEffort || 'off').trim().toLowerCase() || 'off';
  const curMode = normalizePermissionMode(permissionMode || sessionConfig.permissionMode, 'default');

  const encodeModelValue = (m) => `${String(m.provider || '').trim()}::${String(m.model || m.id).trim()}`;
  const matchedModel = available.find((m) =>
    String(m.model || m.id) === curModel && (!curProv || String(m.provider || '') === curProv)
  ) || available.find((m) => m.active) || available[0] || null;

  const configOptions = [];

  if (available.length > 0) {
    const groups = new Map();
    for (const m of available) {
      const gid = String(m.provider || 'default');
      if (!groups.has(gid)) {
        groups.set(gid, {
          group: gid,
          name: String(m.providerName || gid),
          options: [],
        });
      }
      groups.get(gid).options.push({
        value: encodeModelValue(m),
        name: String(m.label || m.name || m.model || m.id),
      });
    }
    const groupList = [...groups.values()];
    configOptions.push({
      id: 'model',
      name: '模型',
      category: 'model',
      type: 'select',
      currentValue: matchedModel ? encodeModelValue(matchedModel) : encodeModelValue(available[0]),
      options: groupList.length === 1 ? groupList[0].options : groupList,
    });
  }

  const rawEfforts = matchedModel && Array.isArray(matchedModel.reasoningEfforts) && matchedModel.reasoningEfforts.length
    ? matchedModel.reasoningEfforts
    : (matchedModel && matchedModel.supportsReasoning ? ['off', 'low', 'medium', 'high', 'max'] : []);

  if (rawEfforts.length > 0) {
    const uniq = [...new Set(rawEfforts.map((e) => String(e || '').trim().toLowerCase()).filter(Boolean))];
    const curHit = uniq.includes(curEffort)
      ? curEffort
      : (curEffort === 'max' && uniq.includes('xhigh') ? 'xhigh'
        : (curEffort === 'xhigh' && uniq.includes('max') ? 'max' : uniq[0]));
    configOptions.push({
      id: 'effort',
      name: '思考强度',
      category: 'thought_level',
      type: 'select',
      currentValue: curHit,
      options: uniq.map((v) => ({ value: v, name: EFFORT_LABELS[v] || v })),
    });
  }

  const modes = {
    currentModeId: curMode,
    availableModes: PERMISSION_MODE_META.map((m) => ({
      id: m.id,
      name: m.shortLabel || m.label,
      description: m.description,
    })),
  };

  return { configOptions, modes };
}

/** 解析 model configOption 编码值 `provider::model`（也兼容裸 modelId）。 */
export function parseModelOptionValue(val) {
  const s = String(val || '').trim();
  if (!s) return { provider: '', model: '' };
  const idx = s.indexOf('::');
  if (idx > 0) {
    return { provider: s.slice(0, idx).trim(), model: s.slice(idx + 2).trim() };
  }
  return { provider: '', model: s };
}

/** 将工具名映射为草案 §4.1 规定的 ACP tool kind。 */
export function classifyToolKind(toolName) {
  const n = String(toolName || '').trim().toLowerCase();
  if (!n) return 'other';
  if (/^(read_|view_|cat|soul_persona|soul_self|soul_health|soul_sessions|soul_frame|soul_ledger|soul_file)/.test(n)) return 'read';
  if (/^(write_|edit_|patch_|apply_patch|create_file|soul_ledger_append)/.test(n)) return 'edit';
  if (/^(delete_|remove_|rm)/.test(n)) return 'delete';
  if (/^(move_|rename_|mv)/.test(n)) return 'move';
  if (/^(grep_|glob_|search_|find_|soul_echo_|soul_recall|soul_query|soul_grep|web_search)/.test(n)) return 'search';
  if (/^(run_|exec|shell|job_|dsh_dispatch|soul_cleanup)/.test(n)) return 'execute';
  if (/^(fetch|http|curl|browse)/.test(n)) return 'fetch';
  return 'other';
}

/** 将工具操作按风险级别映射到草案 §4.2 的 L1 / L2 / L3（预留手机生物识别扩展）。 */
export function classifyRiskLevel(toolName, title = '') {
  const kind = classifyToolKind(toolName);
  const text = `${String(toolName || '')} ${String(title || '')}`.toLowerCase();
  if (kind === 'execute' || kind === 'delete' || /shell|command|exec|delete|remove|rm\b|cleanup/.test(text)) {
    return 'L3';
  }
  if (kind === 'edit' || kind === 'move' || /write|edit|patch|modify|overwrite/.test(text)) {
    return 'L2';
  }
  return 'L1';
}
