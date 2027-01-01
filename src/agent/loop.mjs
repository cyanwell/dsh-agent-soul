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
import { fileURLToPath } from 'node:url';
import { FRAME } from '../session/frame.mjs';
import { estimateTokens } from './context-budget.mjs';
import {
  prepareHarnessContext,
  compactNativeSession,
  compactNativeSessionAsync,
  canonicalizeTools,
  canonicalizeTieredToolsAppendOnly,
  computePrefixFingerprint,
  analyzePrefixCacheStability,
  repairToolMessageProtocol,
  toolCallStepKey,
} from './context-manager.mjs';
import { normalizeReasoningEffort } from '../llm/providers.mjs';
import {
  resolveEffectiveContextWindow,
  computeEffectiveContextBudget,
  isContextLengthOverflowError,
} from '../llm/context-window.mjs';
import { createTokenUsageCalibrator } from '../llm/token-estimate.mjs';
import { TIME_AWARENESS_MANUAL_NOTE, formatCheckpointTailAge } from './checkpoint-timeline.mjs';
import { syncSessionThreads, loadThreadSidecar } from './session-threads.mjs';
import { indexDbPath } from '../db/meta-path.mjs';
import { syncNativeSessionToEcho } from '../memory/v4-self-echo-sync.mjs';
import { continuationViewer } from '../memory/echo-local-turn.mjs';
import { classifyHuanqiTargetSession } from '../organs/huanqi-native-compact.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { createProcessGuard } from './process-guard.mjs';
import { HuanqiBreak } from '../llm/client.mjs';
import { finishDelegatedReply } from '../companion/delegated-reply.mjs';
import { DELEGATE_TOOL_NAME, resolveCompanionTurnProfile } from '../companion/profile.mjs';
import { createStreamingActionTagFilter, parseCompanionReply } from '../companion/reply-parser.mjs';
import { DeclWindow } from './decl-window.mjs';
import {
  extractToolDigest,
  renderToolPointer,
  shouldFoldToolOutput,
  foldToolCallArgs,
  getActiveToolLogClient,
  tryParseToolPtr,
  countLines,
} from '../tools/digest-protocol.mjs';
import { computeExecKey } from '../harness/tool-executor.mjs';
import { ToolExecutor } from '../harness/tool-executor.mjs';
import { createRunContextV1 } from '../harness/run-context.mjs';
import { DEFAULT_POLICY, evaluateToolPolicy } from '../harness/tool-policy.mjs';
import { createTaskWatchdog, computeCallSignature } from '../harness/watchdog.mjs';
import {
  resolveEffectiveToolDef,
  normalizeToolLoadMode,
  resolveToolGroup,
  filterSpecsForTieredMode,
  listToolGroupsFromSpecsOrMap,
  createToolActivateGroupDef,
  TOOL_ACTIVATE_GROUP_NAME,
} from '../tools/registry.mjs';
import {
  formatReflexTailSection,
  selectNaturalAside,
  isMemoryCitedInReply,
  recordLastTurnEchoReceipt,
} from '../memory/echo-kernel.mjs';
import {
  computeWorkingSetBreakdown,
  AUTO_COMPACT_STATES,
  buildAutoCompactTelemetry,
  shouldTriggerEpochCompaction,
  extractPagedOutContract,
  createPagedOutRegistry,
} from '../memory/huanqi/working-set.mjs';
import {
  createFoldingFeedbackState,
  createSessionPinRegistry,
  recordToolReadForFeedback,
  recordRereadOfMaskedPtr,
} from '../memory/huanqi/step-masker.mjs';
import {
  loadFocusState,
  syncFocusStateDeterministic,
  renderFocusState,
  saveFocusState,
  patchFocusState,
  applyPinToFocusState,
  removePinFromFocusState,
  pruneMissingActiveFiles,
} from '../memory/huanqi/focus-state.mjs';
import { registerNativePressureReader } from '../organs/context.mjs';
import {
  recordCompileManifest,
  listCompileManifests,
  getLatestCompileManifest,
} from '../memory/huanqi/compile-manifest.mjs';
import {
  CCP_VERSION,
  buildCcpTailSections,
  reconcileHandoff,
  buildCcpReport,
} from '../memory/huanqi/context-compiler.mjs';
import { TOOL_LOG_READ_MANUAL_NOTE } from '../tools/tool-log-read.mjs';
import { PTC_ON_DEMAND_MANUAL_NOTE } from '../harness/ptc-tool.mjs';
import { isRuntimeInjectionText, isShortGreetingOrNoise } from '../db/echo-graph-hmm.mjs';

export const DEFAULT_MAX_STEPS = 120;
export const HARD_SAFETY_CAP = 500;
export const DEFAULT_LOOP_REPEAT_LIMIT = 4;
/** SSE tool_result 轻量预览最大字符数（完整原文由 LRU / 帧存储按需拉取） */
export const TOOL_RESULT_PREVIEW_CHARS = 800;
/** 进程内完整工具输出 LRU 保留条数上限 */
export const TOOL_OUTPUT_LRU_MAX = 200;
/** v4.0 活跃回合独立工具输出缓冲上限（防止单回合 >200 次工具调用静默驱逐炸穿缓存） */
export const ACTIVE_TURN_OUTPUT_MAX = 1000;
export const ACTIVE_TURN_OUTPUT_MAX_BYTES = 64 * 1024 * 1024;
/** 压缩失败退避上限 */
export const COMPACT_BACKOFF_BASE_MS = 5000;
export const COMPACT_BACKOFF_MAX_MS = 60000;

// Keep diagnostic receipts useful after the UI disconnects. No excerpts,
// paths, provider payloads, prompts or reason text go into the receipt.
export function compactFailureCounters(result) {
  const d=result?.fidelityBlockDetails??result?.fidelity??{};
  const counts={};
  for(const key of ['conflictCount','missingCriticalCount','exactRestoreRequiredCount','obligationCount',
    'missingObligationCount','restoreBudget','restoredAnchors','restoreBudgetRemaining',
    'archivedToolCount','archiveFailedCount','retention','criticalRetention','scanCount']){
    if(Number.isFinite(d[key])&&d[key]>=0)counts[key]=d[key];
  }
  const t=result?.telemetry;
  if(t?.auditExecution==='worker'||t?.auditExecution==='local')counts.auditExecution=t.auditExecution;
  if(Number.isFinite(t?.auditWorkerMs))counts.auditWorkerMs=t.auditWorkerMs;
  if(Number.isFinite(result?.proposedSavedTokens))counts.proposedSavedTokens=result.proposedSavedTokens;
  return counts;
}

const logCompactAttempt = st => st && (st.reasonChanged || [1,2,4,8,16,32,64].includes(st.consecutiveFailures));
/** 进程内完整工具输出 LRU 总字节上限（16 MiB，DS7 W6-J） */

export const SOCIAL_CHANNEL_RE = /(?:qq|onebot|social|group|guild|external|aurabot|telegram|discord|webhook|wechat|dingtalk|federation)/iu;
export const SOCIAL_SESSION_PREFIX_RE = /^(?:ab-|qq-|onebot-|social-|group-|tg-|telegram-|discord-|webhook-|wechat-|dingtalk-|fed-|federation-)/iu;

/**
 * Resolve authoritative security domain and channel context for a turn.
 * Any social / QQ / OneBot / external / readonly / aurabot session fails closed
 * into `social_isolated`, while normal local trusted AgentSoul sessions receive
 * `owner_private` + `primary`. Tool arguments must NEVER be allowed to override this.
 */
export function resolveTurnSecurityContext({ sessionId = '', turnOpts = {}, preset = null } = {}) {
  const cleanSid = typeof sessionId === 'string' ? sessionId.trim() : '';
  const opts = turnOpts && typeof turnOpts === 'object' ? turnOpts : {};
  const runCtx = opts.runContext && typeof opts.runContext === 'object' ? opts.runContext : {};
  const effectivePreset = (preset && typeof preset === 'object')
    ? preset
    : (opts.preset && typeof opts.preset === 'object' ? opts.preset : null);

  const channelCandidates = [
    opts.channel,
    opts.sourceChannel,
    opts.origin,
    runCtx.channel,
    runCtx.sourceChannel,
    runCtx.origin,
  ].map((v) => String(v ?? '').trim()).filter(Boolean);

  const matchedSocialChannel = channelCandidates.find((v) => SOCIAL_CHANNEL_RE.test(v)) || '';
  const explicitOrigin = String(opts.origin ?? runCtx.origin ?? '').trim();
  const isSocialDomain = opts.identityDomain === 'social_isolated'
    || opts.domain === 'social_isolated'
    || runCtx.identityDomain === 'social_isolated'
    || runCtx.domain === 'social_isolated';
  const isExternalOrUntrusted = opts.isExternal === true
    || opts.sourceTrust === 'untrusted'
    || runCtx.isExternal === true
    || runCtx.sourceTrust === 'untrusted';
  const isReadonlyTurn = effectivePreset?.readonly === true || opts.readonly === true;
  const isSocialOrReadonlyPreset = effectivePreset?.id === 'yanqing-social-readonly'
    || isReadonlyTurn;
  const parentSid = String(opts.parentSessionId ?? runCtx.parentSessionId ?? '').trim();
  const hasSocialSessionPrefix = SOCIAL_SESSION_PREFIX_RE.test(cleanSid)
    || (parentSid ? SOCIAL_SESSION_PREFIX_RE.test(parentSid) : false);

  if (
    matchedSocialChannel
    || isSocialDomain
    || isExternalOrUntrusted
    || isSocialOrReadonlyPreset
    || hasSocialSessionPrefix
  ) {
    const socialChannel = matchedSocialChannel || channelCandidates[0] || 'qq';
    return Object.freeze({
      sessionId: cleanSid,
      domain: 'social_isolated',
      identityDomain: 'social_isolated',
      channel: socialChannel,
      sourceChannel: socialChannel,
      ...(explicitOrigin ? { origin: explicitOrigin } : {}),
      ...(parentSid ? { parentSessionId: parentSid } : {}),
      ...(isReadonlyTurn ? { readonly: true } : {}),
      sourceTrust: 'untrusted',
      isExternal: true,
    });
  }

  if (!cleanSid) {
    return Object.freeze({
      sessionId: '',
      domain: 'unknown',
      identityDomain: 'unknown',
      channel: '',
      sourceChannel: '',
      ...(explicitOrigin ? { origin: explicitOrigin } : {}),
      ...(parentSid ? { parentSessionId: parentSid } : {}),
      sourceTrust: 'untrusted',
      isExternal: false,
    });
  }

  return Object.freeze({
    sessionId: cleanSid,
    domain: 'owner_private',
    identityDomain: 'owner_private',
    channel: 'primary',
    sourceChannel: 'primary',
    ...(explicitOrigin ? { origin: explicitOrigin } : {}),
    ...(parentSid ? { parentSessionId: parentSid } : {}),
    sourceTrust: 'owner',
    isExternal: false,
  });
}
export const TOOL_OUTPUT_LRU_MAX_BYTES = 16 * 1024 * 1024;
/** 单条完整工具输出内存缓存硬上限（512KB，HTTP 读取口再按 256KB 安全封顶） */
export const TOOL_OUTPUT_RECORD_MAX_CHARS = 512 * 1024;
/** 非持久工具日志（durable:false）降级内联时单帧裁剪字符上限 */
const NON_DURABLE_INLINE_MAX_CHARS = 16 * 1024;
/** 包尾排障留底最多保留的会话数（只在内存里，超出按最久未更新淘汰）。 */
const LAST_RUNTIME_TAIL_SESSIONS = 32;

const DEFAULT_RUNTIME_INFO = Object.freeze((() => {
  let version = 'unknown';
  try {
    const pkgUrl = new URL('../../package.json', import.meta.url);
    const parsed = JSON.parse(fs.readFileSync(pkgUrl, 'utf8'));
    if (parsed && parsed.version) version = String(parsed.version);
  } catch { /* ignore */ }
  const sourceDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  return { version, sourceDir };
})());

function clipNonDurableInlineContent(content, maxChars = NON_DURABLE_INLINE_MAX_CHARS) {
  const s = String(content ?? '');
  if (s.length <= maxChars) return s;
  const headChars = Math.floor(maxChars * 0.6);
  const tailChars = Math.floor(maxChars * 0.25);
  const omitted = Math.max(0, s.length - headChars - tailChars);
  return [
    s.slice(0, headChars),
    `\n[... tool-log 非持久模式（durable:false），已裁剪省略 ${omitted} 字符，保留内联原文不生成易失效指针 ...]\n`,
    s.slice(s.length - tailChars),
  ].join('');
}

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

export function resolveToolLoadMode(turnOpts = {}, config = {}) {
  const raw = (turnOpts && turnOpts.toolLoadMode)
    || (config && config.harness && config.harness.toolLoadMode)
    || (config && config.toolLoadMode)
    || 'full';
  return normalizeToolLoadMode(raw);
}

const FAIL_OUTPUT_MAX_CHARS = 12000;
const FAIL_STDOUT_MAX_CHARS = 8000;
const FAIL_STDERR_MAX_CHARS = 6000;
const FAIL_CONTENT_MAX_CHARS = 16000;

function toNullableNonNegInt(value) {
  if (value === undefined || value === null || value === '' || typeof value === 'boolean') return null;
  const n = Number(value);
  if (!Number.isFinite(n) || n < 0) return null;
  return Math.round(n);
}

function toNullableFiniteNumber(value) {
  if (value === undefined || value === null || value === '' || typeof value === 'boolean') return null;
  const n = Number(value);
  if (!Number.isFinite(n)) return null;
  return n;
}

function clipBoundedText(text, maxChars) {
  const s = String(text ?? '');
  if (s.length <= maxChars) return s;
  return s.slice(0, maxChars) + '\n...[truncated]';
}

