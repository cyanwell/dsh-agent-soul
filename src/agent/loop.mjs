// 回合驱动 —— AgentSoul v4 原生完全体 Harness 引擎
//
// ★ 核心能力：
//   1. 解除 12 步硬编码上限：默认 120 步，支持三级覆盖与 maxSteps===0 无限续航模式（内置 500 步安全兜底）；
//   2. 智能死循环守卫：追踪 toolName + canonicalArgsHash 与工具进展，连续重复先温和提醒换策略，执迷不悟再安全熔断；
//   3. 近限温柔提醒 + 结构化续跑回执（step_limit / canContinue:true），支持前端一键无缝续跑；
//   4. 真正的 AbortSignal 优雅中断 + 实时 Steer 纠偏注入 + 实时步数进度事件；
//   5. 无副作用只读工具 Promise.all 并发批处理，同时严格按原调用顺序落帧与合并 tool_calls 消息；
//   6. 上传报文包尾：正文（静态系统提示 + tools + 落盘历史）只追加，临时注入全部进包尾（见 runtime-tail.mjs）。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { FRAME } from '../session/frame.mjs';
import { estimateTokens } from './context-budget.mjs';
import {
  prepareHarnessContext,
  compactNativeSession,
  compactNativeSessionAsync,
  canonicalizeTools,
  computePrefixFingerprint,
  analyzePrefixCacheStability,
} from './context-manager.mjs';
import { normalizeReasoningEffort } from '../llm/providers.mjs';
import {
  resolveEffectiveContextWindow,
  computeEffectiveContextBudget,
  isContextLengthOverflowError,
} from '../llm/context-window.mjs';
import { createTokenUsageCalibrator } from '../llm/token-estimate.mjs';
import { TIME_AWARENESS_MANUAL_NOTE, formatCheckpointTailAge } from './checkpoint-timeline.mjs';
import { syncSessionThreads } from './session-threads.mjs';
import { classifyHuanqiTargetSession } from '../organs/huanqi-native-compact.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { createProcessGuard } from './process-guard.mjs';
import { HuanqiBreak } from '../llm/client.mjs';
import { DeclWindow } from './decl-window.mjs';
import {
  DELEGATE_TOOL_NAME,
  mapDelegateEmotionToAction,
  resolveCompanionTurnProfile,
  resolveCompanionDataDir,
} from '../companion/profile.mjs';
import {
  createStreamingActionTagFilter,
  parseCompanionReply,
} from '../companion/reply-parser.mjs';
import { createCompanionMood } from '../companion/mood-lite.mjs';
import {
  extractToolDigest,
  renderToolPointer,
  shouldFoldToolOutput,
  foldToolCallArgs,
  getActiveToolLogClient,
  countLines,
} from '../tools/digest-protocol.mjs';
import { TOOL_LOG_READ_MANUAL_NOTE } from '../tools/tool-log-read.mjs';

export const DEFAULT_MAX_STEPS = 120;
export const HARD_SAFETY_CAP = 500;
export const DEFAULT_LOOP_REPEAT_LIMIT = 4;
/** 包尾排障留底最多保留的会话数（只在内存里，超出按最久未更新淘汰）。 */
const LAST_RUNTIME_TAIL_SESSIONS = 32;

const TOOL_OUTPUT_LRU_LIMIT = 200;
const TOOL_OUTPUT_RECORD_MAX_CHARS = 512 * 1024;
const TOOL_RESULT_PREVIEW_CHARS = 800;

const READING_FOCUS_TOOLS = new Set([
  'read_file', 'read_file_range', 'list_dir', 'glob', 'glob_files', 'grep', 'grep_files',
  'workspace_status', 'soul_echo_search', 'soul_echo_graph', 'soul_echo_open', 'soul_echo_stats',
  'soul_echo_semantic_search', 'soul_echo_window_search', 'soul_recall', 'soul_query',
  'soul_grep', 'soul_file', 'soul_frame', 'soul_sessions', 'soul_ledger', 'soul_ledger_trace',
  'soul_context', 'soul_skill', 'soul_persona', 'soul_self', 'tool_log_read',
]);
const EDITING_FOCUS_TOOLS = new Set([
  'write_file', 'edit_file', 'patch_file', 'delete_file', 'apply_patch', 'create_file',
]);
const SHELL_FOCUS_TOOLS = new Set([
  'run_shell', 'run_command', 'exec', 'shell', 'job_start', 'job_wait', 'job_output',
]);
const APPROVAL_FOCUS_TOOLS = new Set([
  'ask_user', 'request_approval', 'confirm_action',
]);
const TEST_CMD_RE = /\b(test|pytest|vitest|jest|mocha|cargo\s+test|go\s+test|npm\s+test|node\s+--test|selftest|check-repo|privacy-guard)\b/i;

export function buildToolOutputRef(sessionId, callId) {
  return `/api/sessions/${encodeURIComponent(String(sessionId || ''))}/tool-outputs/${encodeURIComponent(String(callId || ''))}`;
}

function shortTargetLabel(raw) {
  const s = String(raw == null ? '' : raw).trim().replace(/\\/g, '/');
  if (!s) return '';
  const parts = s.split('/').filter(Boolean);
  if (parts.length <= 2) return s.slice(0, 64);
  return parts.slice(-2).join('/').slice(0, 64);
}

function extractCallTargetHint(call) {
  const args = (call && call.args && typeof call.args === 'object') ? call.args : {};
  const pathCandidate = args.path || args.file || args.filePath || args.target || args.dir || args.pattern || args.query || args.q;
  if (pathCandidate) return shortTargetLabel(pathCandidate);
  const cmdCandidate = args.command || args.cmd || args.CommandLine;
  if (cmdCandidate) {
    const first = String(cmdCandidate).trim().split(/\r?\n/)[0].slice(0, 64);
    return first;
  }
  return '';
}

export function classifyToolFocus(call) {
  const name = String((call && call.name) || 'tool');
  const hint = extractCallTargetHint(call);
  if (APPROVAL_FOCUS_TOOLS.has(name)) {
    return { phase: 'waiting_approval', label: '等待用户确认与审批…', tool: name };
  }
  if (EDITING_FOCUS_TOOLS.has(name)) {
    return { phase: 'editing', label: hint ? `正在修改代码：${hint}` : `正在编辑文件（${name}）…`, tool: name };
  }
  if (SHELL_FOCUS_TOOLS.has(name)) {
    const args = (call && call.args && typeof call.args === 'object') ? call.args : {};
    const cmdText = String(args.command || args.cmd || args.CommandLine || '');
    if (TEST_CMD_RE.test(cmdText)) {
      return { phase: 'testing', label: hint ? `正在运行测试：${hint}` : '正在运行测试与校验…', tool: name };
    }
    return { phase: 'tool', label: hint ? `正在执行命令：${hint}` : `正在执行命令（${name}）…`, tool: name };
  }
  if (READING_FOCUS_TOOLS.has(name) || /^(read_|list_|glob|grep|search|soul_echo|soul_recall)/i.test(name)) {
    return { phase: 'reading', label: hint ? `正在读取与检索：${hint}` : `正在检索资料（${name}）…`, tool: name };
  }
  return { phase: 'tool', label: hint ? `正在调用 ${name}：${hint}` : `正在调用工具：${name}…`, tool: name };
}

function summarizeWaveTitle(toolCalls) {
  const list = Array.isArray(toolCalls) ? toolCalls : [];
  if (!list.length) return '执行工具调用';
  const focuses = list.map(classifyToolFocus);
  const hints = [...new Set(list.map(extractCallTargetHint).filter(Boolean))].slice(0, 3);
  const names = [...new Set(list.map((c) => String((c && c.name) || 'tool')))].slice(0, 3);
  const allReading = focuses.every((f) => f.phase === 'reading');
  const anyEditing = focuses.some((f) => f.phase === 'editing');
  const anyTesting = focuses.some((f) => f.phase === 'testing');
  const anyApproval = focuses.some((f) => f.phase === 'waiting_approval');

  if (anyApproval) return '等待审批与确认';
  if (anyTesting) return hints.length ? `运行测试验证（${hints[0]}）` : '运行测试与验证';
  if (anyEditing) return hints.length ? `修改代码文件（${hints.join('、')}）` : `修改代码（${names.join('、')}）`;
  if (allReading) {
    return hints.length
      ? `读取与检索资料（${hints.join('、')}）`
      : `并行读取与检索（${names.join('、')}）`;
  }
  return hints.length
    ? `执行工具波次：${names.join('、')}（${hints[0]}）`
    : `执行工具波次（${names.join('、')}）`;
}

/** 明确无副作用的只读工具白名单（仅白名单内工具允许同批并发执行） */
export const READ_ONLY_PARALLEL_TOOLS = new Set([
  // 内置文件与工作区只读检索
  'read_file',
  'read_file_range',
  'list_dir',
  'glob',
  'glob_files',
  'grep',
  'grep_files',
  'workspace_status',
  // ECHO / 记忆 / 账本 / 体检只读工具
  'soul_echo_search',
  'soul_echo_graph',
  'soul_echo_open',
  'soul_echo_stats',
  'soul_echo_semantic_search',
  'soul_echo_window_search',
  'soul_ledger',
  'soul_ledger_trace',
  'soul_recall',
  'soul_self',
  'soul_persona',
  'soul_sessions',
  'soul_frame',
  'soul_query',
  'soul_grep',
  'soul_file',
  'soul_skill',
  'soul_context',
  'soul_autonomy',
  'soul_mnemon',
  'soul_health',
  'soul_diagnose',
  'soul_federation_peers',
  'soul_federation_inbox',
  'soul_echo_pulse',
  // 原生编排与工具日志只读回查
  'harness_list_subtasks',
  'tool_log_read',
]);

function isParallelReadOnlyCall(call) {
  if (!call || typeof call.name !== 'string') return false;
  const name = call.name;
  if (!READ_ONLY_PARALLEL_TOOLS.has(name)) return false;
  const args = (call.args && typeof call.args === 'object') ? call.args : {};
  // 部分工具在显式带写参数时降级为串行执行，兼顾速度与绝对安全
  if (name === 'soul_echo_graph' && args.track === true) return false;
  if (name === 'soul_ledger' && String(args.action || '').toLowerCase() === 'write') return false;
  if (name === 'soul_federation_inbox' && (args.markRead === true || Boolean(args.ackMessageId))) return false;
  if (name === 'soul_echo_pulse' && String(args.action || 'state').toLowerCase() !== 'state') return false;
  return true;
}

function parseNonNegativeInt(val) {
  if (val === undefined || val === null || val === '') return null;
  const n = Number(val);
  if (!Number.isFinite(n) || n < 0) return null;
  return Math.floor(n);
}

function parsePositiveInt(val, fallback) {
  if (val === undefined || val === null || val === '') return fallback;
  const n = Number(val);
  if (!Number.isFinite(n) || n <= 0) return fallback;
  return Math.floor(n);
}

/**
 * 解析回合步数上限：
 *   优先级：turnOpts.maxSteps > config.harness?.maxSteps > config.agent?.maxSteps > DEFAULT_MAX_STEPS (120)
 *   当解析结果为 0 时进入无限续航模式，仅以 HARD_SAFETY_CAP (500) 作防失控兜底。
 */
export function resolveStepBudget(turnOpts = {}, config = {}) {
  const candidates = [
    turnOpts && turnOpts.maxSteps,
    config && config.harness && config.harness.maxSteps,
    config && config.agent && config.agent.maxSteps,
  ];
  let requested = null;
  for (const c of candidates) {
    const parsed = parseNonNegativeInt(c);
    if (parsed !== null) {
      requested = parsed;
      break;
    }
  }
  if (requested === null) requested = DEFAULT_MAX_STEPS;

  if (requested === 0) {
    const safetyCap = parsePositiveInt(
      (turnOpts && turnOpts.hardSafetyCap) ?? (config && config.harness && config.harness.hardSafetyCap),
      HARD_SAFETY_CAP
    );
    return { unlimited: true, maxSteps: 0, stepCap: safetyCap };
  }
  return { unlimited: false, maxSteps: requested, stepCap: requested };
}

function canonicalizeValue(val) {
  if (val === null || val === undefined) return String(val);
  if (typeof val !== 'object') return JSON.stringify(val);
  if (Array.isArray(val)) return '[' + val.map(canonicalizeValue).join(',') + ']';
  const keys = Object.keys(val).sort();
  return '{' + keys.map((k) => JSON.stringify(k) + ':' + canonicalizeValue(val[k])).join(',') + '}';
}

function shortSha1(text) {
  return crypto.createHash('sha1').update(String(text || ''), 'utf8').digest('hex').slice(0, 16);
}

function buildBatchCallSignature(toolCalls) {
  return (toolCalls || [])
    .map((c) => String(c.name || '') + ':' + shortSha1(canonicalizeValue(c.args || {})))
    .join('|');
}

function buildBatchResultSignature(results) {
  return shortSha1(
    (results || [])
      .map((r) => (r.ok ? '1:' : '0:') + String(r.content || '').slice(0, 4000))
      .join('\u0000')
  );
}

function normalizeSteerTexts(items) {
  if (!Array.isArray(items) || !items.length) return [];
  const out = [];
  for (const item of items) {
    const t = typeof item === 'string'
      ? item.trim()
      : String((item && item.text) == null ? '' : item.text).trim();
    if (t) out.push(t);
  }
  return out;
}

const SELF_LIVE_MARKER = '## 活体（自动装配）';
const SELF_DYNAMIC_LINE_RE = /^(?:【此刻】|【本容器】|【距上次|【上次记下的事】|Current\s+time|Now:|Timestamp:)/i;

function splitStaticAndLiveSelf(sl, env, wantLive = false) {
  if (!sl) return { staticText: '', liveText: '' };
  try {
    if (typeof sl.skeletonText === 'function') {
      const staticText = String(sl.skeletonText() || '').trim();
      const liveText = (wantLive && typeof sl.liveText === 'function')
        ? String(sl.liveText(env) || '').trim()
        : '';
      return { staticText, liveText };
    }
    if (typeof sl.render === 'function') {
      // 无独立 skeletonText() 时：渲染后强制把活体与动态时间/gapMinutes 行拆出，严禁污染 Slot ①
      const raw = String(sl.render(env) || '');
      const markerIdx = raw.indexOf(SELF_LIVE_MARKER);
      const beforeMarker = markerIdx >= 0 ? raw.slice(0, markerIdx) : raw;
      const afterMarker = markerIdx >= 0 ? raw.slice(markerIdx) : '';
      const staticLines = [];
      const dynamicLines = [];
      for (const line of beforeMarker.split('\n')) {
        if (SELF_DYNAMIC_LINE_RE.test(line.trim())) dynamicLines.push(line);
        else staticLines.push(line);
      }
      if (afterMarker.trim()) dynamicLines.push(afterMarker.trim());
      return {
        staticText: staticLines.join('\n').trim(),
        liveText: wantLive ? dynamicLines.join('\n').trim() : '',
      };
    }
  } catch { /* ignore */ }
  return { staticText: '', liveText: '' };
}

export class AgentLoop {
  constructor({ store, llm, tools, config }) {
    this.store = store;
    this.llm = llm;
    this.tools = tools;
    this.config = config || {};
    this.personaCache = null;
    /** 器官钩子：每次模型调用前后会被通知。见 organs/ 目录。 */
    this.organs = [];
    // ★ 换气的跨轮窗口：连续 3 轮推理多样性都收敛 → 判退化。
    this.declWindow = new DeclWindow(this.config.huanqi && this.config.huanqi.declWindowOptions);
    // ★ v2.0.0：按会话级持久化模型/思考强度配置、前缀 SHA-256 指纹与引擎遥测快照
    this.__sessionModelConfigs = new Map();
    this.__sessionPrefixFingerprints = new Map();
    this.__sessionEngineSnapshots = new Map();
    // ★ 包尾排障回显：每个会话最近一次实际随请求发出的包尾（只在内存、不落盘，按会话数封顶）
    this.__lastRuntimeTails = new Map();
    // ★ v2.2：最近 200 条完整工具输出内存 LRU（按 sessionId\0callId 隔离存储，含完整 Diff 与输入参数）
    this.__toolOutputs = new Map();
  }

  /** 写入一条完整工具调用输出至内存 LRU（保留最近 200 条）。 */
  recordToolOutput(record) {
    try {
      if (!record || !record.sessionId || !record.callId) return null;
      const sid = String(record.sessionId);
      const cid = String(record.callId);
      const key = `${sid}\0${cid}`;
      const rawContent = String(record.content ?? '');
      const fullLength = Number.isFinite(Number(record.fullLength)) ? Number(record.fullLength) : rawContent.length;
      const storageTruncated = rawContent.length > TOOL_OUTPUT_RECORD_MAX_CHARS;
      const storedContent = storageTruncated ? rawContent.slice(0, TOOL_OUTPUT_RECORD_MAX_CHARS) : rawContent;
      const entry = {
        sessionId: sid,
        callId: cid,
        name: String(record.name || 'tool'),
        tool: String(record.name || 'tool'),
        args: record.args && typeof record.args === 'object' ? structuredClone(record.args) : (record.args ?? {}),
        ok: Boolean(record.ok),
        content: storedContent,
        output: storedContent,
        preview: String(record.preview ?? storedContent.slice(0, TOOL_RESULT_PREVIEW_CHARS)),
        truncated: Boolean(record.truncated),
        storageTruncated,
        fullLength,
        durationMs: Math.max(0, Math.round(Number(record.durationMs) || 0)),
        outputRef: String(record.outputRef || buildToolOutputRef(sid, cid)),
        ...(record.toolPtr ? { toolPtr: String(record.toolPtr) } : {}),
        parallel: Boolean(record.parallel),
        step: Number.isFinite(Number(record.step)) ? Number(record.step) : null,
        createdAt: record.createdAt || new Date().toISOString(),
      };
      this.__toolOutputs.delete(key);
      this.__toolOutputs.set(key, entry);
      while (this.__toolOutputs.size > TOOL_OUTPUT_LRU_MAX) {
        this.__toolOutputs.delete(this.__toolOutputs.keys().next().value);
      }
      return entry;
    } catch {
      return null;
    }
  }

  /** 按 sessionId + callId 读取内存 LRU 中的完整工具输出（严格 session 隔离）。 */
  getToolOutput(sessionId, callId) {
    const sid = String(sessionId || '').trim();
    const cid = String(callId || '').trim();
    if (!sid || !cid) return null;
    const key = `${sid}\0${cid}`;
    const entry = this.__toolOutputs.get(key);
    if (!entry) return null;
    // 刷新 LRU 热度
    this.__toolOutputs.delete(key);
    this.__toolOutputs.set(key, entry);
    return {
      ...entry,
      args: entry.args && typeof entry.args === 'object' ? structuredClone(entry.args) : entry.args,
    };
  }

  /** 列出指定会话最近缓存的工具输出摘要。 */
  listToolOutputs(sessionId, limit = 50) {
    const sid = String(sessionId || '').trim();
    if (!sid) return [];
    const max = Math.max(1, Math.min(TOOL_OUTPUT_LRU_MAX, Number(limit) || 50));
    const out = [];
    for (const entry of this.__toolOutputs.values()) {
      if (entry.sessionId !== sid) continue;
      out.push({
        sessionId: entry.sessionId,
        callId: entry.callId,
        name: entry.name,
        ok: entry.ok,
        durationMs: entry.durationMs,
        truncated: entry.truncated,
        fullLength: entry.fullLength,
        outputRef: entry.outputRef,
        step: entry.step,
        createdAt: entry.createdAt,
      });
    }
    return out.slice(-max).reverse();
  }

  /**
   * 读某会话最近一次随请求发出的包尾（排障回显用，如 /api/prompt）。
   * ★ 包尾只对那一次请求有效、不进历史；这里只是内存里的一份留底，进程重启即无。
   * @returns {null | { text:string, chars:number, sections:string[], step:number, at:string }}
   *   还没发过请求返回 null；最近一次请求没有包尾时 text 为空串。
   */
  lastRuntimeTail(sessionId) {
    const sid = String(sessionId || '').trim();
    const rec = sid ? this.__lastRuntimeTails.get(sid) : null;
    return rec ? { ...rec, sections: rec.sections.slice() } : null;
  }