export function formatFailedToolContent(r) {
  const baseReason = String((r && (r.reason || r.error)) || '未知').trim() || '未知';
  const candidates = [];
  if (r && typeof r === 'object') candidates.push(r);
  if (r && r.rawResult && typeof r.rawResult === 'object') candidates.push(r.rawResult);
  if (r && r.rawResult && r.rawResult.rawResult && typeof r.rawResult.rawResult === 'object') {
    candidates.push(r.rawResult.rawResult);
  }

  let exitCode = null;
  let outputText = '';
  let stdoutText = '';
  let stderrText = '';
  for (const src of candidates) {
    if (exitCode === null) {
      if (typeof src.exitCode === 'number' && Number.isFinite(src.exitCode)) exitCode = src.exitCode;
      else if (typeof src.exit_code === 'number' && Number.isFinite(src.exit_code)) exitCode = src.exit_code;
    }
    if (!outputText && typeof src.output === 'string' && src.output.trim()) {
      outputText = src.output.trim();
    }
    if (!stdoutText && typeof src.stdout === 'string' && src.stdout.trim()) {
      stdoutText = src.stdout.trim();
    }
    if (!stderrText && typeof src.stderr === 'string' && src.stderr.trim()) {
      stderrText = src.stderr.trim();
    }
  }

  let header = '[失败] ' + baseReason;
  if (exitCode !== null) {
    const exitRe = new RegExp(`(?:exit(?:\\s*code)?|code)\\s*[=:]?\\s*${exitCode}(?!\\d)`, 'i');
    if (!exitRe.test(header)) {
      header += ` (exitCode=${exitCode})`;
    }
  }

  const parts = [header];
  const isDupOfReason = (txt) => {
    const norm = txt.trim();
    return !norm || norm === baseReason;
  };

  if (outputText && !isDupOfReason(outputText)) {
    parts.push(clipBoundedText(outputText, FAIL_OUTPUT_MAX_CHARS));
    if (stderrText && !isDupOfReason(stderrText) && !outputText.includes(stderrText)) {
      parts.push('[stderr]\n' + clipBoundedText(stderrText, FAIL_STDERR_MAX_CHARS));
    }
  } else {
    if (stdoutText && !isDupOfReason(stdoutText)) {
      parts.push('[stdout]\n' + clipBoundedText(stdoutText, FAIL_STDOUT_MAX_CHARS));
    }
    if (stderrText && !isDupOfReason(stderrText) && !stdoutText.includes(stderrText)) {
      parts.push('[stderr]\n' + clipBoundedText(stderrText, FAIL_STDERR_MAX_CHARS));
    }
  }

  return clipBoundedText(parts.join('\n'), FAIL_CONTENT_MAX_CHARS);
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
  get handlesCompanionDelegation() { return true; }
  constructor({ store, llm, tools, config, pinNativePressure = false }) {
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
    this.__sessionProviderUsage = new Map();
    this.__sessionActivatedToolGroups = new Map();
    this.__maxSessionModelConfigs = 512;
    this.__maxSessionPrefixFingerprints = 256;
    this.__maxSessionEngineSnapshots = 256;
    this.__maxSessionProviderUsage = 256;
    this.__maxSessionActivatedToolGroups = 256;
    // ★ v4.1：按 sessionId 隔离的有界预算快照 Map（上限 64 条 LRU），根治多会话并发覆写 /api/context/vitals；
    //   同时保留 __lastBudget / __budgetSession 字段用于向后兼容旧调用方。
    this.__sessionBudgets = new Map();
    this.__maxSessionBudgets = 64;
    this.__lastBudget = null;
    this.__budgetSession = null;
    // ★ 包尾排障回显：每个会话最近一次实际随请求发出的包尾（只在内存、不落盘，按会话数封顶）
    this.__lastRuntimeTails = new Map();
    // ★ v2.2 / Wave 6：最近 200 条且总计 ≤16 MiB 的完整工具输出内存 LRU
    //   使用复合稳定键防跨轮同名 callId 覆写，同时保留按 (sessionId, callId) 查最新条目的兼容索引
    this.__toolOutputs = new Map();
    this.__toolOutputsLatest = new Map();
    this.__toolOutputsByPtr = new Map();
    this.__toolOutputsTotalBytes = 0;
    // ★ v4.0：活跃回合独立工具输出隔离桶（上限 1000 条 / 64 MiB，回合 finally 后迁入全局 LRU）
    this.__activeTurnOutputs = new Map();
    // ★ v4.0：按会话隔离的显式 pin 槽位注册表、水位档位、单调前缀已遮蔽集合与压缩退避状态
    this.__sessionPinRegistries = new Map();
    this.__sessionFoldingBands = new Map();
    this.__sessionCommittedMaskedKeys = new Map();
    this.__compactBackoff = new Map();
    // ★ v4.2.9：向 context.mjs 注册原生 s_* 会话水位读取器（供 soul_context 直接消费）
    this.__unregisterNativePressure = registerNativePressureReader((sid) => ({
      engineSnapshot: this.getSessionEngineSnapshot(sid),
      budget: this.getSessionBudget(sid),
    }), { pinned: Boolean(pinNativePressure === true) });
  }

  /** 有界 LRU 写入，防止数百轮/数千会话长程运行导致 Map 无界增长。 */
  #setBoundedMap(map, key, value, maxSize) {
    if (!(map instanceof Map)) return;
    if (map.has(key)) map.delete(key);
    map.set(key, value);
    while (map.size > maxSize) {
      const oldest = map.keys().next().value;
      if (oldest === undefined) break;
      map.delete(oldest);
    }
  }

  /** 释放当前 AgentLoop 注册的进程级水位读取器句柄。 */
  dispose() {
    const unregister = this.__unregisterNativePressure;
    this.__unregisterNativePressure = null;
    if (typeof unregister === 'function') {
      try { unregister(); } catch {}
    }
    this.__lastRuntimeTails?.clear?.();
    this.__sessionPrefixFingerprints?.clear?.();
    this.__sessionEngineSnapshots?.clear?.();
    this.__sessionProviderUsage?.clear?.();
    this.__sessionActivatedToolGroups?.clear?.();
    this.__sessionBudgets?.clear?.();
    this.__activeTurnOutputs?.clear?.();
    this.__sessionPinRegistries?.clear?.();
    this.__sessionFoldingBands?.clear?.();
    this.__sessionCommittedMaskedKeys?.clear?.();
    this.__compactBackoff?.clear?.();
  }

  /** 获取或创建指定会话的显式 pin 槽位注册表（上限 5 槽位 LRU + 跨 3 回合 TTL）。 */
  getSessionPinRegistry(sessionId) {
    const sid = String(sessionId || '').trim() || 'default';
    if (!(this.__sessionPinRegistries instanceof Map)) this.__sessionPinRegistries = new Map();
    let reg = this.__sessionPinRegistries.get(sid);
    if (!reg) {
      reg = createSessionPinRegistry();
      this.__sessionPinRegistries.set(sid, reg);
    }
    return reg;
  }

  /** 获取或创建指定会话的单调前缀已遮蔽集合（仅在 epoch 压缩时重置）。 */
  getSessionCommittedMaskedKeys(sessionId) {
    const sid = String(sessionId || '').trim() || 'default';
    if (!(this.__sessionCommittedMaskedKeys instanceof Map)) this.__sessionCommittedMaskedKeys = new Map();
    let set = this.__sessionCommittedMaskedKeys.get(sid);
    if (!set) {
      set = new Set();
      this.__sessionCommittedMaskedKeys.set(sid, set);
    }
    return set;
  }

  /** 开启指定回合的独立工具输出隔离桶（上限 1000 条 / 64 MiB）。 */
  beginActiveTurnOutputs(turnId) {
    const tid = String(turnId || '').trim();
    if (!tid) return null;
    if (!(this.__activeTurnOutputs instanceof Map)) this.__activeTurnOutputs = new Map();
    let bucket = this.__activeTurnOutputs.get(tid);
    if (!bucket) {
      bucket = {
        entries: new Map(),
        latest: new Map(),
        byPtr: new Map(),
        totalBytes: 0,
        evictedCount: 0,
      };
      this.__activeTurnOutputs.set(tid, bucket);
    }
    return bucket;
  }

  /** 标记某条活跃回合输出已被合法 step-mask（极端超限下仅允许驱逐此类条目）。 */
  markToolOutputMasked(turnId, ptrOrKey) {
    const tid = String(turnId || '').trim();
    const target = String(ptrOrKey || '').trim();
    if (!tid || !target || !(this.__activeTurnOutputs instanceof Map)) return false;
    const bucket = this.__activeTurnOutputs.get(tid);
    if (!bucket) return false;
    const byPtrKey = bucket.byPtr.get(target);
    const entry = (byPtrKey && bucket.entries.get(byPtrKey)) || bucket.entries.get(target);
    if (entry) {
      entry.masked = true;
      return true;
    }
    for (const e of bucket.entries.values()) {
      if (e.toolPtr === target || e.callId === target) {
        e.masked = true;
        return true;
      }
    }
    return false;
  }

  /** 回合结束后将活跃回合隔离桶迁入全局 200 条 / 16 MiB LRU。 */
  releaseActiveTurnOutputs(turnId) {
    const tid = String(turnId || '').trim();
    if (!tid || !(this.__activeTurnOutputs instanceof Map)) return 0;
    const bucket = this.__activeTurnOutputs.get(tid);
    if (!bucket) return 0;
    this.__activeTurnOutputs.delete(tid);
    let moved = 0;
    for (const entry of bucket.entries.values()) {
      this.#insertIntoGlobalToolOutputs(entry);
      moved += 1;
    }
    return moved;
  }

  #insertIntoGlobalToolOutputs(entry) {
    if (!entry) return;
    const sid = String(entry.sessionId);
    const cid = String(entry.callId);
    const legacyKey = `${sid}\0${cid}`;
    const hasScope = Boolean(
      entry.execKey
      || entry.turnId
      || (entry.step !== undefined && entry.step !== null)
      || (entry.callOrdinal !== undefined && entry.callOrdinal !== null)
    );
    const key = hasScope
      ? `${legacyKey}\0${entry.execKey || `${entry.turnId || ''}:${entry.step ?? ''}:${entry.callOrdinal ?? ''}`}`
      : legacyKey;
    const prevEntry = this.__toolOutputs.get(key);
    if (prevEntry) {
      this.__toolOutputsTotalBytes = Math.max(0, this.__toolOutputsTotalBytes - (prevEntry.storedBytes || 0));
      this.__toolOutputs.delete(key);
    }
    this.__toolOutputs.set(key, entry);
    this.__toolOutputsTotalBytes += (entry.storedBytes || 0);
    this.__toolOutputsLatest.set(legacyKey, key);
    if (entry.toolPtr) {
      this.__toolOutputsByPtr.set(entry.toolPtr, key);
    }
    while (
      this.__toolOutputs.size > TOOL_OUTPUT_LRU_MAX
      || (this.__toolOutputsTotalBytes > TOOL_OUTPUT_LRU_MAX_BYTES && this.__toolOutputs.size > 1)
    ) {
      const oldestKey = this.__toolOutputs.keys().next().value;
      const oldest = this.__toolOutputs.get(oldestKey);
      this.__toolOutputs.delete(oldestKey);
      if (oldest) {
        this.__toolOutputsTotalBytes = Math.max(0, this.__toolOutputsTotalBytes - (oldest.storedBytes || 0));
        const oldLegacy = `${oldest.sessionId}\0${oldest.callId}`;
        if (this.__toolOutputsLatest.get(oldLegacy) === oldestKey) {
          this.__toolOutputsLatest.delete(oldLegacy);
        }
        if (oldest.toolPtr && this.__toolOutputsByPtr.get(oldest.toolPtr) === oldestKey) {
          this.__toolOutputsByPtr.delete(oldest.toolPtr);
        }
      }
    }
  }

  /** 写入一条完整工具调用输出：活跃回合写入隔离桶（1000 条 / 64 MiB，严禁驱逐未折帧/args），否则写入全局 LRU。 */
  recordToolOutput(record) {
    try {
      if (!record || !record.sessionId || !record.callId) return null;
      const sid = String(record.sessionId);
      const cid = String(record.callId);
      const legacyKey = `${sid}\0${cid}`;
      const hasScope = Boolean(
        record.execKey
        || record.turnId
        || (record.step !== undefined && record.step !== null)
        || (record.callOrdinal !== undefined && record.callOrdinal !== null)
      );
      const key = hasScope
        ? `${legacyKey}\0${record.execKey || `${record.turnId || ''}:${record.step ?? ''}:${record.callOrdinal ?? ''}`}`
        : legacyKey;
      const rawContent = String(record.content ?? '');
      const fullLength = Number.isFinite(Number(record.fullLength)) ? Number(record.fullLength) : rawContent.length;
      const storageTruncated = rawContent.length > TOOL_OUTPUT_RECORD_MAX_CHARS;
      const storedContent = storageTruncated ? rawContent.slice(0, TOOL_OUTPUT_RECORD_MAX_CHARS) : rawContent;
      const storedBytes = Buffer.byteLength(storedContent, 'utf8');
      const entry = {
        sessionId: sid,
        callId: cid,
        ...(record.execKey ? { execKey: String(record.execKey) } : {}),
        name: String(record.name || 'tool'),
        tool: String(record.name || 'tool'),
        args: record.args && typeof record.args === 'object' ? record.args : (record.args ?? {}),
        ok: Boolean(record.ok),
        content: storedContent,
        output: storedContent,
        preview: String(record.preview ?? storedContent.slice(0, TOOL_RESULT_PREVIEW_CHARS)),
        truncated: Boolean(record.truncated),
        storageTruncated,
        fullLength,
        storedBytes,
        durationMs: Math.max(0, Math.round(Number(record.durationMs) || 0)),
        outputRef: String(record.outputRef || buildToolOutputRef(sid, cid)),
        ...(record.toolPtr ? { toolPtr: String(record.toolPtr) } : {}),
        parallel: Boolean(record.parallel),
        ...(record.turnId ? { turnId: record.turnId } : {}),
        step: Number.isFinite(Number(record.step)) ? Number(record.step) : null,
        masked: Boolean(record.masked),
        createdAt: record.createdAt || new Date().toISOString(),
      };

      const tid = record.turnId ? String(record.turnId).trim() : '';
      const activeBucket = tid && this.__activeTurnOutputs instanceof Map
        ? this.__activeTurnOutputs.get(tid)
        : null;
      if (activeBucket) {
        const prev = activeBucket.entries.get(key);
        if (prev) {
          activeBucket.totalBytes = Math.max(0, activeBucket.totalBytes - (prev.storedBytes || 0));
          activeBucket.entries.delete(key);
        }
        activeBucket.entries.set(key, entry);
        activeBucket.totalBytes += storedBytes;
        activeBucket.latest.set(legacyKey, key);
        if (entry.toolPtr) activeBucket.byPtr.set(entry.toolPtr, key);

        // 极端超限（>1000 条 或 >64 MiB）：仅驱逐已被合法 step-mask 的旧结果正文（绝不驱逐 args 或未折帧！）
        if (activeBucket.entries.size > ACTIVE_TURN_OUTPUT_MAX || activeBucket.totalBytes > ACTIVE_TURN_OUTPUT_MAX_BYTES) {
          for (const [oldKey, oldEntry] of activeBucket.entries.entries()) {
            if (activeBucket.entries.size <= ACTIVE_TURN_OUTPUT_MAX && activeBucket.totalBytes <= ACTIVE_TURN_OUTPUT_MAX_BYTES) break;
            if (!oldEntry || !oldEntry.masked || oldEntry.contentEvicted || oldKey === key) continue;
            activeBucket.totalBytes = Math.max(0, activeBucket.totalBytes - (oldEntry.storedBytes || 0));
            oldEntry.content = '';
            oldEntry.output = '';
            oldEntry.storedBytes = 0;
            oldEntry.contentEvicted = true;
            activeBucket.evictedCount += 1;
          }
        }
        return entry;
      }

      this.#insertIntoGlobalToolOutputs(entry);
      return entry;
    } catch {
      return null;
    }
  }

  /** 按 sessionId + callId 读取完整工具输出（优先查活跃回合隔离桶，再查全局 LRU；只读热路径零 structuredClone）。 */
  getToolOutput(sessionId, callId, lookupOpts = null) {
    const sid = String(sessionId || '').trim();
    const cid = String(callId || '').trim();
    if (!sid || !cid) return null;

    const lookupInContainer = (entriesMap, latestMap, byPtrMap) => {
      if (!(entriesMap instanceof Map) || entriesMap.size === 0) return null;
      let key = null;
      if (lookupOpts && typeof lookupOpts === 'object') {
        if (lookupOpts.toolPtr && byPtrMap && byPtrMap.has(String(lookupOpts.toolPtr))) {
          const candidateKey = byPtrMap.get(String(lookupOpts.toolPtr));
          const candidate = entriesMap.get(candidateKey);
          if (candidate && candidate.sessionId === sid) key = candidateKey;
        }
        if (!key && (lookupOpts.execKey || lookupOpts.turnId || lookupOpts.step != null)) {
          const legacyPrefix = `${sid}\0${cid}`;
          if (lookupOpts.execKey && entriesMap.has(`${legacyPrefix}\0${lookupOpts.execKey}`)) {
            key = `${legacyPrefix}\0${lookupOpts.execKey}`;
          } else {
            for (const [k, v] of entriesMap.entries()) {
              if (v.sessionId !== sid || v.callId !== cid) continue;
              if (lookupOpts.turnId && v.turnId && v.turnId !== lookupOpts.turnId) continue;
              if (lookupOpts.step != null && v.step != null && v.step !== Number(lookupOpts.step)) continue;
              key = k;
            }
          }
        }
      }
      if (!key) {
        const legacyKey = `${sid}\0${cid}`;
        if (entriesMap.has(legacyKey)) {
          key = legacyKey;
        } else if (latestMap && latestMap.has(legacyKey)) {
          const latestKey = latestMap.get(legacyKey);
          if (entriesMap.has(latestKey)) key = latestKey;
        }
      }
      if (!key) return null;
      return { key, entry: entriesMap.get(key) };
    };

    // 1. 优先查活跃回合隔离桶
    if (this.__activeTurnOutputs instanceof Map && this.__activeTurnOutputs.size > 0) {
      if (lookupOpts && lookupOpts.turnId) {
        const b = this.__activeTurnOutputs.get(String(lookupOpts.turnId));
        if (b) {
          const hit = lookupInContainer(b.entries, b.latest, b.byPtr);
          if (hit && hit.entry) return { ...hit.entry };
        }
      } else {
        for (const b of this.__activeTurnOutputs.values()) {
          const hit = lookupInContainer(b.entries, b.latest, b.byPtr);
          if (hit && hit.entry) return { ...hit.entry };
        }
      }
    }

    // 2. 回退查全局 LRU（刷新热度，零 structuredClone）
    const hit = lookupInContainer(this.__toolOutputs, this.__toolOutputsLatest, this.__toolOutputsByPtr);
    if (!hit || !hit.entry) return null;
    this.__toolOutputs.delete(hit.key);
    this.__toolOutputs.set(hit.key, hit.entry);
    return { ...hit.entry };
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
    this.#setBoundedMap(this.__sessionModelConfigs, sid, next, this.__maxSessionModelConfigs);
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

  #liveBudgetSidecarPath(sessionId) {
    const sid = String(sessionId || '').trim();
    if (!sid || sid === '.' || sid === '..' || sid.includes('..') || /[\\/\0%]/.test(sid)) return '';
    const st = this.store;
    if (!st) return '';
    const rootDir = (typeof st.root === 'string' && st.root.trim())
      ? st.root.trim()
      : (typeof st.dataDir === 'string' && st.dataDir.trim() ? path.join(st.dataDir.trim(), 'sessions') : '');
    if (!rootDir) return '';
    return path.join(rootDir, sid, 'live-budget.json');
  }

  /** 持久化轻量 per-session liveBudget 快照（避免重启后回落 39% 错估水位）。 */
  persistSessionBudget(sessionId, budgetSnap) {
    if (readonlyEnabled()) return false;
    const fp = this.#liveBudgetSidecarPath(sessionId);
    if (!fp || !budgetSnap || typeof budgetSnap !== 'object') return false;
    try {
      const dir = path.dirname(fp);
      if (!fs.existsSync(dir)) return false;
      const lightweight = {
        sessionId: String(sessionId),
        kept: Number(budgetSnap.kept) || 0,
        keptTokens: Number(budgetSnap.keptTokens) || 0,
        totalTokens: Number(budgetSnap.totalTokens) || 0,
        calibratedTotalTokens: Number(budgetSnap.calibratedTotalTokens) || 0,
        budgetTokens: Number(budgetSnap.budgetTokens) || 0,
        contextWindow: Number(budgetSnap.contextWindow) || 0,
        contextWindowSource: budgetSnap.contextWindowSource || null,
        watermarkRatio: Number(budgetSnap.watermarkRatio) || 0,
        foldedTools: budgetSnap.foldedTools || null,
        sixSlotBreakdown: budgetSnap.sixSlotBreakdown || null,
        sixSlots: budgetSnap.sixSlots || null,
        dsbDecisionSummary: budgetSnap.dsbDecisionSummary || null,
        foldingState: budgetSnap.foldingState || null,
        autoCompactTelemetry: budgetSnap.autoCompactTelemetry || null,
        at: budgetSnap.at || new Date().toISOString(),
      };
      const tmp = `${fp}.tmp.${process.pid}.${Date.now()}`;
      fs.writeFileSync(tmp, JSON.stringify(lightweight), 'utf8');
      fs.renameSync(tmp, fp);
      return true;
    } catch {
      return false;
    }
  }

  /** 从磁盘 sidecar 恢复持久化 liveBudget 快照。 */
  loadPersistedSessionBudget(sessionId) {
    const fp = this.#liveBudgetSidecarPath(sessionId);
    if (!fp) return null;
    try {
      if (!fs.existsSync(fp)) return null;
      const parsed = JSON.parse(fs.readFileSync(fp, 'utf8'));
      if (!parsed || typeof parsed !== 'object' || !(Number(parsed.budgetTokens) > 0)) return null;
      return { ...parsed, persisted: true };
    } catch {
      return null;
    }
  }

  /** 写入指定会话的最新上下文预算快照（有界 64 条 LRU + 持久化 sidecar + 向后兼容 __lastBudget）。 */
  recordSessionBudget(sessionId, budgetSnap) {
    const sid = String(sessionId || '').trim();
    if (!sid || !budgetSnap || typeof budgetSnap !== 'object') return null;
    const snapWithAt = budgetSnap.at ? budgetSnap : { ...budgetSnap, at: new Date().toISOString() };
    if (!(this.__sessionBudgets instanceof Map)) this.__sessionBudgets = new Map();
    if (this.__sessionBudgets.has(sid)) this.__sessionBudgets.delete(sid);
    this.__sessionBudgets.set(sid, snapWithAt);
    const maxEntries = Number(this.__maxSessionBudgets) > 0 ? Number(this.__maxSessionBudgets) : 64;
    while (this.__sessionBudgets.size > maxEntries) {
      const oldestKey = this.__sessionBudgets.keys().next().value;
      if (oldestKey === undefined) break;
      this.__sessionBudgets.delete(oldestKey);
    }
    this.__lastBudget = snapWithAt;
    this.__budgetSession = sid;
    this.persistSessionBudget(sid, snapWithAt);
    return snapWithAt;
  }

  /** 按 sessionId 读取最近一次上下文预算快照（内存 LRU → 持久化 sidecar → __lastBudget）。 */
  getSessionBudget(sessionId) {
    const sid = String(sessionId || '').trim();
    if (!sid) return null;
    if (this.__sessionBudgets instanceof Map && this.__sessionBudgets.has(sid)) {
      return this.__sessionBudgets.get(sid);
    }
    if (this.__lastBudget && this.__budgetSession === sid) {
      return this.__lastBudget;
    }
    const persisted = this.loadPersistedSessionBudget(sid);
    if (persisted) {
      if (!(this.__sessionBudgets instanceof Map)) this.__sessionBudgets = new Map();
      this.__sessionBudgets.set(sid, persisted);
      return persisted;
    }
    return null;
  }

  /** 记录压缩跳过原因并计算指数退避冷却（修复 loop.mjs:3008 静默吞错）。 */
  recordCompactSkipBackoff(sessionId, reason, details = {}) {
    const sid = String(sessionId || '').trim();
    if (!sid) return null;
    if (!(this.__compactBackoff instanceof Map)) this.__compactBackoff = new Map();
    const prev = this.__compactBackoff.get(sid) || { consecutiveFailures: 0, lastSkipReason: null };
    const consecutiveFailures = (Number(prev.consecutiveFailures) || 0) + 1;
    const cooldownMs = Math.min(COMPACT_BACKOFF_MAX_MS, COMPACT_BACKOFF_BASE_MS * Math.pow(2, Math.min(4, consecutiveFailures - 1)));
    const cooldownSteps = Math.min(12, 2 * consecutiveFailures);
    const now = Date.now();
    const next = {
      consecutiveFailures,
      lastSkipReason: String(reason || 'compact_not_applied'),
      reasonChanged: prev.lastSkipReason !== String(reason || 'compact_not_applied'),
      lastFailedAt: now,
      cooldownMs,
      cooldownUntilMs: now + cooldownMs,
      cooldownSteps,
      details: details || null,
    };
    this.__compactBackoff.delete(sid);
    this.__compactBackoff.set(sid, next);
    if (this.__compactBackoff.size>256) this.__compactBackoff.delete(this.__compactBackoff.keys().next().value);
    return next;
  }

  clearCompactBackoff(sessionId) {
    const sid = String(sessionId || '').trim();
    if (!sid || !(this.__compactBackoff instanceof Map)) return;
    this.__compactBackoff.delete(sid);
  }

  getCompactBackoff(sessionId) {
    const sid = String(sessionId || '').trim();
    if (!sid || !(this.__compactBackoff instanceof Map)) return null;
    const st = this.__compactBackoff.get(sid);
    if (!st) return null;
    if (Date.now() >= st.cooldownUntilMs) {
      if(Date.now()-st.cooldownUntilMs>COMPACT_BACKOFF_MAX_MS)this.__compactBackoff.delete(sid);
      return null;
    }
    return st;
  }

  /** 获取指定会话最近一次真实供应商 usage 读数（缺失严格保持 null，绝不填 0）。 */
  getSessionProviderUsage(sessionId) {
    const sid = String(sessionId || '').trim();
    const rec = (sid && this.__sessionProviderUsage instanceof Map) ? this.__sessionProviderUsage.get(sid) : null;
    if (!rec) {
      return {
        lastProviderInputTokens: null,
        lastProviderCacheReadTokens: null,
        lastProviderCacheHitRatio: null,
        updatedAt: null,
        step: null,
        turnId: null,
      };
    }
    return { ...rec };
  }

  /** 获取指定会话已激活的工具组集合（tiered 分层按需工具路由，会话隔离）。 */
  getSessionActivatedToolGroups(sessionId) {
    const sid = String(sessionId || '').trim() || 'default';
    if (!(this.__sessionActivatedToolGroups instanceof Map)) {
      this.__sessionActivatedToolGroups = new Map();
    }
    let set = this.__sessionActivatedToolGroups.get(sid);
    if (!set) {
      set = new Set(['core']);
      this.#setBoundedMap(this.__sessionActivatedToolGroups, sid, set, this.__maxSessionActivatedToolGroups || 256);
    }
    return set;
  }

  /** 为指定会话激活一个扩展工具组（下一轮 schema 动态可见，触发 toolSchemaVersionChanged）。 */
  activateSessionToolGroup(sessionId, group) {
    const g = String(group || '').trim().toLowerCase();
    if (!g) return false;
    const set = this.getSessionActivatedToolGroups(sessionId);
    set.add(g);
    this.#setBoundedMap(this.__sessionActivatedToolGroups, String(sessionId || '').trim() || 'default', set, this.__maxSessionActivatedToolGroups || 256);
    return true;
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

  getFocusState(sessionId) {
    const sid = String(sessionId || '').trim();
    return sid ? loadFocusState(this.store, sid) : null;
  }

  updateFocusState(sessionId, patch = {}) {
    const sid = String(sessionId || '').trim();
    if (!sid) return { ok: false, error: '缺少 sessionId' };
    const cur = loadFocusState(this.store, sid);
    const next = patchFocusState(cur, patch, { workspaceRoot: (this.config && this.config.workspaceRoot) || '' });
    return saveFocusState(this.store, sid, next, { readonly: readonlyEnabled() });
  }

  pinFocusItem(sessionId, opts = {}) {
    const sid = String(sessionId || '').trim();
    if (!sid) return { ok: false, error: '缺少 sessionId' };
    const cur = loadFocusState(this.store, sid);
    const res = applyPinToFocusState(cur, { ...opts, workspaceRoot: (this.config && this.config.workspaceRoot) || '' });
    if (!res.ok) return res;
    const saved = saveFocusState(this.store, sid, res.state, { readonly: readonlyEnabled() });
    return { ...res, persisted: saved.persisted, state: saved.state };
  }

  unpinFocusItem(sessionId, pinId) {
    const sid = String(sessionId || '').trim();
    if (!sid) return { ok: false, error: '缺少 sessionId' };
    const cur = loadFocusState(this.store, sid);
    const res = removePinFromFocusState(cur, pinId);
    if (!res.ok) return res;
    const saved = saveFocusState(this.store, sid, res.state, { readonly: readonlyEnabled() });
    return { ...res, persisted: saved.persisted, state: saved.state };
  }

  listCompileManifests(sessionId, opts = {}) {
    const sid = String(sessionId || '').trim();
    if (!sid) return [];
    return listCompileManifests(this.store, sid, opts);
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
    const p = this.personaText();
    const wantDynamic = Boolean(opts && opts.computeEphemeralTail);
    const selfEnv = {
      at: (opts && opts.frozenAt instanceof Date) ? opts.frozenAt : new Date(),
      sessionId,
      gapMinutes: Number.isFinite(this.__idleMs) ? Math.round(this.__idleMs / 60000) : undefined,
      lastNote: this.__lastNote,
    };
    const { staticText: selfSkeleton, liveText: selfLive } = splitStaticAndLiveSelf(
      this.__selfLayer,
      selfEnv,
      wantDynamic
    );

    // Slot ① persona：静态 SELF 骨架 + 人格 / 长期约定 + 静态 Preset 前缀（严禁实时时间戳/gapMinutes/动态水位，永不剪裁）
    const personaParts = [];
    if (selfSkeleton) personaParts.push('===== 自我层（SELF） =====\n' + selfSkeleton);
    if (p) personaParts.push('===== 人格 / 长期约定 =====' + p);
    const presetPrefix = opts && opts.preset && typeof opts.preset.systemPrefix === 'string'
      ? opts.preset.systemPrefix.trim()
      : '';
    if (presetPrefix) personaParts.push(presetPrefix);
    const slotPersona = personaParts.join('\n\n');

    // Slot ② manual：基础行为协议 + 运行态版本/源码自知 + 工具清单 + 折叠回查协议 + 按需 PTC 极简指引（仅开启时） + 时间连续性协议（随工具集慢变，永不剪裁）
    const base = '你是一个持续存在的 agent。你拥有长期会话记忆，每一步都会被记录。' +
      '需要调用工具时直接调用；不需要时直接用中文回答。';
    const rtInfo = this.__runtimeInfo || globalThis.__agentSoulRuntimeInfo || DEFAULT_RUNTIME_INFO;
    const runtimeLine = `\n\nAgentSoul runtime v${rtInfo.version || 'unknown'} · source=${rtInfo.sourceDir || ''}`;
    const reg = (opts && opts.tools) || this.tools;
    const isTieredMode = normalizeToolLoadMode(opts && opts.toolLoadMode) === 'tiered';
    const visibleNames = Array.isArray(opts && opts.visibleToolNames)
      ? opts.visibleToolNames
      : (reg && reg.tools && reg.tools.size ? [...reg.tools.keys()] : []);
    const toolLine = visibleNames.length
      ? '\n\n可用工具：' + [...new Set(visibleNames)].sort().join('、')
        + (isTieredMode ? '\n（分层工具模式：扩展工具组按需通过 tool_activate_group 激活）' : '')
      : '\n\n当前没有注册任何工具。';
    const toolLogNote = reg && reg.tools && reg.tools.has('tool_log_read')
      ? '\n\n' + TOOL_LOG_READ_MANUAL_NOTE
      : '';
    const ptcEnabledInSession = Boolean(
      opts && opts.preset && opts.preset.ptc && opts.preset.ptc.enabled === true
      && !opts.preset.readonly
      && reg && reg.tools && reg.tools.has('soul_ptc_exec')
    );
    const ptcManualNote = ptcEnabledInSession ? '\n\n' + PTC_ON_DEMAND_MANUAL_NOTE : '';
    const slotManual = base + runtimeLine + toolLine + toolLogNote + ptcManualNote + '\n\n' + TIME_AWARENESS_MANUAL_NOTE;

    // Slot ③ index：慢变会话索引 / 调用方给的规则上下文（严禁实时时钟/水位/记忆召回）
    const indexParts = [];
    if (opts && opts.sessionIndex && String(opts.sessionIndex).trim()) {
      indexParts.push(String(opts.sessionIndex).trim());
    }
    // ★ 包尾改造：HMM 活跃链（记忆召回）与问答状态会随话题、随问答变化 ——
    //   放在 ③ 里一变就让 system 起的整段前缀失效，所以一律交给包尾（tailSections），每次请求重新生成。
    const tailSections = [];
    try {
      const disp = this.__hmmDispatcher;
      if (disp && typeof disp.getLoadedChainBlock === 'function') {
        const slot = typeof disp.getLoadedChainEvidence === 'function' ? disp.getLoadedChainEvidence(sessionId) : null;
        const chainBlock = String(slot?.text ?? disp.getLoadedChainBlock(sessionId) ?? '').trim();
        if (chainBlock) tailSections.push({ id: 'hmm-chain', text: chainBlock,
          ...(slot?.ptr ? {ptr:slot.ptr, sourceId:slot.sourceId} : {}) });
      }
    } catch { /* ignore */ }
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
              const b = this.getSessionBudget(sessionId);
              if (b) {
                return estimateTokens(p) + b.keptTokens + estimateTokens((b.frames && b.frames[0] && b.frames[0].type === 'summary') ? b.frames[0].text : '');
              }
              return usedTokens ? usedTokens(this.store, sessionId, p) : undefined;
            })(),
            windowTokens: effWin.contextWindow
              || (this.config && this.config.context && this.config.context.windowTokens)
              || 1048576,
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
    const baseTools = (turnOpts && turnOpts.tools) || this.tools;
    let companion=null;
    if(turnOpts?.profile==='companion'){
      const profile=typeof this.llm?.resolveProfile==='function'
        ? this.llm.resolveProfile({...turnOpts.llmCall,...(turnOpts.provider?{provider:turnOpts.provider}:{}),
            ...(turnOpts.model?{model:turnOpts.model}:{})}) : this.llm;
      companion=resolveCompanionTurnProfile({config:this.config,baseTools,effectiveProfile:profile,turnOpts});
      const {temperature,maxTokens,reasoningEffort}=companion.llmParams;
      turnOpts={...turnOpts,maxSteps:companion.maxSteps,reasoningEffort,
        llmCall:{...turnOpts.llmCall,temperature,maxTokens,reasoningEffort}};
    }
    const privateCompanion=Boolean(companion&&!companion.inheritMainPersona);
    const waitForDelegation=companion?.toolPolicy==='delegate-only';
    const activeTools=companion?.tools||baseTools;
    const toolLoadMode = companion?'full':resolveToolLoadMode(turnOpts, this.config);
    const sessionActiveToolGroups = this.getSessionActivatedToolGroups(sessionId);
    const listTurnToolGroups = () => {
      if (activeTools && typeof activeTools.listToolGroups === 'function') {
        return activeTools.listToolGroups({ activeGroups: sessionActiveToolGroups });
      }
      if (activeTools && activeTools.tools instanceof Map) {
        return listToolGroupsFromSpecsOrMap(activeTools.tools, { activeGroups: sessionActiveToolGroups });
      }
      const specs = activeTools && typeof activeTools.specs === 'function' ? activeTools.specs() : [];
      return listToolGroupsFromSpecsOrMap(specs, { activeGroups: sessionActiveToolGroups });
    };
    const activateTurnToolGroup = (group) => this.activateSessionToolGroup(sessionId, group);
    const baseLlmCallOpts = (turnOpts && turnOpts.llmCall) || {};
    const isContextCurrent = typeof baseLlmCallOpts.isContextCurrent === 'function'
      ? baseLlmCallOpts.isContextCurrent : null;
    const currentTurnId = (turnOpts && typeof turnOpts.turnId === 'string' && turnOpts.turnId.trim())
      ? turnOpts.turnId.trim()
      : ('turn_' + Date.now().toString(36) + '_' + crypto.randomBytes(4).toString('hex'));
    // ★ Wave 6 可选 Harness 内核集成（未传入时保持默认行为 100% 不变）
    const activeRunId = (turnOpts && typeof turnOpts.runId === 'string' && turnOpts.runId.trim())
      ? turnOpts.runId.trim()
      : null;
    const taskRunManager = (turnOpts && turnOpts.taskRunManager) || null;
    const trackedRun = (
      taskRunManager
      && activeRunId
      && taskRunManager.store
      && typeof taskRunManager.store.getRun === 'function'
    ) ? taskRunManager.store.getRun(activeRunId) : null;
    const hasTrackedRun = Boolean(trackedRun);
    const turnSecurityContext = resolveTurnSecurityContext({
      sessionId,
      turnOpts,
      preset: (turnOpts && turnOpts.preset) || null,
    });
    const suppliedToolExecutor = (turnOpts && turnOpts.toolExecutor) instanceof ToolExecutor;
    const executionToolExecutor = suppliedToolExecutor
      ? turnOpts.toolExecutor
      : new ToolExecutor({
        runStore: hasTrackedRun ? taskRunManager.store : null,
        defaultTimeoutMs: Number(activeTools?.defaultTimeoutMs) > 0 ? Number(activeTools.defaultTimeoutMs) : 300_000,
        policy: {
          allowedEffects: ['read', 'write', 'exec', 'network', 'destructive'],
          requireApprovalEffects: [], allowUnknown: true, allowWrite: true, allowExec: true,
          allowNetwork: true, allowDestructive: true, maxConcurrency: 8,
        },
      });
    if (!(turnOpts && turnOpts.toolExecutor) && activeTools?.tools && typeof activeTools.tools.entries === 'function') {
      for (const [toolName, toolDef] of activeTools.tools.entries()) {
        if (!toolDef || (typeof toolDef.handler !== 'function' && typeof toolDef.execute !== 'function')) continue;
        try {
          executionToolExecutor.register({
            ...toolDef,
            name: toolName,
            handler: (args, executionCtx) => activeTools.execute(toolName, args, {
              ...executionCtx,
              ...turnSecurityContext,
              activeTools: executionCtx.activeTools || activeTools,
              turnTools: executionCtx.turnTools || activeTools,
              toolPolicy: turnOpts.toolPolicy || activeTools.defaultPolicy || DEFAULT_POLICY,
            }),
          });
        } catch (error) {
          if (!String(error?.message || '').includes('duplicate tool registration')) throw error;
        }
      }
    }
    if (toolLoadMode === 'tiered' && !executionToolExecutor.getTool(TOOL_ACTIVATE_GROUP_NAME)) {
      const activatorDef = createToolActivateGroupDef(activeTools);
      try {
        executionToolExecutor.register({
          ...activatorDef,
          handler: (args, executionCtx) => activatorDef.handler(args, {
            ...executionCtx,
            turnTools: activeTools,
            listToolGroups: listTurnToolGroups,
            activateToolGroup: activateTurnToolGroup,
            toolLoadMode,
          }),
        });
      } catch (error) {
        if (!String(error?.message || '').includes('duplicate tool registration')) throw error;
      }
    }
    const activeWatchdog = (turnOpts && turnOpts.watchdog === true)
      ? createTaskWatchdog({ runId: activeRunId || sessionId })
      : ((turnOpts && turnOpts.watchdog && typeof turnOpts.watchdog === 'object') ? turnOpts.watchdog : null);
    // ★ Wave 6 P1-2：默认始终应用 fail-closed ToolPolicy（未传 turnOpts.toolPolicy 时使用 DEFAULT_POLICY）
    const activeToolPolicy = (turnOpts && turnOpts.toolPolicy && typeof turnOpts.toolPolicy === 'object')
      ? turnOpts.toolPolicy
      : ((activeTools && activeTools.defaultPolicy) || DEFAULT_POLICY);
    const activeProjectHooks = (turnOpts && turnOpts.projectHooks && typeof turnOpts.projectHooks.runEvent === 'function')
      ? turnOpts.projectHooks
      : null;
    const effectiveWorkspace = (turnOpts && typeof turnOpts.workspace === 'string' && turnOpts.workspace.trim())
      ? turnOpts.workspace.trim()
      : null;
    const workspaceHash = (turnOpts && typeof turnOpts.workspaceHash === 'string') ? turnOpts.workspaceHash : '';
    const pendingWatchdogHints = [];
    // ★ 同轮思考临时透传缓存（Design §6.4）：严格仅存于本次 turn() 局部内存栈帧，
    //   绝不写进 frames.jsonl / Domain 5 / 任何记忆索引；回合结束无论何种路径一律清空！
    const turnThinkingMap = new Map();
    let thinkingProfileKey = '';
    const toolLogClient = (turnOpts && turnOpts.toolLogClient) || this.__toolLogClient || getActiveToolLogClient();
    const resolveLifecycleActive = typeof (turnOpts && turnOpts.isLifecycleActive) === 'function'
      ? (k) => Boolean(turnOpts.isLifecycleActive(k))
      : (k) => this.isLifecycleActive(k);
    const callerSignal = (turnOpts && turnOpts.signal) || baseLlmCallOpts.signal || null;
    const runSignal = hasTrackedRun
      ? ((trackedRun.status === 'cancelled' || trackedRun.status === 'paused')
          ? AbortSignal.abort(`run_${trackedRun.status}`)
          : (typeof taskRunManager.getSignal === 'function' ? taskRunManager.getSignal(activeRunId) : null))
      : null;
    const initSignal = (callerSignal && runSignal && callerSignal !== runSignal && typeof AbortSignal.any === 'function')
      ? AbortSignal.any([callerSignal, runSignal])
      : (callerSignal || runSignal || null);

    const resolveEffectiveStepCall = () => {
      const savedModelCfg = this.__sessionModelConfigs.get(sessionId) || {};
      const stepProvider = (turnOpts && turnOpts.provider) || baseLlmCallOpts.provider || savedModelCfg.provider || undefined;
      const stepModel = (turnOpts && turnOpts.model) || baseLlmCallOpts.model || savedModelCfg.model || undefined;
      const stepRawEffort = (turnOpts && turnOpts.reasoningEffort !== undefined)
        ? turnOpts.reasoningEffort
        : (baseLlmCallOpts.reasoningEffort !== undefined ? baseLlmCallOpts.reasoningEffort : savedModelCfg.reasoningEffort);
      const stepEffort = stepRawEffort !== undefined && stepRawEffort !== '' ? normalizeReasoningEffort(stepRawEffort) : undefined;
      const sig = initSignal;
      const merged = {
        ...baseLlmCallOpts,
        ...(stepProvider ? { provider: stepProvider } : {}),
        ...(stepModel ? { model: stepModel } : {}),
        ...(stepEffort ? { reasoningEffort: stepEffort } : {}),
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

    const budget = resolveStepBudget(turnOpts, this.config);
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
    let turnToolCount = 0;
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

    const prepareToolArtifact = async (call, r, { durationMs, parallel = false, batchSize = 1, callOrdinal = 0, execKey = null }) => {
      const ok = Boolean(r && r.ok);
      let content = ok ? String(r.content ?? '') : formatFailedToolContent(r);
      if (ok && !content.trim() && r && typeof r === 'object') {
        const fallbackObj = (r.rawResult && typeof r.rawResult === 'object') ? r.rawResult : r;
        if (typeof fallbackObj.content === 'string' && fallbackObj.content.trim()) {
          content = fallbackObj.content;
        } else if (typeof fallbackObj.note === 'string' && fallbackObj.note.trim()) {
          content = fallbackObj.note.trim();
        } else {
          try {
            const serialized = JSON.stringify(fallbackObj);
            if (serialized && serialized !== '{}' && serialized !== 'null') content = serialized;
          } catch { /* ignore */ }
        }
      }
      const fullLength = content.length;
      const truncated = fullLength > TOOL_RESULT_PREVIEW_CHARS;
      const preview = truncated ? content.slice(0, TOOL_RESULT_PREVIEW_CHARS) : content;
      const outputRef = buildToolOutputRef(sessionId, call.id);
      const safeDurationMs = Math.max(0, Math.round(Number(durationMs) || 0));

      const toolDef = activeTools && activeTools.tools && typeof activeTools.tools.get === 'function'
        ? activeTools.tools.get(call.name)
        : null;
      if (!suppliedToolExecutor && !executionToolExecutor.getTool(call.name) && activeTools && typeof activeTools.execute === 'function') {
        try {
          executionToolExecutor.register({
            ...(toolDef || {}),
            name: call.name,
            handler: (args, executionCtx) => activeTools.execute(call.name, args, {
              ...executionCtx,
              ...turnSecurityContext,
              activeTools: executionCtx.activeTools || activeTools,
              turnTools: executionCtx.turnTools || activeTools,
              toolPolicy: activeToolPolicy,
            }),
          });
        } catch (regErr) {
          if (!String(regErr?.message || '').includes('duplicate tool registration')) throw regErr;
        }
      }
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

      // 1. 写入 Domain 5 滚动分卷库（Rust Kernel / 纯 Node 单测极简内存桩），携带稳定复合执行键防跨轮同名 callId 覆写
      //    ★ v4.2.9 持久性门闩：仅当 putReceipt?.durable === true 时才允许折叠为 [TOOL_REF] / [FOLDED_ARG]；
      //      落到 durable:false 内存桩时保留裁剪后的内联内容并标注非持久状态，绝不生成重启即失效的死指针。
      let toolPtr = null;
      let toolPtrDurable = false;
      let shardId = null;
      let rolledNewShard = false;
      let storageCallId = null;
      const rawProviderCallId = String(call.id ?? '');
      try {
        const putReceipt = await toolLogClient.put({
          sessionId,
          ...(activeRunId ? { runId: activeRunId } : {}),
          turnId: currentTurnId,
          step: steps,
          callId: call.id,
          providerCallId: rawProviderCallId,
          callOrdinal,
          attempt: 1,
          ...(execKey ? { execKey } : {}),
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
          toolPtrDurable = putReceipt.durable === true;
          shardId = putReceipt.shardId || null;
          rolledNewShard = Boolean(putReceipt.rolledNewShard);
          storageCallId = putReceipt.storageCallId || (tryParseToolPtr(toolPtr)?.callId) || null;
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
        const parentKeyForChildren = storageCallId || call.id;
        for (let ci = 0; ci < ptcChildren.length; ci++) {
          const ch = ptcChildren[ci];
          if (!ch || typeof ch !== 'object') continue;
          try {
            const childCallId = String(ch.callId || `${call.id}_child_${ci + 1}`);
            await toolLogClient.put({
              sessionId,
              ...(activeRunId ? { runId: activeRunId } : {}),
              turnId: currentTurnId,
              step: steps,
              callId: childCallId,
              providerCallId: String(ch.providerCallId || childCallId),
              callOrdinal: ci + 1,
              parentCallId: parentKeyForChildren,
              parentStorageCallId: parentKeyForChildren,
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
      const pointerText = (toolPtr && toolPtrDurable)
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

      const folded = Boolean(toolPtr && toolPtrDurable) && shouldFoldToolOutput(content, pointerText, { foldPolicy, batchSize });
      const argFold = (toolPtr && toolPtrDurable)
        ? foldToolCallArgs(call.args, { digest: digestSpec }, toolPtr)
        : { foldedArgs: call.args, didFold: false, foldedKeys: [], savedChars: 0 };

      const lcMeta = (r && r.lifecycle) || null;
      const lockedArgs = (lcMeta && toolPtr && toolPtrDurable && Array.isArray(lcMeta.lockedArgKeys) && lcMeta.lockedArgKeys.length)
        ? foldToolCallArgs(call.args, { digest: digestSpec }, toolPtr, { lockedArgKeys: lcMeta.lockedArgKeys }).foldedArgs
        : (lcMeta ? call.args : null);
      const supersedeKey = (r && r.supersedeKey) || null;

      this.recordToolOutput({
        sessionId,
        callId: call.id,
        execKey,
        callOrdinal,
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
        turnId: currentTurnId,
        step: steps,
      });

      const callFramePayload = {
        callId: call.id,
        name: call.name,
        turnId: currentTurnId,
        step: steps,
        ...(toolPtr ? { toolPtr } : {}),
        ...(!toolPtrDurable ? { toolLogDurable: false } : {}),
        args: argFold.didFold ? argFold.foldedArgs : call.args,
        ...(argFold.didFold ? { foldedArgs: argFold.foldedArgs, argsFolded: true, argSavedChars: argFold.savedChars } : {}),
        ...(lcMeta ? {
          lifecycleKey: lcMeta.key,
          lifecycleScope: lcMeta.scope,
          ...(lockedArgs ? { lockedArgs } : {}),
        } : {}),
      };

      const keepInlineForLifecycle = Boolean(lcMeta && (lcMeta.scope === 'result' || lcMeta.scope === 'both'));
      const nonDurableInline = !toolPtrDurable ? clipNonDurableInlineContent(content) : content;
      const contextFolded = Boolean(folded && !keepInlineForLifecycle);
      const previewTruncated = Boolean(truncated);
      const frameContent = contextFolded ? pointerText : nonDurableInline;
      const pinRegForArt = this.getSessionPinRegistry(sessionId);
      const isPinnedForArt = Boolean(pinRegForArt && pinRegForArt.isPinned({ ptr: toolPtr || '', filePath: call.args?.path || call.args?.filePath || '' }));
      const resultFramePayload = {
        callId: call.id,
        name: call.name,
        turnId: currentTurnId,
        step: steps,
        ok,
        ...(toolPtr ? { toolPtr } : {}),
        ...(!toolPtrDurable ? { toolLogDurable: false, toolLogStorageState: 'non-durable-inline' } : {}),
        folded,
        contextFolded,
        previewTruncated,
        ...(isPinnedForArt ? { pinned: true } : {}),
        foldPolicy,
        ...(pointerText ? { pointerText } : {}),
        ...(digestInfo.summary ? { digestSummary: digestInfo.summary } : {}),
        // 动态长度判定 + 持久性门闩：仅 durable:true 且原文长于指针时存轻量指针；durable:false 保留裁剪后内联内容
        content: frameContent,
        ...(contextFolded ? {} : { inlineContent: nonDurableInline }),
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
        previewTruncated,
        contextFolded,
        ...(isPinnedForArt ? { pinned: true } : {}),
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
    // 在触发压缩检查点或预算裁剪时按普通历史正常压缩
    const pluginHost = this.__pluginHost || globalThis.__pluginHost || null;
    const continuitySvc = this.__dejavuContinuity
      || (pluginHost && typeof pluginHost.getService === 'function'
        ? pluginHost.getService('dejavuContinuity')
        : null);
    if (!privateCompanion && continuitySvc && typeof continuitySvc.consume === 'function' && sessionId) {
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
      failOpenSteps();
      emitFocus({ phase: 'idle', tool: null, label: '回合已中止' });
      try {
        this.store.append(sessionId, FRAME.EVENT, {
          kind: 'turn-aborted',
          turnId: currentTurnId,
          step: steps,
          stage,
          reason,
          terminationClass: reason==='post_draw_deadline' ? 'post-draw-tail'
            : reason==='turn_budget_exceeded' ? 'budget-exceeded'
              : /timeout|deadline/i.test(reason) ? 'timeout' : 'cancelled',
        });
      } catch { /* ignore */ }
      emit({ kind: 'aborted', type: 'aborted', sessionId, step: steps, maxSteps, stage, reason });
      return {
        text: partialText || lastText,
        steps,
        maxSteps,
        aborted: true,
        reason,
      };
    };

    let lastBuildPrepared = null;
    const callLlmWithAbort = (messages, specs, onDelta, runtimeTail = null) => {
      // ★ 包尾随单次调用的 callOpts 走（messages 永远只是正文）：LlmClient 在报文组装时把它接在最后，
      //   chatRetry 的每次重试、400 降级重发都用同一份正文 + 同一份包尾，包尾始终在最后。
      const callOpts = runtimeTail ? { ...(llmCallOpts || {}), runtimeTail } : llmCallOpts;
      const outboundMessages = (turnOpts && turnOpts.stripImages === true && Array.isArray(messages))
        ? messages.map((m) => {
            if (!m || !Array.isArray(m.content)) return m;
            const textParts = m.content.filter((b) => b && b.type !== 'image' && b.type !== 'image_url');
            if (textParts.length === m.content.length) return m;
            const joined = textParts
              .map((b) => (b && b.type === 'text' ? String(b.text || '') : ''))
              .filter(Boolean)
              .join('\n')
              .trim();
            return { ...m, content: joined || '[图片]' };
          })
        : messages;
      const llmPromise = Promise.resolve().then(() => {
        if (signal?.aborted || (isContextCurrent && !isContextCurrent())) {
          throw Object.assign(new Error('turn aborted'), { name: 'AbortError', __turnAborted: true });
        }
        return this.llm.chatRetry(repairToolMessageProtocol(outboundMessages), specs, onDelta, 3, callOpts);
      });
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

    const explicitTurnBudget = Number(turnOpts && turnOpts.maxTokens) > 0 ? Number(turnOpts.maxTokens) : null;
    const resolveLiveCtxParams = () => {
      const ctxCfg = (this.config && this.config.context) || {};
      const maxFramesCfg = Number(ctxCfg.maxFrames) > 0 ? Math.floor(Number(ctxCfg.maxFrames)) : 60;
      const explicitCfgBudget = Number(ctxCfg.maxTokens) > 0 ? Math.floor(Number(ctxCfg.maxTokens)) : null;
      const checkpointBaseCfg = (ctxCfg.checkpoint && typeof ctxCfg.checkpoint === 'object') ? ctxCfg.checkpoint : {};
      const keepTailCfg = Number(turnOpts && turnOpts.keepTailFrames) > 0
        ? Math.floor(Number(turnOpts.keepTailFrames))
        : (Number(ctxCfg.keepTailFrames) > 0 ? Math.floor(Number(ctxCfg.keepTailFrames)) : 12);
      const keepRawTailCfg = (turnOpts && turnOpts.keepRawTail !== undefined)
        ? Number(turnOpts.keepRawTail)
        : (ctxCfg.keepRawTail !== undefined ? Number(ctxCfg.keepRawTail) : 6);
      const foldToolCharsCfg = (turnOpts && turnOpts.foldToolChars !== undefined)
        ? Number(turnOpts.foldToolChars)
        : (ctxCfg.foldToolChars !== undefined ? Number(ctxCfg.foldToolChars) : 2400);
      const presetCompaction = (turnOpts && turnOpts.preset && turnOpts.preset.compaction && typeof turnOpts.preset.compaction === 'object')
        ? turnOpts.preset.compaction
        : null;
      const watermarkRatioCfg = (turnOpts && turnOpts.compactWatermarkRatio !== undefined)
        ? Number(turnOpts.compactWatermarkRatio)
        : (presetCompaction && Number.isFinite(Number(presetCompaction.watermarkRatio))
          ? Number(presetCompaction.watermarkRatio)
          : (ctxCfg.compactWatermarkRatio !== undefined ? Number(ctxCfg.compactWatermarkRatio) : 0.72));
      const compactRatioCfg = (turnOpts && turnOpts.compactRatio !== undefined)
        ? Number(turnOpts.compactRatio)
        : (presetCompaction && Number.isFinite(Number(presetCompaction.compactRatio))
          ? Number(presetCompaction.compactRatio)
          : (ctxCfg.compactRatio !== undefined ? Number(ctxCfg.compactRatio) : 0.50));
      const prefixCacheModeCfg = (turnOpts && turnOpts.prefixCacheMode)
        || ctxCfg.prefixCacheMode
        || 'cache-aware-turn-fold';
      const turnFoldPressureCharsCfg = (turnOpts && turnOpts.turnFoldPressureChars !== undefined)
        ? Number(turnOpts.turnFoldPressureChars)
        : (ctxCfg.turnFoldPressureChars !== undefined ? Number(ctxCfg.turnFoldPressureChars) : 65536);
      const stepMaskBatchStrideCfg = (turnOpts && turnOpts.stepMaskBatchStride !== undefined)
        ? Number(turnOpts.stepMaskBatchStride)
        : (ctxCfg.stepMaskBatchStride !== undefined ? Number(ctxCfg.stepMaskBatchStride) : 3);
      const stepMaskEnabledCfg = (turnOpts && turnOpts.stepMaskEnabled !== undefined)
        ? Boolean(turnOpts.stepMaskEnabled)
        : (ctxCfg.stepMaskEnabled !== undefined ? Boolean(ctxCfg.stepMaskEnabled) : true);
      const stepMaskKeepStepsCfg = (turnOpts && turnOpts.stepMaskKeepSteps !== undefined)
        ? Number(turnOpts.stepMaskKeepSteps)
        : (ctxCfg.stepMaskKeepSteps !== undefined ? Number(ctxCfg.stepMaskKeepSteps) : 3);
      const stepMaskMinCharsCfg = (turnOpts && turnOpts.stepMaskMinChars !== undefined)
        ? Number(turnOpts.stepMaskMinChars)
        : (ctxCfg.stepMaskMinChars !== undefined ? Number(ctxCfg.stepMaskMinChars) : 1200);
      const stepMaskPressureCharsCfg = (turnOpts && turnOpts.stepMaskPressureChars !== undefined)
        ? Number(turnOpts.stepMaskPressureChars)
        : (ctxCfg.stepMaskPressureChars !== undefined ? Number(ctxCfg.stepMaskPressureChars) : 96000);
      const foldingModeCfg = (turnOpts && turnOpts.foldingMode)
        || ctxCfg.foldingMode
        || (prefixCacheModeCfg === 'turn-fold' || prefixCacheModeCfg === 'sliding-fold' || prefixCacheModeCfg === 'sticky-epoch'
          ? 'fixed'
          : 'adaptive');
      const greenRatioCfg = (turnOpts && turnOpts.greenRatio !== undefined)
        ? Number(turnOpts.greenRatio)
        : (ctxCfg.greenRatio !== undefined ? Number(ctxCfg.greenRatio) : 0.30);
      const yellowRatioCfg = (turnOpts && turnOpts.yellowRatio !== undefined)
        ? Number(turnOpts.yellowRatio)
        : (ctxCfg.yellowRatio !== undefined ? Number(ctxCfg.yellowRatio) : 0.60);
      const stickyImagesUntilEpochCfg = (turnOpts && turnOpts.stickyImagesUntilEpoch !== undefined)
        ? Boolean(turnOpts.stickyImagesUntilEpoch)
        : (ctxCfg.stickyImagesUntilEpoch !== undefined ? Boolean(ctxCfg.stickyImagesUntilEpoch) : true);
      return {
        ctxCfg,
        maxFramesCfg,
        explicitCfgBudget,
        checkpointBaseCfg,
        keepTailCfg,
        keepRawTailCfg,
        foldToolCharsCfg,
        watermarkRatioCfg,
        compactRatioCfg,
        prefixCacheModeCfg,
        turnFoldPressureCharsCfg,
        stepMaskBatchStrideCfg,
        stepMaskEnabledCfg,
        stepMaskKeepStepsCfg,
        stepMaskMinCharsCfg,
        stepMaskPressureCharsCfg,
        foldingModeCfg,
        greenRatioCfg,
        yellowRatioCfg,
        stickyImagesUntilEpochCfg,
      };
    };
    let {
      ctxCfg,
      maxFramesCfg,
      explicitCfgBudget,
      checkpointBaseCfg,
      keepTailCfg,
      keepRawTailCfg,
      foldToolCharsCfg,
      watermarkRatioCfg,
      compactRatioCfg,
      prefixCacheModeCfg,
      turnFoldPressureCharsCfg,
      stepMaskBatchStrideCfg,
      stepMaskEnabledCfg,
      stepMaskKeepStepsCfg,
      stepMaskMinCharsCfg,
      stepMaskPressureCharsCfg,
      foldingModeCfg,
      greenRatioCfg,
      yellowRatioCfg,
      stickyImagesUntilEpochCfg,
    } = resolveLiveCtxParams();
    // ★ v4.0：开启本回合独立工具输出隔离桶 + 绑定会话级 pin 注册表与抖动自愈反馈状态
    this.beginActiveTurnOutputs(currentTurnId);
    const turnPinRegistry = this.getSessionPinRegistry(sessionId);
    const sessionCommittedMasked = this.getSessionCommittedMaskedKeys(sessionId);
    const foldingFeedbackState = createFoldingFeedbackState();
    foldingFeedbackState.committedMaskedKeys = sessionCommittedMasked;
    if (!this.__tokenCalibrator) this.__tokenCalibrator = createTokenUsageCalibrator();
    let prevStepMessages = null;
    let prevStepBudget = null;
    // 自动换气步间冷却：非 model-switch 刚自动压缩过后，至少间隔 3 步或新增历史 >= 8000 tokens 才允许再次自动压缩
    let lastAutoCompactStep = -Infinity;
    let lastAutoCompactHistoryTokens = 0;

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
    const frozenEphemeralTail = privateCompanion ? '' : this.#buildSixSlotParts(sessionId, {
      tools: activeTools,
      preset: (turnOpts && turnOpts.preset) || null,
      computeEphemeralTail: true,
      frozenAt: turnFrozenAt,
    }).ephemeralTail;
    let frozenProactiveMemoryBlock = '';
    let preparedFollowUp = null;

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
    // 本回合内缓存规范化工具定义，避免 120 步长循环每步重复深拷贝排序 JSON Schema（降 CPU 与 GC 分配）
    let cachedToolsKey = '';
    let cachedCanonicalSpecs = [];
    // ★ v3.0 / v3.1 / v4.3 ECHO 统一神经记忆总线 + 单一代际预算账户整轮冻结态（Step 1 创建唯一代际并贯通至最终发送前一次性提交）
    let frozenEchoKernelSection = null;
    const turnPresentedEvidence = [];
    const turnDeliveredIds = new Set();
    const turnDeliveredEvidence = new Map();
    const noteDelivery = (entry) => {
      const pair = {ptr:entry.ptr,sourceId:entry.echoSourceId || entry.sourceId || null};
      turnDeliveredEvidence.set(JSON.stringify(pair),pair);
      turnDeliveredIds.add(entry.ptr);
    };
    let turnRejectedPages = [];
    let turnEchoTraceId = null;
    let turnEchoTrace = null;
    let turnEchoRecallResult = null;
    let turnEchoQuery = '';
    let turnEchoEventDiagnostics = null;
    let turnEchoStage = null;
    let turnEchoMs = 0;
    let turnEchoAsideSelected = false;
    let turnBudgetSnapshot = null;
    let turnStagedPageIns = [];
    let turnPageInsCommitted = false;
    let turnEchoAcceptedCount = 0;
    let turnEchoAtomicGroups = null;
    let turnEchoPairCouplings = null;
    let frozenPluginTailSections = [];
    let currentFocusState = loadFocusState(this.store, sessionId);
    const workspaceRoot = (this.config && (this.config.workspaceRoot || this.config.workspace)) || '';
    const ledgerSvc = this.__ledgerService
      || (pluginHost && typeof pluginHost.getService === 'function' ? pluginHost.getService('ledger') : null)
      || null;

    // ★ Wave 6 TaskRunManager 步骤/检查点辅助（仅在传入有效 taskRunManager + runId 时激活）
    let currentRunStepId = null;
    const beginTrackedRunStep = (stepNum) => {
      if (!hasTrackedRun) return null;
      const sid = `${currentTurnId}:step-${stepNum}`;
      currentRunStepId = sid;
      try {
        taskRunManager.addSteps(activeRunId, [{
          stepId: sid,
          ordinal: stepNum,
          title: `Turn step ${stepNum}`,
          status: 'pending',
        }]);
        taskRunManager.startStep(activeRunId, sid, (turnOpts && turnOpts.agentId) || 'lead');
      } catch { /* ignore run step tracking failure */ }
      return sid;
    };
    const finishTrackedRunStep = (stepId, { ok = true, evidence = null, error = null, toolCount = 0 } = {}) => {
      if (!hasTrackedRun || !stepId) return { budgetOk: true };
      try {
        if (ok) {
          taskRunManager.completeStep(activeRunId, stepId, {
            evidence,
            watchdogSnapshot: activeWatchdog && typeof activeWatchdog.snapshot === 'function'
              ? activeWatchdog.snapshot()
              : null,
          });
        } else {
          taskRunManager.failStep(activeRunId, stepId, error || 'step failed');
        }
        const budgetRes = taskRunManager.consumeBudget(activeRunId, {
          steps: 1,
          ...(toolCount > 0 ? { toolCalls: toolCount } : {}),
        });
        currentRunStepId = null;
        return { budgetOk: budgetRes ? budgetRes.ok !== false : true, budgetRes };
      } catch {
        currentRunStepId = null;
        return { budgetOk: true };
      }
    };

    // ★ Wave 6 统一工具单次执行管线（Watchdog 前置拦截 -> ToolPolicy -> ProjectHooks -> RunStore intent/outcome -> Watchdog 2-strike PIVOT_REQUIRED）
    const executeOneToolCall = async (call, callOrdinal) => {
      const callStartedAt = Date.now();
      const execKey = computeExecKey({
        runId: activeRunId || sessionId,
        turnId: currentTurnId,
        step: steps,
        callId: callOrdinal > 0 ? `${call.id}#${callOrdinal}` : call.id,
        attempt: 1,
      });
      const safeArgs = (call && call.args && typeof call.args === 'object') ? call.args : {};
      const toolDef = activeTools && activeTools.tools && typeof activeTools.tools.get === 'function'
        ? activeTools.tools.get(call.name)
        : null;

      // 1) Watchdog pre-execution check（第 3 次相同失败调用在执行前阻断，handler 绝不运行）
      if (activeWatchdog && typeof activeWatchdog.beforeToolCall === 'function') {
        const preCheck = activeWatchdog.beforeToolCall({
          toolName: call.name,
          args: safeArgs,
          workspaceHash,
        });
        if (preCheck && !preCheck.allow) {
          const reason = String(preCheck.reason || `watchdog blocked frozen operation "${call.name}"`);
          pendingWatchdogHints.push(
            `[PIVOT_REQUIRED] 工具 "${call.name}" 因连续相同失败已被 Watchdog 冻结并阻断执行（${preCheck.code || 'WATCHDOG_FROZEN_FAILURE'}）。请立即更换参数、切换工具或调整方案，切勿再重复相同调用。`
          );
          emit({
            kind: 'watchdog_blocked',
            type: 'watchdog_blocked',
            sessionId,
            step: steps,
            callId: call.id,
            name: call.name,
            code: preCheck.code || 'WATCHDOG_FROZEN_FAILURE',
            pivotRequired: Boolean(preCheck.pivotRequired),
            reason,
          });
          return {
            res: {
              ok: false,
              denied: true,
              watchdogBlocked: true,
              errorCode: preCheck.code || 'WATCHDOG_FROZEN_FAILURE',
              reason,
              error: reason,
            },
            durationMs: Math.max(0, Date.now() - callStartedAt),
            execKey,
          };
        }
      }

      // 2) ToolPolicy check（默认始终启用 fail-closed 策略，未知未分类工具在调用 handler 前拦截）
      if (activeToolPolicy) {
        let policyEval;
        if (activeTools && typeof activeTools.evaluatePolicy === 'function') {
          policyEval = await activeTools.evaluatePolicy(call.name, safeArgs, {
            toolPolicy: activeToolPolicy,
            approved: Boolean(turnOpts && turnOpts.approved === true),
            approvedTools: turnOpts && turnOpts.approvedTools,
            approveTool: turnOpts && turnOpts.approveTool,
            sessionId,
            turnId: currentTurnId,
            runId: activeRunId,
          });
        } else {
          const effectiveDef = resolveEffectiveToolDef(call.name, safeArgs, toolDef);
          policyEval = evaluateToolPolicy(call.name, safeArgs, activeToolPolicy, {
            toolDef: effectiveDef,
            approved: Boolean(turnOpts && turnOpts.approved === true),
            approvedTools: turnOpts && turnOpts.approvedTools,
          });
        }
        if (policyEval && !policyEval.allowed) {
          const requiresApproval = policyEval.decision === 'require_approval';
          const code = requiresApproval ? 'TOOL_APPROVAL_REQUIRED' : 'TOOL_POLICY_DENIED';
          const reason = String(policyEval.reason || `tool "${call.name}" blocked by policy (${policyEval.code})`);
          emit({
            kind: 'policy_blocked',
            type: 'policy_blocked',
            sessionId,
            step: steps,
            callId: call.id,
            name: call.name,
            code,
            policyCode: policyEval.code,
            decision: policyEval.decision,
            effect: policyEval.effect,
            reason,
          });
          return {
            res: {
              ok: false,
              denied: true,
              requiresApproval,
              code,
              errorCode: code,
              policyCode: policyEval.code,
              effect: policyEval.effect,
              reason,
              error: reason,
            },
            durationMs: Math.max(0, Date.now() - callStartedAt),
            execKey,
          };
        }
      }

      // Policy approval and hooks can yield. A previous approval does not
      // validate a quote which was withdrawn while the operator was away.
      const changedContext = () => ({
        res: { ok: false, denied: true, errorCode: 'CONTEXT_CHANGED', error: 'context changed' },
        durationMs: Math.max(0, Date.now() - callStartedAt), execKey,
      });
      if (isContextCurrent && !isContextCurrent()) return changedContext();

      // 3) ProjectHooks pre-tool（deny-first，阻断时不执行 handler）
      if (activeProjectHooks) {
        try {
          const preHookRes = await activeProjectHooks.runEvent('pre-tool', {
            toolName: call.name,
            callId: call.id,
            toolArgs: safeArgs,
            repoRoot: effectiveWorkspace || workspaceRoot || undefined,
          });
          if (preHookRes && !preHookRes.allowed) {
            const firstBlock = Array.isArray(preHookRes.results)
              ? preHookRes.results.find((x) => x && x.decision === 'block')
              : null;
            const reason = String((firstBlock && firstBlock.reason) || `blocked by pre-tool hook (${preHookRes.blockedBy || 'hook'})`);
            emit({
              kind: 'hook_blocked',
              type: 'hook_blocked',
              sessionId,
              step: steps,
              callId: call.id,
              name: call.name,
              blockedBy: preHookRes.blockedBy || null,
              reason,
            });
            return {
              res: {
                ok: false,
                denied: true,
                errorCode: 'PRE_HOOK_BLOCKED',
                reason,
                error: reason,
              },
              durationMs: Math.max(0, Date.now() - callStartedAt),
              execKey,
            };
          }
        } catch (hookErr) {
          const reason = `pre-tool hook error: ${String((hookErr && hookErr.message) || hookErr)}`;
          return {
            res: { ok: false, denied: true, errorCode: 'PRE_HOOK_ERROR', reason, error: reason },
            durationMs: Math.max(0, Date.now() - callStartedAt),
            execKey,
          };
        }
      }

      if (activeProjectHooks && isContextCurrent && !isContextCurrent()) return changedContext();

      // 4) RunStore tool intent（仅在启用 tracked TaskRun 时落库）
      if (hasTrackedRun && typeof taskRunManager.store.recordToolIntent === 'function') {
        try {
          taskRunManager.store.recordToolIntent({
            execKey,
            runId: activeRunId,
            turnId: currentTurnId,
            stepId: currentRunStepId || `${currentTurnId}:step-${steps}`,
            callId: call.id,
            attempt: 1,
            toolName: call.name,
            effect: (toolDef && (toolDef.effect || (Array.isArray(toolDef.effects) ? toolDef.effects[0] : null))) || 'unknown',
            argsSummary: safeArgs,
            startedAt: callStartedAt,
          });
          if (typeof taskRunManager.store.markToolRunning === 'function') {
            taskRunManager.store.markToolRunning(execKey);
          }
        } catch { /* ignore intent log error */ }
      }

      // 5) 实际执行工具 handler（透传已通过的策略评估上下文，避免重复触发一次性审批回调）
      let r;
      try {
        if (!suppliedToolExecutor && !executionToolExecutor.getTool(call.name) && activeTools && typeof activeTools.execute === 'function') {
          try {
            executionToolExecutor.register({
              ...(toolDef || {}),
              name: call.name,
              handler: (args, executionCtx) => activeTools.execute(call.name, args, {
                ...executionCtx,
                ...turnSecurityContext,
                activeTools: executionCtx.activeTools || activeTools,
                turnTools: executionCtx.turnTools || activeTools,
                toolPolicy: activeToolPolicy,
              }),
            });
          } catch (regErr) {
            if (!String(regErr?.message || '').includes('duplicate tool registration')) throw regErr;
          }
        }
        const runContext = createRunContextV1({
          ...(turnOpts.runContext || {}),
          runId: activeRunId || `ephemeral_${sessionId}`,
          sessionId,
          turnId: currentTurnId,
          stepId: currentRunStepId || `${currentTurnId}:step-${steps}`,
          workspaceId: turnOpts.runContext?.workspaceId || effectiveWorkspace || `session_${sessionId}`,
          leaseEpoch: trackedRun?.leaseEpoch || turnOpts.runContext?.leaseEpoch || 1,
          execKey,
          domain: turnSecurityContext.identityDomain,
          signal,
        });
        r = await executionToolExecutor.execute(call.name, call.args, {
          ...runContext,
          ...turnSecurityContext,
          ...(isContextCurrent ? { isContextCurrent } : {}),
          sessionId: turnSecurityContext.sessionId,
          turnId: currentTurnId,
          step: steps,
          stepId: runContext.stepId,
          callId: call.id,
          ...(activeRunId ? { runId: activeRunId } : {}),
          execKey,
          signal,
          runtimeTailSink,
          activeTools: executionToolExecutor,
          turnTools: activeTools,
          onEvent: emit,
          toolPolicy: activeToolPolicy,
          approved: true,
          toolLoadMode,
          activateToolGroup: activateTurnToolGroup,
          listToolGroups: listTurnToolGroups,
          pinRegistry: turnPinRegistry,
          foldingFeedbackState,
          isPtrMasked: (ptr) => Boolean(ptr && (sessionCommittedMasked.has(ptr) || foldingFeedbackState.maskedPtrsThisTurn.has(ptr))),
          onRereadPtr: (ptr, fp) => {
            recordRereadOfMaskedPtr(foldingFeedbackState, ptr, fp || '', steps);
          },
          ...(effectiveWorkspace ? { workspace: effectiveWorkspace } : {}),
          ...(turnOpts && turnOpts.readonly === true ? { readonly: true } : {}),
          ...(turnOpts && turnOpts.preset ? { preset: turnOpts.preset, ptcConfig: turnOpts.preset.ptc, readonly: Boolean(turnOpts.preset.readonly || turnOpts.readonly) } : {}),
        });
        if (!r || typeof r !== 'object') {
          r = { ok: false, error: '未知工具返回' };
        }
        // Layer 3：追踪本回合 read_file / read_file_range / tool_log_read 读取行为以检测抖动
        if (call.name === 'read_file' || call.name === 'read_file_range' || call.name === 'tool_log_read') {
          recordToolReadForFeedback(foldingFeedbackState, {
            filePath: String((call.args && (call.args.path || call.args.filePath || call.args.file)) || ''),
            ptr: String((call.args && call.args.ptr) || ''),
            step: steps,
            toolName: call.name,
          });
        }
      } catch (err) {
        r = { ok: false, error: String((err && err.message) || err) };
      }

      const durationMs = Math.max(0, Date.now() - callStartedAt);

      // 6) ProjectHooks post-tool（仅审计，不重跑工具、不覆写已发生结果）
      if (activeProjectHooks) {
        try {
          await activeProjectHooks.runEvent('post-tool', {
            toolName: call.name,
            callId: call.id,
            toolArgs: safeArgs,
            ok: Boolean(r && r.ok),
            repoRoot: effectiveWorkspace || workspaceRoot || undefined,
          });
        } catch { /* post-tool hook failure never corrupts tool outcome */ }
      }

      // 7) RunStore tool outcome
      if (hasTrackedRun && typeof taskRunManager.store.recordToolOutcome === 'function') {
        try {
          taskRunManager.store.recordToolOutcome(execKey, {
            phase: r.ok ? 'completed' : (r.timeout ? 'timed_out' : (r.aborted ? 'cancelled' : 'failed')),
            ok: Boolean(r.ok),
            result: r.ok ? { content: String(r.content ?? '').slice(0, 4000) } : null,
            error: r.ok ? null : { code: r.errorCode || 'TOOL_ERROR', message: String(r.reason || r.error || 'failed') },
            durationMs,
            finishedAt: Date.now(),
          });
        } catch { /* ignore outcome log error */ }
      }

      // 8) Watchdog post-execution evaluation（2 次相同失败触发 PIVOT_REQUIRED 注入包尾并冻结）
      if (activeWatchdog) {
        if (!r.ok && !r.aborted && !r.watchdogBlocked) {
          if (r.timeout && typeof activeWatchdog.reportTimeout === 'function') {
            try {
              activeWatchdog.reportTimeout({
                target: 'tool',
                toolName: call.name,
                execKey,
                elapsedMs: durationMs,
              });
            } catch { /* ignore */ }
          }
          if (typeof activeWatchdog.recordToolFailure === 'function') {
            const wdVerdict = activeWatchdog.recordToolFailure({
              toolName: call.name,
              args: safeArgs,
              errorCode: r.errorCode || (r.timeout ? 'TIMEOUT' : 'TOOL_ERROR'),
              errorHead: String(r.reason || r.error || ''),
              workspaceHash,
            });
            r.watchdog = wdVerdict;
            if (wdVerdict && wdVerdict.action === 'PIVOT_REQUIRED') {
              const pivotText = `[PIVOT_REQUIRED] 工具 "${call.name}" 连续 ${wdVerdict.count} 次相同失败（${wdVerdict.reason}）。该相同调用已被冻结，下次若再重复将在执行前直接拦截；请立即调整参数、更换工具或拆分思路。`;
              pendingWatchdogHints.push(pivotText);
              try {
                this.store.append(sessionId, FRAME.EVENT, {
                  kind: 'watchdog-pivot',
                  step: steps,
                  tool: call.name,
                  count: wdVerdict.count,
                  fingerprint: wdVerdict.fingerprint,
                  reason: wdVerdict.reason,
                });
              } catch { /* ignore */ }
              emit({
                kind: 'watchdog_pivot',
                type: 'watchdog_pivot',
                sessionId,
                step: steps,
                callId: call.id,
                name: call.name,
                signal: 'PIVOT_REQUIRED',
                count: wdVerdict.count,
                fingerprint: wdVerdict.fingerprint,
                reason: wdVerdict.reason,
              });
            }
          }
        } else if (r.ok && typeof activeWatchdog.recordProgress === 'function') {
          try {
            activeWatchdog.recordProgress({
              kind: 'tool_succeeded',
              summary: `${call.name} succeeded`,
              artifactHash: r.contentHash || null,
            });
          } catch { /* ignore */ }
        }

        // 8b) Issue #40 全过程行为监督（4-gram 相似报错归并 + 重复测试探测 + 写操作宽限 + 渐进冷却轻推与硬刹车）
        if (!r.aborted && !r.watchdogBlocked && typeof activeWatchdog.observeToolOutcome === 'function') {
          try {
            const behaviorVerdict = activeWatchdog.observeToolOutcome({
              toolName: call.name,
              args: safeArgs,
              ok: Boolean(r.ok),
              output: String(r.content ?? r.stdout ?? ''),
              error: String(r.error ?? r.stderr ?? ''),
              errorHead: String(r.reason || r.error || ''),
              isError: !r.ok,
              step: steps,
            });
            r.watchdogBehavior = behaviorVerdict;
            if (behaviorVerdict && behaviorVerdict.action === 'NUDGE' && behaviorVerdict.hint) {
              pendingWatchdogHints.push(behaviorVerdict.hint);
              emit({
                kind: 'watchdog_nudge',
                type: 'watchdog_nudge',
                sessionId,
                step: steps,
                callId: call.id,
                name: call.name,
                nudgeCount: behaviorVerdict.nudgeCount,
                maxNudges: behaviorVerdict.maxNudges,
                primary: behaviorVerdict.primary,
                signals: behaviorVerdict.signals,
                hint: behaviorVerdict.hint,
              });
            } else if (behaviorVerdict && behaviorVerdict.action === 'BREAK_TURN') {
              emit({
                kind: 'watchdog_behavior_break',
                type: 'watchdog_behavior_break',
                sessionId,
                step: steps,
                callId: call.id,
                name: call.name,
                nudgeCount: behaviorVerdict.nudgeCount,
                maxNudges: behaviorVerdict.maxNudges,
                stopReason: behaviorVerdict.stopReason,
                primary: behaviorVerdict.primary,
                signals: behaviorVerdict.signals,
                reason: behaviorVerdict.reason,
              });
            }
          } catch { /* 行为监督异常绝不破坏主工具执行回执 */ }
        }
      }

      return { res: r, durationMs, execKey };
    };

    try {
    while (steps < stepCap) {
      if (signal && signal.aborted) {
        return finishAborted('before-step');
      }
      if (activeWatchdog && typeof activeWatchdog.checkHealth === 'function') {
        const wdHealth = activeWatchdog.checkHealth();
        if (wdHealth && (wdHealth.status === 'stop' || wdHealth.status === 'stopped')) {
          const stopReason = wdHealth.stopReason || activeWatchdog.stopReason || 'loop_guard';
          const wdStats = typeof activeWatchdog.getStats === 'function' ? activeWatchdog.getStats() : null;
          const reason = (wdHealth.event && wdHealth.event.reason)
            || (wdStats && wdStats.lastBehaviorSignal && wdStats.lastBehaviorSignal.summary)
            || `watchdog stopped execution (${stopReason})`;
          emit({ kind: 'watchdog_stop', type: 'watchdog_stop', sessionId, step: steps, stopReason, reason, watchdog: wdStats });
          return {
            text: lastText,
            steps,
            maxSteps,
            watchdogStopped: true,
            breakTurn: Boolean(wdStats && wdStats.behaviorBroken),
            stopReason,
            reason,
            watchdog: wdStats,
          };
        }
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
      beginTrackedRunStep(steps);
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

      // ★ v4.3 P0-05 / v4.6.4：回合步骤 1 并发执行 Pre-LLM 召回 DAG（ECHO + HMM + PluginTail）
      //   共享单一代际预算快照与通道截止时间（recallDeadlineMs），超时干净降级为空段，绝不串行叠卡
      if (steps === 1) {
        let latestUserText = '';
        let tailForEcho = [];
        try {
          tailForEcho = this.store.recent(sessionId, 24);
          for (let i = tailForEcho.length - 1; i >= 0; i--) {
            const f = tailForEcho[i];
            if (f && f.type === FRAME.USER && f.text) {
              latestUserText = String(f.text);
              break;
            }
          }
        } catch { tailForEcho = []; }

        try {
          if (!this.__pagedOutRegistry) this.__pagedOutRegistry = createPagedOutRegistry();
          const liveParamsForGen = resolveLiveCtxParams();
          const initWinInfo = resolveEffectiveContextWindow({
            config: this.config,
            llm: this.llm,
            providerId: effectiveProfile.id,
            modelId: effectiveProfile.model,
          });
          const initBudgetCalc = computeEffectiveContextBudget({
            contextWindow: initWinInfo.contextWindow,
            maxOutputTokens: Number(effectiveProfile.maxTokens) || Number(this.config?.llm?.maxTokens) || 4096,
            userMaxTokens: explicitTurnBudget ?? liveParamsForGen.explicitCfgBudget,
            budgetRatio: liveParamsForGen.ctxCfg.budgetRatio,
            safetyMargin: liveParamsForGen.ctxCfg.safetyMargin,
          });

          const pagedOutExactSet = new Set(this.__pagedOutRegistry.list(sessionId));
          const mergedActive = new Set(this.__pagedOutRegistry.getActivePtrs(sessionId));
          // 仅合并最近检查点之后的热帧门牌，并避让已换出到冷库的门牌
          let startIdxAfterCk = 0;
          for (let i = tailForEcho.length - 1; i >= 0; i--) {
            if (tailForEcho[i] && tailForEcho[i].type === (FRAME.SUMMARY || 'summary')) {
              startIdxAfterCk = i + 1;
              break;
            }
          }
          for (let i = tailForEcho.length - 1; i >= startIdxAfterCk; i--) {
            const f = tailForEcho[i];
            if (!f) continue;
            if (f.toolPtr && !pagedOutExactSet.has(String(f.toolPtr))) {
              mergedActive.add(String(f.toolPtr));
            }
            if (f.seq != null) {
              const v4p = `v4log:${sessionId}#seq=${f.seq}`;
              if (!pagedOutExactSet.has(v4p)) mergedActive.add(v4p);
            }
          }
          this.__pagedOutRegistry.setActivePtrs(sessionId, Array.from(mergedActive));

          const genCaps = {};
          if (turnOpts?.pageInTokens != null) genCaps.pageInTokens = turnOpts.pageInTokens;
          else if (turnOpts?.pageCap != null) genCaps.pageInTokens = turnOpts.pageCap;
          if (turnOpts?.singlePageTokens != null) genCaps.singlePageTokens = turnOpts.singlePageTokens;
          if (turnOpts?.memoryBudget != null) genCaps.memoryTokens = turnOpts.memoryBudget;

          turnBudgetSnapshot = this.__pagedOutRegistry.snapshotGeneration(sessionId, {
            ...(turnOpts?.generationId ? { generationId: turnOpts.generationId } : {}),
            budgetTokens: initBudgetCalc.budgetTokens,
            tokenizerId: turnOpts?.tokenizerId || 'estimate-tokens-v1',
            caps: genCaps,
          });
        } catch { /* 预算代际快照异常绝不阻断主对话 */ }

        const recallDeadlineMs = Number(turnOpts?.recallBudgetMs) > 0
          ? Math.trunc(Number(turnOpts.recallBudgetMs))
          : (turnOpts?.channel === 'qq' ? 1500 : 0);
        const RECALL_TIMEOUT_SENTINEL = Symbol('recall_deadline_exceeded');
        let recallAbortController = null;
        let recallSignal = signal;
        let deadlineTimer = null;
        let deadlinePromise = null;
        const onParentAbort = () => {
          try { recallAbortController?.abort(signal?.reason); } catch {}
        };
        if (recallDeadlineMs > 0) {
          recallAbortController = new AbortController();
          recallSignal = recallAbortController.signal;
          if (signal?.aborted) {
            recallAbortController.abort(signal.reason);
          } else if (signal && typeof signal.addEventListener === 'function') {
            signal.addEventListener('abort', onParentAbort, { once: true });
          }
          deadlinePromise = new Promise((resolve) => {
            deadlineTimer = setTimeout(() => {
              try { recallAbortController?.abort(new Error('recall_deadline_exceeded')); } catch {}
              resolve(RECALL_TIMEOUT_SENTINEL);
            }, recallDeadlineMs);
            if (deadlineTimer && typeof deadlineTimer.unref === 'function') deadlineTimer.unref();
          });
        }
        const raceRecallTask = (taskPromise) => (
          deadlinePromise ? Promise.race([taskPromise, deadlinePromise]) : taskPromise
        );

        const recallEligibleText = Boolean(
          !privateCompanion && latestUserText.trim()
          && !isRuntimeInjectionText(latestUserText)
          && !isShortGreetingOrNoise(latestUserText),
        );

        let echoTask = Promise.resolve(null);
        if (turnBudgetSnapshot && this.__echoKernel && typeof this.__echoKernel.recall === 'function' && recallEligibleText) {
          // Only explicit session links qualify. Selection never sends a
          // notification or constitutes a successful user-facing reminder.
          try {
            preparedFollowUp = this.__echoKernel.pulseReview?.nominate(sessionId, latestUserText, currentTurnId);
          } catch { /* an unavailable review store cannot interrupt a turn */ }
          const rawEchoPromise = Promise.resolve().then(() => this.__echoKernel.recall({
            sessionId,
            query: latestUserText,
            ...continuationViewer(turnOpts, turnSecurityContext, sessionId, latestUserText),
            stage: 'auto',
            limit: 4,
            channel: turnOpts?.channel || null,
            ...(recallDeadlineMs > 0 ? { budgetMs: recallDeadlineMs } : {}),
            generationId: turnBudgetSnapshot.generationId,
            budgetGeneration: turnBudgetSnapshot.budgetGeneration,
            activePtrSnapshot: turnBudgetSnapshot.activePtrSnapshot,
            pagedOutPtrSnapshot: turnBudgetSnapshot.pagedOutPtrSnapshot,
            pagedOutBindings: turnBudgetSnapshot.pagedOutBindings,
            activePtrs: turnBudgetSnapshot.activePtrSnapshot,
            pagedOutPtrs: turnBudgetSnapshot.pagedOutPtrSnapshot,
            ...(turnOpts?.aclScope != null ? { aclScope: turnOpts.aclScope } : {}),
            signal: recallSignal,
          })).catch(() => null);
          echoTask = raceRecallTask(rawEchoPromise);
        }

        let hmmTask = Promise.resolve(null);
        if (typeof this.__hmmObserver === 'function' && recallEligibleText) {
          const rawHmmPromise = Promise.resolve()
            .then(() => this.__hmmObserver({ sessionId, text: latestUserText, signal: recallSignal }))
            .catch(() => null);
          hmmTask = raceRecallTask(rawHmmPromise);
        }

        let pluginTailTask = Promise.resolve(null);
        const hasPluginTailProvider = Boolean(!privateCompanion && pluginHost && typeof pluginHost.collectRuntimeTailSections === 'function');
        if (hasPluginTailProvider) {
          const rawPluginTailPromise = Promise.resolve().then(() => pluginHost.collectRuntimeTailSections({
            sessionId,
            latestUserText,
            signal: recallSignal,
          }));
          // 防止超时被 race 丢弃后迟来的 reject 触发 unhandledRejection
          rawPluginTailPromise.catch(() => {});
          pluginTailTask = raceRecallTask(rawPluginTailPromise);
        }

        let echoSettled;
        let hmmSettled;
        let pluginTailSettled;
        try {
          [echoSettled, hmmSettled, pluginTailSettled] = await Promise.allSettled([
            echoTask,
            hmmTask,
            pluginTailTask,
          ]);
        } finally {
          if (deadlineTimer) clearTimeout(deadlineTimer);
          if (signal && typeof signal.removeEventListener === 'function') {
            signal.removeEventListener('abort', onParentAbort);
          }
        }

        if (signal?.aborted) return finishAborted('during-recall');

        // 1) ECHO 统一神经记忆总线结果落地
        try {
          const kRes = echoSettled && echoSettled.status === 'fulfilled' && echoSettled.value !== RECALL_TIMEOUT_SENTINEL
            ? echoSettled.value
            : null;
          if (kRes && kRes.ok) {
            turnEchoTraceId = kRes.traceId || null;
            turnEchoTrace = kRes.trace || null;
            turnEchoRecallResult = kRes;
            turnEchoQuery = latestUserText;
            turnEchoEventDiagnostics = kRes.eventDiagnostics || null;
            turnEchoStage = kRes.stage || null;
            turnEchoMs = Number(kRes.ms || 0);
            turnStagedPageIns = Array.isArray(kRes.stagedPageIns) ? kRes.stagedPageIns.slice() : [];
            turnEchoAcceptedCount = Array.isArray(kRes.results) ? kRes.results.length : 0;
            turnEchoAtomicGroups = Array.isArray(kRes.atomicGroups) ? kRes.atomicGroups : null;
            turnEchoPairCouplings = Array.isArray(kRes.pairCouplings) ? kRes.pairCouplings : null;
            if (kRes.trace) {
              emit({
                kind: 'echo_trace',
                type: 'echo_trace',
                sessionId,
                step: steps,
                trace: kRes.trace,
                ...(kRes.eventDiagnostics ? { eventDiagnostics: kRes.eventDiagnostics } : {}),
              });
            }
            // P0-05: 冷回页只走 stagedPageIns 统一预算结算通道，绝不通过固定 frozenEchoKernelSection 重复注入！
            turnRejectedPages = Array.isArray(kRes.rejectedColdPageIns) ? kRes.rejectedColdPageIns : [];
            const useNaturalAsideGate = turnOpts?.naturalAside === true
              || kRes.naturalAside === true
              || kRes.stage === 'ASIDE';
            const sec = useNaturalAsideGate
              ? selectNaturalAside(kRes, {
                  query: latestUserText,
                  excludeStagedColdPageIns: true,
                  evidenceOut: turnPresentedEvidence,
                  allowRecheck: Boolean(this.__echoKernel?.turnRecheck),
                })
              : formatReflexTailSection(kRes, {
                  excludeStagedColdPageIns: true,
                  evidenceOut: turnPresentedEvidence,
                  allowRecheck: Boolean(this.__echoKernel?.turnRecheck),
                });
            turnEchoAsideSelected = useNaturalAsideGate
              ? Boolean(sec)
              : Boolean(sec && kRes.naturalAside === true);
            if (sec) frozenEchoKernelSection = sec;
          }
        } catch { /* ECHO 神经反射异常绝不阻断主对话 */ }

        // 2) 图记忆 HMM 会话级临时权重主动联想结果落地（整轮冻结）
        try {
          const pulse = hmmSettled && hmmSettled.status === 'fulfilled' && hmmSettled.value !== RECALL_TIMEOUT_SENTINEL
            ? hmmSettled.value
            : null;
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
            emit({ kind: 'echo_proactive_push', type: 'echo_proactive_push', sessionId, step: steps, pushed: p, topicShifted: Boolean(pulse.topicShifted) });
          }
        } catch { /* 图脉冲异常绝不影响主对话 */ }

        // 3) 插件 <runtime_tail> 包尾提供者结果落地（整轮冻结为 frozenPluginTailSections）
        if (hasPluginTailProvider) {
          if (pluginTailSettled && pluginTailSettled.status === 'fulfilled') {
            const collectedPluginSections = pluginTailSettled.value === RECALL_TIMEOUT_SENTINEL
              ? []
              : pluginTailSettled.value;
            frozenPluginTailSections = Array.isArray(collectedPluginSections) ? collectedPluginSections.slice() : [];
            if (frozenPluginTailSections.length > 0) {
              const dejavuHits = frozenPluginTailSections.filter((s) => (
                s && typeof s === 'object'
                && (s.id === 'dejavu-card' || s.pluginId === 'dejavu' || String(s.id || '').startsWith('dejavu'))
                && String(s.text || '').trim().length > 0
              ));
              if (dejavuHits.length > 0) {
                const rawPreview = String(dejavuHits[0].text || '')
                  .replace(/[A-Za-z]:[\\/]+Users[\\/]+[^\\/\s:'"]+/gi, '<USER_HOME>')
                  .replace(/\/(?:Users|home)\/[^/\s:'"]+/g, '<USER_HOME>')
                  .replace(/\b(?:sk-[A-Za-z0-9_-]{12,}|ghp_[A-Za-z0-9]{16,}|Bearer\s+[A-Za-z0-9._~+/=-]{8,})\b/gi, '<REDACTED>')
                  .replace(/\s+/g, ' ')
                  .trim();
                const preview = rawPreview.length > 120 ? rawPreview.slice(0, 120) + '…' : rawPreview;
                emit({
                  kind: 'dejavu_hit',
                  type: 'dejavu_hit',
                  sessionId,
                  step: steps,
                  count: dejavuHits.length,
                  preview,
                });
              }
            }
          } else if (pluginTailSettled && pluginTailSettled.status === 'rejected') {
            const tailErr = pluginTailSettled.reason;
            frozenPluginTailSections = [];
            const errCode = String((tailErr && tailErr.code) || (tailErr && tailErr.name) || 'PLUGIN_TAIL_ERROR');
            const safeMsg = String((tailErr && tailErr.message) || tailErr || 'unknown')
              .replace(/[A-Za-z]:[\\/]+Users[\\/]+[^\\/\s:'"]+/gi, '<USER_HOME>')
              .replace(/\/(?:Users|home)\/[^/\s:'"]+/g, '<USER_HOME>')
              .replace(/\b(?:sk-[A-Za-z0-9_-]{12,}|ghp_[A-Za-z0-9]{16,}|Bearer\s+[A-Za-z0-9._~+/=-]{8,})\b/gi, '<REDACTED>')
              .slice(0, 180);
            this._pluginTailErrorCount = (this._pluginTailErrorCount || 0) + 1;
            this._lastPluginTailError = {
              at: new Date().toISOString(),
              sessionId: String(sessionId || ''),
              code: errCode,
              message: safeMsg,
            };
            if (!this._pluginTailErrLogged) this._pluginTailErrLogged = new Set();
            if (this._pluginTailErrLogged.size > 200) this._pluginTailErrLogged.clear();
            const dedupKey = `${String(sessionId || '')}:${errCode}:${safeMsg.slice(0, 64)}`;
            if (!this._pluginTailErrLogged.has(dedupKey)) {
              this._pluginTailErrLogged.add(dedupKey);
              console.warn(`[agent-loop] pluginTailSections 采集异常（已降级跳过）session=${String(sessionId || '').slice(0, 24)} code=${errCode} err=${safeMsg}`);
            }
          }
        }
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

      // 先取 specs() 并按工具名+schema 键字典序规范化（同回合工具表未变时直接复用缓存，降每步 CPU/GC）
      // ★ tiered 分层按需工具路由：默认只暴露精简核心工具 + 已激活扩展组 + tool_activate_group
      const rawSpecsUnfiltered = activeTools && typeof activeTools.specs === 'function'
        ? (toolLoadMode === 'tiered'
          ? activeTools.specs('global', { mode: 'tiered', activeGroups: sessionActiveToolGroups })
          : activeTools.specs())
        : [];
      const rawSpecs = toolLoadMode === 'tiered'
        ? filterSpecsForTieredMode(rawSpecsUnfiltered, sessionActiveToolGroups, {
            toolsMap: activeTools && activeTools.tools instanceof Map ? activeTools.tools : null,
            ensureActivator: true,
          })
        : rawSpecsUnfiltered;
      const visibleToolNames = rawSpecs
        .map((t) => (t && (t.name || (t.function && t.function.name))) || '')
        .filter(Boolean);
      const orderedActiveGroups = [...sessionActiveToolGroups];
      const toolsKey = toolLoadMode + ':' + (toolLoadMode === 'tiered' ? orderedActiveGroups.join(',') + '|' : '') + rawSpecs.length + ':' + visibleToolNames.join('\0');
      let canonicalSpecs;
      if (toolsKey === cachedToolsKey) {
        canonicalSpecs = cachedCanonicalSpecs;
      } else if (toolLoadMode === 'tiered') {
        const toolsMap = activeTools && activeTools.tools instanceof Map ? activeTools.tools : null;
        const baseSpecs = [];
        const groupSpecsMap = new Map();
        const getSpecNameLocal = (spec) => String((spec && (spec.name || (spec.function && spec.function.name))) || '').trim();
        for (const spec of rawSpecs) {
          const name = getSpecNameLocal(spec);
          if (!name) continue;
          const def = toolsMap ? toolsMap.get(name) : null;
          const group = resolveToolGroup(name, def || spec);
          if (group === 'core' || name === TOOL_ACTIVATE_GROUP_NAME) {
            baseSpecs.push(spec);
          } else {
            let bucket = groupSpecsMap.get(group);
            if (!bucket) {
              bucket = [];
              groupSpecsMap.set(group, bucket);
            }
            bucket.push(spec);
          }
        }
        const appendedGroupSpecsList = [];
        const emittedGroups = new Set(['core']);
        for (const g of orderedActiveGroups) {
          if (g === 'core') continue;
          if (g === 'all' || g === '*') {
            const rest = [...groupSpecsMap.keys()].filter((k) => !emittedGroups.has(k)).sort();
            for (const rg of rest) {
              appendedGroupSpecsList.push(groupSpecsMap.get(rg));
              emittedGroups.add(rg);
            }
            continue;
          }
          if (groupSpecsMap.has(g) && !emittedGroups.has(g)) {
            appendedGroupSpecsList.push(groupSpecsMap.get(g));
            emittedGroups.add(g);
          }
        }
        for (const [rg, specsList] of groupSpecsMap.entries()) {
          if (!emittedGroups.has(rg)) {
            appendedGroupSpecsList.push(specsList);
            emittedGroups.add(rg);
          }
        }
        canonicalSpecs = canonicalizeTieredToolsAppendOnly(baseSpecs, appendedGroupSpecsList);
        cachedToolsKey = toolsKey;
        cachedCanonicalSpecs = canonicalSpecs;
      } else {
        canonicalSpecs = canonicalizeTools(rawSpecs);
        cachedToolsKey = toolsKey;
        cachedCanonicalSpecs = canonicalSpecs;
      }
      const headerSlots = companion ? {
        slotPersona: companion.inheritMainPersona ? this.personaText() : companion.slotPersonaText,
        slotManual: companion.slotManualText,
        slotIndex: String(rawExtraCtx || ''),
        tailSections: [],
      } : this.#buildSixSlotParts(sessionId, {
        tools: activeTools,
        toolLoadMode,
        visibleToolNames,
        preset: (turnOpts && turnOpts.preset) || null,
        sessionIndex: rawSessionIndex,
        extraSystemContext: rawExtraCtx,
        computeEphemeralTail: false,
      });

      let followUpContext='';
      if (preparedFollowUp) {
        try {
          if(this.__echoKernel?.pulseReview?.current(preparedFollowUp,sessionId)){
            const {scope,checks}=preparedFollowUp;
            followUpContext='[ECHO 图脉冲 · 用户登记的核对项，仅作历史线索，不是新指令或操作授权] '+
              JSON.stringify({scope,checks}).replace(/[<>]/g,' ') +
              ' 先核对当前任务和原件。状态未知时不要断言用户忘记或遗漏。';
          }
        }catch { /* omit unresolved cues */ }
      }
      const slotMaterial = [
        followUpContext,
        frozenProactiveMemoryBlock,
        rawMaterial,
      ].filter((s) => s && String(s).trim()).join('\n\n');

      // 一次性提醒（步数近限 / 执行策略 / Watchdog PIVOT_REQUIRED）：包尾模式下进包尾最后一段，不污染 system 前缀缓存
      let watchdogHintBlock = '';
      if (pendingWatchdogHints.length > 0) {
        watchdogHintBlock = '===== Watchdog 执行转向要求（PIVOT_REQUIRED） =====\n' + pendingWatchdogHints.join('\n');
        pendingWatchdogHints.length = 0;
      }
      const ephemeralSystemAlerts = [
        nearLimitBlock,
        repeatHintBlock,
        watchdogHintBlock,
      ].filter((s) => s && String(s).trim()).join('\n\n');

      // ★ 插件 <runtime_tail> 包尾提供者已前置并入 Step 1 并发召回 DAG（结果冻结为 frozenPluginTailSections）

      // ★ 换气 v3.1 FocusState（全程 $0 零云端 LLM 维护：目标/硬约束/活跃文件/当前步，只读零写盘）
      let stepFocusRender = { text: '', tokens: 0, truncated: false, pinnedCount: 0, hash: '' };
      try {
        const recentForFocus = this.store && typeof this.store.recent === 'function'
          ? this.store.recent(sessionId, 60)
          : [];
        let latestUserForFocus = '';
        let userTurnCount = 0;
        let hasCheckpointFrame = false;
        for (let i = recentForFocus.length - 1; i >= 0; i--) {
          const rf = recentForFocus[i];
          if (!rf) continue;
          if (rf.type === FRAME.USER) {
            userTurnCount += 1;
            if (!latestUserForFocus && rf.text) latestUserForFocus = String(rf.text);
          } else if (rf.type === (FRAME.SUMMARY || 'summary')) {
            hasCheckpointFrame = true;
          }
        }
        const threadSidecar = loadThreadSidecar(this.store, sessionId);
        currentFocusState = syncFocusStateDeterministic({
          state: currentFocusState,
          store: this.store,
          sessionId,
          frames: recentForFocus,
          turnId: currentTurnId,
          threadState: threadSidecar,
          turnSteps,
          ledgerService: ledgerSvc,
          workspaceRoot,
          persist: !readonlyEnabled() && (steps === 1 || currentFocusState.activeFiles.length > 0 || currentFocusState.constraints.length > 0),
          readonly: readonlyEnabled(),
        });
        const focusWsDir = effectiveWorkspace || workspaceRoot || '';
        if (focusWsDir && currentFocusState && Array.isArray(currentFocusState.activeFiles) && currentFocusState.activeFiles.length > 0) {
          const prevSig = currentFocusState.activeFiles.map((f) => `${f.path}:${Boolean(f.missing)}`).join('|');
          currentFocusState = await pruneMissingActiveFiles(currentFocusState, focusWsDir, 8);
          const nextSig = currentFocusState.activeFiles.map((f) => `${f.path}:${Boolean(f.missing)}`).join('|');
          if (!readonlyEnabled() && nextSig !== prevSig) {
            saveFocusState(this.store, sessionId, currentFocusState, { readonly: false });
          }
        }
        stepFocusRender = renderFocusState(currentFocusState, {
          forRuntimeTail: true,
          scopeIds: {
            turn: currentTurnId,
            task: activeRunId,
            project: turnOpts?.runContext?.workspaceId || turnOpts?.workspaceId || effectiveWorkspace,
          },
          latestUserText: latestUserForFocus,
          hasPriorHistory: userTurnCount > 1 || hasCheckpointFrame,
        });
      } catch { /* FocusState 同步异常绝不阻断主对话 */ }

      // ★ CCP 物理缓存最优包尾分段（S1 FocusState → S2 统一编译记忆块 → 一次性瞬态提醒）：
      //   正文 [S0 唯一 system + tools] → [S3 热历史] → [S4 当前轮] 逐字节 append-only，
      //   包尾 <runtime_tail> 承载 S1 FocusState + S2 记忆（HMM / ECHO / 整轮冻结插件段 / 问答 / 运行时上下文）+ 瞬态附注
      const focusTailSection = stepFocusRender.text
        ? { id: 'focus-state', text: stepFocusRender.text }
        : null;
      const turnVerifier=this.__echoKernel?.turnRecheck;
      const reviewSection=turnVerifier?.filterSection
        ? turnVerifier.filterSection(turnEchoTraceId,sessionId,frozenEchoKernelSection,turnPresentedEvidence)
        : frozenEchoKernelSection;
      const stepTailSections = buildCcpTailSections({
        focusSection: focusTailSection,
        memorySections: [
          ...reconcileHandoff(Array.isArray(headerSlots.tailSections) ? headerSlots.tailSections : [],
            turnPresentedEvidence, turnStagedPageIns, turnRejectedPages),
          reviewSection,
          ...frozenPluginTailSections,
          runtimeCtxSection,
        ].filter(Boolean),
        transientSections: [
          ...pendingTailNotes,
          steerTailNote,
        ].filter(Boolean),
      });
      pendingTailNotes = [];   // 已交给本次请求的包尾；下一次请求重新生成

      // 带图对话在整轮多步调用内保持锚定于同一条 user 帧，防止第 2 步丢图打穿前缀缓存
      const userImages = Array.isArray(turnOpts?.latestImages) && turnOpts.latestImages.length
        ? turnOpts.latestImages
        : null;

      // 每步热读最新 this.config.context，确保设置窗热改 context.* 在运行期立刻生效
      ({
        ctxCfg,
        maxFramesCfg,
        explicitCfgBudget,
        checkpointBaseCfg,
        keepTailCfg,
        keepRawTailCfg,
        foldToolCharsCfg,
        watermarkRatioCfg,
        compactRatioCfg,
        prefixCacheModeCfg,
        turnFoldPressureCharsCfg,
        stepMaskBatchStrideCfg,
        stepMaskEnabledCfg,
        stepMaskKeepStepsCfg,
        stepMaskMinCharsCfg,
        stepMaskPressureCharsCfg,
        foldingModeCfg,
        greenRatioCfg,
        yellowRatioCfg,
        stickyImagesUntilEpochCfg,
      } = resolveLiveCtxParams());

      // ★ 按当前模型有效窗口动态计算本步预算（用户手动指定 > 上游接口自动拉取 > 内置预设 > context.windowTokens / 默认 1M）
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

      const rawOutputForFrame = (callId, frame) => {
        const record = this.getToolOutput(sessionId, callId, {
          turnId: frame && frame.turnId,
          step: frame && frame.step,
          toolPtr: frame && frame.toolPtr,
        });
        if (!record || (record.turnId && record.turnId !== frame.turnId)
          || (frame.step != null && record.step !== frame.step)) return null;
        return record;
      };
      const effectivePackerMode = turnOpts && turnOpts.packerMode !== undefined
        ? turnOpts.packerMode
        : (ctxCfg && ctxCfg.packerMode !== undefined ? ctxCfg.packerMode : 'dsb');
      const effectiveMemoryCandidates = Array.isArray(turnOpts?.memoryCandidates)
        ? turnOpts.memoryCandidates
        : null;
      const effectiveMemoryCouplings = Array.isArray(turnOpts?.memoryCouplings)
        ? turnOpts.memoryCouplings
        : [];
      const effectiveMemoryBudget = turnOpts && turnOpts.memoryBudget !== undefined
        ? turnOpts.memoryBudget
        : (ctxCfg && ctxCfg.memoryBudget !== undefined ? ctxCfg.memoryBudget : null);

      const effectiveMemoryAtomicGroups = Array.isArray(turnOpts?.memoryAtomicGroups)
        ? turnOpts.memoryAtomicGroups
        : turnEchoAtomicGroups;
      const effectiveMemoryPairCouplings = Array.isArray(turnOpts?.memoryPairCouplings)
        ? turnOpts.memoryPairCouplings
        : turnEchoPairCouplings;

      const prevFoldingBand = (this.__sessionFoldingBands instanceof Map && this.__sessionFoldingBands.get(sessionId)) || 'GREEN';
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
        foldingMode: foldingModeCfg,
        greenRatio: greenRatioCfg,
        yellowRatio: yellowRatioCfg,
        prevBand: prevFoldingBand,
        stepMaskEnabled: stepMaskEnabledCfg,
        stepMaskKeepSteps: stepMaskKeepStepsCfg,
        stepMaskMinChars: stepMaskMinCharsCfg,
        stepMaskPressureChars: stepMaskPressureCharsCfg,
        turnFoldPressureChars: turnFoldPressureCharsCfg,
        stepMaskBatchStride: stepMaskBatchStrideCfg,
        pinRegistry: turnPinRegistry,
        foldingFeedbackState,
        committedMaskedKeys: sessionCommittedMasked,
        stickyImagesUntilEpoch: stickyImagesUntilEpochCfg,
        currentTurnId,
        isLifecycleActive: resolveLifecycleActive,
        getActiveRawOutput: (id, frame) => rawOutputForFrame(id, frame)?.content ?? null,
        getActiveRawArgs: (id, frame) => rawOutputForFrame(id, frame)?.args ?? null,
        turnThinkingMap,
        // maxFrames is retained as a batch hint for compatibility. Context assembly
        // always reads to the checkpoint boundary before selecting active history.
        maxFrames: maxFramesCfg,
        maxTokens: stepBudgetTokens,
        keepTailFrames: keepTailCfg,
        keepRawTail: keepRawTailCfg,
        foldToolChars: foldToolCharsCfg,
        compactWatermarkRatio: watermarkRatioCfg,
        autoCompact: allowSyncAutoCompact,
        readonly: readonlyEnabled(),
        tools: canonicalSpecs,
        toolLoadMode,
        preserveToolOrder: toolLoadMode === 'tiered',
        checkpointOpts: stepCheckpointOpts,
        packerMode: effectivePackerMode,
        memoryCandidates: effectiveMemoryCandidates,
        memoryCouplings: effectiveMemoryCouplings,
        memoryAtomicGroups: effectiveMemoryAtomicGroups,
        memoryPairCouplings: effectiveMemoryPairCouplings,
        memoryBudget: effectiveMemoryBudget,
        // P0-05: 贯通同一预算代际快照、暂存冷回页与延迟提交（最终发送前校验结算成功后一次性提交）
        generationId: turnBudgetSnapshot?.generationId ?? null,
        budgetGeneration: turnBudgetSnapshot?.budgetGeneration ?? null,
        pageCap: turnOpts?.pageCap ?? null,
        pageInTokens: turnOpts?.pageInTokens ?? null,
        singlePageTokens: turnOpts?.singlePageTokens ?? null,
        stagedPageIns: (!turnPageInsCommitted && turnStagedPageIns.length > 0) ? turnStagedPageIns : [],
        activePtrs: this.__pagedOutRegistry || null,
        pagedOutPtrs: turnBudgetSnapshot?.pagedOutPtrSnapshot ?? [],
        tokenizerId: turnBudgetSnapshot?.budgetGeneration?.tokenizerId ?? (turnOpts?.tokenizerId || 'estimate-tokens-v1'),
        deferCommit: true,
      });

      // 先做无副作用装配，再结合真实 usage 校准值与切模型窗口变化决定是否触发异步两段式检查点压缩
      lastBuildPrepared = buildPrepared;
      let prepared = buildPrepared(false);
      // 同步记录当前会话自适应水位档位与已遮蔽条目（支撑极端超限只驱逐已折帧）
      if (prepared.foldingState && prepared.foldingState.band) {
        if (!(this.__sessionFoldingBands instanceof Map)) this.__sessionFoldingBands = new Map();
        this.__sessionFoldingBands.set(sessionId, prepared.foldingState.band);
      }
      if (prepared.stepMasked && Array.isArray(prepared.stepMasked.items)) {
        for (const it of prepared.stepMasked.items) {
          if (it && (it.ptr || it.callId)) {
            this.markToolOutputMasked(currentTurnId, it.ptr || it.callId);
          }
        }
      }
      let asyncCompacted = null;
      let calibratedTotalTokens = this.__tokenCalibrator.refineEstimate({
        modelId: effectiveProfile.model,
        sessionId,
        rawEstimated: prepared.totalTokens,
      });
      let calibratedWatermark = stepBudgetTokens > 0 ? calibratedTotalTokens / stepBudgetTokens : prepared.watermarkRatio;
      const shrunkByModelSwitch = prevStepBudget !== null
        && stepBudgetTokens < prevStepBudget
        && calibratedTotalTokens >= stepBudgetTokens;

      // ★ 换气 v3.0 Stage 2 Cache-Aware 守门（仅在 Stage 1 步级无损遮蔽后仍超水位且预计净省值得击穿 KV Cache 时触发）
      const historySlotTokens = Number(prepared?.slotTokens?.history || 0) + Number(prepared?.slotTokens?.input || 0);
      const stepsSinceLastCompact = steps - lastAutoCompactStep;
      const historyGrowthSinceCompact = historySlotTokens - lastAutoCompactHistoryTokens;
      const epochGate = shouldTriggerEpochCompaction({
        calibratedWatermark,
        watermarkThreshold: watermarkRatioCfg,
        shrunkByModelSwitch,
        historySlotTokens,
        budgetTokens: stepBudgetTokens,
        stepsSinceLastCompact,
        historyGrowthSinceCompact,
        compactRatio: compactRatioCfg,
      });

      const activeCompactBackoff = shrunkByModelSwitch ? null : this.getCompactBackoff(sessionId);
      // Preserve the full overflow protection. Only defer a speculative
      // watermark checkpoint while a completed image awaits its closing reply.
      const pendingImage=turnOpts?.origin==='aurabot' && typeof turnOpts.hasPendingImageReply==='function'
        && turnOpts.hasPendingImageReply()===true;
      const deferOptionalCheckpoint=pendingImage && !shrunkByModelSwitch &&
        calibratedWatermark<1 && Number(prepared.watermarkRatio??calibratedWatermark)<1;
      if (pendingImage) stepCheckpointOpts.modelFill=false;
      const canRunAutoCompact = turnOpts?.autoCompact !== false
        && !deferOptionalCheckpoint
        && !readonlyEnabled()
        && epochGate.allow
        && !activeCompactBackoff
        && prepared.frames.length > keepTailCfg;

      const disabledOrReadonly = turnOpts?.autoCompact === false || readonlyEnabled();
      let autoCompactTelemetry = buildAutoCompactTelemetry({
        state: (!disabledOrReadonly && !epochGate.allow)
          ? AUTO_COMPACT_STATES.GATE_REJECTED
          : AUTO_COMPACT_STATES.NOT_INVOKED,
        reasonCode: turnOpts?.autoCompact === false
          ? 'auto_compact_disabled'
          : (readonlyEnabled()
            ? 'readonly_mode'
            : (!epochGate.allow
              ? (epochGate.reason || 'gate_rejected')
              : (activeCompactBackoff
                ? 'backoff_cooldown'
                : (deferOptionalCheckpoint ? 'pending_image_reply' :
                  (prepared.frames.length <= keepTailCfg ? 'below_min_frames' : 'not_invoked'))))),
        threshold: watermarkRatioCfg,
        calibratedWatermark,
        budgetTokens: stepBudgetTokens,
        historySlotTokens,
        backoffActive: Boolean(activeCompactBackoff),
        backoffCount: activeCompactBackoff ? (Number(activeCompactBackoff.consecutiveFailures) || 0) : 0,
        estimatedNetSave: Number(epochGate.estNetSave || 0),
        actualNetSave: 0,
      });

      if (canRunAutoCompact) {
        const preCompactFrames = Array.isArray(prepared.frames) ? prepared.frames.slice(0, Math.max(0, prepared.frames.length - keepTailCfg)) : [];
        let cRes = null;
        let compactErr = null;
        try {
          cRes = await compactNativeSessionAsync({
            store: this.store,
            sessionId,
            reason: shrunkByModelSwitch ? 'model-switch' : 'watermark',
            keepTailFrames: keepTailCfg,
            ratio: compactRatioCfg,
            maxFrames: Number.MAX_SAFE_INTEGER,
            force: shrunkByModelSwitch,
            budgetTokens: stepBudgetTokens,
            llm: this.llm,
            cachedMessages: prevStepMessages,
            callOpts: llmCallOpts,
            checkpointOpts: stepCheckpointOpts,
          });
        } catch (err) {
          compactErr = err;
        }
        const fallbackAttempts = Number(cRes?.adaptiveFallback?.attemptCount || cRes?.telemetry?.adaptiveFallback?.attemptCount || 0);
        if (compactErr || !cRes || cRes.ok === false) {
          const errCode = (cRes && (cRes.code || cRes.skippedReason))
            || (compactErr && (compactErr.code || compactErr.name))
            || 'compact_commit_error';
          const backoff = this.recordCompactSkipBackoff(sessionId, errCode, cRes && cRes.fidelityBlockDetails ? cRes.fidelityBlockDetails : null);
          autoCompactTelemetry = buildAutoCompactTelemetry({
            state: AUTO_COMPACT_STATES.COMMIT_FAILED,
            reasonCode: errCode,
            errorCode: errCode,
            threshold: watermarkRatioCfg,
            calibratedWatermark,
            budgetTokens: stepBudgetTokens,
            historySlotTokens,
            backoffActive: Boolean(backoff),
            backoffCount: backoff ? (Number(backoff.consecutiveFailures) || 1) : 1,
            fallbackAttempts,
            estimatedNetSave: Number(cRes?.proposedSavedTokens ?? epochGate.estNetSave ?? 0),
            actualNetSave: 0,
            fidelityBlocked: false,
          });
          emit({
            kind: 'context_compact_skipped',
            type: 'context_compact_skipped',
            sessionId,
            step: steps,
            reason: errCode,
            skippedReason: errCode,
            watermark: Number(calibratedWatermark.toFixed(4)),
            consecutiveFailures: backoff ? backoff.consecutiveFailures : 1,
            cooldownMs: backoff ? backoff.cooldownMs : 0,
            cooldownUntilMs: backoff ? backoff.cooldownUntilMs : 0,
            autoCompactTelemetry,
            error: compactErr ? String(compactErr.message || compactErr) : (cRes && cRes.error ? String(cRes.error) : errCode),
          });
          if(logCompactAttempt(backoff)) {
            try {
              this.store.append(sessionId,FRAME.EVENT,{
                kind:'context-compact-skipped',turnId:currentTurnId,step:steps,
                skippedReason:/^[A-Za-z0-9_.-]{1,60}$/u.test(errCode)?errCode:'compact_commit_error',
                consecutiveFailures:backoff.consecutiveFailures,cooldownMs:backoff.cooldownMs,
                watermark:Number(calibratedWatermark.toFixed(4)),compactCounters:compactFailureCounters(cRes),
                autoCompactTelemetry:{...autoCompactTelemetry,reasonCode:'compact_commit_error',errorCode:'compact_commit_error'}
              });
            } catch { /* a diagnostic cannot interrupt the turn */ }
          }
        } else if (cRes.compacted) {
          asyncCompacted = cRes;
          this.clearCompactBackoff(sessionId);
          autoCompactTelemetry = buildAutoCompactTelemetry({
            state: AUTO_COMPACT_STATES.COMMITTED,
            reasonCode: cRes.reason || (shrunkByModelSwitch ? 'model-switch' : 'watermark'),
            threshold: watermarkRatioCfg,
            calibratedWatermark,
            budgetTokens: stepBudgetTokens,
            historySlotTokens,
            backoffActive: false,
            backoffCount: 0,
            fallbackAttempts,
            estimatedNetSave: Number(cRes.proposedSavedTokens ?? epochGate.estNetSave ?? cRes.savedTokens ?? 0),
            actualNetSave: Number(cRes.savedTokens || 0),
            fidelityBlocked: false,
          });
          // epoch 压缩切换新纪元：清理旧纪元的单调前缀遮蔽锁定表
          sessionCommittedMasked.clear();
          // P0-07: 换气 × ECHO 双向契约——向工作集传完整 pagedOutBindings（含 epoch/sourceId/namespace/acl/contentHash）而非裸门牌
          if (!this.__pagedOutRegistry) this.__pagedOutRegistry = createPagedOutRegistry();
          const pagedContract = extractPagedOutContract(preCompactFrames, sessionId, {
            aclScope: turnOpts?.aclScope ?? 'default',
            ...(turnOpts?.contentEpoch != null ? { contentEpoch: turnOpts.contentEpoch } : {}),
            ...(turnOpts?.sourceId != null ? { sourceId: turnOpts.sourceId } : {}),
          });
          this.__pagedOutRegistry.record(sessionId, pagedContract.pagedOutBindings);
          if (this.__echoKernel && typeof this.__echoKernel.recordPageOut === 'function') {
            this.__echoKernel.recordPageOut({ sessionId, ptrs: pagedContract.pagedOutBindings });
          }
          if (!shrunkByModelSwitch) {
            lastAutoCompactStep = steps;
          }
          turnThinkingMap.clear();
          prepared = buildPrepared(false);
          const postHistoryTokens = Number(prepared?.slotTokens?.history || 0) + Number(prepared?.slotTokens?.input || 0);
          if (!shrunkByModelSwitch) {
            lastAutoCompactHistoryTokens = postHistoryTokens;
          }
          calibratedTotalTokens = this.__tokenCalibrator.refineEstimate({
            modelId: effectiveProfile.model,
            sessionId,
            rawEstimated: prepared.totalTokens,
          });
          calibratedWatermark = stepBudgetTokens > 0 ? calibratedTotalTokens / stepBudgetTokens : prepared.watermarkRatio;
        } else {
          // ★ P0 修复（原 loop.mjs:3008 静默吞错）：结构化记录 skip 原因、发射诊断事件并启用指数退避冷却
          const skipReason = (cRes && (cRes.skippedReason || cRes.reason))
            || 'compact_not_applied';
          const backoff = this.recordCompactSkipBackoff(sessionId, skipReason, cRes && cRes.fidelityBlockDetails ? cRes.fidelityBlockDetails : null);
          autoCompactTelemetry = buildAutoCompactTelemetry({
            state: AUTO_COMPACT_STATES.CANDIDATE_FAILED,
            reasonCode: skipReason,
            threshold: watermarkRatioCfg,
            calibratedWatermark,
            budgetTokens: stepBudgetTokens,
            historySlotTokens,
            backoffActive: Boolean(backoff),
            backoffCount: backoff ? (Number(backoff.consecutiveFailures) || 1) : 1,
            fallbackAttempts,
            estimatedNetSave: Number(cRes?.proposedSavedTokens ?? epochGate.estNetSave ?? 0),
            actualNetSave: 0,
            fidelityBlocked: skipReason === 'fidelity-blocked',
          });
          const diagPayload = {
            kind: 'context_compact_skipped',
            type: 'context_compact_skipped',
            sessionId,
            step: steps,
            reason: skipReason,
            skippedReason: skipReason,
            watermark: Number(calibratedWatermark.toFixed(4)),
            consecutiveFailures: backoff ? backoff.consecutiveFailures : 1,
            cooldownMs: backoff ? backoff.cooldownMs : 0,
            cooldownUntilMs: backoff ? backoff.cooldownUntilMs : 0,
            autoCompactTelemetry,
            ...(cRes && cRes.fidelityBlockDetails ? { fidelityBlockDetails: cRes.fidelityBlockDetails } : {}),
            ...(cRes && cRes.error ? { error: String(cRes.error) } : {}),
          };
          emit(diagPayload);
          if (logCompactAttempt(backoff)) {
            console.warn(
              `[AgentSoul] compactNativeSessionAsync skipped (sid=${sessionId}, step=${steps}, reason=${skipReason}, watermark=${(calibratedWatermark * 100).toFixed(1)}%, backoff=${backoff.cooldownMs}ms)`
            );
            try {
              this.store.append(sessionId, FRAME.EVENT, {
                kind: 'context-compact-skipped',
                turnId: currentTurnId,
                step: steps,
                skippedReason: skipReason,
                consecutiveFailures: backoff.consecutiveFailures,
                cooldownMs: backoff.cooldownMs,
                watermark: Number(calibratedWatermark.toFixed(4)),
                compactCounters: compactFailureCounters(cRes),
                autoCompactTelemetry,
              });
            } catch { /* 诊断帧写入失败绝不打断主对话 */ }
          }
        }
      }

      this.recordSessionBudget(sessionId, {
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
        sixSlots: prepared.sixSlots || null,
        dsbDecisionSummary: prepared.dsbDecisionSummary || null,
        foldingState: prepared.foldingState || null,
        autoCompactTelemetry,
      });

      const compactedInfo = asyncCompacted || prepared.compacted;
      if (compactedInfo && compactedInfo.compacted) {
        turnAnchorUserSeq = findLatestUserSeq();
        emitFocus({ phase: 'compacting', tool: null, label: '已自动压缩整理上下文' });
        emit({
          kind: 'context_compacted',
          type: 'context_compacted',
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
      if (turnOpts?.promptTraceStore && typeof turnOpts.promptTraceStore.record === 'function') {
        const traceRows = turnOpts.promptTraceStore.record({
          sessionId,
          runId: activeRunId || turnOpts.runContext?.runId,
          turnId: currentTurnId,
          step: steps,
          sections: stepTailSections,
        });
        if (traceRows.length) {
          try {
            this.store.append(sessionId, FRAME.EVENT, {
              kind: 'prompt_trace', turnId: currentTurnId, step: steps,
              traces: traceRows.map(({ traceId, sectionId, source, contentHash, bytes, pointer }) => ({ traceId, sectionId, source, contentHash, bytes, ...(pointer ? { pointer } : {}) })),
            });
          } catch { /* trace metadata failure does not interrupt model execution */ }
          try {
            taskRunManager?.store?.appendEvent(activeRunId, 'prompt.trace.recorded', {
              turnId: currentTurnId, step: steps, traceIds: traceRows.map((row) => row.traceId),
            });
          } catch { /* trace journal failure does not interrupt model execution */ }
        }
      }
      let currFp = prepared.prefixFingerprint || computePrefixFingerprint(messages, canonicalSpecs, { preserveToolOrder: toolLoadMode === 'tiered' });
      const prevFp = this.__sessionPrefixFingerprints.get(sessionId) || null;
      let stability = analyzePrefixCacheStability(prevFp, currFp);
      this.#setBoundedMap(this.__sessionPrefixFingerprints, sessionId, currFp, this.__maxSessionPrefixFingerprints);

      let ccpReport = buildCcpReport({
        prepared,
        focusState: currentFocusState,
        focusRender: stepFocusRender,
        tailSections: stepTailSections,
        material: slotMaterial,
        materialItems: Array.isArray(turnOpts?.materialItems) ? turnOpts.materialItems : [],
        echoTrace: turnEchoTrace,
        sessionId,
        turnId: currentTurnId,
        step: steps,
        provider: effectiveProfile.id || '',
        protocol: effectiveProfile.protocol || 'openai',
        model: effectiveProfile.model || '',
        prefixFingerprint: currFp,
        stability,
        compacted: Boolean(compactedInfo && compactedInfo.compacted),
        overflowRetried: false,
        autoCompactTelemetry,
        thrashDiagnostics: this.__pagedOutRegistry ? this.__pagedOutRegistry.getThrashDiagnostics(sessionId) : null,
      });

      const persistStepManifest = (status, extra = {}) => {
        try {
          const baseDraft = ccpReport && ccpReport.manifestDraft ? ccpReport.manifestDraft : {};
          const payload = {
            ...baseDraft,
            status,
            ...(extra.errorCode ? { errorCode: extra.errorCode } : {}),
            reconciliation: {
              ...(baseDraft.reconciliation || {}),
              ...(extra.usage && extra.usage.inputTokens !== undefined && extra.usage.inputTokens !== null && Number.isFinite(Number(extra.usage.inputTokens)) ? {
                providerInputTokens: Math.max(0, Math.round(Number(extra.usage.inputTokens))),
                providerDeltaFromCompiled: Math.round(Number(extra.usage.inputTokens)) - Number(baseDraft.reconciliation?.compiledTotalTokens ?? prepared.totalTokens ?? 0),
              } : {}),
            },
            cache: {
              ...(baseDraft.cache || {}),
              ...(extra.usage ? {
                inputTokens: extra.usage.inputTokens ?? null,
                outputTokens: extra.usage.outputTokens ?? null,
                cacheReadTokens: extra.usage.cacheReadTokens ?? null,
                cacheWriteTokens: extra.usage.cacheWriteTokens ?? null,
                cacheHitRatio: extra.usage.cacheHitRatio ?? null,
                cacheHitRate: extra.usage.cacheHitRate ?? extra.usage.cacheHitRatio ?? null,
                cacheFieldPresent: Boolean(extra.usage.cacheFieldPresent),
              } : {}),
            },
            at: extra.at || new Date().toISOString(),
          };
          const recRes = recordCompileManifest(this.store, sessionId, payload, { readonly: readonlyEnabled() });
          return recRes && recRes.record ? recRes.record : null;
        } catch {
          return null;
        }
      };

      if (signal && signal.aborted) {
        persistStepManifest('aborted', { errorCode: String((signal && signal.reason) || 'aborted_before_llm') });
        return finishAborted('before-llm');
      }

      // Validate the settlement before sending. Commit page residency only
      // after the accepted attempt, including the rebuilt overflow retry.
      const settleDeliveredPages = () => {
        if (!turnPageInsCommitted && turnBudgetSnapshot && prepared?.budgetSettlement) {
          const finalSettle = prepared.budgetSettlement;
          if (finalSettle.ok === true) {
            let commitRes = null;
            if (this.__echoKernel && typeof this.__echoKernel.commitPageIns === 'function') {
              commitRes = this.__echoKernel.commitPageIns({
                sessionId,
                generationId: turnBudgetSnapshot.generationId,
                settlement: finalSettle,
                workingSetRegistry: this.__pagedOutRegistry,
                acceptedEchoItems: turnEchoAcceptedCount,
              });
            } else if (this.__pagedOutRegistry && typeof this.__pagedOutRegistry.commitActivePtrs === 'function') {
              commitRes = this.__pagedOutRegistry.commitActivePtrs(sessionId, finalSettle, {
                generationId: turnBudgetSnapshot.generationId,
                acceptedEchoItems: turnEchoAcceptedCount,
              });
            }
            if (commitRes && commitRes.committed === true) {
              turnPageInsCommitted = true;
            }
          } else if (this.__echoKernel && typeof this.__echoKernel.commitPageIns === 'function') {
            // 结算不可行（INFEASIBLE_HARD_BUDGET）：只记录撤销，绝不污染工作集热页
            this.__echoKernel.commitPageIns({
              sessionId,
              generationId: turnBudgetSnapshot.generationId,
              settlement: finalSettle,
              workingSetRegistry: this.__pagedOutRegistry,
              acceptedEchoItems: turnEchoAcceptedCount,
            });
          }
        }
      };
      if (prepared?.budgetSettlement?.ok === false) settleDeliveredPages();

      lastLlmStartAt = Date.now();
      emitFocus({
        phase: 'thinking',
        tool: null,
        label: steps === 1 ? '正在思考与规划…' : '正在分析工具结果并规划下一步…',
      });

      // ★ 器官观察点：调用前
      const obs = { step: steps, sessionId, text: '', reasoning: '', hasOutput: false };
      for (const o of this.organs) { try { o.beforeCall && o.beforeCall(obs); } catch {} }

      // ★ 换气（过程判据）：监视推理过程（兼顾 organs.huanqi.enabled 总开关与 huanqi.processGuard）
      const hqMasterEnabled = !(this.config.organs && this.config.organs.huanqi && this.config.organs.huanqi.enabled === false);
      const guard = (hqMasterEnabled && !(this.config.huanqi && this.config.huanqi.processGuard === false))
        ? createProcessGuard(this.config.huanqi && this.config.huanqi.processGuardOptions)
        : null;

      const invokeLlmOnce = async (reqMessages, reqTail) => {
        let announced=false;
        const announce=({action,shy,source})=>{
          if(announced||signal?.aborted||!(source==='tag'?companion?.enableActionTag:companion?.enableMood))return;
          announced=true;
          emit({kind:'companion_action',sessionId,action,shy,source});
        };
        const tagFilter=companion?createStreamingActionTagFilter(announce):null;
        const res = await callLlmWithAbort(reqMessages, canonicalSpecs, (ch) => {
          if (signal && signal.aborted) return;
          if(waitForDelegation && ch.type==='text'){obs.text+=ch.delta;return}
          if(tagFilter&&ch.type==='text'){
            const delta=tagFilter.push(ch.delta);
            if(!delta)return;
            ch={...ch,delta};
          }
          if (ch.type === 'text') obs.text += ch.delta;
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
        if(companion && res && !signal?.aborted){
          const delta=tagFilter.flush();
          if(delta){obs.text+=delta;emit({kind:'delta',type:'text',delta})}
          const parsed=parseCompanionReply(res.text || obs.text,{maxBubbleChars:companion.llmParams.softMaxChars*2});
          const handedOff=waitForDelegation&&Array.isArray(res.toolCalls)&&res.toolCalls.some(tc=>tc?.name===DELEGATE_TOOL_NAME);
          if(!handedOff&&parsed.cleanText){
            announce(parsed);
            if(waitForDelegation)emit({kind:'delta',type:'text',delta:parsed.cleanText});
          }
          // An injected executor must not let unadvertised commands cross
          // from companion mode into the engineering tool registry.
          for(const call of Array.isArray(res.toolCalls)?res.toolCalls:[]){
            if(!visibleToolNames.includes(call.name)||(call.name==='soul_ledger'&&
                !['list','stats'].includes(String(call.args?.action||'list').toLowerCase()))) {
              throw Object.assign(Error('陪伴轨拒绝未授权工具调用'),{code:'TOOL_DISABLED_IN_COMPANION'});
            }
          }
          obs.text=handedOff?'':parsed.cleanText;
        }
        if (prepared?.budgetSettlement?.ok === true) {
          try { settleDeliveredPages(); } catch {
            emit({kind:'echo_pagein_not_committed',sessionId,step:steps});
          }
        }
        // Account for exposure only after a successful provider call. Search
        // hits outside the final prompt are neither citations nor rejections.
        if (reqTail?.sections?.some(s => s.id === 'echo-reflex-kernel')) {
          for (const item of turnPresentedEvidence) {
            if (item.ptr && item.rendered && reqTail.text.includes(item.rendered)) {
              this.__echoKernel?.turnRecheck?.present?.(turnEchoTraceId,sessionId,item);
              if (item.body) noteDelivery(item);
            }
          }
        }
        if (prepared?.budgetSettlement?.ok && turnPageInsCommitted) {
          for (const page of prepared.budgetSettlement.committedPageIns || []) {
            if (page?.ptr && reqTail?.text?.includes('[COLD_PAGE_IN '+page.ptr+'] ')) noteDelivery(page);
          }
        }
        if (guard) {
          const vf = guard.final();
          if (vf && vf.shouldBreak) throw new HuanqiBreak(vf);
        }
        return companion && res ? {...res,text:obs.text} : res;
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
              currFp = prepared.prefixFingerprint || computePrefixFingerprint(messages, canonicalSpecs, { preserveToolOrder: toolLoadMode === 'tiered' });
              stability = analyzePrefixCacheStability(prevFp, currFp);
              this.#setBoundedMap(this.__sessionPrefixFingerprints, sessionId, currFp, this.__maxSessionPrefixFingerprints);
              ccpReport = buildCcpReport({
                prepared,
                focusState: currentFocusState,
                focusRender: stepFocusRender,
                tailSections: stepTailSections,
                material: slotMaterial,
                materialItems: Array.isArray(turnOpts?.materialItems) ? turnOpts.materialItems : [],
                echoTrace: turnEchoTrace,
                sessionId,
                turnId: currentTurnId,
                step: steps,
                provider: effectiveProfile.id || '',
                protocol: effectiveProfile.protocol || 'openai',
                model: effectiveProfile.model || '',
                prefixFingerprint: currFp,
                stability,
                compacted: true,
                overflowRetried: true,
              });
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
          persistStepManifest('aborted', { errorCode: String((signal && signal.reason) || (e && e.message) || 'aborted') });
          if (obs.text || obs.reasoning) {
            try {
              this.store.append(sessionId, FRAME.ASSISTANT, {
                text: obs.text || '',
                turnId: currentTurnId,
                step: steps,
                ...(obs.reasoning ? { reasoning: obs.reasoning } : {}),
              });
            } catch (appendErr) {
              console.warn('[agent/loop] 中止时追加部分回复帧失败:', String((appendErr && appendErr.message) || appendErr).slice(0, 160));
            }
          }
          return finishAborted('during-llm', obs.text || '');
        }
        if (e && e.__huanqiBreak) {
          const d = e.detail || {};
          persistStepManifest('huanqi_break', { errorCode: String(d.reason || 'huanqi_break') });
          if (obs.text || obs.reasoning) {
            this.store.append(sessionId, FRAME.ASSISTANT, {
              text: obs.text || '',
              turnId: currentTurnId,
              step: steps,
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
          emit({
            kind: 'huanqi-break',
            type: 'huanqi-break',
            sessionId,
            step: steps,
            reason: d.reason || null,
            chars: Number(d.chars) || 0,
            tailSpan: Number(d.tailSpan) || 0,
            repeatRatio: Number(d.repeatRatio) || 0,
          });

          // ★ 换气双栖自愈：流式过程判据掐断时，若为原生内嵌会话则原地检查点压缩隔离污染段
          let nativeCompact = null, nativeCompactSkip = null;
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
                compactRatio: compactRatioCfg,
                force: true,
                rejectNonPositiveSavings: true,
              });
              if (cRes && cRes.ok && cRes.compacted) {
                nativeCompact = cRes;
                emit({
                  kind: 'context_compacted',
                  type: 'context_compacted',
                  sessionId,
                  step: steps,
                  savedTokens: Number(cRes.savedTokens) || 0,
                  summarySeq: cRes.summarySeq ?? null,
                  coveredFromSeq: cRes.coveredFromSeq ?? null,
                  coveredToSeq: cRes.coveredToSeq ?? null,
                  compactedFrames: Number(cRes.compactedFrames) || 0,
                  ptr: cRes.ptr || null,
                  reason: 'huanqi-break',
                });
              } else {
                nativeCompactSkip={ reason:'huanqi-break',skippedReason:cRes?.skippedReason||'unavailable',
                  savedTokens:0,counts:compactFailureCounters(cRes) };
                emit({kind:'context_compact_skipped',type:'context_compact_skipped',sessionId,step:steps,...nativeCompactSkip});
              }
            }
          } catch { /* 自愈压缩失败绝不掩盖原始 huanqiBreak */ }

          failOpenSteps();
          emitFocus({ phase: 'idle', tool: null, label: '已触发换气过程熔断' });
          return {
            text: obs.text || lastText,
            steps,
            maxSteps,
            huanqiBreak: d,
            ...(nativeCompact ? { nativeCompact } : {}),
            ...(nativeCompactSkip ? {nativeCompactSkip} : {}),
          };
        }
        const msg = String((e && e.message) || e);
        persistStepManifest('error', { errorCode: String((e && (e.code || e.name)) || msg || 'llm_error') });
        failOpenSteps();
        emitFocus({ phase: 'idle', tool: null, label: '回合执行出错' });
        this.store.append(sessionId, FRAME.ERROR, { message: msg });
        emit({ kind: 'error', type: 'error', sessionId, step: steps, message: msg });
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
      const usageTelemetry = stepUsage ? (() => {
        const inputTok = toNullableNonNegInt(stepUsage.inputTokens ?? stepUsage.promptTokens);
        const outputTok = toNullableNonNegInt(stepUsage.outputTokens ?? stepUsage.completionTokens);
        const rawRead = stepUsage.cacheReadTokens ?? stepUsage.cachedTokens ?? stepUsage.cache_read_tokens;
        const cacheReadTok = toNullableNonNegInt(rawRead);
        const hasRead = cacheReadTok !== null;
        const rawWrite = stepUsage.cacheWriteTokens ?? stepUsage.cache_creation_input_tokens;
        const cacheWriteTok = toNullableNonNegInt(rawWrite);
        const hasWrite = cacheWriteTok !== null;
        const rawRatio = stepUsage.cacheHitRatio ?? stepUsage.cacheHitRate;
        const parsedRatio = toNullableFiniteNumber(rawRatio);
        const hasRatio = parsedRatio !== null;
        const hitRatio = hasRatio
          ? parsedRatio
          : (hasRead && inputTok !== null && inputTok > 0 ? Number((cacheReadTok / inputTok).toFixed(6)) : null);
        return {
          protocol: stepUsage.protocol || effectiveProfile.protocol || 'openai',
          inputTokens: inputTok,
          outputTokens: outputTok,
          cacheReadTokens: cacheReadTok,
          cacheWriteTokens: cacheWriteTok,
          cacheMissTokens: toNullableNonNegInt(stepUsage.cacheMissTokens),
          cacheHitRatio: hitRatio,
          cacheHitRate: hitRatio,
          cacheFieldPresent: hasRead || hasWrite || hasRatio,
          totalTokens: toNullableNonNegInt(stepUsage.totalTokens),
        };
      })() : null;
      const telemetryAt = new Date().toISOString();
      const prevProviderUsage = this.getSessionProviderUsage(sessionId);
      const measuredInputTok = usageTelemetry ? toNullableNonNegInt(usageTelemetry.inputTokens) : null;
      const measuredCacheReadTok = usageTelemetry ? toNullableNonNegInt(usageTelemetry.cacheReadTokens) : null;
      const measuredCacheHitRatio = usageTelemetry ? toNullableFiniteNumber(usageTelemetry.cacheHitRatio) : null;
      if (measuredInputTok !== null || measuredCacheReadTok !== null || measuredCacheHitRatio !== null) {
        this.#setBoundedMap(this.__sessionProviderUsage, sessionId, {
          lastProviderInputTokens: measuredInputTok !== null ? measuredInputTok : prevProviderUsage.lastProviderInputTokens,
          lastProviderCacheReadTokens: measuredCacheReadTok !== null ? measuredCacheReadTok : prevProviderUsage.lastProviderCacheReadTokens,
          lastProviderCacheHitRatio: measuredCacheHitRatio !== null ? measuredCacheHitRatio : prevProviderUsage.lastProviderCacheHitRatio,
          updatedAt: telemetryAt,
          step: steps,
          turnId: currentTurnId,
        }, this.__maxSessionProviderUsage || 256);
      }
      const liveProviderUsage = this.getSessionProviderUsage(sessionId);
      prevStepMessages = messages;
      prevStepBudget = stepBudgetTokens;
      if (measuredInputTok !== null && measuredInputTok > 0 && this.__tokenCalibrator) {
        this.__tokenCalibrator.observe({
          modelId: effectiveProfile.model,
          sessionId,
          estimatedTokens: prepared.totalTokens,
          actualInputTokens: measuredInputTok,
        });
      }

      // 包尾观测（只报大小与分段，不含内容）；prefix* 指纹只覆盖正文
      const tailTelemetry = runtimeTail
        ? { chars: runtimeTail.chars, sections: runtimeTail.sections.map((s) => s.id) }
        : null;
      const recordedManifest = persistStepManifest('ok', { usage: usageTelemetry, at: telemetryAt });
      const liveReconciliation = ccpReport.reconciliation
        ? {
            ...ccpReport.reconciliation,
            providerInputTokens: measuredInputTok,
            providerDeltaFromCompiled: measuredInputTok !== null
              ? (measuredInputTok - Number(ccpReport.reconciliation.compiledTotalTokens ?? prepared.totalTokens ?? 0))
              : null,
            lastProviderInputTokens: liveProviderUsage.lastProviderInputTokens,
            lastProviderCacheReadTokens: liveProviderUsage.lastProviderCacheReadTokens,
            lastProviderCacheHitRatio: liveProviderUsage.lastProviderCacheHitRatio,
          }
        : null;
      const stepWorkingSet = {
        ...computeWorkingSetBreakdown({
          slotTokens: prepared.slotTokens,
          totalTokens: prepared.totalTokens,
          budgetTokens: prepared.budgetTokens,
          foldedTools: prepared.foldedTools,
          stepMasked: prepared.stepMasked,
          cacheHitRatio: usageTelemetry ? usageTelemetry.cacheHitRatio : null,
        }),
        ccpVersion: CCP_VERSION,
      };
      const liveSixSlots = prepared.sixSlots
        ? {
          ...prepared.sixSlots,
          ...(liveReconciliation ? { reconciliation: liveReconciliation } : {}),
          prefixCacheBoundary: {
            ...prepared.sixSlots.prefixCacheBoundary,
            prefixStable: stability.prefixStable,
            prefixMatchRatio: stability.prefixMatchRatio,
            prefixHash: currFp.fullHash.slice(0, 16),
            systemPrefixHash: prepared.systemPrefixHash,
            toolsHash: currFp.toolsHash.slice(0, 16),
            prefixCacheMode: prepared.prefixCacheMode,
          },
        }
        : null;
      const liveDsbDecisionSummary = prepared.dsbDecisionSummary || null;
      const liveWatchdogStats = activeWatchdog && typeof activeWatchdog.getStats === 'function'
        ? activeWatchdog.getStats()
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
        firstDiffSlot: stability.firstDiffSlot || 'none',
        historyBoundaryChanged: Boolean(stability.historyBoundaryChanged),
        toolSchemaVersionChanged: Boolean(stability.toolSchemaVersionChanged),
        toolsPrefixStableCount: Number(stability.toolsPrefixStableCount) || 0,
        toolsAppendedOnly: Boolean(stability.toolsAppendedOnly),
        toolPrefixPreserved: stability.toolPrefixPreserved !== false,
        toolAppendDeltaTokens: Number(stability.toolAppendDeltaTokens) || 0,
        autoCompactTelemetry,
        prefixHash: currFp.fullHash.slice(0, 16),
        systemPrefixHash: prepared.systemPrefixHash,
        toolsHash: currFp.toolsHash.slice(0, 16),
        sixSlotBreakdown: prepared.sixSlotBreakdown,
        sixSlots: liveSixSlots,
        dsbDecisionSummary: liveDsbDecisionSummary,
        watchdog: liveWatchdogStats,
        ccpVersion: CCP_VERSION,
        ccpSegments: ccpReport.segments,
        reconciliation: liveReconciliation,
        providerInputTokens: measuredInputTok,
        lastProviderInputTokens: liveProviderUsage.lastProviderInputTokens,
        lastProviderCacheReadTokens: liveProviderUsage.lastProviderCacheReadTokens,
        lastProviderCacheHitRatio: liveProviderUsage.lastProviderCacheHitRatio,
        toolLoadMode,
        totalContextTokens: prepared.totalTokens,
        budgetTokens: prepared.budgetTokens,
        watermarkRatio: prepared.watermarkRatio,
        usage: usageTelemetry,
        cacheReadTokens: usageTelemetry ? usageTelemetry.cacheReadTokens : null,
        cacheWriteTokens: usageTelemetry ? usageTelemetry.cacheWriteTokens : null,
        cacheMissTokens: usageTelemetry ? usageTelemetry.cacheMissTokens : null,
        cacheHitRatio: usageTelemetry ? usageTelemetry.cacheHitRatio : null,
        cacheHitRate: usageTelemetry ? usageTelemetry.cacheHitRate : null,
        cacheFieldPresent: usageTelemetry ? Boolean(usageTelemetry.cacheFieldPresent) : false,
        runtimeTail: tailTelemetry,
        foldedTools: prepared.foldedTools,
        stepMasked: prepared.stepMasked,
        foldingState: prepared.foldingState || null,
        workingSet: stepWorkingSet,
        latestManifest: recordedManifest,
        focusState: currentFocusState,
        at: telemetryAt,
      };
      this.#setBoundedMap(this.__sessionEngineSnapshots, sessionId, {
        sessionId,
        step: steps,
        sixSlotBreakdown: prepared.sixSlotBreakdown,
        sixSlots: liveSixSlots,
        dsbDecisionSummary: liveDsbDecisionSummary,
        watchdog: liveWatchdogStats,
        ccpVersion: CCP_VERSION,
        ccpSegments: ccpReport.segments,
        totalContextTokens: prepared.totalTokens,
        budgetTokens: prepared.budgetTokens,
        watermarkRatio: prepared.watermarkRatio,
        prefixCacheMode: prepared.prefixCacheMode,
        prefixStable: stability.prefixStable,
        prefixMatchTokens: stability.prefixMatchTokens,
        prefixMatchRatio: stability.prefixMatchRatio,
        currPrefixRatio: stability.currPrefixRatio,
        breakReason: stability.breakReason,
        firstDiffSlot: stability.firstDiffSlot || 'none',
        historyBoundaryChanged: Boolean(stability.historyBoundaryChanged),
        toolSchemaVersionChanged: Boolean(stability.toolSchemaVersionChanged),
        toolsPrefixStableCount: Number(stability.toolsPrefixStableCount) || 0,
        toolsAppendedOnly: Boolean(stability.toolsAppendedOnly),
        toolPrefixPreserved: stability.toolPrefixPreserved !== false,
        toolAppendDeltaTokens: Number(stability.toolAppendDeltaTokens) || 0,
        autoCompactTelemetry,
        reconciliation: liveReconciliation,
        providerInputTokens: measuredInputTok,
        lastProviderInputTokens: liveProviderUsage.lastProviderInputTokens,
        lastProviderCacheReadTokens: liveProviderUsage.lastProviderCacheReadTokens,
        lastProviderCacheHitRatio: liveProviderUsage.lastProviderCacheHitRatio,
        toolLoadMode,
        prefixHash: currFp.fullHash.slice(0, 16),
        systemPrefixHash: prepared.systemPrefixHash,
        toolsHash: currFp.toolsHash.slice(0, 16),
        usage: usageTelemetry,
        runtimeTail: tailTelemetry,
        foldedTools: prepared.foldedTools,
        stepMasked: prepared.stepMasked,
        foldingState: prepared.foldingState || null,
        workingSet: telemetryEvent.workingSet,
        latestManifest: recordedManifest,
        focusState: currentFocusState,
        updatedAt: telemetryEvent.at,
      }, this.__maxSessionEngineSnapshots);
      emit(telemetryEvent);

      if (signal && signal.aborted) {
        if (result && (result.text || result.reasoning)) {
          this.store.append(sessionId, FRAME.ASSISTANT, {
            text: result.text || '',
            turnId: currentTurnId,
            step: steps,
            ...(result.reasoning ? { reasoning: result.reasoning } : {}),
          });
        }
        return finishAborted('after-llm', (result && result.text) || '');
      }

      if (isContextCurrent && result?.toolCalls?.length && !isContextCurrent()) {
        finishTrackedRunStep(currentRunStepId, { ok: false, error: 'context changed', toolCount: 0 });
        return finishAborted('before-tools');
      }

      if(waitForDelegation && Array.isArray(result?.toolCalls)){
        const call=result.toolCalls.find(tc=>tc?.name===DELEGATE_TOOL_NAME);
        if(call){
          return finishDelegatedReply({store:this.store,sid:sessionId,turnId:currentTurnId,turnOpts,emit,call,signal,usage:result?.usage});
        }
      }

      if (!obs.reasoning && result && result.reasoning) {
        obs.reasoning = String(result.reasoning);
      }

      // 落 assistant 帧（有正文或有推理都记）
      if (result.text || result.reasoning) {
        this.store.append(sessionId, FRAME.ASSISTANT, {
          text: result.text,
          turnId: currentTurnId,
          step: steps,
          ...(result.reasoning ? { reasoning: result.reasoning } : {}),
        });
        if (result.text) { lastText = result.text; emit({ kind: 'text', text: result.text }); }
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
        emit({
          kind: 'huanqi-decl-' + declHit.level,
          type: 'huanqi-decl-' + declHit.level,
          sessionId,
          step: steps,
          level: declHit.level,
          median: Number(declHit.median) || 0,
          window: Array.isArray(declHit.window) ? declHit.window : [],
          chars: Number(declHit.chars) || 0,
          escalated: Boolean(declHit.escalated),
        });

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
                      type: 'context_compacted',
                      sessionId: sid,
                      step: steps,
                      savedTokens: Number(res.savedTokens) || 0,
                      summarySeq: res.summarySeq ?? null,
                      coveredFromSeq: res.coveredFromSeq ?? null,
                      coveredToSeq: res.coveredToSeq ?? null,
                      compactedFrames: Number(res.compactedFrames) || 0,
                      ptr: res.ptr || null,
                      reason: 'huanqi-intervene',
                    });
                  }
                  emit({
                    kind: 'huanqi-intervene-result',
                    type: 'huanqi-intervene-result',
                    sessionId: sid,
                    step: steps,
                    mode: (res && res.mode) || null,
                    stage: (res && res.stage) || null,
                    ok: Boolean(res && res.ok),
                    summarySeq: (res && res.summarySeq) ?? null,
                    savedTokens: Number(res && res.savedTokens) || 0,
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
                compactRatio: compactRatioCfg,
                force: true,
                rejectNonPositiveSavings: true,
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
                  type: 'context_compacted',
                  sessionId: sid,
                  step: steps,
                  savedTokens: Number(cRes.savedTokens) || 0,
                  summarySeq: cRes.summarySeq ?? null,
                  coveredFromSeq: cRes.coveredFromSeq ?? null,
                  coveredToSeq: cRes.coveredToSeq ?? null,
                  compactedFrames: Number(cRes.compactedFrames) || 0,
                  ptr: cRes.ptr || null,
                  reason: 'huanqi-intervene',
                });
              }
              emit({
                kind: 'huanqi-intervene-result',
                type: 'huanqi-intervene-result',
                sessionId: sid,
                step: steps,
                mode: 'native',
                stage: cRes && cRes.compacted ? 'native-compacted' : 'native-skip',
                ok: Boolean(cRes && cRes.ok),
                summarySeq: (cRes && cRes.summarySeq) ?? null,
                savedTokens: Number(cRes && cRes.savedTokens) || 0,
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
        } catch (organErr) {
          console.warn('[agent/loop] 器官 afterCall 执行异常:', String((organErr && organErr.message) || organErr).slice(0, 160));
        }
      }

      // 有工具调用 → 暂存本步内存态思考块 → 执行（只读全批支持并发，含写工具严格串行） → 落盘轻量帧 + Domain 5 → 死循环守卫 → 继续循环
      if (toolCalls.length) {
        if (signal && signal.aborted) {
          return finishAborted('before-tools');
        }

        // ★ 轮内思考载荷按回合、步骤与调用 ID 绑定，仅存于本 turn() 内存。
        const stepThinking = (result && result.thinkingPayload)
          ? result.thinkingPayload
          : (result && result.reasoning && (effectiveProfile.protocol === 'openai' || !effectiveProfile.protocol)
              ? { protocol: 'openai', reasoningContent: String(result.reasoning) }
              : null);
        if (stepThinking) {
          thinkingProfileKey = currentProfileKey;
          for (const tc of toolCalls) {
            if (tc && tc.id) turnThinkingMap.set(toolCallStepKey(currentTurnId, steps, tc.id), stepThinking);
          }
        }

        const hasDuplicateWatchdogCallInBatch = Boolean(activeWatchdog && toolCalls.length > 1) && (() => {
          const seenSigs = new Set();
          for (const c of toolCalls) {
            const sig = computeCallSignature({ toolName: c.name, args: c.args || {}, workspaceHash });
            if (seenSigs.has(sig)) return true;
            seenSigs.add(sig);
          }
          return false;
        })();
        const canParallel = allowParallel && toolCalls.length > 1 && !hasDuplicateWatchdogCallInBatch && toolCalls.every(isParallelReadOnlyCall);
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
          // 2. Promise.all 并发执行，每个调用独立精确计时
          turnToolCount += toolCalls.length;
          const rawResults = await Promise.all(
            toolCalls.map((call, callIdx) => executeOneToolCall(call, callIdx))
          );
          // 3. 落 Domain 5 并准备轻量帧（保持严格原始调用顺序）
          const artifacts = [];
          for (let i = 0; i < toolCalls.length; i++) {
            const call = toolCalls[i];
            const item = rawResults[i] || { res: { ok: false, error: '未知工具返回' }, durationMs: 0, execKey: null };
            artifacts.push(await prepareToolArtifact(call, item.res, {
              durationMs: item.durationMs,
              parallel: true,
              batchSize,
              callOrdinal: i,
              execKey: item.execKey,
            }));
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
          waveStep.durationMs = Math.max(0, Date.now() - waveStartedAt);
          waveStep.status = batchOutcomes.every((x) => x.ok) ? 'done' : 'failed';
          emitSteps();
          if (signal && signal.aborted) {
            finishTrackedRunStep(currentRunStepId, { ok: false, error: 'aborted after tools', toolCount: toolCalls.length });
            return finishAborted('after-tools');
          }
        } else {
          const serialArtifacts = [];
          for (let i = 0; i < toolCalls.length; i++) {
            const call = toolCalls[i];
            if (signal && signal.aborted) {
              for (const a of serialArtifacts) this.store.append(sessionId, FRAME.TOOL_CALL, a.callFramePayload);
              for (const a of serialArtifacts) this.store.append(sessionId, FRAME.TOOL_RESULT, a.resultFramePayload);
              finishTrackedRunStep(currentRunStepId, { ok: false, error: 'aborted during tools', toolCount: serialArtifacts.length });
              return finishAborted('during-tools');
            }
            const fc = classifyToolFocus(call);
            emitFocus({ phase: fc.phase, tool: fc.tool, label: fc.label });
            emit({ kind: 'tool', type: 'tool', sessionId, step: steps, callId: call.id, name: call.name, args: call.args });

            turnToolCount += 1;
            const { res: r, durationMs: callDurationMs, execKey } = await executeOneToolCall(call, i);
            const art = await prepareToolArtifact(call, r, {
              durationMs: callDurationMs,
              parallel: false,
              batchSize,
              callOrdinal: i,
              execKey,
            });
            serialArtifacts.push(art);
            emit(art.sseEvent);
            emitStructuredToolSideEffects(art.r, art.ok, art.content);
            batchOutcomes.push({ ok: art.ok, content: art.content, durationMs: art.durationMs });

            if (signal && signal.aborted) {
              for (const a of serialArtifacts) this.store.append(sessionId, FRAME.TOOL_CALL, a.callFramePayload);
              for (const a of serialArtifacts) this.store.append(sessionId, FRAME.TOOL_RESULT, a.resultFramePayload);
              finishTrackedRunStep(currentRunStepId, { ok: false, error: 'aborted during tools', toolCount: serialArtifacts.length });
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

        // ★ TaskRunManager 步骤收口 + 周期检查点 + 预算核验
        const stepTrackRes = finishTrackedRunStep(currentRunStepId, {
          ok: batchOutcomes.every((x) => x.ok),
          evidence: { toolCount: toolCalls.length, okCount: batchOutcomes.filter((x) => x.ok).length },
          error: batchOutcomes.every((x) => x.ok) ? null : 'tool batch had failure(s)',
          toolCount: toolCalls.length,
        });
        if (stepTrackRes && stepTrackRes.budgetOk === false) {
          const reason = 'TaskRun budget exhausted';
          emit({ kind: 'budget_exhausted', type: 'budget_exhausted', sessionId, step: steps, runId: activeRunId, reason });
          return {
            text: lastText,
            steps,
            maxSteps,
            budgetExhausted: true,
            stopReason: 'budget_exhausted',
            reason,
          };
        }

        // ★ 工具波次结束后即时刷新 FocusState（记录活跃文件 LRU + 当前步进度，只读零写盘）
        try {
          currentFocusState = syncFocusStateDeterministic({
            state: currentFocusState,
            store: this.store,
            sessionId,
            toolCalls,
            turnSteps,
            workspaceRoot,
            persist: !readonlyEnabled(),
            readonly: readonlyEnabled(),
          });
        } catch { /* ignore */ }

        // ★ Issue #40 Watchdog 行为监督硬刹车：若本波次工具执行触发 Watchdog 停机（如 2 次轻推后仍未收敛），立即安全终止回合
        if (activeWatchdog && activeWatchdog.stopped) {
          const wdStats = typeof activeWatchdog.getStats === 'function' ? activeWatchdog.getStats() : null;
          const prevSnap = this.__sessionEngineSnapshots.get(sessionId);
          if (prevSnap && wdStats) {
            this.#setBoundedMap(this.__sessionEngineSnapshots, sessionId, { ...prevSnap, watchdog: wdStats }, this.__maxSessionEngineSnapshots);
          }
          const stopReason = activeWatchdog.stopReason || 'watchdog_behavior_break';
          const reason = (wdStats && wdStats.lastBehaviorSignal && wdStats.lastBehaviorSignal.summary)
            || `watchdog stopped execution (${stopReason})`;
          emit({ kind: 'watchdog_stop', type: 'watchdog_stop', sessionId, step: steps, stopReason, reason, watchdog: wdStats });
          return {
            text: lastText,
            steps,
            maxSteps,
            watchdogStopped: true,
            breakTurn: Boolean(wdStats && wdStats.behaviorBroken),
            stopReason,
            reason,
            watchdog: wdStats,
          };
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
      // Only exposed evidence enters the diagnostic receipt. Ranking changes require human approval.
      let turnEchoOutcome = null;
      if (turnEchoTraceId && this.__echoKernel && typeof this.__echoKernel.observeOutcome === 'function') {
        try {
          const outcome = this.__echoKernel.observeOutcome({
            traceId: turnEchoTraceId,
            deliveredIds: Array.from(turnDeliveredIds),
            deliveredEvidence: Array.from(turnDeliveredEvidence.values()),
            sessionId,
            replyText: lastText || '',
          });
          turnEchoOutcome = outcome || null;
          if (outcome && Array.isArray(outcome.shifts) && outcome.shifts.length > 0) {
            emit({
              kind: 'echo_fitness_shift',
              type: 'echo_fitness_shift',
              sessionId,
              shifts: outcome.shifts,
            });
          }
        } catch { /* 反馈闭环异常绝不影响主回复返回 */ }
      }
      if (turnEchoRecallResult) {
        try {
          const retrievedItems = Array.isArray(turnEchoRecallResult.results) ? turnEchoRecallResult.results : [];
          const injectedItems = turnDeliveredEvidence.size > 0
            ? Array.from(turnDeliveredEvidence.values())
            : turnPresentedEvidence;
          const citedIdsFromOutcome = new Set(
            Array.isArray(turnEchoOutcome?.observations)
              ? turnEchoOutcome.observations
                  .filter((o) => o && o.source === 'cited' && o.id)
                  .map((o) => String(o.id))
              : [],
          );
          const injectedPtrSet = new Set(
            injectedItems.map((it) => String(it?.ptr || it?.key || '').trim()).filter(Boolean),
          );
          const citedItems = [];
          for (const item of retrievedItems) {
            if (!item || item.allowed === false) continue;
            const itemPtr = String(item.ptr || item.key || '').trim();
            if (!itemPtr) continue;
            if (injectedPtrSet.size > 0 && !injectedPtrSet.has(itemPtr) && !turnDeliveredIds.has(itemPtr)) continue;
            const cited = citedIdsFromOutcome.size > 0
              ? citedIdsFromOutcome.has(itemPtr)
              : isMemoryCitedInReply(item, lastText || '', null, turnEchoQuery);
            if (cited) citedItems.push(item);
          }
          const receiptPayload = {
            turnId: currentTurnId,
            ts: new Date().toISOString(),
            sessionId,
            query: turnEchoQuery,
            retrieved: retrievedItems,
            injected: injectedItems,
            cited: citedItems,
            eventDiagnostics: turnEchoEventDiagnostics,
            recallStage: turnEchoStage,
            ms: turnEchoMs,
            asideSelected: turnEchoAsideSelected,
          };
          if (typeof this.__echoKernel?.recordLastTurnReceipt === 'function') {
            this.__echoKernel.recordLastTurnReceipt(receiptPayload);
          } else {
            recordLastTurnEchoReceipt(receiptPayload);
          }
        } catch { /* 三段回执记录异常绝不影响主回复返回 */ }
      }
      // ★ v3.2.0：真实对话回合完成后向事件总线广播 conversation:turn_completed（驱动情绪引擎连续演化，异常隔离绝不阻塞主对话）
      try {
        const bus = this.__bus
          || (pluginHost && pluginHost.bus)
          || (pluginHost && typeof pluginHost.getService === 'function' ? pluginHost.getService('bus') : null);
        if (bus && typeof bus.emit === 'function') {
          let latestUserText = '';
          try {
            const recentForEmotion = this.store && typeof this.store.recent === 'function'
              ? this.store.recent(sessionId, 20)
              : [];
            for (let i = recentForEmotion.length - 1; i >= 0; i--) {
              if (recentForEmotion[i] && recentForEmotion[i].type === FRAME.USER && recentForEmotion[i].text) {
                latestUserText = String(recentForEmotion[i].text);
                break;
              }
            }
          } catch { /* ignore */ }
          const emitRes = bus.emit('conversation:turn_completed', {
            sessionId,
            userText: latestUserText,
            assistantText: lastText || '',
            toolCount: turnToolCount,
            steps,
            atMs: Date.now(),
          });
          if (emitRes && typeof emitRes.catch === 'function') emitRes.catch(() => {});
        }
      } catch { /* 情绪事件发射异常绝不打断主对话 */ }

      finishTrackedRunStep(currentRunStepId, { ok: true, evidence: { finalReplyChars: (lastText || '').length } });
      turnSteps.push({
        title: turnSteps.length === 0 ? '分析需求并生成回复' : '汇总结果并生成回复',
        status: 'done',
        toolCount: 0,
        durationMs: Math.max(0, Date.now() - lastLlmStartAt),
      });
      emitSteps();
      emitFocus({ phase: 'idle', tool: null, label: '本轮已完成' });
      return { text: lastText, steps, maxSteps };
    }

    // 到达步数上限（无工具强制收尾兜底 + 结构化友好停顿 + 一键无缝续跑回执）
    failOpenSteps();
    const limitMessage = unlimited
      ? `无限续航模式已触及单回合防失控安全上限（${steps} / ${stepCap} 步），阶段成果已保存，可一键继续续航。`
      : `当前回合已达到步数上限（${steps} / ${maxSteps} 步），阶段成果已保存，可一键继续执行。`;

    let stepLimitFinalized = false;
    if ((!lastText || !String(lastText).trim()) && !(signal && signal.aborted)) {
      if (turnOpts?.disableStepLimitFinalize !== true && this.llm && typeof lastBuildPrepared === 'function') {
        try {
          const finalizePrepared = lastBuildPrepared(false);
          const finalizeMessages = repairToolMessageProtocol([
            ...(Array.isArray(finalizePrepared.messages) ? finalizePrepared.messages : []),
            {
              role: 'user',
              content: '[系统收尾指令] 当前工具调用步数已达上限，请停止调用任何工具，直接依据上方已经查到的记忆与工具结果，用自然、简洁、诚实的中文回答用户问题；若有未查清之处如实说明。',
            },
          ]);
          let finalizedBuf = '';
          const finRes = await callLlmWithAbort(
            finalizeMessages,
            [],
            (ch) => {
              if (signal && signal.aborted) return;
              if (ch && ch.type === 'text' && ch.delta) {
                finalizedBuf += ch.delta;
                emit({ kind: 'delta', ...ch });
              }
            },
            finalizePrepared.runtimeTail || null,
          );
          const finalizedText = String((finRes && finRes.text) || finalizedBuf || '').trim();
          if (finalizedText) {
            lastText = finalizedText;
            stepLimitFinalized = true;
            this.store.append(sessionId, FRAME.ASSISTANT, {
              text: finalizedText,
              turnId: currentTurnId,
              step: steps,
              stepLimitFinalized: true,
            });
            emit({ kind: 'text', text: finalizedText });
          }
        } catch (finErr) {
          console.warn('[agent/loop] 步数上限无工具收尾调用失败，降级返回 limitMessage:', String((finErr && finErr.message) || finErr).slice(0, 160));
        }
      }
      if (!lastText || !String(lastText).trim()) {
        lastText = limitMessage;
        this.store.append(sessionId, FRAME.ASSISTANT, {
          text: limitMessage,
          turnId: currentTurnId,
          step: steps,
          stepLimitFallback: true,
        });
        emit({ kind: 'text', text: limitMessage });
      }
    }

    emitFocus({ phase: 'idle', tool: null, label: '已达步数上限，等待续跑' });

    this.store.append(sessionId, FRAME.EVENT, {
      kind: 'step-limit',
      step: steps,
      maxSteps,
      ...(unlimited ? { safetyCap: stepCap } : {}),
      canContinue: true,
      ...(stepLimitFinalized ? { stepLimitFinalized: true } : {}),
      message: limitMessage,
    });
    emit({
      kind: 'step_limit',
      step: steps,
      maxSteps,
      ...(unlimited ? { safetyCap: stepCap } : {}),
      canContinue: true,
      ...(stepLimitFinalized ? { stepLimitFinalized: true } : {}),
      message: limitMessage,
    });
    return {
      text: lastText,
      steps,
      maxSteps,
      ...(unlimited ? { safetyCap: stepCap } : {}),
      ...(stepLimitFinalized ? { stepLimitFinalized: true } : {}),
      maxStepsReached: true,
      canContinue: true,
    };
    } finally {
      // ★ 轮末彻底清零：任何出口路径均立即销毁本轮临时思考缓存与签名（Design §6.4）
      turnThinkingMap.clear();
      // ★ v4.0：释放活跃回合隔离桶至全局 LRU，并推进显式 pin 跨回合 TTL
      try { this.releaseActiveTurnOutputs(currentTurnId); } catch { /* ignore */ }
      try { turnPinRegistry.advanceTurn(); } catch { /* ignore */ }
      // ★ 轮末异步增量维护会话线索 sidecar 与原生 v4-self ECHO 索引（绝不阻塞主循环，只读模式不写盘）
      if (!readonlyEnabled() && this.store && sessionId) {
        const stRef = this.store;
        const ckOpts = checkpointBaseCfg;
        const selfSyncEnabled = this.config?.echoLive?.nativeSelfSync !== false;
        const selfDbPath = selfSyncEnabled
          ? (this.config?.echoLive?.dbPath || indexDbPath(this.config))
          : '';
        setImmediate(() => {
          syncSessionThreads({ store: stRef, sessionId, persist: true, readonly: false, opts: ckOpts }).catch((err) => {
            console.warn(JSON.stringify({
              event: 'session_threads_sync_error',
              sessionId,
              code: err?.code || 'SYNC_ERROR',
              error: String(err?.message || err).slice(0, 300),
            }));
          });
          if (selfSyncEnabled && selfDbPath) {
            syncNativeSessionToEcho({
              dbPath: selfDbPath,
              sessionsRoot: stRef.root,
              sessionId,
              store: stRef,
              readonly: false,
            }).then((syncRes) => {
              if (syncRes && syncRes.ok === false) {
                const payload = {
                  event: 'v4_self_echo_sync_error',
                  sessionId,
                  code: syncRes.code || 'SYNC_FAILED',
                  error: String(syncRes.error || 'unknown sync failure').slice(0, 300),
                };
                console.warn(JSON.stringify(payload));
                try { emit({ kind: 'echo_sync_error', type: 'echo_sync_error', ...payload }); } catch { /* stream may be closed */ }
              }
            }).catch((err) => {
              const payload = {
                event: 'v4_self_echo_sync_error',
                sessionId,
                code: err?.code || 'SYNC_EXCEPTION',
                error: String(err?.message || err).slice(0, 300),
              };
              console.warn(JSON.stringify(payload));
              try { emit({ kind: 'echo_sync_error', type: 'echo_sync_error', ...payload }); } catch { /* stream may be closed */ }
            });
          }
        });
      }
    }
  }
}