  #rememberRuntimeTail(sessionId, tail, step) {
    try {
      const map = this.__lastRuntimeTails;
      map.delete(sessionId);
      map.set(sessionId, {
        text: tail ? String(tail.text || '') : '',
        chars: tail ? Number(tail.chars) || 0 : 0,
        sections: tail && Array.isArray(tail.sections) ? tail.sections.map((s) => String((s && s.id) || '')) : [],
        step,
        at: new Date().toISOString(),
      });
      while (map.size > LAST_RUNTIME_TAIL_SESSIONS) map.delete(map.keys().next().value);
    } catch { /* 留底失败不影响回合 */ }
  }

  /** 按会话保存模型 / 供应商 / 思考强度偏好（供对话台与 SessionRuntime 透传）。 */
  setSessionModelConfig(sessionId, patch = {}) {
    const sid = String(sessionId || '').trim();
    if (!sid) return null;
    const prev = this.__sessionModelConfigs.get(sid) || { provider: '', model: '', reasoningEffort: '' };
    const next = { ...prev };
    if (patch.provider !== undefined) next.provider = String(patch.provider || '').trim();
    if (patch.model !== undefined) next.model = String(patch.model || '').trim();
    if (patch.reasoningEffort !== undefined) {
      next.reasoningEffort = patch.reasoningEffort === '' || patch.reasoningEffort === null
        ? ''
        : normalizeReasoningEffort(patch.reasoningEffort);
    }
    next.updatedAt = new Date().toISOString();
    this.__sessionModelConfigs.set(sid, next);
    return { ...next };
  }

  /** 读取会话生效的模型与思考强度配置。 */
  getSessionModelConfig(sessionId) {
    const sid = String(sessionId || '').trim();
    const saved = sid ? this.__sessionModelConfigs.get(sid) : null;
    const baseProf = this.llm && typeof this.llm.resolveProfile === 'function'
      ? this.llm.resolveProfile(saved || undefined)
      : {
          id: (this.llm && this.llm.provider) || (this.config && this.config.llm && this.config.llm.provider) || '',
          protocol: (this.llm && this.llm.protocol) || (this.config && this.config.llm && this.config.llm.protocol) || 'openai',
          model: (this.llm && this.llm.model) || (this.config && this.config.llm && this.config.llm.model) || '',
          reasoningEffort: (this.llm && this.llm.reasoningEffort) || '',
        };
    return {
      provider: (saved && saved.provider) || baseProf.id || '',
      protocol: baseProf.protocol || 'openai',
      model: (saved && saved.model) || baseProf.model || '',
      reasoningEffort: (saved && saved.reasoningEffort) || baseProf.reasoningEffort || 'off',
      updatedAt: (saved && saved.updatedAt) || null,
    };
  }

  /** 读取指定会话的实时引擎快照（六槽位 token、缓存命中率、模型与思考强度）；未采样过返回 null，不捏造全 0 遥测。 */
  getSessionEngineSnapshot(sessionId) {
    const sid = String(sessionId || '').trim();
    const snap = sid ? this.__sessionEngineSnapshots.get(sid) : null;
    if (!snap) return null;
    const modelConfig = this.getSessionModelConfig(sid);
    return {
      ...snap,
      modelConfig,
    };
  }

  /** 人格层：把配置里列的文件读成一段文本（带 mtime 缓存） */
  personaText() {
    // 有 PersonaLayer 就用它（分层 + 可见裁剪）；否则退回旧的文件拼接
    if (this.personaLayer) {
      try { return this.personaLayer.render().text; } catch { /* 退回 */ }
    }
    const files = (this.config.persona && this.config.persona.files) || [];
    if (!files.length) return '';
    const stamp = files.map(f => { try { return fs.statSync(f).mtimeMs; } catch { return 0; } }).join(',');
    if (this.personaCache && this.personaCache.stamp === stamp) return this.personaCache.text;
    const parts = [];
    for (const f of files) {
      try { parts.push('\n\n<!-- ' + path.basename(f) + ' -->\n' + fs.readFileSync(f, 'utf8')); }
      catch { /* 读不到就跳过 */ }
    }
    const text = parts.join('');
    this.personaCache = { stamp, text };
    return text;
  }

  /** 把帧转成 OpenAI 消息（自动合并连续并发 TOOL_CALL 帧以符合 OpenAI/Anthropic 批调用协议） */
  #framesToMessages(frames) {
    const msgs = [];
    const mergeContinuityToUser = (txt) => {
      const clean = String(txt || '').trim();
      if (!clean) return;
      const prev = msgs.length ? msgs[msgs.length - 1] : null;
      if (prev && prev.role === 'user') {
        prev.content = [clean, String(prev.content || '')].filter(Boolean).join('\n\n');
      } else {
        msgs.push({ role: 'user', content: clean });
      }
    };
    for (const f of frames) {
      switch (f.type) {
        case FRAME.USER:
          msgs.push({ role: 'user', content: f.text || '' });
          break;
        case FRAME.ASSISTANT:
          msgs.push({ role: 'assistant', content: f.text || '' });
          break;
        case 'summary':
          if (f.kind === 'dejavu-continuity') {
            mergeContinuityToUser(f.text);
          } else {
            msgs.push({ role: 'system', content: String(f.text || '') });
          }
          break;
        case FRAME.SYSTEM:
          if (f.kind === 'dejavu-continuity') {
            mergeContinuityToUser(f.text);
          } else {
            msgs.push({ role: 'system', content: String(f.text || '') });
          }
          break;
        case FRAME.TOOL_CALL: {
          const tc = {
            id: f.callId,
            type: 'function',
            function: { name: f.name, arguments: JSON.stringify(f.args || {}) },
          };
          const prev = msgs.length ? msgs[msgs.length - 1] : null;
          if (prev && prev.role === 'assistant' && Array.isArray(prev.tool_calls) && !prev.content) {
            prev.tool_calls.push(tc);
          } else {
            msgs.push({ role: 'assistant', content: '', tool_calls: [tc] });
          }
          break;
        }
        case FRAME.TOOL_RESULT:
          msgs.push({ role: 'tool', tool_call_id: f.callId, content: String(f.content ?? '') });
          break;
        default:
          break;
      }
    }
    return msgs;
  }

  /**
   * 拆出板栗「星枢」六槽位中的前三个彻底静态化的系统槽位（① persona / ② manual / ③ index）
   * 与尾部瞬态上下文 ephemeralTail（动态时钟/gapMinutes/水位），严禁把实时时钟或水位写入 ①②③！
   */
  #buildSixSlotParts(sessionId, opts = {}) {
    const comp = (opts && opts.companion) || null;
    const useCustomCompanionPersona = Boolean(comp && !comp.inheritMainPersona);
    const p = useCustomCompanionPersona ? '' : this.personaText();
    const wantDynamic = Boolean(opts && opts.computeEphemeralTail);
    const selfEnv = {
      at: (opts && opts.frozenAt instanceof Date) ? opts.frozenAt : new Date(),
      sessionId,
      gapMinutes: Number.isFinite(this.__idleMs) ? Math.round(this.__idleMs / 60000) : undefined,
      lastNote: this.__lastNote,
    };
    const { staticText: selfSkeleton, liveText: selfLive } = useCustomCompanionPersona
      ? { staticText: '', liveText: '' }
      : splitStaticAndLiveSelf(this.__selfLayer, selfEnv, wantDynamic);

    // Slot ① persona：普通模式为静态 SELF 骨架 + 人格；桌宠 custom 模式仅用独立精简人格，不沿用主会话工程正文
    let slotPersona = '';
    if (useCustomCompanionPersona) {
      slotPersona = String(comp.slotPersonaText || '').trim();
    } else {
      const personaParts = [];
      if (selfSkeleton) personaParts.push('===== 自我层（SELF） =====\n' + selfSkeleton);
      if (p) personaParts.push('===== 人格 / 长期约定 =====' + p);
      slotPersona = personaParts.join('\n\n');
    }

    // Slot ② manual：基础行为协议 + 工具清单 + 折叠回查协议 + 时间连续性协议（桌宠陪伴轨使用静态冻结口语协议 + Few-shot，严禁变动）
    let slotManual = '';
    if (comp && comp.slotManualText) {
      slotManual = String(comp.slotManualText);
    } else {
      const base = '你是一个持续存在的 agent。你拥有长期会话记忆，每一步都会被记录。' +
        '需要调用工具时直接调用；不需要时直接用中文回答。';
      const reg = (opts && opts.tools) || this.tools;
      const toolLine = reg && reg.tools && reg.tools.size
        ? '\n\n可用工具：' + [...reg.tools.keys()].sort().join('、')
        : '\n\n当前没有注册任何工具。';
      const toolLogNote = reg && reg.tools && reg.tools.has('tool_log_read')
        ? '\n\n' + TOOL_LOG_READ_MANUAL_NOTE
        : '';
      slotManual = base + toolLine + toolLogNote + '\n\n' + TIME_AWARENESS_MANUAL_NOTE;
    }

    // Slot ③ index：慢变会话索引 / 调用方给的规则上下文（严禁实时时钟/水位/记忆召回）
    const indexParts = [];
    if (opts && opts.sessionIndex && String(opts.sessionIndex).trim()) {
      indexParts.push(String(opts.sessionIndex).trim());
    }
    // ★ 包尾改造：HMM 活跃链（记忆召回）与问答状态会随话题、随问答变化 ——
    //   放在 ③ 里一变就让 system 起的整段前缀失效，所以一律交给包尾（tailSections），每次请求重新生成。
    const tailSections = [];
    if (comp && comp.moodTailSection) {
      tailSections.push(comp.moodTailSection);
    }
    try {
      const disp = this.__hmmDispatcher;
      if (disp && typeof disp.getLoadedChainBlock === 'function') {
        const chainBlock = String(disp.getLoadedChainBlock(sessionId) || '').trim();
        if (chainBlock) tailSections.push({ id: 'hmm-chain', text: chainBlock });
      }
    } catch { /* ignore */ }
    if (!comp) {
      try {
        const st = globalThis.__questionStore;
        if (st && typeof st.digest === 'function') {
          const d = st.digest(sessionId);
          const rows = [];
          for (const q of d.answered || []) rows.push('·（已回答）问：' + q.question + '　→ 答：' + q.answer);
          for (const q of d.open || []) rows.push('·（还没答）问：' + q.question);
          if (rows.length) {
            tailSections.push({
              id: 'questions',
              text: '===== 你问过的问题 =====\n' + rows.join('\n')
                + '\n（★ 答案是**人给的**，可以当事实用；还没答的不要自己替他答。）',
            });
          }
        }
      } catch { /* ignore */ }
    }
    if (opts && opts.extraSystemContext && String(opts.extraSystemContext).trim()) {
      indexParts.push(String(opts.extraSystemContext).trim());
    }
    const slotIndex = indexParts.join('\n\n');

    // 动态时空上下文（归入尾部瞬态 ephemeralTail，且单轮多步循环内冻结不变，保护 ①②③ 与历史前缀缓存！）
    let dynamicCtx = '';
    if (wantDynamic) {
      const dynParts = [];
      if (selfLive) dynParts.push(selfLive);
      try {
        const { renderContext, usedTokens } = this.__ctxMod || {};
        if (renderContext) {
          const effWin = resolveEffectiveContextWindow({ config: this.config, llm: this.llm });
          const ckptAgeLine = (() => {
            try {
              const recentFrames = this.store && typeof this.store.recent === 'function'
                ? this.store.recent(sessionId, 80)
                : [];
              for (let i = recentFrames.length - 1; i >= 0; i--) {
                const rf = recentFrames[i];
                if (rf && rf.type === (FRAME.SUMMARY || 'summary') && rf.kind === 'native-checkpoint') {
                  return formatCheckpointTailAge(rf, selfEnv.at);
                }
              }
            } catch { /* ignore */ }
            return '';
          })();
          const ctxBlock = renderContext({
            at: selfEnv.at,
            idleMs: this.__idleMs,
            usedTokens: (() => {
              const b = this.__lastBudget;
              if (b && this.__budgetSession === sessionId) {
                return estimateTokens(p) + b.keptTokens + estimateTokens((b.frames && b.frames[0] && b.frames[0].type === 'summary') ? b.frames[0].text : '');
              }
              return usedTokens ? usedTokens(this.store, sessionId, p) : undefined;
            })(),
            windowTokens: effWin.contextWindow || (this.config && this.config.context && this.config.context.windowTokens) || 128000,
            watermark: this.config && this.config.context && this.config.context.watermark,
          });
          dynParts.push('===== 此刻 =====\n' + (ckptAgeLine ? ctxBlock + '\n' + ckptAgeLine : ctxBlock));
        }
      } catch { /* ignore */ }
      dynamicCtx = dynParts.filter((s) => s && String(s).trim()).join('\n\n');
    }

    return { slotPersona, slotManual, slotIndex, dynamicCtx, ephemeralTail: dynamicCtx, tailSections };
  }

  /**
   * 拼系统提示（兼容既有直接调用方，按 ① persona → ② manual → ③ index 顺序拼装）。
   * ★ 只回正文里的系统提示；includeDynamic=true 时再把包尾里的时空运行态与记忆/问答段追加在后面（排障回显用）。
   */
  systemPrompt(sessionId, opts = {}) {
    const wantDynamic = opts?.includeDynamic === true;
    const parts = this.#buildSixSlotParts(sessionId, { ...opts, computeEphemeralTail: wantDynamic });
    return [
      parts.slotPersona,
      parts.slotManual,
      parts.slotIndex,
      wantDynamic ? parts.ephemeralTail : '',
      ...(wantDynamic ? parts.tailSections.map((s) => s.text) : []),
    ]
      .filter((s) => s && String(s).trim())
      .join('\n\n');
  }

  /**
   * 生命周期锁探针（Design §6.1）：判断 swarm:<id> / committee:<id> / job:<id> 是否仍处于活跃态。
   * 活跃态返回 true（契约字段原样保留不折）；终态或不存在返回 false（自动一次性解锁折叠）。
   */
  isLifecycleActive(lifecycleKey) {
    const key = String(lifecycleKey || '').trim();
    if (!key) return false;
    if (typeof this.lifecycleResolver === 'function') {
      try {
        const custom = this.lifecycleResolver(key);
        if (typeof custom === 'boolean') return custom;
      } catch { /* fall through */ }
    }
    const pluginHost = this.__pluginHost || globalThis.__pluginHost || null;

    if (key.startsWith('swarm:')) {
      const swarmId = key.slice(6).trim();
      if (!swarmId) return false;
      const mgr = this.__swarmManager
        || (pluginHost && typeof pluginHost.getService === 'function' ? pluginHost.getService('swarm') : null)
        || null;
      if (!mgr || typeof mgr.getSwarm !== 'function') return false;
      const sw = mgr.getSwarm(swarmId);
      if (!sw || !sw.meta || sw.meta.status !== 'active') return false;
      if (Array.isArray(sw.spawnQueue) && sw.spawnQueue.length > 0) return true;
      const allMembers = sw.roster && typeof sw.roster.list === 'function'
        ? sw.roster.list({ includeKilled: true })
        : [];
      if (allMembers.length === 0) return true;
      const nonCoord = allMembers.filter((m) => m && m.role !== 'coordinator' && m.name !== 'coordinator');
      if (nonCoord.length === 0) return true;
      return nonCoord.some((m) => !m.killed);
    }

    if (key.startsWith('committee:')) {
      const cid = key.slice(10).trim();
      if (!cid) return false;
      const orch = this.__committeeOrchestrator
        || (pluginHost && typeof pluginHost.getService === 'function' ? pluginHost.getService('committee') : null)
        || null;
      if (!orch) return false;
      const cm = (orch.state && orch.state.committees && orch.state.committees[cid])
        || (typeof orch.getCommitteeSnapshotRaw === 'function' ? orch.getCommitteeSnapshotRaw(cid)?.committee : null)
        || null;
      if (!cm) return false;
      const phase = String(cm.phase || '').toUpperCase();
      return phase !== 'DONE' && phase !== 'CLOSED';
    }

    if (key.startsWith('job:')) {
      const jid = key.slice(4).trim();
      if (!jid) return false;
      const jm = this.__jobManager || globalThis.__jobManager || null;
      if (!jm || typeof jm.list !== 'function') return false;
      const hit = jm.list().find((j) => j && j.jobId === jid);
      return Boolean(hit && hit.status === 'running');
    }

    return false;
  }

  /**
   * 跑一个回合。用户消息已经写进会话（调用方负责）。
   * @returns { text, steps, maxSteps?, maxStepsReached?, canContinue?, aborted?, loopGuardTriggered?, error? }
   */
  async turn(sessionId, onEvent, turnOpts = {}) {
    const emit = (e) => { try { onEvent && onEvent(e); } catch { /* 不让 UI 错误毁掉回合 */ } };
    const isCompanionTurn = String((turnOpts && turnOpts.profile) || '').trim().toLowerCase() === 'companion';
    const rawBaseTools = (turnOpts && turnOpts.tools) || this.tools;
    const baseLlmCallOpts = (turnOpts && turnOpts.llmCall) || {};
    const currentTurnId = 'turn_' + Date.now().toString(36) + '_' + crypto.randomBytes(4).toString('hex');
    // ★ 同轮思考临时透传缓存（Design §6.4）：严格仅存于本次 turn() 局部内存栈帧，
    //   绝不写进 frames.jsonl / Domain 5 / 任何记忆索引；回合结束无论何种路径一律清空！
    const turnThinkingMap = new Map();
    let thinkingProfileKey = '';
    const toolLogClient = (turnOpts && turnOpts.toolLogClient) || this.__toolLogClient || getActiveToolLogClient();
    const resolveLifecycleActive = typeof (turnOpts && turnOpts.isLifecycleActive) === 'function'
      ? (k) => Boolean(turnOpts.isLifecycleActive(k))
      : (k) => this.isLifecycleActive(k);

    const initialSavedModelCfg = this.__sessionModelConfigs.get(sessionId) || {};
    let resolvedProvider = (turnOpts && turnOpts.provider) || baseLlmCallOpts.provider || initialSavedModelCfg.provider || undefined;
    let resolvedModel = (turnOpts && turnOpts.model) || baseLlmCallOpts.model || initialSavedModelCfg.model || undefined;
    const rawEffortInit = (turnOpts && turnOpts.reasoningEffort !== undefined)
      ? turnOpts.reasoningEffort
      : (baseLlmCallOpts.reasoningEffort !== undefined ? baseLlmCallOpts.reasoningEffort : initialSavedModelCfg.reasoningEffort);
    let resolvedEffort = rawEffortInit !== undefined && rawEffortInit !== '' ? normalizeReasoningEffort(rawEffortInit) : undefined;
    const initSignal = (turnOpts && turnOpts.signal) || baseLlmCallOpts.signal || null;

    const probeCallOpts = {
      ...baseLlmCallOpts,
      ...(resolvedProvider ? { provider: resolvedProvider } : {}),
      ...(resolvedModel ? { model: resolvedModel } : {}),
      ...(resolvedEffort ? { reasoningEffort: resolvedEffort } : {}),
    };
    const probeProfile = this.llm && typeof this.llm.resolveProfile === 'function'
      ? this.llm.resolveProfile(probeCallOpts)
      : {
          id: resolvedProvider || (this.llm && this.llm.provider) || '',
          protocol: (this.llm && this.llm.protocol) || 'openai',
          model: resolvedModel || (this.llm && this.llm.model) || '',
          reasoningEffort: resolvedEffort || 'off',
        };

    // ★ Desktop Pet Companion 轨：独立轻量人格 + v41f/DeepSeek 五重短回复适配 + 工具裁剪
    let companionCtx = null;
    let companionMood = null;
    if (isCompanionTurn) {
      companionCtx = resolveCompanionTurnProfile({
        config: this.config,
        baseTools: rawBaseTools,
        effectiveProfile: probeProfile,
        turnOpts,
      });
      if (!resolvedProvider && companionCtx.modelOverride && companionCtx.modelOverride.provider) {
        resolvedProvider = companionCtx.modelOverride.provider;
      }
      if (!resolvedModel && companionCtx.modelOverride && companionCtx.modelOverride.model) {
        resolvedModel = companionCtx.modelOverride.model;
      }
      if (resolvedProvider || resolvedModel) {
        const reProbe = this.llm && typeof this.llm.resolveProfile === 'function'
          ? this.llm.resolveProfile({
              ...probeCallOpts,
              ...(resolvedProvider ? { provider: resolvedProvider } : {}),
              ...(resolvedModel ? { model: resolvedModel } : {}),
            })
          : { ...probeProfile, id: resolvedProvider || probeProfile.id, model: resolvedModel || probeProfile.model };
        companionCtx = resolveCompanionTurnProfile({
          config: this.config,
          baseTools: rawBaseTools,
          effectiveProfile: reProbe,
          turnOpts,
        });
      }
      resolvedEffort = companionCtx.llmParams.reasoningEffort;
      if (companionCtx.enableMood) {
        companionMood = createCompanionMood({ dataDir: resolveCompanionDataDir(this.config) });
        try {
          const tail = this.store.recent(sessionId, 8);
          for (let i = tail.length - 1; i >= 0; i--) {
            if (tail[i] && tail[i].type === FRAME.USER && tail[i].text) {
              companionMood.observe(String(tail[i].text), { readonly: readonlyEnabled() });
              break;
            }
          }
          companionCtx.moodTailSection = companionMood.tailSection();
        } catch { /* 心情推算异常绝不阻塞陪伴对话 */ }
      }
    }

    const activeTools = companionCtx ? companionCtx.tools : rawBaseTools;
    const rawExplicitMaxTokens = turnOpts && turnOpts.maxOutputTokens !== undefined
      ? Number(turnOpts.maxOutputTokens)
      : (baseLlmCallOpts.maxTokens !== undefined ? Number(baseLlmCallOpts.maxTokens) : NaN);
    const resolvedMaxTokens = companionCtx
      ? companionCtx.llmParams.maxTokens
      : (Number.isFinite(rawExplicitMaxTokens) && rawExplicitMaxTokens > 0 ? Math.floor(rawExplicitMaxTokens) : undefined);

    const resolveEffectiveStepCall = () => {
      const savedModelCfg = this.__sessionModelConfigs.get(sessionId) || {};
      const stepProvider = companionCtx
        ? resolvedProvider
        : ((turnOpts && turnOpts.provider) || baseLlmCallOpts.provider || savedModelCfg.provider || undefined);
      const stepModel = companionCtx
        ? resolvedModel
        : ((turnOpts && turnOpts.model) || baseLlmCallOpts.model || savedModelCfg.model || undefined);
      const stepRawEffort = companionCtx
        ? resolvedEffort
        : ((turnOpts && turnOpts.reasoningEffort !== undefined)
            ? turnOpts.reasoningEffort
            : (baseLlmCallOpts.reasoningEffort !== undefined ? baseLlmCallOpts.reasoningEffort : savedModelCfg.reasoningEffort));
      const stepEffort = stepRawEffort !== undefined && stepRawEffort !== '' ? normalizeReasoningEffort(stepRawEffort) : undefined;
      const sig = initSignal;
      const merged = {
        ...baseLlmCallOpts,
        ...(stepProvider ? { provider: stepProvider } : {}),
        ...(stepModel ? { model: stepModel } : {}),
        ...(stepEffort ? { reasoningEffort: stepEffort } : {}),
        ...(resolvedMaxTokens !== undefined ? { maxTokens: resolvedMaxTokens } : {}),
        ...(companionCtx ? { temperature: companionCtx.llmParams.temperature } : {}),
        promptCacheKey: (turnOpts && turnOpts.promptCacheKey) || baseLlmCallOpts.promptCacheKey || ('soul:' + sessionId),
        ...(sig ? { signal: sig } : {}),
      };
      const opts = Object.keys(merged).length > 0 ? merged : undefined;
      const prof = this.llm && typeof this.llm.resolveProfile === 'function'
        ? this.llm.resolveProfile(opts)
        : {
            id: stepProvider || (this.llm && this.llm.provider) || '',
            protocol: (this.llm && this.llm.protocol) || 'openai',
            model: stepModel || (this.llm && this.llm.model) || '',
            reasoningEffort: stepEffort || 'off',
          };
      const profileKey = [prof.id || '', prof.protocol || '', prof.model || '', prof.reasoningEffort || ''].join('\0');
      return { llmCallOpts: opts, effectiveProfile: prof, profileKey, signal: sig };
    };

    let { llmCallOpts, effectiveProfile, profileKey: currentProfileKey, signal } = resolveEffectiveStepCall();

    const budget = companionCtx
      ? { unlimited: false, maxSteps: companionCtx.maxSteps, stepCap: companionCtx.maxSteps }
      : resolveStepBudget(turnOpts, this.config);
    const { unlimited, maxSteps, stepCap } = budget;

    const rawRepeatLimit = turnOpts && turnOpts.loopRepeatLimit !== undefined
      ? turnOpts.loopRepeatLimit
      : (this.config && this.config.harness && this.config.harness.loopRepeatLimit);
    const repeatLimit = rawRepeatLimit === false || rawRepeatLimit === 0
      ? 0
      : parsePositiveInt(rawRepeatLimit, DEFAULT_LOOP_REPEAT_LIMIT);

    const allowParallel = turnOpts && turnOpts.parallelReadOnlyTools !== undefined
      ? Boolean(turnOpts.parallelReadOnlyTools)
      : (this.config && this.config.harness && this.config.harness.parallelReadOnlyTools !== undefined
        ? Boolean(this.config.harness.parallelReadOnlyTools)
        : true);

    const consumeSteersFn = (turnOpts && typeof turnOpts.consumeSteers === 'function')
      ? turnOpts.consumeSteers
      : null;

    let steps = 0;
    let lastText = '';
    let nearLimitNotified = false;
    const turnStartedAt = Date.now();
    let lastLlmStartAt = turnStartedAt;
    const turnSteps = Array.isArray(turnOpts && turnOpts.initialSteps)
      ? turnOpts.initialSteps
        .filter((s) => s && typeof s === 'object' && String(s.title || '').trim())
        .slice(0, 64)
        .map((s) => ({
          title: String(s.title).trim().slice(0, 200),
          status: ['pending', 'running', 'done', 'failed'].includes(String(s.status)) ? String(s.status) : 'pending',
          toolCount: Math.max(0, Math.floor(Number(s.toolCount) || 0)),
          durationMs: Math.max(0, Math.round(Number(s.durationMs) || 0)),
        }))
      : [];

    const emitFocus = ({ label, phase = 'thinking', tool = null }) => {
      emit({
        kind: 'focus_update',
        type: 'focus_update',
        sessionId,
        step: steps,
        label: String(label || ''),
        phase: String(phase || 'thinking'),
        tool: tool ? String(tool) : null,
        elapsedMs: Math.max(0, Date.now() - turnStartedAt),
      });
    };

    const emitSteps = () => {
      emit({
        kind: 'steps_update',
        type: 'steps_update',
        sessionId,
        step: steps,
        steps: turnSteps.map((s) => ({
          title: s.title,
          status: s.status,
          toolCount: s.toolCount,
          durationMs: s.durationMs,
        })),
      });
    };

    const emitArtifactEvent = (action, artifact) => {
      if (!artifact || typeof artifact !== 'object') return;
      emit({
        kind: 'artifact_event',
        type: 'artifact_event',
        sessionId,
        step: steps,
        action: String(action || 'registered'),
        artifact,
      });
    };

    const failOpenSteps = () => {
      let touched = false;
      for (const s of turnSteps) {
        if (s.status === 'running') {
          s.status = 'failed';
          touched = true;
        }
      }
      if (touched) emitSteps();
    };

    const prepareToolArtifact = async (call, r, { durationMs, parallel = false, batchSize = 1 }) => {
      const ok = Boolean(r && r.ok);
      const content = ok ? String(r.content ?? '') : ('[失败] ' + ((r && (r.reason || r.error)) || '未知'));
      const fullLength = content.length;
      const truncated = fullLength > TOOL_RESULT_PREVIEW_CHARS;
      const preview = truncated ? content.slice(0, TOOL_RESULT_PREVIEW_CHARS) : content;
      const outputRef = buildToolOutputRef(sessionId, call.id);
      const safeDurationMs = Math.max(0, Math.round(Number(durationMs) || 0));

      const toolDef = activeTools && activeTools.tools && typeof activeTools.tools.get === 'function'
        ? activeTools.tools.get(call.name)
        : null;
      const digestSpec = (r && r.digestSpec) || (toolDef && toolDef.digest) || { kind: 'auto', targetArgs: [], foldPolicy: 'turn-end' };
      const digestInfo = (r && r.digestInfo) || extractToolDigest(
        { name: call.name, digest: digestSpec },
        call.args || {},
        r && r.rawResult !== undefined ? r.rawResult : null,
        content,
        { ok, error: ok ? '' : ((r && (r.reason || r.error)) || ''), durationMs: safeDurationMs }
      );
      const origBytes = Number.isFinite(Number(r && r.origBytes)) ? Number(r.origBytes) : Buffer.byteLength(content, 'utf8');
      const origLines = Number.isFinite(Number(r && r.origLines)) ? Number(r.origLines) : countLines(content);
      const rawArgsJson = (() => {
        try { return JSON.stringify(call.args ?? {}); } catch { return '{}'; }
      })();

      // 1. 写入 Domain 5 滚动分卷库（Rust Kernel / 纯 Node 单测极简内存桩）
      let toolPtr = null;
      let shardId = null;
      let rolledNewShard = false;
      try {
        const putReceipt = await toolLogClient.put({
          sessionId,
          turnId: currentTurnId,
          callId: call.id,
          ...(call.parentCallId ? { parentCallId: String(call.parentCallId) } : {}),
          ...(call.childSeq != null ? { childSeq: Number(call.childSeq) } : {}),
          ...(call.pinShardId ? { pinShardId: String(call.pinShardId) } : {}),
          toolName: call.name,
          ok,
          status: ok ? 'ok' : (r && r.timeout ? 'timeout' : (r && r.denied ? 'denied' : 'error')),
          durationMs: safeDurationMs,
          targetArgs: digestInfo.targetLine || '',
          digestText: digestInfo.summary || '',
          errorHead: digestInfo.errorHead || '',
          rawArgsJson,
          rawOutput: content,
        });
        if (putReceipt && putReceipt.ok && putReceipt.ptr) {
          toolPtr = putReceipt.ptr;
          shardId = putReceipt.shardId || null;
          rolledNewShard = Boolean(putReceipt.rolledNewShard);
        }
      } catch { /* Domain 5 写失败时降级内联，绝不中断主对话 */ }

      // 切卷时触发异步磁盘配额治理（Design §7.4）
      if (rolledNewShard && typeof toolLogClient.quota === 'function') {
        const qCfg = (this.config && this.config.toolLogs) || {};
        Promise.resolve(toolLogClient.quota({
          ...(qCfg.maxTotalBytes ? { maxTotalBytes: Number(qCfg.maxTotalBytes) } : {}),
          ...(qCfg.maxRetentionDays ? { maxRetentionDays: Number(qCfg.maxRetentionDays) } : {}),
          ...(qCfg.evictMode ? { evictMode: String(qCfg.evictMode) } : {}),
          ...(qCfg.archiveDir ? { archiveDir: String(qCfg.archiveDir) } : {}),
        })).catch(() => {});
      }

      // 若调用产出了 PTC 子调用列表（rawResult._ptcChildren），同卷落库（Design §6.2）
      const ptcChildren = r && r.rawResult && typeof r.rawResult === 'object' && Array.isArray(r.rawResult._ptcChildren)
        ? r.rawResult._ptcChildren
        : null;
      if (ptcChildren && ptcChildren.length && shardId) {
        for (let ci = 0; ci < ptcChildren.length; ci++) {
          const ch = ptcChildren[ci];
          if (!ch || typeof ch !== 'object') continue;
          try {
            await toolLogClient.put({
              sessionId,
              turnId: currentTurnId,
              callId: String(ch.callId || `${call.id}_child_${ci + 1}`),
              parentCallId: call.id,
              childSeq: ci + 1,
              pinShardId: shardId,
              toolName: String(ch.toolName || ch.name || 'ptc_child'),
              ok: ch.ok !== false,
              durationMs: Number(ch.durationMs) || 0,
              targetArgs: String(ch.targetArgs || ''),
              digestText: String(ch.digestText || ch.summary || ''),
              errorHead: String(ch.errorHead || ch.error || ''),
              rawArgsJson: typeof ch.rawArgsJson === 'string' ? ch.rawArgsJson : JSON.stringify(ch.args ?? {}),
              rawOutput: typeof ch.rawOutput === 'string' ? ch.rawOutput : String(ch.output ?? ch.content ?? ''),
            });
          } catch { /* ignore child log write error */ }
        }
      }

      const foldPolicy = digestSpec.foldPolicy || 'turn-end';
      const pointerText = toolPtr
        ? renderToolPointer({
            ptr: toolPtr,
            toolName: call.name,
            ok,
            origBytes,
            origLines,
            durationMs: safeDurationMs,
            targetLine: digestInfo.targetLine,
            summary: digestInfo.summary,
            highlights: digestInfo.highlights,
            compact: batchSize >= 3,
          })
        : '';

      const folded = Boolean(toolPtr) && shouldFoldToolOutput(content, pointerText, { foldPolicy, batchSize });
      const argFold = toolPtr
        ? foldToolCallArgs(call.args, { digest: digestSpec }, toolPtr)
        : { foldedArgs: call.args, didFold: false, foldedKeys: [], savedChars: 0 };

      const lcMeta = (r && r.lifecycle) || null;
      const lockedArgs = (lcMeta && toolPtr && Array.isArray(lcMeta.lockedArgKeys) && lcMeta.lockedArgKeys.length)
        ? foldToolCallArgs(call.args, { digest: digestSpec }, toolPtr, { lockedArgKeys: lcMeta.lockedArgKeys }).foldedArgs
        : (lcMeta ? call.args : null);
      const supersedeKey = (r && r.supersedeKey) || null;

      this.recordToolOutput({
        sessionId,
        callId: call.id,
        name: call.name,
        args: call.args,
        ok,
        content,
        preview,
        truncated,
        fullLength,
        durationMs: safeDurationMs,
        outputRef,
        toolPtr,
        parallel,
        step: steps,
      });

      const callFramePayload = {
        callId: call.id,
        name: call.name,
        turnId: currentTurnId,
        ...(toolPtr ? { toolPtr } : {}),
        args: argFold.didFold ? argFold.foldedArgs : call.args,
        ...(argFold.didFold ? { foldedArgs: argFold.foldedArgs, argsFolded: true, argSavedChars: argFold.savedChars } : {}),
        ...(lcMeta ? {
          lifecycleKey: lcMeta.key,
          lifecycleScope: lcMeta.scope,
          ...(lockedArgs ? { lockedArgs } : {}),
        } : {}),
      };

      const keepInlineForLifecycle = Boolean(lcMeta && (lcMeta.scope === 'result' || lcMeta.scope === 'both'));
      const resultFramePayload = {
        callId: call.id,
        name: call.name,
        turnId: currentTurnId,
        ok,
        ...(toolPtr ? { toolPtr } : {}),
        folded,
        foldPolicy,
        ...(pointerText ? { pointerText } : {}),
        ...(digestInfo.summary ? { digestSummary: digestInfo.summary } : {}),
        // 动态长度判定：原文短于指针时直接内联（零多余间接寻址）；长于指针时主帧仅存轻量指针，原文在 Domain 5
        content: (folded && !keepInlineForLifecycle) ? pointerText : content,
        ...(folded && !keepInlineForLifecycle ? {} : { inlineContent: content }),
        ...(lcMeta ? { lifecycleKey: lcMeta.key, lifecycleScope: lcMeta.scope } : {}),
        ...(supersedeKey ? { supersedeKey } : {}),
        batchSize,
        origChars: fullLength,
        origBytes,
        origLines,
        durationMs: safeDurationMs,
        truncated,
        fullLength,
        outputRef,
      };

      const sseEvent = {
        kind: 'tool_result',
        type: 'tool_result',
        sessionId,
        step: steps,
        callId: call.id,
        name: call.name,
        ok,
        content: preview,
        preview,
        durationMs: safeDurationMs,
        truncated,
        fullLength,
        outputRef,
        ...(toolPtr ? { toolPtr, folded } : {}),
        ...(parallel ? { parallel: true } : {}),
      };

      return {
        call,
        r,
        ok,
        content,
        durationMs: safeDurationMs,
        callFramePayload,
        resultFramePayload,
        sseEvent,
      };
    };

    const emitStructuredToolSideEffects = (r, ok, content) => {
      // 支持规划类工具透传任务步进清单，或产物类工具实时推送 artifact_event
      // 兼容直接返回对象（mock tools）与 ToolRegistry JSON 序列化至 content 的两种形态
      let structuredPayload = null;
      if (r && typeof r === 'object' && (Array.isArray(r.steps) || r.artifact || Array.isArray(r.artifacts))) {
        structuredPayload = r;
      } else if (ok && content.length >= 2 && content.length <= 65536 && content[0] === '{' && content[content.length - 1] === '}') {
        try {
          const parsed = JSON.parse(content);
          if (parsed && typeof parsed === 'object' && !Array.isArray(parsed) && (Array.isArray(parsed.steps) || parsed.artifact || Array.isArray(parsed.artifacts))) {
            structuredPayload = parsed;
          }
        } catch { /* 普通非 JSON 文本，忽略 */ }
      }
      if (structuredPayload) {
        if (Array.isArray(structuredPayload.steps) && structuredPayload.steps.length > 0) {
          turnSteps.length = 0;
          for (const st of structuredPayload.steps.slice(0, 64)) {
            if (!st || typeof st !== 'object' || !String(st.title || '').trim()) continue;
            turnSteps.push({
              title: String(st.title).trim().slice(0, 200),
              status: ['pending', 'running', 'done', 'failed'].includes(String(st.status)) ? String(st.status) : 'pending',
              toolCount: Math.max(0, Math.floor(Number(st.toolCount) || 0)),
              durationMs: Math.max(0, Math.round(Number(st.durationMs) || 0)),
            });
          }
          if (turnSteps.length) emitSteps();
        }
        if (structuredPayload.artifact && typeof structuredPayload.artifact === 'object') {
          emitArtifactEvent(structuredPayload.artifactAction || structuredPayload.action || 'registered', structuredPayload.artifact);
        }
        if (Array.isArray(structuredPayload.artifacts)) {
          for (const item of structuredPayload.artifacts) {
            if (!item || typeof item !== 'object') continue;
            emitArtifactEvent(item.action || 'registered', item.artifact || item);
          }
        }
      }
    };

    if (turnSteps.length > 0) emitSteps();

    // 既视感 3.0 插件解耦接入：新会话初始化仅首轮一次性注入，以普通上下文帧落盘
    // （FRAME.SYSTEM kind='dejavu-continuity'），并入首轮对话历史，与其余上下文等同，
    // 在触发压缩检查点或预算裁剪时按普通历史正常压缩；
    // 桌宠独立人格模式默认不注入主会话连续性初始化，保持最简行为逻辑
    const pluginHost = this.__pluginHost || globalThis.__pluginHost || null;
    const allowContinuityInit = !companionCtx || companionCtx.inheritMainPersona;
    const continuitySvc = allowContinuityInit
      ? (this.__dejavuContinuity
        || (pluginHost && typeof pluginHost.getService === 'function'
          ? pluginHost.getService('dejavuContinuity')
          : null))
      : null;
    if (continuitySvc && typeof continuitySvc.consume === 'function' && sessionId) {
      try {
        const existing = this.store.recent(sessionId, 40);
        const hasAssistant = existing.some((f) => f && f.type === FRAME.ASSISTANT);
        const hasInit = existing.some((f) => f && f.kind === 'dejavu-continuity');
        if (!hasAssistant && !hasInit) {
          const firstUser = existing.find((f) => f && f.type === FRAME.USER);
          const firstUserText = firstUser ? String(firstUser.text || '') : '';
          const r = continuitySvc.consume({
            host: 'soul',
            sessionId,
            isNewSession: true,
            firstUserText,
          });
          if (r && r.injected && r.text) {
            this.store.append(sessionId, FRAME.SYSTEM, { kind: 'dejavu-continuity', text: r.text });
          }
        }
      } catch { /* 初始化失败绝不阻塞正常对话 */ }
    }

    // 智能死循环守卫状态
    let lastCallSig = null;
    let lastResSig = null;
    let repeatStreak = 0;
    let repeatWarnedForSig = null;
    let pendingRepeatHint = '';

    const finishAborted = (stage, partialText = '') => {
      const reason = String((signal && signal.reason) || 'aborted');
      try {
        this.store.append(sessionId, FRAME.EVENT, {
          kind: 'turn-aborted',
          step: steps,
          stage,
          reason,
        });
      } catch { /* ignore */ }
      emit({ kind: 'aborted', sessionId, step: steps, maxSteps, stage, reason });
      return {
        text: partialText || lastText,
        steps,
        maxSteps,
        aborted: true,
        reason,
      };
    };

    const callLlmWithAbort = (messages, specs, onDelta, runtimeTail = null) => {
      // ★ 包尾随单次调用的 callOpts 走（messages 永远只是正文）：LlmClient 在报文组装时把它接在最后，
      //   chatRetry 的每次重试、400 降级重发都用同一份正文 + 同一份包尾，包尾始终在最后。
      const callOpts = runtimeTail ? { ...(llmCallOpts || {}), runtimeTail } : llmCallOpts;
      const llmPromise = Promise.resolve().then(() => this.llm.chatRetry(messages, specs, onDelta, 3, callOpts));
      if (!signal) return llmPromise;
      if (signal.aborted) {
        llmPromise.catch(() => {});
        const err = new Error('turn aborted');
        err.__turnAborted = true;
        return Promise.reject(err);
      }
      // 防止 abort 抢先返回时底层迟到 reject 造成 UnhandledPromiseRejection
      llmPromise.catch(() => {});
      let onAbort;
      const abortPromise = new Promise((_, reject) => {
        onAbort = () => {
          const err = new Error(String(signal.reason || 'aborted'));
          err.__turnAborted = true;
          reject(err);
        };
        signal.addEventListener('abort', onAbort, { once: true });
      });
      return Promise.race([llmPromise, abortPromise]).finally(() => {
        if (onAbort) {
          try { signal.removeEventListener('abort', onAbort); } catch { /* ignore */ }
        }
      });
    };

    const ctxCfg = (this.config && this.config.context) || {};
    const maxFramesCfg = ctxCfg.maxFrames || 60;
    const explicitTurnBudget = Number(turnOpts && turnOpts.maxTokens) > 0 ? Number(turnOpts.maxTokens) : null;
    const explicitCfgBudget = Number(ctxCfg.maxTokens) > 0 ? Number(ctxCfg.maxTokens) : null;
    const checkpointBaseCfg = (ctxCfg.checkpoint && typeof ctxCfg.checkpoint === 'object') ? ctxCfg.checkpoint : {};
    if (!this.__tokenCalibrator) this.__tokenCalibrator = createTokenUsageCalibrator();
    let prevStepMessages = null;
    let prevStepBudget = null;
    const keepTailCfg = Number(turnOpts && turnOpts.keepTailFrames) > 0
      ? Number(turnOpts.keepTailFrames)
      : (ctxCfg.keepTailFrames || 12);
    const keepRawTailCfg = (turnOpts && turnOpts.keepRawTail !== undefined)
      ? Number(turnOpts.keepRawTail)
      : (ctxCfg.keepRawTail !== undefined ? Number(ctxCfg.keepRawTail) : 6);
    const foldToolCharsCfg = (turnOpts && turnOpts.foldToolChars !== undefined)
      ? Number(turnOpts.foldToolChars)
      : (ctxCfg.foldToolChars !== undefined ? Number(ctxCfg.foldToolChars) : 2400);
    const watermarkRatioCfg = (turnOpts && turnOpts.compactWatermarkRatio !== undefined)
      ? Number(turnOpts.compactWatermarkRatio)
      : (ctxCfg.compactWatermarkRatio !== undefined ? Number(ctxCfg.compactWatermarkRatio) : 0.72);
    const prefixCacheModeCfg = (turnOpts && turnOpts.prefixCacheMode)
      || ctxCfg.prefixCacheMode
      || 'turn-fold';

    // ★ v2.0.0 Prompt Prefix Cache 冻结锚点：
    //   1. 单轮起始时定位当前轮最新一条 FRAME.USER 的 seq 作为锚点，多步工具循环内绝不移动、绝不篡改历史帧；
    //   2. 单轮动态时钟/水位/活体快照仅在开轮前冻结一次，整轮多步循环内 100% 逐字节不变！
    const findLatestUserSeq = () => {
      try {
        const recent = this.store.recent(sessionId, 40);
        for (let i = recent.length - 1; i >= 0; i--) {
          if (recent[i] && recent[i].type === FRAME.USER && Number.isFinite(Number(recent[i].seq))) {
            return Number(recent[i].seq);
          }
        }
      } catch { /* ignore */ }
      return null;
    };
    let turnAnchorUserSeq = findLatestUserSeq();
    const turnFrozenAt = new Date();
    const frozenEphemeralTail = this.#buildSixSlotParts(sessionId, {
      tools: activeTools,
      companion: companionCtx,
      computeEphemeralTail: true,
      frozenAt: turnFrozenAt,
    }).ephemeralTail;
    let frozenProactiveMemoryBlock = '';

    // ★ 包尾改造：回合内跨步传递的一次性附注（工具读类回执 _hmmChain、换气重开提示……）。
    //   只进「下一次」请求的包尾，交出去就清空 —— 绝不写进工具结果或会话历史。
    let pendingTailNotes = [];
    const runtimeTailSink = (note) => {
      try {
        if (!note) return;
        const n = typeof note === 'string' ? { id: 'note', text: note } : note;
        const text = String((n && n.text) || '').trim();
        if (!text) return;
        if (pendingTailNotes.length >= 16) pendingTailNotes.shift();
        pendingTailNotes.push({ id: String(n.id || 'note'), title: n.title ? String(n.title) : '', text });
      } catch { /* 附注丢了也绝不影响工具执行 */ }
    };

    // ★ 实时 Steer 纠偏：把队列里的插话落盘为新的 FRAME.USER（append-only，不改写旧历史前缀），返回落了几条。
    //   包尾改造：落盘的只有用户插话原文（它是对话正文，steer:true 标记来源）；
    //   「这是执行中途的纠偏、请立即调整」这句提示只进下一次请求的包尾（见 steerNoteFor）。
    const applySteers = async (atStep) => {
      if (!consumeSteersFn) return 0;
      // ★ 回合已中止：不再从队列里取、不落盘（中止就是不要这一轮了；剩下的纠偏由调用方按中止处理）。
      //   否则「最后一次调用刚回来、用户就点了中止」时，迟到的纠偏会被写进历史却没有任何回应。
      if (signal && signal.aborted) return 0;
      try {
        const rawSteers = await Promise.resolve(consumeSteersFn());
        const texts = normalizeSteerTexts(rawSteers);
        if (!texts.length) return 0;
        this.store.append(sessionId, FRAME.USER, {
          text: texts.join('\n'),
          steer: true,
        });
        emit({ kind: 'steer_applied', sessionId, step: atStep, count: texts.length, texts });
        return texts.length;
      } catch { return 0; }   // 纠偏消费异常绝不炸主循环
    };
    const steerNoteFor = (count) => (count > 0
      ? {
          id: 'steer',
          title: '插话纠偏',
          text: '用户插话纠偏 ' + count + ' 条（已作为最新的用户消息记入对话）。'
            + '请先据此调整当前计划与下一步动作，再继续执行；不要忽略，也不要延后处理。',
        }
      : null);
    // 回合本该结束时才到的纠偏（见循环末尾）：已落盘，提示带进下一步的包尾
    let lateSteerCount = 0;

    try {
    while (steps < stepCap) {
      if (signal && signal.aborted) {
        return finishAborted('before-step');
      }

      // ★ 兜底红线 1（Design §6.4）：每步重算生效模型档案；若中途切模型/供应商/协议/思考档位，立刻清空旧档案的临时思考缓存
      const stepResolved = resolveEffectiveStepCall();
      llmCallOpts = stepResolved.llmCallOpts;
      effectiveProfile = stepResolved.effectiveProfile;
      currentProfileKey = stepResolved.profileKey;
      signal = stepResolved.signal;
      if (thinkingProfileKey && currentProfileKey !== thinkingProfileKey) {
        turnThinkingMap.clear();
        thinkingProfileKey = '';
      }

      steps++;
      emit({
        kind: 'step',
        step: steps,
        maxSteps,
        unlimited,
        ...(unlimited ? { safetyCap: stepCap } : {}),
      });

      // ★ 实时 Steer 纠偏消费：每步开始前消费（见 applySteers）；上一步末尾才到的纠偏已落盘，这里一并提示
      const steerTailNote = steerNoteFor(lateSteerCount + await applySteers(steps));
      lateSteerCount = 0;

      // ★ v1.5.0：图记忆 HMM 会话级临时权重主动联想（每轮仅步骤 1 计算一次并在整轮内冻结，避免步 2 消失破缓存）
      if (steps === 1 && typeof this.__hmmObserver === 'function') {
        try {
          const tailForHmm = this.store.recent(sessionId, 24);
          let latestUserText = '';
          for (let i = tailForHmm.length - 1; i >= 0; i--) {
            if (tailForHmm[i] && tailForHmm[i].type === FRAME.USER && tailForHmm[i].text) {
              latestUserText = String(tailForHmm[i].text);
              break;
            }
          }
          if (latestUserText.trim()) {
            const pulse = await Promise.resolve(this.__hmmObserver({ sessionId, text: latestUserText })).catch(() => null);
            if (pulse && pulse.pushed) {
              const p = pulse.pushed;
              // 活跃推理链已经在包尾里（hmm-chain 段）时不重复推送同一条记忆
              const chainAlreadyInTail = Boolean(
                this.__hmmDispatcher
                && typeof this.__hmmDispatcher.getLoadedChainBlock === 'function'
                && String(this.__hmmDispatcher.getLoadedChainBlock(sessionId) || '').trim()
              );
              if (!chainAlreadyInTail) {
                const traceLines = Array.isArray(p.reasoningTrace) && p.reasoningTrace.length
                  ? p.reasoningTrace.slice(0, 6).map((s, idx) =>
                      `  ${idx + 1}. [轮#${s.turn ?? '?'}] ${s.nodeId || ''}${s.viaEdge ? ' --(' + s.viaEdge + ')-->' : ''} ${s.ptr || ''}${s.terms && s.terms.length ? ' {' + s.terms.slice(0, 3).join(',') + '}' : ''}`
                    ).join('\n')
                  : '  (直达种子高权激活)';
                frozenProactiveMemoryBlock = [
                  '===== ECHO 图记忆主动联想（Top-1 专注单推） =====',
                  `门牌：${p.ptr || p.nodeId}（会话临时权重 ${Number(p.ephemeralWeight || 0).toFixed(2)}，连续 ${p.turnsAccumulated || 1} 轮抬升）`,
                  p.snippet ? `关联原文摘要：${String(p.snippet).slice(0, 280)}` : '',
                  '可追溯推理链：\n' + traceLines,
                  '（提示：本轮仅推送 1 条最强相关记忆以保持专注；如需回溯完整上下文请按门牌调用 soul_echo_open。）',
                ].filter(Boolean).join('\n');
              }
              emit({ type: 'echo_proactive_push', sessionId, pushed: p, topicShifted: Boolean(pulse.topicShifted) });
            }
          }
        } catch { /* 图脉冲异常绝不影响主对话 */ }
      }

      // ★ 近限温柔提醒（有限步数模式，剩余 3 步时触发一次性轻提示）
      let nearLimitBlock = '';
      if (!unlimited && stepCap > 3 && !nearLimitNotified && (stepCap - steps) === 3) {
        nearLimitNotified = true;
        const warnText = '当前回合还剩 3 步，如任务未完可先整理阶段成果，用户可一键继续执行。';
        nearLimitBlock = '===== 步数近限提醒 =====\n' + warnText;
        emit({ kind: 'step_warning', step: steps, maxSteps, remaining: 3, message: warnText });
      }

      // ★ 死循环守卫一次性温和提醒
      let repeatHintBlock = '';
      if (pendingRepeatHint) {
        repeatHintBlock = '===== 执行策略提醒 =====\n' + pendingRepeatHint;
        pendingRepeatHint = '';
      }

      // ★ 告诉调用方：纠偏已由本循环在每步开头消费并落盘（见上），systemContext 里不要再塞纠偏提示
      //   （否则它会进 ③ 打穿 system 前缀，而且只出现一步就消失）。
      const rawExtraCtx = typeof turnOpts?.systemContext === 'function'
        ? await Promise.resolve(turnOpts.systemContext(consumeSteersFn ? { steersConsumedByLoop: true } : undefined)).catch(() => '')
        : (turnOpts?.systemContext || '');

      const rawSessionIndex = typeof turnOpts?.sessionIndex === 'function'
        ? await Promise.resolve(turnOpts.sessionIndex()).catch(() => '')
        : (turnOpts?.sessionIndex || '');

      const rawMaterial = typeof turnOpts?.material === 'function'
        ? await Promise.resolve(turnOpts.material()).catch(() => '')
        : (turnOpts?.material || '');

      // ★ 包尾改造：调用方的「每轮运行时上下文」（如 Aurabot 模块的记忆印象、心情、N 分钟前做过的事……）
      //   随时间与对话变化 —— 放进 ③ 一变就让 system 起的整段前缀失效，所以进包尾（不参与预算裁剪，和 ③ 一样常驻）。
      //   systemContext / sessionIndex 只放跨请求稳定的规则与索引。
      const rawRuntimeCtx = typeof turnOpts?.runtimeContext === 'function'
        ? await Promise.resolve().then(() => turnOpts.runtimeContext()).catch(() => '')
        : (turnOpts?.runtimeContext || '');
      const runtimeCtxSection = rawRuntimeCtx && String(rawRuntimeCtx).trim()
        ? { id: 'runtime-context', title: '本轮运行时上下文', text: String(rawRuntimeCtx) }
        : null;

      // 先取 specs() 并按工具名+schema 键字典序规范化，确保工具表跨轮跨重启 100% 逐字节一致
      const rawSpecs = activeTools && typeof activeTools.specs === 'function' ? activeTools.specs() : [];
      const canonicalSpecs = canonicalizeTools(rawSpecs);
      const headerSlots = this.#buildSixSlotParts(sessionId, {
        tools: activeTools,
        companion: companionCtx,
        sessionIndex: rawSessionIndex,
        extraSystemContext: rawExtraCtx,
        computeEphemeralTail: false,
      });

      const slotMaterial = [
        frozenProactiveMemoryBlock,
        rawMaterial,
      ].filter((s) => s && String(s).trim()).join('\n\n');

      // 一次性提醒（步数近限 / 执行策略）：包尾模式下进包尾最后一段，不再拼进 system
      const ephemeralSystemAlerts = [
        nearLimitBlock,
        repeatHintBlock,
      ].filter((s) => s && String(s).trim()).join('\n\n');

      // ★ 插件 <runtime_tail> 包尾提供者接线（如既视感 3.0 认识卡主动推送，只在首步采集并入本次请求末尾，不破坏前缀缓存）
      let pluginTailSections = [];
      if (steps === 1 && pluginHost && typeof pluginHost.collectRuntimeTailSections === 'function') {
        try {
          const recentForTail = this.store.recent(sessionId, 20);
          let latestUserText = '';
          for (let i = recentForTail.length - 1; i >= 0; i--) {
            if (recentForTail[i] && recentForTail[i].type === FRAME.USER) {
              latestUserText = String(recentForTail[i].text || '');
              break;
            }
          }
          pluginTailSections = await pluginHost.collectRuntimeTailSections({
            sessionId,
            latestUserText,
          });
        } catch { pluginTailSections = []; }
      }

      // ★ 包尾分段（顺序即呈现顺序；时空运行态在最前、素材与提醒由 context-manager 接在最后）：
      //   记忆召回（HMM 活跃链）/ 问答状态 → 插件包尾段（如既视感认识卡）→ 调用方的运行时上下文 → 上一步留下的一次性附注（_hmmChain 回执、换气重开）
      //   → 插话纠偏提示
      const stepTailSections = [
        ...(Array.isArray(headerSlots.tailSections) ? headerSlots.tailSections : []),
        ...(Array.isArray(pluginTailSections) ? pluginTailSections : []),
        runtimeCtxSection,
        ...pendingTailNotes,
        steerTailNote,
      ].filter(Boolean);
      pendingTailNotes = [];   // 已交给本次请求的包尾；下一次请求重新生成

      // 带图对话在整轮多步调用内保持锚定于同一条 user 帧，防止第 2 步丢图打穿前缀缓存
      const userImages = Array.isArray(turnOpts?.latestImages) && turnOpts.latestImages.length
        ? turnOpts.latestImages
        : null;

      // ★ 按当前模型有效窗口动态计算本步预算（用户手动指定 > 上游接口自动拉取 > 内置预设 > 默认 1M）
      const stepWinInfo = resolveEffectiveContextWindow({
        config: this.config,
        llm: this.llm,
        providerId: effectiveProfile.id,
        modelId: effectiveProfile.model,
      });
      const stepBudgetCalc = computeEffectiveContextBudget({
        contextWindow: stepWinInfo.contextWindow,
        maxOutputTokens: Number(effectiveProfile.maxTokens) || Number(this.config?.llm?.maxTokens) || 4096,
        userMaxTokens: explicitTurnBudget ?? explicitCfgBudget,
        budgetRatio: ctxCfg.budgetRatio,
        safetyMargin: ctxCfg.safetyMargin,
      });
      const stepBudgetTokens = stepBudgetCalc.budgetTokens;
      const timelineBudgetScale = Math.min(2.0, Math.max(1.0, stepWinInfo.contextWindow / 128000));
      const stepCheckpointOpts = {
        ...checkpointBaseCfg,
        timelineTokenBudget: Math.min(4000, Math.round((Number(checkpointBaseCfg.timelineTokenBudget) || 2000) * timelineBudgetScale)),
        ...(turnOpts?.checkpointOpts && typeof turnOpts.checkpointOpts === 'object' ? turnOpts.checkpointOpts : {}),
      };

      const buildPrepared = (allowSyncAutoCompact = false) => prepareHarnessContext({
        store: this.store,
        sessionId,
        persona: headerSlots.slotPersona,
        manual: headerSlots.slotManual,
        index: headerSlots.slotIndex,
        material: slotMaterial,
        materialItems: Array.isArray(turnOpts?.materialItems) ? turnOpts.materialItems : [],
        ephemeralTail: frozenEphemeralTail,
        anchorUserSeq: turnAnchorUserSeq,
        latestImages: userImages,
        ephemeralSystemAlerts,
        tailSections: stepTailSections,
        runtimeTail: true,
        prefixCacheMode: prefixCacheModeCfg,
        currentTurnId,
        isLifecycleActive: resolveLifecycleActive,
        getActiveRawOutput: (callId) => {
          const rec = this.getToolOutput(sessionId, callId);
          return rec ? rec.content : null;
        },
        getActiveRawArgs: (callId) => {
          const rec = this.getToolOutput(sessionId, callId);
          return rec ? rec.args : null;
        },
        turnThinkingMap,
        maxFrames: companionCtx ? Math.min(maxFramesCfg, 36) : Math.max(maxFramesCfg, 160),
        maxTokens: stepBudgetTokens,
        keepTailFrames: companionCtx ? Math.min(keepTailCfg, 10) : keepTailCfg,
        keepRawTail: keepRawTailCfg,
        foldToolChars: foldToolCharsCfg,
        compactWatermarkRatio: watermarkRatioCfg,
        autoCompact: allowSyncAutoCompact,
        readonly: readonlyEnabled(),
        tools: canonicalSpecs,
        checkpointOpts: stepCheckpointOpts,
      });

      // 先做无副作用装配，再结合真实 usage 校准值与切模型窗口变化决定是否触发异步两段式检查点压缩
      let prepared = buildPrepared(false);
      let asyncCompacted = null;
      const calibratedTotalTokens = this.__tokenCalibrator.refineEstimate({
        modelId: effectiveProfile.model,
        sessionId,
        rawEstimated: prepared.totalTokens,
      });
      const calibratedWatermark = stepBudgetTokens > 0 ? calibratedTotalTokens / stepBudgetTokens : prepared.watermarkRatio;
      const shrunkByModelSwitch = prevStepBudget !== null
        && stepBudgetTokens < prevStepBudget
        && calibratedTotalTokens >= stepBudgetTokens;

      if (
        turnOpts?.autoCompact !== false
        && !readonlyEnabled()
        && (calibratedWatermark >= watermarkRatioCfg || shrunkByModelSwitch)
        && prepared.frames.length > keepTailCfg
      ) {
        const cRes = await compactNativeSessionAsync({
          store: this.store,
          sessionId,
          reason: shrunkByModelSwitch ? 'model-switch' : 'watermark',
          keepTailFrames: keepTailCfg,
          ratio: ctxCfg.compactRatio,
          maxFrames: Math.max(maxFramesCfg, 400),
          force: shrunkByModelSwitch,
          llm: this.llm,
          cachedMessages: prevStepMessages,
          callOpts: llmCallOpts,
          checkpointOpts: stepCheckpointOpts,
        });
        if (cRes && cRes.ok && cRes.compacted) {
          asyncCompacted = cRes;
          turnThinkingMap.clear();
          prepared = buildPrepared(false);
        }
      }

      this.__lastBudget = {
        frames: prepared.frames,
        kept: prepared.frames.length,
        keptTokens: prepared.keptTokens,
        totalTokens: prepared.totalTokens,
        calibratedTotalTokens,
        budgetTokens: stepBudgetTokens,
        contextWindow: stepWinInfo.contextWindow,
        contextWindowSource: stepWinInfo.contextWindowSource,
        watermarkRatio: calibratedWatermark,
        foldedTools: prepared.foldedTools,
        sixSlotBreakdown: prepared.sixSlotBreakdown,
      };
      this.__budgetSession = sessionId;

      const compactedInfo = asyncCompacted || prepared.compacted;
      if (compactedInfo && compactedInfo.compacted) {
        turnAnchorUserSeq = findLatestUserSeq();
        emit({
          kind: 'context_compacted',
          sessionId,
          step: steps,
          format: compactedInfo.format || null,
          savedTokens: Number(compactedInfo.savedTokens) || 0,
          summarySeq: compactedInfo.summarySeq ?? null,
          coveredFromSeq: compactedInfo.coveredFromSeq ?? null,
          coveredToSeq: compactedInfo.coveredToSeq ?? null,
          compactedFrames: Number(compactedInfo.compactedFrames) || 0,
          ptr: compactedInfo.ptr || null,
          telemetry: compactedInfo.telemetry || null,
          reason: compactedInfo.reason || 'watermark',
        });
      }

      let messages = prepared.messages;   // 只是正文；包尾 prepared.runtimeTail 随 callOpts 走
      let runtimeTail = prepared.runtimeTail || null;
      this.#rememberRuntimeTail(sessionId, runtimeTail, steps);
      let currFp = prepared.prefixFingerprint || computePrefixFingerprint(messages, canonicalSpecs);
      const prevFp = this.__sessionPrefixFingerprints.get(sessionId) || null;
      let stability = analyzePrefixCacheStability(prevFp, currFp);
      this.__sessionPrefixFingerprints.set(sessionId, currFp);

      if (signal && signal.aborted) {
        return finishAborted('before-llm');
      }

      // ★ 器官观察点：调用前
      const obs = { step: steps, sessionId, text: '', reasoning: '', hasOutput: false };
      for (const o of this.organs) { try { o.beforeCall && o.beforeCall(obs); } catch {} }

      // ★ 换气（过程判据）：监视推理过程
      const guard = (this.config.huanqi && this.config.huanqi.processGuard !== false)
        ? createProcessGuard(this.config.huanqi && this.config.huanqi.processGuardOptions)
        : null;

      const isDelegateOnlyCompanion = Boolean(companionCtx && companionCtx.toolPolicy === 'delegate-only');
      const bufferedDelegateTextDeltas = [];
      let bufferedDelegateAction = null;

      const actionTagFilter = (companionCtx && companionCtx.enableActionTag)
        ? createStreamingActionTagFilter((act) => {
            const actionEv = {
              kind: 'companion_action',
              sessionId,
              action: act.action,
              shy: Boolean(act.shy),
              source: act.source || 'tag',
            };
            if (isDelegateOnlyCompanion) {
              // ★ 路线 A 流式缓冲动作事件：待确认未命中 delegate_to_backend 后再释放，杜绝动作双发
              bufferedDelegateAction = actionEv;
              return;
            }
            emit(actionEv);
          })
        : null;

      const invokeLlmOnce = async (reqMessages, reqTail) => {
        const res = await callLlmWithAbort(reqMessages, canonicalSpecs, (ch) => {
          if (signal && signal.aborted) return;
          if (ch.type === 'text') {
            obs.text += ch.delta;
            if (actionTagFilter) {
              const cleanDelta = actionTagFilter.push(ch.delta);
              if (cleanDelta) {
                if (isDelegateOnlyCompanion) {
                  bufferedDelegateTextDeltas.push(cleanDelta);
                } else {
                  emit({ kind: 'delta', type: 'text', delta: cleanDelta });
                }
              }
              return;
            }
            if (isDelegateOnlyCompanion) {
              if (ch.delta) bufferedDelegateTextDeltas.push(ch.delta);
              return;
            }
          }
          if (ch.type === 'reasoning') obs.reasoning += ch.delta;
          emit({ kind: 'delta', ...ch });
          if (guard && ch.type === 'reasoning') {
            const v = guard.push(ch.delta);
            if (v && v.shouldBreak) {
              const err = new HuanqiBreak(v);
              err.partial = { text: obs.text, reasoning: obs.reasoning };
              throw err;
            }
          }
        }, reqTail);
        if (actionTagFilter) {
          const tailDelta = actionTagFilter.flush();
          if (tailDelta) {
            if (isDelegateOnlyCompanion) {
              bufferedDelegateTextDeltas.push(tailDelta);
            } else {
              emit({ kind: 'delta', type: 'text', delta: tailDelta });
            }
          }
        }
        if (guard) {
          const vf = guard.final();
          if (vf && vf.shouldBreak) throw new HuanqiBreak(vf);
        }
        return res;
      };

      let result;
      let overflowRetried = false;
      try {
        try {
          result = await invokeLlmOnce(messages, runtimeTail);
        } catch (firstErr) {
          // ★ Design §8.1.3：三协议上下文超长 400 自动强制再压一次并重发（严格只重试一次，绝不死循环）
          if (
            !overflowRetried
            && turnOpts?.autoCompact !== false
            && !readonlyEnabled()
            && !(firstErr && (firstErr.__turnAborted || firstErr.__huanqiBreak || firstErr.name === 'AbortError'))
            && isContextLengthOverflowError(firstErr, effectiveProfile.protocol)
          ) {
            overflowRetried = true;
            const retryCompact = await compactNativeSessionAsync({
              store: this.store,
              sessionId,
              reason: 'overflow-400',
              keepTailFrames: Math.max(2, Math.min(keepTailCfg, 6)),
              ratio: 0.65,
              maxFrames: Math.max(maxFramesCfg, 400),
              force: true,
              llm: this.llm,
              callOpts: llmCallOpts,
              checkpointOpts: stepCheckpointOpts,
            });
            if (retryCompact && retryCompact.ok && retryCompact.compacted) {
              turnThinkingMap.clear();
              turnAnchorUserSeq = findLatestUserSeq();
              emit({
                kind: 'context_compacted',
                type: 'context_compacted',
                sessionId,
                step: steps,
                format: retryCompact.format || null,
                savedTokens: Number(retryCompact.savedTokens) || 0,
                summarySeq: retryCompact.summarySeq ?? null,
                coveredFromSeq: retryCompact.coveredFromSeq ?? null,
                coveredToSeq: retryCompact.coveredToSeq ?? null,
                compactedFrames: Number(retryCompact.compactedFrames) || 0,
                ptr: retryCompact.ptr || null,
                telemetry: retryCompact.telemetry || null,
                reason: 'overflow-400',
              });
              prepared = buildPrepared(false);
              messages = prepared.messages;
              runtimeTail = prepared.runtimeTail || null;
              currFp = prepared.prefixFingerprint || computePrefixFingerprint(messages, canonicalSpecs);
              stability = analyzePrefixCacheStability(prevFp, currFp);
              this.__sessionPrefixFingerprints.set(sessionId, currFp);
              obs.text = '';
              obs.reasoning = '';
              result = await invokeLlmOnce(messages, runtimeTail);
            } else {
              throw firstErr;
            }
          } else {
            throw firstErr;
          }
        }
      } catch (e) {
        if ((e && (e.__turnAborted || e.name === 'AbortError')) || (signal && signal.aborted)) {
          if (obs.text || obs.reasoning) {
            try {
              this.store.append(sessionId, FRAME.ASSISTANT, {
                text: obs.text || '',
                ...(obs.reasoning ? { reasoning: obs.reasoning } : {}),
              });
            } catch { /* ignore */ }
          }
          return finishAborted('during-llm', obs.text || '');
        }
        if (e && e.__huanqiBreak) {
          const d = e.detail || {};
          if (obs.text || obs.reasoning) {
            this.store.append(sessionId, FRAME.ASSISTANT, {
              text: obs.text || '',
              ...(obs.reasoning ? { reasoning: obs.reasoning } : {}),
            });
          }
          this.store.append(sessionId, FRAME.EVENT, {
            kind: 'huanqi-break',
            step: steps,
            reason: d.reason || null,
            chars: d.chars || 0,
            tailSpan: d.tailSpan || 0,
            repeatRatio: d.repeatRatio || 0,
          });
          emit({ kind: 'huanqi-break', reason: d.reason || null, chars: d.chars || 0 });

          // ★ 换气双栖自愈：流式过程判据掐断时，若为原生内嵌会话则原地检查点压缩隔离污染段
          let nativeCompact = null;
          try {
            if (
              turnOpts?.autoCompactOnHuanqiBreak !== false
              && !readonlyEnabled()
              && classifyHuanqiTargetSession({ store: this.store, sessionId }).kind === 'native'
            ) {
              const cRes = compactNativeSession({
                store: this.store,
                sessionId,
                reason: 'huanqi-break',
                keepTailFrames: Math.min(keepTailCfg, 8),
                force: true,
              });
              if (cRes && cRes.ok && cRes.compacted) {
                nativeCompact = cRes;
                emit({
                  kind: 'context_compacted',
                  sessionId,
                  step: steps,
                  savedTokens: cRes.savedTokens,
                  summarySeq: cRes.summarySeq,
                  coveredFromSeq: cRes.coveredFromSeq,
                  coveredToSeq: cRes.coveredToSeq,
                  compactedFrames: cRes.compactedFrames,
                  ptr: cRes.ptr,
                  reason: 'huanqi-break',
                });
              }
            }
          } catch { /* 自愈压缩失败绝不掩盖原始 huanqiBreak */ }

          return {
            text: obs.text || lastText,
            steps,
            maxSteps,
            huanqiBreak: d,
            ...(nativeCompact ? { nativeCompact } : {}),
          };
        }
        const msg = String((e && e.message) || e);
        this.store.append(sessionId, FRAME.ERROR, { message: msg });
        emit({ kind: 'error', message: msg });
        return { text: lastText, steps, maxSteps, error: msg };
      }

      // ★ v2.0.0：每步推送精确 Prompt Prefix Cache 遥测事件（含服务端实测缓存命中率 + 本地逐字节指纹稳定性 + 六槽位分布）
      // ★ LlmClient 每次都回 usage（拿不到时为 null，按调用独立记账）；只有不带 usage 字段的旧式适配器
      //   才退回读客户端的「最近一次用量」—— 否则同一客户端上并发的另一次调用的用量会被记到这一步头上。
      const stepUsage = (result && result.usage)
        || (result && result.usage === undefined
          && this.llm && this.llm.stat && this.llm.stat.usage && this.llm.stat.usageSeq === this.llm.stat.callSeq
          ? this.llm.stat.usage
          : null);
      const usageTelemetry = stepUsage ? {
        protocol: stepUsage.protocol || effectiveProfile.protocol || 'openai',
        inputTokens: stepUsage.inputTokens ?? stepUsage.promptTokens ?? null,
        outputTokens: stepUsage.outputTokens ?? stepUsage.completionTokens ?? null,
        cacheReadTokens: stepUsage.cacheReadTokens ?? 0,
        cacheWriteTokens: stepUsage.cacheWriteTokens ?? 0,
        cacheMissTokens: stepUsage.cacheMissTokens ?? null,
        cacheHitRatio: stepUsage.cacheHitRatio ?? 0,
        totalTokens: stepUsage.totalTokens ?? null,
      } : null;
      prevStepMessages = messages;
      prevStepBudget = stepBudgetTokens;
      if (usageTelemetry && Number(usageTelemetry.inputTokens) > 0 && this.__tokenCalibrator) {
        this.__tokenCalibrator.observe({
          modelId: effectiveProfile.model,
          sessionId,
          estimatedTokens: prepared.totalTokens,
          actualInputTokens: usageTelemetry.inputTokens,
        });
      }

      // 包尾观测（只报大小与分段，不含内容）；prefix* 指纹只覆盖正文
      const tailTelemetry = runtimeTail
        ? { chars: runtimeTail.chars, sections: runtimeTail.sections.map((s) => s.id) }
        : null;
      const telemetryEvent = {
        type: 'cache_telemetry',
        kind: 'cache_telemetry',
        sessionId,
        step: steps,
        provider: effectiveProfile.id || '',
        protocol: effectiveProfile.protocol || 'openai',
        model: effectiveProfile.model || '',
        contextWindow: stepWinInfo.contextWindow,
        contextWindowSource: stepWinInfo.contextWindowSource,
        reasoningEffort: effectiveProfile.reasoningEffort || 'off',
        prefixCacheMode: prepared.prefixCacheMode,
        prefixStable: stability.prefixStable,
        isFirstRequest: stability.isFirstRequest,
        prefixMatchTokens: stability.prefixMatchTokens,
        prefixMatchRatio: stability.prefixMatchRatio,
        currPrefixRatio: stability.currPrefixRatio,
        breakAtIndex: stability.breakAtIndex,
        breakReason: stability.breakReason,
        prefixHash: currFp.fullHash.slice(0, 16),
        systemPrefixHash: prepared.systemPrefixHash,
        toolsHash: currFp.toolsHash.slice(0, 16),
        sixSlotBreakdown: prepared.sixSlotBreakdown,
        totalContextTokens: prepared.totalTokens,
        budgetTokens: prepared.budgetTokens,
        watermarkRatio: prepared.watermarkRatio,
        usage: usageTelemetry,
        cacheReadTokens: usageTelemetry ? usageTelemetry.cacheReadTokens : 0,
        cacheWriteTokens: usageTelemetry ? usageTelemetry.cacheWriteTokens : 0,
        cacheMissTokens: usageTelemetry ? usageTelemetry.cacheMissTokens : null,
        cacheHitRatio: usageTelemetry ? usageTelemetry.cacheHitRatio : null,
        runtimeTail: tailTelemetry,
        foldedTools: prepared.foldedTools,
        at: new Date().toISOString(),
      };
      this.__sessionEngineSnapshots.set(sessionId, {
        sessionId,
        step: steps,
        sixSlotBreakdown: prepared.sixSlotBreakdown,
        totalContextTokens: prepared.totalTokens,
        budgetTokens: prepared.budgetTokens,
        watermarkRatio: prepared.watermarkRatio,
        prefixCacheMode: prepared.prefixCacheMode,
        prefixStable: stability.prefixStable,
        prefixMatchTokens: stability.prefixMatchTokens,
        prefixMatchRatio: stability.prefixMatchRatio,
        currPrefixRatio: stability.currPrefixRatio,
        breakReason: stability.breakReason,
        prefixHash: currFp.fullHash.slice(0, 16),
        systemPrefixHash: prepared.systemPrefixHash,
        toolsHash: currFp.toolsHash.slice(0, 16),
        usage: usageTelemetry,
        runtimeTail: tailTelemetry,
        foldedTools: prepared.foldedTools,
        updatedAt: telemetryEvent.at,
      });
      emit(telemetryEvent);

      if (signal && signal.aborted) {
        if (result && (result.text || result.reasoning)) {
          this.store.append(sessionId, FRAME.ASSISTANT, {
            text: result.text || '',
            ...(result.reasoning ? { reasoning: result.reasoning } : {}),
          });
        }
        return finishAborted('after-llm', (result && result.text) || '');
      }

      if (!obs.reasoning && result && result.reasoning) {
        obs.reasoning = String(result.reasoning);
      }

      // ★ Phase 1 路线 A（C1 单轮规范化落帧）：必须在落 result.text 之前拦截 delegate_to_backend
      //   1. 合并抑制同轮先吐出的 result.text，绝不双写 FRAME.ASSISTANT 或重复发 text SSE；
      //   2. 绝不向前台写入 FRAME.TOOL_CALL / FRAME.TOOL_RESULT（根除四协议 400 与跨轮串台）；
      //   3. 仅落 1 条标准 FRAME.ASSISTANT + 1 条无 text 字段的审计 FRAME.EVENT 并立刻终止本轮。
      const rawToolCalls = Array.isArray(result && result.toolCalls) ? result.toolCalls : [];
      const delegateCall = isDelegateOnlyCompanion
        ? rawToolCalls.find((tc) => tc && tc.name === DELEGATE_TOOL_NAME)
        : null;

      if (delegateCall) {
        const rawArgs = (delegateCall.args && typeof delegateCall.args === 'object' && !Array.isArray(delegateCall.args))
          ? delegateCall.args
          : {};
        const argsTruncated = typeof rawArgs.__raw === 'string' && rawArgs.__raw.length > 0;
        const rawReply = (!argsTruncated && typeof rawArgs.reply_to_user === 'string')
          ? rawArgs.reply_to_user.trim()
          : '';
        let warning = null;
        let finalReply = '';
        if (argsTruncated) {
          warning = 'delegate_args_truncated';
          finalReply = '好，我这就去后台帮你处理一下。';
        } else if (rawReply) {
          const parsedReply = parseCompanionReply(rawReply, {
            maxBubbleChars: companionCtx.llmParams.softMaxChars * 2,
          });
          finalReply = parsedReply.cleanText || rawReply;
        } else {
          warning = 'delegate_reply_empty';
          finalReply = '好，我这就去后台帮你处理一下。';
        }

        const { emotion, action, shy } = mapDelegateEmotionToAction(argsTruncated ? 'think' : rawArgs.emotion);
        const suppressedDuplicateText = Boolean(String((result && result.text) || '').trim());

        let rawUserInput = '';
        let attachments = [];
        const recentTurns = [];
        try {
          const recentFrames = (this.store && typeof this.store.recent === 'function')
            ? this.store.recent(sessionId, 40)
            : [];
          let latestUserIdx = -1;
          for (let i = recentFrames.length - 1; i >= 0; i--) {
            if (recentFrames[i] && recentFrames[i].type === FRAME.USER) {
              latestUserIdx = i;
              break;
            }
          }
          if (latestUserIdx >= 0) {
            const latestUser = recentFrames[latestUserIdx];
            rawUserInput = String(latestUser.text || '');
            if (Array.isArray(latestUser.attachments) && latestUser.attachments.length) {
              attachments = latestUser.attachments.map((a) => ({ ...a }));
            }
            const priorDialog = [];
            for (let i = latestUserIdx - 1; i >= 0 && priorDialog.length < 6; i--) {
              const f = recentFrames[i];
              if (!f) continue;
              if (f.type === FRAME.USER || f.type === FRAME.ASSISTANT) {
                const txt = String(f.text || '').trim();
                if (txt) {
                  priorDialog.push({
                    role: f.type === FRAME.USER ? 'user' : 'assistant',
                    text: txt,
                    ...(Number.isFinite(Number(f.seq)) ? { seq: Number(f.seq) } : {}),
                  });
                }
              }
            }
            priorDialog.reverse();
            recentTurns.push(...priorDialog);
          }
        } catch { /* ignore */ }
        if (!attachments.length && Array.isArray(turnOpts?.attachments) && turnOpts.attachments.length) {
          attachments = turnOpts.attachments.map((a) => ({ ...a }));
        }

        let receipt = null;
        if (turnOpts && typeof turnOpts.onDelegateToBackend === 'function') {
          try {
            receipt = await Promise.resolve(turnOpts.onDelegateToBackend({
              foregroundSid: sessionId,
              rawUserInput,
              recentTurns,
              attachments,
              emotion,
              replyToUser: finalReply,
            }));
          } catch (err) {
            receipt = {
              accepted: false,
              queueStatus: 'error',
              rejectedReason: String((err && err.message) || err),
            };
          }
        }

        const taskId = (receipt && typeof receipt.taskId === 'string' && receipt.taskId.trim())
          ? receipt.taskId.trim()
          : ('dt_' + crypto.randomBytes(6).toString('hex'));
        const workerSid = (receipt && typeof receipt.workerSid === 'string' && receipt.workerSid.trim())
          ? receipt.workerSid.trim()
          : null;
        const accepted = receipt ? (receipt.accepted !== false) : true;
        const queueStatus = (receipt && typeof receipt.queueStatus === 'string' && receipt.queueStatus.trim())
          ? receipt.queueStatus.trim()
          : (accepted ? 'accepted' : 'rejected');
        const queueState = (receipt && receipt.queueState !== undefined) ? receipt.queueState : null;
        const rejectedReason = (receipt && receipt.rejectedReason) ? String(receipt.rejectedReason) : null;

        const companionActionMeta = {
          action,
          emotion,
          shy,
          source: 'delegate_tool',
        };

        this.store.append(sessionId, FRAME.ASSISTANT, {
          text: finalReply,
          turnId: currentTurnId,
          companionAction: companionActionMeta,
          delegatedTaskId: taskId,
        });
        // 严禁填写 text 字段，防污染 index.jsonl 与 ECHO 原文检索
        this.store.append(sessionId, FRAME.EVENT, {
          eventType: 'delegated_task_opened',
          delegatedTaskId: taskId,
          emotion,
          workerSid,
          queueStatus,
          ...(accepted === false ? { accepted: false } : {}),
          ...(rejectedReason ? { rejectedReason } : {}),
          ...(suppressedDuplicateText ? { suppressedDuplicateText: true } : {}),
          ...(warning ? { warning, argsTruncated } : {}),
        });

        emit({
          kind: 'companion_action',
          sessionId,
          action: companionActionMeta.action,
          emotion: companionActionMeta.emotion,
          shy: companionActionMeta.shy,
          source: companionActionMeta.source,
        });
        emit({ kind: 'text', text: finalReply });
        emit({
          kind: 'delegated_task_opened',
          sessionId,
          taskId,
          workerSid,
          emotion,
          replyToUser: finalReply,
          queueStatus,
          queueState,
          accepted,
          ...(rejectedReason ? { rejectedReason } : {}),
          ...(warning ? { warning, argsTruncated } : {}),
        });

        return {
          text: finalReply,
          steps,
          maxSteps,
          delegated: {
            taskId,
            workerSid,
            emotion,
            queueStatus,
            queueState,
            accepted,
            ...(rejectedReason ? { rejectedReason } : {}),
          },
        };
      }

      // ★ 路线 A 纯闲聊直出：未命中 delegate_to_backend，立即释放本步缓冲的动作与流式文本 delta
      if (isDelegateOnlyCompanion) {
        if (bufferedDelegateAction) {
          emit(bufferedDelegateAction);
        }
        for (const chunk of bufferedDelegateTextDeltas) {
          if (chunk) emit({ kind: 'delta', type: 'text', delta: chunk });
        }
      }

      // 落 assistant 帧（有正文或有推理都记；桌宠陪伴轨自动剥离控制标签与泄漏思考块并补发兜底动作）
      if (result.text || result.reasoning) {
        let finalAssistantText = result.text;
        let companionActionMeta = null;
        if (companionCtx && result.text) {
          const parsed = parseCompanionReply(result.text, {
            maxBubbleChars: companionCtx.llmParams.softMaxChars * 2,
          });
          if (parsed.cleanText) {
            finalAssistantText = parsed.cleanText;
          }
          const emittedDuringStream = actionTagFilter ? actionTagFilter.getAction() : null;
          companionActionMeta = emittedDuringStream
            ? { action: emittedDuringStream.action, shy: Boolean(emittedDuringStream.shy), source: emittedDuringStream.source || 'tag' }
            : { action: parsed.action, shy: Boolean(parsed.shy), source: parsed.source || 'fallback' };
          if (!emittedDuringStream) {
            emit({
              kind: 'companion_action',
              sessionId,
              action: companionActionMeta.action,
              shy: companionActionMeta.shy,
              source: companionActionMeta.source,
            });
          }
        }
        this.store.append(sessionId, FRAME.ASSISTANT, {
          text: finalAssistantText,
          turnId: currentTurnId,
          ...(result.reasoning ? { reasoning: result.reasoning } : {}),
          ...(companionActionMeta ? { companionAction: companionActionMeta } : {}),
        });
        if (finalAssistantText) {
          lastText = finalAssistantText;
          emit({ kind: 'text', text: finalAssistantText });
        }
      }

      // ★ 换气 · 跨轮判据 + 双栖原地自愈
      const declHit = this.declWindow.push(sessionId, obs.reasoning);
      if (declHit && declHit.shouldReport) {
        this.store.append(sessionId, FRAME.EVENT, {
          kind: 'huanqi-decl-' + declHit.level,
          step: steps,
          median: declHit.median,
          window: declHit.window,
          chars: declHit.chars,
          escalated: declHit.escalated,
          top: declHit.top,
        });
        emit({ kind: 'huanqi-decl-' + declHit.level, median: declHit.median, window: declHit.window });

        if (declHit.level === 'intervene' && !this.__intervening) {
          const sid = sessionId;
          const why = { median: declHit.median, window: declHit.window, chars: declHit.chars };
          if (typeof this.huanqiIntervene === 'function') {
            this.__intervening = true;
            Promise.resolve()
              .then(() => this.huanqiIntervene({ sessionId: sid, reason: 'huanqi-intervene' }))
              .then((res) => {
                try {
                  this.store.append(sid, FRAME.EVENT, {
                    kind: 'huanqi-intervene-result',
                    mode: res && res.mode,
                    stage: res && res.stage,
                    ok: res && res.ok,
                    ranges: res && res.ranges ? res.ranges.length : 0,
                    summarySeq: res && res.summarySeq,
                    savedTokens: res && res.savedTokens,
                    reason: res && res.reason,
                    trigger: why,
                  });
                  if (res && res.compacted) {
                    emit({
                      kind: 'context_compacted',
                      sessionId: sid,
                      step: steps,
                      savedTokens: res.savedTokens,
                      summarySeq: res.summarySeq,
                      coveredFromSeq: res.coveredFromSeq,
                      coveredToSeq: res.coveredToSeq,
                      compactedFrames: res.compactedFrames,
                      ptr: res.ptr,
                      reason: 'huanqi-intervene',
                    });
                  }
                  emit({
                    kind: 'huanqi-intervene-result',
                    mode: res && res.mode,
                    stage: res && res.stage,
                    ok: res && res.ok,
                    summarySeq: res && res.summarySeq,
                    savedTokens: res && res.savedTokens,
                  });
                } catch {}
              })
              .catch((e) => {
                try { this.store.append(sid, FRAME.ERROR, { message: '换气干预失败：' + String((e && e.message) || e).slice(0, 200) }); } catch {}
              })
              .finally(() => { this.__intervening = false; });
          } else if (!readonlyEnabled() && classifyHuanqiTargetSession({ store: this.store, sessionId: sid }).kind === 'native') {
            // ★ 无外部宿主干预器时，对原生内嵌 Harness 会话直接同步完成检查点原地自愈压缩
            this.__intervening = true;
            try {
              const cRes = compactNativeSession({
                store: this.store,
                sessionId: sid,
                reason: 'huanqi-intervene',
                keepTailFrames: keepTailCfg,
                force: true,
              });
              this.store.append(sid, FRAME.EVENT, {
                kind: 'huanqi-intervene-result',
                mode: 'native',
                stage: cRes && cRes.compacted ? 'native-compacted' : 'native-skip',
                ok: Boolean(cRes && cRes.ok),
                ranges: cRes && cRes.compacted ? 1 : 0,
                summarySeq: cRes && cRes.summarySeq,
                savedTokens: cRes && cRes.savedTokens,
                reason: cRes && cRes.compacted ? '内嵌 Harness 换气跨轮自愈压缩完成' : (cRes && cRes.reason),
                trigger: why,
              });
              if (cRes && cRes.compacted) {
                turnThinkingMap.clear();
                thinkingProfileKey = '';
                emit({
                  kind: 'context_compacted',
                  sessionId: sid,
                  step: steps,
                  savedTokens: cRes.savedTokens,
                  summarySeq: cRes.summarySeq,
                  coveredFromSeq: cRes.coveredFromSeq,
                  coveredToSeq: cRes.coveredToSeq,
                  compactedFrames: cRes.compactedFrames,
                  ptr: cRes.ptr,
                  reason: 'huanqi-intervene',
                });
              }
              emit({
                kind: 'huanqi-intervene-result',
                mode: 'native',
                stage: cRes && cRes.compacted ? 'native-compacted' : 'native-skip',
                ok: Boolean(cRes && cRes.ok),
                summarySeq: cRes && cRes.summarySeq,
                savedTokens: cRes && cRes.savedTokens,
              });
            } catch (e) {
              try { this.store.append(sid, FRAME.ERROR, { message: '换气原生自愈失败：' + String((e && e.message) || e).slice(0, 200) }); } catch {}
            } finally {
              this.__intervening = false;
            }
          }
        }
      }

      // ★ 器官观察点：调用后
      const toolCalls = Array.isArray(result.toolCalls) ? result.toolCalls : [];
      obs.hasOutput = Boolean(result.text) || toolCalls.length > 0;
      for (const o of this.organs) {
        try {
          const v = o.afterCall && o.afterCall(obs);
          if (v && v.breakTurn) {
            const msg = '[换气] ' + (v.reason || '判定这一轮是废的') + '，已中断';
            this.store.append(sessionId, FRAME.ERROR, { message: msg });
            emit({ kind: 'error', message: msg });
            return { text: lastText, steps, maxSteps, error: msg };
          }
        } catch {}
      }

      // 有工具调用 → 暂存本步内存态思考块 → 执行（只读全批支持并发，含写工具严格串行） → 落盘轻量帧 + Domain 5 → 死循环守卫 → 继续循环
      if (toolCalls.length) {
        if (isDelegateOnlyCompanion) {
          // 路线 A 严禁向前台写入未闭合 TOOL_CALL / TOOL_RESULT 或进入第二轮 LLM
          return { text: lastText, steps, maxSteps };
        }
        if (signal && signal.aborted) {
          return finishAborted('before-tools');
        }

        // ★ 轮内内存态思考透传登记（Design §6.4）：按 callId 绑定本步思考载荷，仅存于本 turn() 内存
        const stepThinking = (result && result.thinkingPayload)
          ? result.thinkingPayload
          : (result && result.reasoning && (effectiveProfile.protocol === 'openai' || !effectiveProfile.protocol)
              ? { protocol: 'openai', reasoningContent: String(result.reasoning) }
              : null);
        if (stepThinking) {
          thinkingProfileKey = currentProfileKey;
          for (const tc of toolCalls) {
            if (tc && tc.id) turnThinkingMap.set(tc.id, stepThinking);
          }
        }

        const canParallel = allowParallel && toolCalls.length > 1 && toolCalls.every(isParallelReadOnlyCall);
        const batchOutcomes = [];
        const batchSize = toolCalls.length;
        const waveStartedAt = Date.now();
        const waveStep = {
          title: summarizeWaveTitle(toolCalls),
          status: 'running',
          toolCount: toolCalls.length,
          durationMs: 0,
        };
        turnSteps.push(waveStep);
        emitSteps();

        if (canParallel) {
          const primaryFocus = classifyToolFocus(toolCalls[0]);
          emitFocus({
            phase: primaryFocus.phase,
            tool: toolCalls[0].name,
            label: `正在并行执行 ${toolCalls.length} 项只读工具…`,
          });
          // 1. 先向 UI 推送实时执行状态
          for (const call of toolCalls) {
            emit({ kind: 'tool', type: 'tool', sessionId, step: steps, callId: call.id, name: call.name, args: call.args, parallel: true });
          }
          // 2. Promise.all 并发执行
          const rawResults = await Promise.all(
            toolCalls.map((call) => {
              const callStartedAt = Date.now();
              return Promise.resolve()
                .then(() => activeTools.execute(call.name, call.args, { sessionId, turnId: currentTurnId, signal, runtimeTailSink }))
                .then((res) => ({ res: res || { ok: false, error: '未知工具返回' }, durationMs: Math.max(0, Date.now() - callStartedAt) }))
                .catch((err) => ({
                  res: { ok: false, error: String((err && err.message) || err) },
                  durationMs: Math.max(0, Date.now() - callStartedAt),
                }));
            })
          );
          // 3. 落 Domain 5 并准备轻量帧（保持严格原始调用顺序）
          const artifacts = [];
          for (let i = 0; i < toolCalls.length; i++) {
            const call = toolCalls[i];
            const item = rawResults[i] || { res: { ok: false, error: '未知工具返回' }, durationMs: 0 };
            artifacts.push(await prepareToolArtifact(call, item.res, { durationMs: item.durationMs, parallel: true, batchSize }));
          }
          // 4. 先按原序连续落 TOOL_CALL 帧（保证合并进单条 assistant.tool_calls），再按原序落 TOOL_RESULT 帧
          for (const a of artifacts) {
            this.store.append(sessionId, FRAME.TOOL_CALL, a.callFramePayload);
          }
          for (const a of artifacts) {
            this.store.append(sessionId, FRAME.TOOL_RESULT, a.resultFramePayload);
            emit(a.sseEvent);
            emitStructuredToolSideEffects(a.r, a.ok, a.content);
            batchOutcomes.push({ ok: a.ok, content: a.content, durationMs: a.durationMs });
          }
          if (signal && signal.aborted) {
            return finishAborted('after-tools');
          }
        } else {
          const serialArtifacts = [];
          for (const call of toolCalls) {
            if (signal && signal.aborted) {
              return finishAborted('during-tools');
            }
            const callStartedAt = Date.now();
            const fc = classifyToolFocus(call);
            emitFocus({ phase: fc.phase, tool: fc.tool, label: fc.label });
            emit({ kind: 'tool', type: 'tool', sessionId, step: steps, callId: call.id, name: call.name, args: call.args });

            let r;
            try {
              // runtimeTailSink：工具的一次性回执（如 _hmmChain）交给包尾，不写进会落盘的工具结果
              r = await activeTools.execute(call.name, call.args, { sessionId, turnId: currentTurnId, signal, runtimeTailSink });
            } catch (err) {
              r = { ok: false, error: String((err && err.message) || err) };
            }
            const callDurationMs = Math.max(0, Date.now() - callStartedAt);
            const art = await prepareToolArtifact(call, r, { durationMs: callDurationMs, parallel: false, batchSize });
            serialArtifacts.push(art);
            emit(art.sseEvent);
            emitStructuredToolSideEffects(art.r, art.ok, art.content);
            batchOutcomes.push({ ok: art.ok, content: art.content, durationMs: art.durationMs });

            if (signal && signal.aborted) {
              // 仅把已执行完成的调用成对落盘，避免孤立 TOOL_CALL
              for (const a of serialArtifacts) this.store.append(sessionId, FRAME.TOOL_CALL, a.callFramePayload);
              for (const a of serialArtifacts) this.store.append(sessionId, FRAME.TOOL_RESULT, a.resultFramePayload);
              return finishAborted('during-tools');
            }
          }
          // 严格按原序先落 TOOL_CALL 再落 TOOL_RESULT（兼容同一步多串行工具合并为单条 assistant.tool_calls）
          for (const a of serialArtifacts) this.store.append(sessionId, FRAME.TOOL_CALL, a.callFramePayload);
          for (const a of serialArtifacts) this.store.append(sessionId, FRAME.TOOL_RESULT, a.resultFramePayload);
          waveStep.durationMs = Math.max(0, Date.now() - waveStartedAt);
          waveStep.status = batchOutcomes.every((x) => x.ok) ? 'done' : 'failed';
          emitSteps();
        }

        // ★ 智能死循环守卫：追踪连续相同工具+参数签名且无新进展
        if (repeatLimit > 0) {
          const callSig = buildBatchCallSignature(toolCalls);
          const resSig = buildBatchResultSignature(batchOutcomes);
          const allFailed = batchOutcomes.length > 0 && batchOutcomes.every((x) => !x.ok);

          if (callSig === lastCallSig) {
            if (resSig === lastResSig || allFailed) {
              repeatStreak += 1;
            } else {
              // 虽调用同参数，但成功获得不同新输出（如轮询后台作业进度变化）→ 视为有进展，不误杀
              repeatStreak = 1;
              lastResSig = resSig;
              repeatWarnedForSig = null;
            }
          } else {
            lastCallSig = callSig;
            lastResSig = resSig;
            repeatStreak = 1;
            repeatWarnedForSig = null;
          }

          const toolNames = [...new Set(toolCalls.map((c) => c.name))];
          if (repeatStreak >= repeatLimit + 2) {
            const reason = `智能死循环守卫已安全熔断：连续 ${repeatStreak} 次以完全相同的参数调用工具（${toolNames.join('、')}）且无新进展，已停止以防空转。`;
            this.store.append(sessionId, FRAME.EVENT, {
              kind: 'loop-repeat-break',
              step: steps,
              repeatCount: repeatStreak,
              limit: repeatLimit,
              tools: toolNames,
              reason,
            });
            emit({
              kind: 'loop_guard',
              step: steps,
              maxSteps,
              repeatCount: repeatStreak,
              limit: repeatLimit,
              tools: toolNames,
              message: reason,
            });
            return {
              text: lastText,
              steps,
              maxSteps,
              loopGuardTriggered: true,
              repeatCount: repeatStreak,
              reason,
            };
          }

          if (repeatStreak >= repeatLimit && repeatWarnedForSig !== callSig) {
            repeatWarnedForSig = callSig;
            pendingRepeatHint = `你已连续 ${repeatStreak} 次使用完全相同的工具与参数（${toolNames.join('、')}）且未产生新进展。请立即更换检索词、换用其它工具、或者直接基于已有结果给出总结，不要继续重复同一调用。`;
            this.store.append(sessionId, FRAME.EVENT, {
              kind: 'loop-repeat-warn',
              step: steps,
              repeatCount: repeatStreak,
              limit: repeatLimit,
              tools: toolNames,
            });
            emit({
              kind: 'loop_repeat_warn',
              step: steps,
              maxSteps,
              repeatCount: repeatStreak,
              limit: repeatLimit,
              tools: toolNames,
              message: pendingRepeatHint,
            });
          }
        }

        continue;   // 再调一次模型
      }

      // ★ 器官闸门：没有工具调用不等于「做完了」
      let voided = null;
      for (const o of this.organs) {
        try {
          const v = o.endTurn && o.endTurn(obs);
          if (v && v.voidTurn) { voided = v; break; }
        } catch {}
      }
      if (voided) {
        emit({ kind: 'void', reason: voided.reason || '废轮', step: steps });
        const voidText = '[换气] 这一轮没有产出，重开（' + (voided.reason || '') + '）';
        // ★ 包尾改造：SYSTEM 帧照旧留档，但标 transient（只留档、不进正文）；提示本身只进下一次请求的包尾
        this.store.append(sessionId, FRAME.SYSTEM, { text: voidText, transient: true });
        runtimeTailSink({ id: 'huanqi-void', title: '换气提醒', text: voidText });
        continue;
      }

      // ★ 回合本该在这里结束，但最后一次模型调用期间又到了纠偏：它还在队列里，直接返回就会丢
      //   （回合一结束，调用方的回合状态与队列随之作废）。落盘后再走一步，让模型回应这条插话；
      //   步数用完时它也已在历史里，续跑或下一回合照样看得到。
      const lateSteers = await applySteers(steps + 1);
      if (lateSteers > 0) {
        lateSteerCount = lateSteers;
        continue;
      }

      // 没有工具调用、器官也没否决、也没有迟到的纠偏 → 这一回合真的结束了
      return { text: lastText, steps, maxSteps };
    }

    // 到达步数上限（结构化友好停顿 + 一键无缝续跑回执）
    const limitMessage = unlimited
      ? `无限续航模式已触及单回合防失控安全上限（${steps} / ${stepCap} 步），阶段成果已保存，可一键继续续航。`
      : `当前回合已达到步数上限（${steps} / ${maxSteps} 步），阶段成果已保存，可一键继续执行。`;

    this.store.append(sessionId, FRAME.EVENT, {
      kind: 'step-limit',
      step: steps,
      maxSteps,
      ...(unlimited ? { safetyCap: stepCap } : {}),
      canContinue: true,
      message: limitMessage,
    });
    emit({
      kind: 'step_limit',
      step: steps,
      maxSteps,
      ...(unlimited ? { safetyCap: stepCap } : {}),
      canContinue: true,
      message: limitMessage,
    });
    return {
      text: lastText,
      steps,
      maxSteps,
      ...(unlimited ? { safetyCap: stepCap } : {}),
      maxStepsReached: true,
      canContinue: true,
    };
    } finally {
      // ★ 轮末彻底清零：任何出口路径均立即销毁本轮临时思考缓存与签名（Design §6.4）
      turnThinkingMap.clear();
      // ★ 轮末异步增量维护会话线索 sidecar（绝不阻塞主循环，只读模式不写盘，Design §5.1）
      if (!readonlyEnabled() && this.store && sessionId) {
        const stRef = this.store;
        const ckOpts = checkpointBaseCfg;
        setImmediate(() => {
          syncSessionThreads({ store: stRef, sessionId, persist: true, readonly: false, opts: ckOpts }).catch(() => {});
        });
      }
    }
  }
}
